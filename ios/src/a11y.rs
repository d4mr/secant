//! VoiceOver, Voice Control, Switch Control and UI tests: the view's
//! accessibility elements.
//!
//! [`access`] serves [`secant::a11y::Bridge`]'s flat list as
//! `UIAccessibilityElement`s, one for each thing to stop on, kept for as long
//! as the thing is there so a reader's cursor stays where it is. What a
//! reader does goes to the `Ui` at once, through the paths a finger's tap
//! takes, and shows with the next frame.
//!
//! The field being typed in answers questions about its text through UIKit's
//! text view that stands over it (`accessibilityTextInputResponder`), which
//! is what VoiceOver moves through by character and word and echoes typing
//! from. It stays the same element, so the cursor does not jump when typing
//! starts.
//!
//! Lists, tabs and bars are containers around their elements, so that a
//! reader says when it comes to one and can jump over it, and a view of the
//! host's has the place of the hole it shows through.
//!
//! Nothing is worked out until something asks: VoiceOver running, or the
//! first question from UIKit (a UI test, Switch Control).

mod large;
mod rotors;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ptr::NonNull;
use std::rc::{Rc, Weak as RcWeak};

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSArray, NSAttributedString, NSDictionary, NSNumber, NSObject, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, NSObjectUIAccessibilityAction, NSObjectUIAccessibilityContainer, NSObjectUIAccessibilityTextOperations,
    UIAccessibilityAnnouncementNotification, UIAccessibilityContainerType, UIAccessibilityConvertFrameToScreenCoordinates, UIAccessibilityCustomAction,
    UIAccessibilityElement, UIAccessibilityExpandedStatus, UIAccessibilityIdentification, UIAccessibilityIsVoiceOverRunning,
    UIAccessibilityLayoutChangedNotification, UIAccessibilityNotifications, UIAccessibilityPageScrolledNotification, UIAccessibilityPostNotification,
    UIAccessibilityPriorityHigh, UIAccessibilityScreenChangedNotification, UIAccessibilityScrollDirection, UIAccessibilitySpeechAttributeAnnouncementPriority,
    UIAccessibilitySpeechAttributeLanguage, UIAccessibilityTextAttributeHeadingLevel, UIAccessibilityTraitAdjustable, UIAccessibilityTraitButton,
    UIAccessibilityTraitHeader, UIAccessibilityTraitImage, UIAccessibilityTraitLink, UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText, UIAccessibilityTraitTabBar, UIAccessibilityTraitToggleButton,
    UIAccessibilityTraitUpdatesFrequently, UIAccessibilityTraits, UIView,
};
use secant::Ui;
use secant::a11y::accesskit::{Action, ActionData, ActionRequest, NodeId, TreeId};
use secant::a11y::{Bridge, Element, Group, GroupKind, News, Screen, Toward, Traits};

pub(crate) use large::Large;
use rotors::Rotors;

use crate::places::rect;
use crate::view::{Access, SecantView};

/// Frames a list may go on moving before a reader is told anyway: what never
/// rests would never be said.
const PATIENCE: u32 = 30;

/// What the adapter itself says, for an app in another language than English.
pub struct Words {
    /// The action that opens an element's menu.
    pub menu: String,
    /// The hint of a field nobody is typing in. UIKit has no public trait
    /// that says "text field".
    pub edit: String,
    /// After a three-finger swipe: the page and how many there are.
    pub page: Box<dyn Fn(u32, u32) -> String>,
}

impl Default for Words {
    fn default() -> Self {
        Words { menu: "Show menu".into(), edit: "Text field. Double tap to edit.".into(), page: Box::new(|page, of| format!("Page {page} of {of}")) }
    }
}

/// A [`SecantView`]'s accessibility, for [`SecantView::set_access`].
pub fn access(words: Words) -> Box<dyn Access> {
    let shared = Shared { bridge: RefCell::new(Bridge::new()), words, on: Cell::new(None) };
    Box::new(Served {
        shared: Rc::new(shared),
        shown: Vec::new(),
        groups: HashMap::new(),
        order: Vec::new(),
        array: NSArray::new(),
        rotors: Rotors::default(),
        asked: false,
        screen: None,
        left: HashMap::new(),
        read_from: None,
        moved: None,
        warned: HashSet::new(),
    })
}

/// What the elements use too, when a reader acts on one.
struct Shared {
    bridge: RefCell<Bridge>,
    words: Words,
    /// Where the reader's cursor is.
    on: Cell<Option<NodeId>>,
}

/// What stands where in the reading order, besides what it says.
#[derive(Clone, PartialEq)]
struct Slot {
    id: NodeId,
    group: Option<NodeId>,
    hole: Option<Retained<UIView>>,
}

struct Served {
    shared: Rc<Shared>,
    shown: Vec<(Element, Retained<SecantElement>)>,
    groups: HashMap<NodeId, (Group, Retained<SecantElement>)>,
    order: Vec<Slot>,
    array: Retained<NSArray>,
    rotors: Rotors,
    /// Something wants elements, and there is a list for it.
    asked: bool,
    screen: Option<Screen>,
    /// Where the reader was on each screen when another came over it.
    left: HashMap<Option<NodeId>, NodeId>,
    /// Where a handler sent the reader.
    read_from: Option<String>,
    /// Something came, went or moved, this many frames ago, and the reader
    /// has not been told.
    moved: Option<u32>,
    /// The controls without a name this said so of.
    warned: HashSet<String>,
}

impl Access for Served {
    fn before_frame(&mut self, ui: &mut Ui) {
        self.read_from = ui.take_read_from().or(self.read_from.take());
    }

    fn after_frame(&mut self, ui: &Ui, view: &UIView) {
        if cfg!(debug_assertions) && ui.changed() {
            self.warn(ui);
        }
        if !self.asked && !UIAccessibilityIsVoiceOverRunning() {
            self.read_from = None;
            return;
        }
        let first = !self.asked;
        self.refresh(ui, view);
        let (news, screen) = {
            let mut bridge = self.shared.bridge.borrow_mut();
            (bridge.take_news(), bridge.screen().cloned())
        };
        let about = |screen: &Option<Screen>| screen.as_ref().map(|screen| (screen.id, screen.name.clone()));
        let sent = self.read_from.take().and_then(|path| self.shared.bridge.borrow().found(&path));
        if first || about(&screen) != about(&self.screen) {
            // Another screen: the reader starts from its first element, or
            // where it was when it comes back to one.
            let id = |screen: &Option<Screen>| screen.as_ref().map(|screen| screen.id);
            if let Some(on) = self.shared.on.get() {
                self.left.insert(id(&self.screen), on);
            }
            let back = self.left.remove(&id(&screen)).filter(|on| self.object(*on).is_some() && id(&screen) != id(&self.screen));
            let to = sent.or(back).or(screen.as_ref().and_then(|screen| screen.first)).and_then(|id| self.object(id));
            self.moved = None;
            // SAFETY: a constant; one of the view's elements.
            post(unsafe { UIAccessibilityScreenChangedNotification }, to.as_deref().map(AsRef::as_ref));
        } else if let Some(to) = sent.and_then(|id| self.object(id)) {
            self.moved = None;
            // SAFETY: as above.
            post(unsafe { UIAccessibilityLayoutChangedNotification }, Some(to.as_ref()));
        } else if let Some(frames) = &mut self.moved {
            *frames += 1;
            if !ui.animating() || *frames > PATIENCE {
                self.moved = None;
                // SAFETY: as above. Without an argument the cursor stays.
                post(unsafe { UIAccessibilityLayoutChangedNotification }, None);
            }
        }
        self.screen = screen;
        news.iter().for_each(say);
    }

    fn elements(&mut self, view: &UIView) -> Option<Retained<NSArray>> {
        if !self.asked
            && let Some(secant) = view.downcast_ref::<SecantView>()
        {
            // `None` from inside a frame: the next one tells.
            secant.peek(|ui| self.refresh(ui, view));
            secant.wake();
        }
        self.asked.then(|| self.array.clone())
    }

    fn element_at(&self, ui: &Ui, at: CGPoint) -> Option<Retained<AnyObject>> {
        let id = self.shared.bridge.borrow().element_at(ui, at.x as f32, at.y as f32)?;
        self.object(id).map(|object| object.into_super().into_super().into_super().into())
    }

    fn modal(&self) -> bool {
        self.shared.bridge.borrow().modal().is_some()
    }
}

impl Served {
    fn object(&self, id: NodeId) -> Option<Retained<SecantElement>> {
        self.shown.iter().find(|(element, _)| element.id == id && element.hole.is_none()).map(|(_, object)| object.clone())
    }

    /// Bring the elements up to date with the tree.
    fn refresh(&mut self, ui: &Ui, view: &UIView) {
        let mtm = view.mtm();
        let secant = view.downcast_ref::<SecantView>();
        let list = self.shared.bridge.borrow_mut().elements(ui);
        // An element is drawn in a hole too: a card that is both.
        let mut before: HashMap<(NodeId, bool), (Element, Retained<SecantElement>)> =
            self.shown.drain(..).map(|(old, object)| ((old.id, old.hole.is_some()), (old, object))).collect();
        let mut moved = false;
        let mut order = Vec::with_capacity(list.len());
        for new in list {
            // A view that says it's hidden is one element, and nobody reads what is in it.
            let hole = new.hole.as_deref().and_then(|name| secant?.placed(name)).filter(|view| !unsafe { msg_send![&**view, accessibilityElementsHidden] });
            if new.hole.is_none() || hole.is_some() {
                order.push(Slot { id: new.id, group: new.group, hole });
            }
            let object = match before.remove(&(new.id, new.hole.is_some())) {
                Some((old, object)) => {
                    if old != new {
                        moved |= old.frame != new.frame || old.away != new.away;
                        object.describe(&new, &self.shared, mtm);
                    }
                    object
                }
                None => {
                    let object = SecantElement::new(view, &self.shared, mtm);
                    object.describe(&new, &self.shared, mtm);
                    object
                }
            };
            if new.traits.has(Traits::FIELD) {
                // Not that of a password: a reader would say what was typed. Its value is its bullets.
                let text = secant.filter(|_| new.traits.has(Traits::FOCUSED)).and_then(SecantView::text_view).filter(|text| !text.is_secure());
                object.setAccessibilityTextInputResponder(text.as_deref().map(ProtocolObject::from_ref), mtm);
            }
            self.shown.push((new, object));
        }
        let regrouped = self.group(&order, view, mtm);
        if !self.asked || order != self.order || regrouped {
            moved = true;
            self.order = order;
            self.array = self.arrange(mtm);
        }
        self.rotors.follow(self.shown.iter().map(|(element, object)| (&element.rotors[..], object)), view, mtm);
        if moved {
            self.moved = Some(self.moved.unwrap_or(0));
        }
        self.asked = true;
    }

    /// Keep a container for each group the elements are in. True when one
    /// came, went or changed.
    fn group(&mut self, order: &[Slot], view: &UIView, mtm: MainThreadMarker) -> bool {
        let bridge = self.shared.bridge.borrow();
        let mut before = std::mem::take(&mut self.groups);
        let mut changed = false;
        for slot in order {
            let mut at = slot.group;
            while let Some(group) = at.and_then(|id| bridge.group(id)) {
                if self.groups.contains_key(&group.id) {
                    break;
                }
                let object = match before.remove(&group.id) {
                    Some((old, object)) if old == *group => object,
                    old => {
                        changed = true;
                        let object = old.map_or_else(|| SecantElement::new(view, &self.shared, mtm), |(_, object)| object);
                        object.contain(group, mtm);
                        object
                    }
                };
                self.groups.insert(group.id, (group.clone(), object));
                at = group.parent;
            }
        }
        changed || !before.is_empty()
    }

    /// The elements in their containers, and each container's place.
    fn arrange(&self, mtm: MainThreadMarker) -> Retained<NSArray> {
        // The groups open at this point, outermost first, and what is in
        // each so far; the view itself is the first.
        let mut open: Vec<(Option<NodeId>, Vec<Retained<AnyObject>>)> = vec![(None, Vec::new())];
        let close = |open: &mut Vec<(Option<NodeId>, Vec<Retained<AnyObject>>)>| {
            let Some((Some(id), inside)) = open.pop() else { return };
            let Some((_, object)) = self.groups.get(&id) else { return };
            // SAFETY: accessibility elements and views.
            unsafe { object.setAccessibilityElements(Some(&NSArray::from_retained_slice(&inside)), mtm) };
            if let Some((_, outer)) = open.last_mut() {
                outer.push(object.clone().into_super().into_super().into_super().into());
            }
        };
        let object = |slot: &Slot| self.shown.iter().find(|(e, _)| e.id == slot.id && e.hole.is_some() == slot.hole.is_some()).map(|(_, object)| object.clone());
        for slot in &self.order {
            let mut chain: Vec<Option<NodeId>> = Vec::new();
            let mut at = slot.group;
            while let Some((group, _)) = at.and_then(|id| self.groups.get(&id)) {
                chain.insert(0, Some(group.id));
                at = group.parent;
            }
            chain.insert(0, None);
            let shared = chain.iter().zip(&open).take_while(|(id, (open, _))| *id == open).count();
            while open.len() > shared {
                close(&mut open);
            }
            open.extend(chain[shared..].iter().map(|id| (*id, Vec::new())));
            let around = slot.group.and_then(|id| self.groups.get(&id)).map(|(_, object)| object);
            let Some(object) = object(slot) else { continue };
            object.stand_in(around.map(|object| object.as_ref()));
            let (_, inside) = open.last_mut().expect("the view's own never closes");
            inside.push(match &slot.hole {
                Some(view) => view.clone().into_super().into_super().into(),
                None => object.into_super().into_super().into_super().into(),
            });
        }
        while open.len() > 1 {
            close(&mut open);
        }
        for (group, object) in self.groups.values() {
            let around = group.parent.and_then(|id| self.groups.get(&id)).map(|(_, object)| object);
            object.stand_in(around.map(|object| object.as_ref()));
        }
        NSArray::from_retained_slice(&open.remove(0).1)
    }

    /// Say once of each control without a name that it has none.
    fn warn(&mut self, ui: &Ui) {
        for problem in ui.unnamed_controls() {
            if !self.warned.contains(&problem) {
                eprintln!("secant: {problem}");
                self.warned.insert(problem);
            }
        }
    }
}

fn post(what: UIAccessibilityNotifications, with: Option<&AnyObject>) {
    // SAFETY: on the main thread, with the argument each notification takes:
    // nothing, an element, or something to say.
    unsafe { UIAccessibilityPostNotification(what, with) };
}

fn say(news: &News) {
    let words = NSString::from_str(&news.text);
    // SAFETY: constants, and a string with the attribute's own kind of value.
    unsafe {
        if news.urgent {
            let attributes = NSDictionary::from_slices(&[UIAccessibilitySpeechAttributeAnnouncementPriority], &[UIAccessibilityPriorityHigh.as_ref() as &AnyObject]);
            let words = NSAttributedString::new_with_attributes(&words, &attributes);
            post(UIAccessibilityAnnouncementNotification, Some(&words));
        } else {
            post(UIAccessibilityAnnouncementNotification, Some(&words));
        }
    }
}

pub(crate) struct Ivars {
    view: Weak<SecantView>,
    shared: RcWeak<Shared>,
    id: Cell<Option<NodeId>>,
    presses: Cell<bool>,
    away: Cell<bool>,
    /// Points on the view.
    frame: Cell<[f32; 4]>,
}

define_class!(
    // SAFETY: the overrides call super where UIKit asks for it; no Drop.
    #[unsafe(super(UIAccessibilityElement, objc2_ui_kit::UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "SecantAccessibilityElement"]
    pub(crate) struct SecantElement;

    impl SecantElement {
        #[unsafe(method(accessibilityActivate))]
        fn activate(&self) -> bool {
            self.ivars().presses.get() && self.ask(Action::Click, None)
        }

        #[unsafe(method(accessibilityIncrement))]
        fn increment(&self) {
            self.ask(Action::Increment, None);
        }

        #[unsafe(method(accessibilityDecrement))]
        fn decrement(&self) {
            self.ask(Action::Decrement, None);
        }

        /// Worked out when asked: the view may have moved since the frame.
        #[unsafe(method(accessibilityFrame))]
        fn frame(&self) -> CGRect {
            self.on_screen()
        }

        #[unsafe(method(accessibilityPerformMagicTap))]
        fn magic_tap(&self) -> bool {
            self.with(|_, ui, _| ui.magic_tap().yes()).unwrap_or(false)
        }

        /// False goes on to the containers around: the app's own.
        #[unsafe(method(accessibilityPerformEscape))]
        fn escape(&self) -> bool {
            self.with(|bridge, ui, _| bridge.escape(ui).yes()).unwrap_or(false)
        }

        #[unsafe(method(accessibilityScroll:))]
        fn scroll(&self, direction: UIAccessibilityScrollDirection) -> bool {
            self.turn(direction)
        }

        #[unsafe(method(accessibilityElementDidBecomeFocused))]
        fn became_focused(&self) {
            // SAFETY: forwarding to NSObject's implementation.
            let _: () = unsafe { msg_send![super(self), accessibilityElementDidBecomeFocused] };
            if let Some(shared) = self.ivars().shared.upgrade() {
                shared.on.set(self.ivars().id.get());
            }
            if self.ivars().away.get() {
                self.ask(Action::ScrollIntoView, None);
            }
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for SecantElement {}
);

impl SecantElement {
    fn new(view: &UIView, shared: &Rc<Shared>, mtm: MainThreadMarker) -> Retained<SecantElement> {
        let ivars = Ivars {
            view: view.downcast_ref::<SecantView>().map_or_else(Weak::default, Weak::new),
            shared: Rc::downgrade(shared),
            id: Cell::new(None),
            presses: Cell::new(false),
            away: Cell::new(false),
            frame: Cell::new([0.0; 4]),
        };
        let this = SecantElement::alloc(mtm).set_ivars(ivars);
        // SAFETY: the designated initializer; the view, which serves the
        // element, is its container, and is held weakly.
        unsafe { msg_send![super(this), initWithAccessibilityContainer: view] }
    }

    fn describe(&self, element: &Element, shared: &Rc<Shared>, mtm: MainThreadMarker) {
        let ivars = self.ivars();
        ivars.id.set(Some(element.id));
        ivars.presses.set(element.presses);
        ivars.away.set(element.away);
        let string = |text: &str| NSString::from_str(text);
        self.setAccessibilityAttributedLabel(Some(&label(element)), mtm);
        self.setAccessibilityIdentifier(element.identifier.as_deref().map(string).as_deref());
        let spoken: Vec<_> = std::iter::once(&element.label).chain(&element.spoken).map(|name| string(name)).collect();
        let spoken = (!element.spoken.is_empty()).then(|| NSArray::from_retained_slice(&spoken));
        // SAFETY: strings, or nothing for the label alone.
        unsafe { self.setAccessibilityUserInputLabels(spoken.as_deref(), mtm) };
        self.setAccessibilityRespondsToUserInteraction(element.interactive(), mtm);
        self.setAccessibilityValue(element.value.as_deref().map(string).as_deref());
        let edit = (element.traits.has(Traits::FIELD) && !element.traits.has(Traits::DISABLED)).then_some(shared.words.edit.as_str());
        self.setAccessibilityHint(element.hint.as_deref().or(edit).map(string).as_deref());
        self.setAccessibilityTraits(traits(element.traits));
        ivars.frame.set(element.frame);
        self.setAccessibilityExpandedStatus(
            match element.expanded {
                Some(true) => UIAccessibilityExpandedStatus::Expanded,
                Some(false) => UIAccessibilityExpandedStatus::Collapsed,
                None => UIAccessibilityExpandedStatus::Unsupported,
            },
            mtm,
        );
        let named = element.actions.iter().enumerate().map(|(at, name)| (name.as_str(), Action::CustomAction, Some(ActionData::CustomAction(at as i32))));
        let menu = element.menu.then_some((shared.words.menu.as_str(), Action::ShowContextMenu, None));
        let actions: Vec<Retained<UIAccessibilityCustomAction>> = named.chain(menu).map(|(name, action, data)| self.action(name, action, data, mtm)).collect();
        let actions = (!actions.is_empty()).then(|| NSArray::from_retained_slice(&actions));
        self.setAccessibilityCustomActions(actions.as_deref(), mtm);
    }

    /// Be a container: not an element itself, but what is said when a
    /// reader comes to those in it.
    fn contain(&self, group: &Group, mtm: MainThreadMarker) {
        self.setIsAccessibilityElement(false);
        self.setAccessibilityLabel((!group.label.is_empty()).then(|| NSString::from_str(&group.label)).as_deref());
        // SAFETY: constants.
        let traits = if group.kind == GroupKind::Tabs { unsafe { UIAccessibilityTraitTabBar } } else { 0 };
        self.setAccessibilityTraits(traits);
        let kind = match group.kind {
            GroupKind::List => UIAccessibilityContainerType::List,
            GroupKind::Landmark => UIAccessibilityContainerType::Landmark,
            GroupKind::Tabs => UIAccessibilityContainerType::None,
            GroupKind::Named => UIAccessibilityContainerType::SemanticGroup,
        };
        self.setAccessibilityContainerType(kind, mtm);
        self.ivars().frame.set(group.frame);
    }

    /// Belong to `group`, or to the view itself.
    fn stand_in(&self, group: Option<&AnyObject>) {
        let view = self.ivars().view.load();
        let view: Option<&AnyObject> = view.as_deref().map(|view| view.as_ref());
        if let Some(container) = group.or(view) {
            // SAFETY: held weakly; both serve this element.
            unsafe { self.setAccessibilityContainer(Some(container)) };
        }
    }

    fn on_screen(&self) -> CGRect {
        let view = self.ivars().view.load();
        view.map_or(CGRect::ZERO, |view| UIAccessibilityConvertFrameToScreenCoordinates(rect(self.ivars().frame.get()), &view))
    }

    fn action(&self, name: &str, action: Action, data: Option<ActionData>, mtm: MainThreadMarker) -> Retained<UIAccessibilityCustomAction> {
        // Weakly: the element keeps the action.
        let element = Weak::new(self);
        let run = RcBlock::new(move |_: NonNull<UIAccessibilityCustomAction>| -> Bool {
            Bool::new(element.load().is_some_and(|element| element.ask(action, data.clone())))
        });
        // SAFETY: UIKit copies the block, which only touches the main thread.
        unsafe {
            UIAccessibilityCustomAction::initWithName_actionHandler(UIAccessibilityCustomAction::alloc(mtm), &NSString::from_str(name), RcBlock::as_ptr(&run))
        }
    }

    /// Do `f` with the `Ui`. `None` from inside a frame, or when the view or
    /// its access is gone.
    fn with<R>(&self, f: impl FnOnce(&mut Bridge, &mut Ui, &Words) -> R) -> Option<R> {
        let (view, shared) = (self.ivars().view.load()?, self.ivars().shared.upgrade()?);
        view.with_ui(|ui| Some(f(&mut *shared.bridge.try_borrow_mut().ok()?, ui, &shared.words))).flatten()
    }

    fn turn(&self, direction: UIAccessibilityScrollDirection) -> bool {
        // Up and down are where the content goes on; left and right are
        // where the fingers go.
        let toward: &[Toward] = match direction {
            UIAccessibilityScrollDirection::Up => &[Toward::Up],
            UIAccessibilityScrollDirection::Down => &[Toward::Down],
            UIAccessibilityScrollDirection::Left => &[Toward::Right],
            UIAccessibilityScrollDirection::Right => &[Toward::Left],
            UIAccessibilityScrollDirection::Next => &[Toward::Down, Toward::Right],
            UIAccessibilityScrollDirection::Previous => &[Toward::Up, Toward::Left],
            _ => return false,
        };
        let Some(id) = self.ivars().id.get() else { return false };
        let page = self.with(|bridge, ui, words| {
            let (page, of) = toward.iter().find_map(|&toward| bridge.scroll_page(ui, id, toward))?;
            Some((words.page)(page, of))
        });
        let Some(page) = page.flatten() else { return false };
        // SAFETY: a constant, which takes a string.
        post(unsafe { UIAccessibilityPageScrolledNotification }, Some(&NSString::from_str(&page)));
        true
    }

    fn ask(&self, action: Action, data: Option<ActionData>) -> bool {
        let Some(target_node) = self.ivars().id.get() else { return false };
        let request = ActionRequest { action, target_tree: TreeId::ROOT, target_node, data };
        self.with(|bridge, ui, _| bridge.act(ui, &request).yes()).unwrap_or(false)
    }
}

/// The label with its language and a heading's level.
fn label(element: &Element) -> Retained<NSAttributedString> {
    let words = NSString::from_str(&element.label);
    let lang = element.lang.as_deref().map(NSString::from_str);
    let level = element.level.map(|level| NSNumber::new_usize(level.min(6)));
    let mut keys = Vec::new();
    let mut values: Vec<&AnyObject> = Vec::new();
    // SAFETY: constants, each with its own kind of value.
    unsafe {
        if let Some(lang) = &lang {
            keys.push(UIAccessibilitySpeechAttributeLanguage);
            values.push(lang.as_ref());
        }
        if let Some(level) = &level {
            keys.push(UIAccessibilityTextAttributeHeadingLevel);
            values.push(level.as_ref());
        }
        NSAttributedString::new_with_attributes(&words, &NSDictionary::from_slices(&keys, &values))
    }
}

fn traits(of: Traits) -> UIAccessibilityTraits {
    // SAFETY: constants.
    let known = unsafe {
        [
            (Traits::BUTTON, UIAccessibilityTraitButton),
            (Traits::LINK, UIAccessibilityTraitLink),
            (Traits::HEADER, UIAccessibilityTraitHeader),
            (Traits::IMAGE, UIAccessibilityTraitImage),
            (Traits::STATIC_TEXT, UIAccessibilityTraitStaticText),
            (Traits::ADJUSTABLE, UIAccessibilityTraitAdjustable),
            // Both: what UIKit's own switch says.
            (Traits::TOGGLE, UIAccessibilityTraitToggleButton | UIAccessibilityTraitButton),
            (Traits::SELECTED, UIAccessibilityTraitSelected),
            (Traits::DISABLED, UIAccessibilityTraitNotEnabled),
            (Traits::SEARCH_FIELD, UIAccessibilityTraitSearchField),
            (Traits::UPDATES_OFTEN, UIAccessibilityTraitUpdatesFrequently),
        ]
    };
    known.iter().filter(|(mine, _)| of.has(*mine)).fold(0, |all, (_, theirs)| all | theirs)
}
