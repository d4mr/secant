//! VoiceOver for a Secant surface in any `NSView`: AccessKit's macOS adapter
//! and a [`Bridge`], wired the one way that is safe inside AppKit. Needs the
//! `macos-embed` feature.
//!
//! VoiceOver asks for the tree from inside AppKit calls, sometimes while the
//! host is using its `Ui` (mid-frame, in a resize). So:
//!
//! * [`MacAccess`] is not kept behind the host's own borrow of its `Ui`, and
//!   every method takes `&self`: call it from a view callback at any time.
//! * It never holds a `Ui`. When the adapter first needs the tree the host
//!   *lends* one: a closure that calls `read(&ui, backing_scale)`, or returns
//!   without calling it when the `Ui` is busy. The adapter then shows a
//!   placeholder, [`MacAccess`] asks for a frame through `wake`, and the next
//!   [`update`](MacAccess::update) sends the whole tree.
//! * Requests from assistive technology wait for the next frame, like input.
//! * Notifications are posted by [`raise_events`](MacAccess::raise_events),
//!   which the host calls with no borrow held: VoiceOver may ask for the tree
//!   while they are posted.
//!
//! Each frame:
//!
//! ```ignore
//! access.apply_requests(&mut ui);
//! ui.frame(w, h, dt);
//! access.update(&ui, scale);
//! // ...once the `Ui` is no longer borrowed:
//! access.raise_events();
//! ```
//!
//! A view class the host defines uses [`MacAccess::new`] and forwards
//! `accessibilityChildren`, `accessibilityFocusedUIElement` and
//! `accessibilityHitTest:` to [`view_children`](MacAccess::view_children),
//! [`focused_element`](MacAccess::focused_element) and
//! [`hit_test`](MacAccess::hit_test). A view whose class it does not control
//! (one a browser engine made) uses [`MacAccess::subclassing`], which answers those
//! three itself.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem;
use std::ptr::{self, null_mut};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use accesskit_macos::{Adapter, NSPoint, QueuedEvents, SubclassingAdapter};
use block2::RcBlock;
use objc2::ffi;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{AnyThread, sel};
use objc2_app_kit::NSAccessibilityCustomAction;
use objc2_foundation::{NSArray, NSString};

use super::Bridge;
use super::accesskit::{Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, NodeId, TreeId, TreeUpdate};
use super::for_macos;
use crate::ui::Ui;

/// What a context menu is called in VoiceOver's list of actions, as on iOS.
const SHOW_MENU: &str = "Show menu";

thread_local! {
    /// The trees of this thread whose views are alive: what the element
    /// methods `install` adds look a node's actions up in.
    static LIVE: RefCell<Vec<Weak<Tree>>> = const { RefCell::new(Vec::new()) };
}

/// The tree's state, shared with the handlers the adapter owns.
struct Tree {
    bridge: RefCell<Bridge>,
    /// The adapter asked for the whole tree while the `Ui` was busy, and got
    /// a placeholder; the next frame sends the tree.
    owe_full: Cell<bool>,
    /// Inside the adapter's request for the tree: an update now would
    /// re-enter it.
    activating: Cell<bool>,
    wake: Box<dyn Fn()>,
    /// Requests this tree's elements take, for the next frame.
    requests: Rc<RefCell<Vec<ActionRequest>>>,
}

impl Tree {
    /// The whole tree for an adapter that is starting, if the host can lend
    /// its `Ui` now. If not, owe it and ask for a frame.
    fn initial(&self, lend: &mut dyn FnMut(&mut dyn FnMut(&Ui, f64))) -> Option<TreeUpdate> {
        let mut full = None;
        if let Ok(mut bridge) = self.bridge.try_borrow_mut() {
            self.activating.set(true);
            lend(&mut |ui, scale| {
                bridge.set_scale(scale);
                full = Some(for_macos(bridge.full(ui)));
            });
            self.activating.set(false);
        }
        self.owe_full.set(full.is_none());
        if full.is_none() {
            (self.wake)();
        }
        full
    }

    /// What this frame changed: the whole tree if one is owed, nothing until
    /// a client has asked for a tree.
    fn after_frame(&self, ui: &Ui, scale: f64) -> Option<TreeUpdate> {
        let mut bridge = self.bridge.try_borrow_mut().ok()?;
        bridge.set_scale(scale);
        if self.owe_full.replace(false) {
            return Some(for_macos(bridge.full(ui)));
        }
        if !bridge.started() {
            return None;
        }
        bridge.update(ui).map(for_macos)
    }

    /// Send an action from VoiceOver as the matching input: for the next
    /// frame, and ask for one.
    fn request(&self, request: ActionRequest) {
        self.requests.borrow_mut().push(request);
        (self.wake)();
    }
}

/// What the adapter calls when it first needs the tree.
struct Activation<L> {
    tree: Rc<Tree>,
    lend: L,
}

impl<L: FnMut(&mut dyn FnMut(&Ui, f64))> ActivationHandler for Activation<L> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.tree.initial(&mut self.lend)
    }
}

/// Queues AccessKit's requests for the next frame, and asks for one.
struct Requests {
    queue: Rc<RefCell<Vec<ActionRequest>>>,
    tree: Rc<Tree>,
}

impl ActionHandler for Requests {
    fn do_action(&mut self, request: ActionRequest) {
        self.queue.borrow_mut().push(request);
        (self.tree.wake)();
    }
}

enum Platform {
    /// The host's view class forwards the accessibility methods.
    Forwarded(Adapter),
    /// The adapter subclassed the view and answers them itself.
    Subclassed(SubclassingAdapter),
}

impl Platform {
    fn update(&mut self, update: TreeUpdate) -> Option<QueuedEvents> {
        match self {
            Platform::Forwarded(adapter) => adapter.update_if_active(|| update),
            Platform::Subclassed(adapter) => adapter.update_if_active(|| update),
        }
    }

    fn set_view_focused(&mut self, focused: bool) -> Option<QueuedEvents> {
        match self {
            Platform::Forwarded(adapter) => adapter.update_view_focus_state(focused),
            Platform::Subclassed(adapter) => adapter.update_view_focus_state(focused),
        }
    }
}

/// One view's accessibility tree, served to VoiceOver. See the
/// [module docs](self) for the calls a host makes. Main thread only.
pub struct MacAccess {
    platform: RefCell<Platform>,
    tree: Rc<Tree>,
    requests: Rc<RefCell<Vec<ActionRequest>>>,
    events: RefCell<Vec<QueuedEvents>>,
    /// A focus change not yet given to the adapter.
    view_focus: Cell<Option<bool>>,
}

impl MacAccess {
    /// For a view class the host defines, which forwards the three
    /// accessibility methods. `view_focused` is whether the view has
    /// keyboard focus now. `wake` asks the host for a frame soon; it may be
    /// called from inside an AppKit callback, so it must only schedule one.
    ///
    /// Panics off the main thread, or if `view` is null.
    ///
    /// # Safety
    ///
    /// `view` must be a valid `NSView`.
    pub unsafe fn new(view: *mut c_void, view_focused: bool, wake: impl Fn() + 'static) -> MacAccess {
        let (tree, requests, handler) = parts(wake);
        // SAFETY: the caller's contract. The adapter keeps a weak reference.
        let adapter = unsafe { Adapter::new(view, view_focused, handler) };
        MacAccess::with(Platform::Forwarded(adapter), tree, requests)
    }

    /// For a view whose class the host does not control: dynamically
    /// subclasses it to answer the accessibility methods, until this value
    /// is dropped. Make it before the view is first shown or focused, and
    /// tell it about focus with [`set_view_focused`](Self::set_view_focused).
    ///
    /// `lend` lends the `Ui` (see the [module docs](self)); it must only read
    /// the `Ui`, and must not message the view's accessibility methods.
    ///
    /// Panics off the main thread, if `view` is null, or if the view already
    /// has one.
    ///
    /// # Safety
    ///
    /// `view` must be a valid `NSView`.
    pub unsafe fn subclassing(
        view: *mut c_void,
        lend: impl FnMut(&mut dyn FnMut(&Ui, f64)) + 'static,
        wake: impl Fn() + 'static,
    ) -> MacAccess {
        let (tree, requests, handler) = parts(wake);
        let activation = Activation { tree: tree.clone(), lend };
        // SAFETY: the caller's contract.
        let adapter = unsafe { SubclassingAdapter::new(view, activation, handler) };
        MacAccess::with(Platform::Subclassed(adapter), tree, requests)
    }

    fn with(platform: Platform, tree: Rc<Tree>, requests: Rc<RefCell<Vec<ActionRequest>>>) -> MacAccess {
        MacAccess {
            platform: RefCell::new(platform),
            tree,
            requests,
            events: RefCell::new(Vec::new()),
            view_focus: Cell::new(None),
        }
    }

    /// Before a frame: carry out what assistive technology asked for.
    pub fn apply_requests(&self, ui: &mut Ui) {
        let Ok(mut bridge) = self.tree.bridge.try_borrow_mut() else { return };
        let requests = std::mem::take(&mut *self.requests.borrow_mut());
        for request in &requests {
            bridge.act(ui, request);
        }
    }

    /// After a frame: send the adapter what changed, at `scale` device pixels
    /// per logical pixel. Nothing is computed until a client has asked for
    /// the tree.
    pub fn update(&self, ui: &Ui, scale: f64) {
        if self.tree.activating.get() {
            return;
        }
        // The adapter first: an update made is one it must receive.
        let Ok(mut platform) = self.platform.try_borrow_mut() else { return };
        let mut events = Vec::new();
        if let Some(focused) = self.view_focus.take() {
            events.extend(platform.set_view_focused(focused));
        }
        if let Some(update) = self.tree.after_frame(ui, scale) {
            events.extend(platform.update(update));
        }
        drop(platform);
        self.events.borrow_mut().extend(events);
        install();
    }

    /// The view gained or lost keyboard focus.
    pub fn set_view_focused(&self, focused: bool) {
        if self.tree.activating.get() {
            self.view_focus.set(Some(focused));
            return;
        }
        let Ok(mut platform) = self.platform.try_borrow_mut() else {
            // Given to the adapter with the next update.
            self.view_focus.set(Some(focused));
            return;
        };
        self.view_focus.set(None);
        let events = platform.set_view_focused(focused);
        drop(platform);
        self.events.borrow_mut().extend(events);
    }

    /// Post the queued notifications. Call with no borrow held: VoiceOver
    /// may ask for the tree while they are posted.
    pub fn raise_events(&self) {
        install();
        let events = std::mem::take(&mut *self.events.borrow_mut());
        for events in events {
            events.raise();
        }
    }

    /// `accessibilityChildren`: an autoreleased `NSArray`. `None` when the
    /// adapter is in use (a re-entrant call) or the view was subclassed; a
    /// view forwards to `super` then.
    pub fn view_children(&self, lend: impl FnMut(&mut dyn FnMut(&Ui, f64))) -> Option<*mut c_void> {
        self.forwarded(lend, |adapter, activation| adapter.view_children(activation).cast())
    }

    /// `accessibilityFocusedUIElement`: an autoreleased element, or null.
    pub fn focused_element(&self, lend: impl FnMut(&mut dyn FnMut(&Ui, f64))) -> *mut c_void {
        self.forwarded(lend, |adapter, activation| adapter.focus(activation).cast()).unwrap_or(null_mut())
    }

    /// `accessibilityHitTest:` at a point in the view's window's screen
    /// coordinates, as AppKit passes it: an autoreleased element, or null.
    pub fn hit_test(&self, x: f64, y: f64, lend: impl FnMut(&mut dyn FnMut(&Ui, f64))) -> *mut c_void {
        let point = NSPoint::new(x, y);
        self.forwarded(lend, |adapter, activation| adapter.hit_test(point, activation).cast()).unwrap_or(null_mut())
    }

    fn forwarded<L: FnMut(&mut dyn FnMut(&Ui, f64))>(
        &self,
        lend: L,
        ask: impl FnOnce(&mut Adapter, &mut Activation<L>) -> *mut c_void,
    ) -> Option<*mut c_void> {
        let mut platform = self.platform.try_borrow_mut().ok()?;
        let Platform::Forwarded(adapter) = &mut *platform else { return None };
        let mut activation = Activation { tree: self.tree.clone(), lend };
        let answer = ask(adapter, &mut activation);
        install();
        Some(answer)
    }
}

type Parts = (Rc<Tree>, Rc<RefCell<Vec<ActionRequest>>>, Requests);

fn parts(wake: impl Fn() + 'static) -> Parts {
    let requests: Rc<RefCell<Vec<ActionRequest>>> = Rc::default();
    let tree = Rc::new(Tree {
        bridge: RefCell::new(Bridge::new()),
        owe_full: Cell::new(false),
        activating: Cell::new(false),
        wake: Box::new(wake),
        requests: requests.clone(),
    });
    LIVE.with(|live| live.borrow_mut().push(Rc::downgrade(&tree)));
    let handler = Requests { queue: requests.clone(), tree: tree.clone() };
    (tree, requests, handler)
}

/// What platform element's node this is, and what actions it has.
///
/// `accesskit_macos` gives its elements the class `AccessKitNode`, whose
/// one instance variable (`ivars`) holds `{ context: Weak<..>, node_id }`
/// in the version this crate builds against. Each word is tried as the
/// node id: only one that names a node of a live tree counts, anything
/// else is no node.
fn node_actions(object: *mut AnyObject) -> Option<Actions> {
    // SAFETY: the object is an `AnyObject` a platform method was called on;
    // the ivar and its offset are asked for by name, not assumed.
    let class = AnyClass::get(c"AccessKitNode")?;
    let ivar = class.instance_variable(c"ivars")?;
    // The encoding's first number is the ivar's size in bytes; the fields
    // are three words wide in this version.
    let encoding = ivar.type_encoding().to_bytes();
    let size: usize = std::str::from_utf8(encoding.get(1..)?).ok()?.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    if size < 24 {
        return None;
    }
    // SAFETY: the ivar is in this instance and at least 24 bytes wide; its
    // words are read unaligned.
    let words = unsafe { (object as *mut u8).add(ivar.offset() as usize) as *const u64 };
    for at in 0..3 {
        // SAFETY: `at` is inside the ivar.
        let id = NodeId(unsafe { words.add(at).read_unaligned() });
        let found = LIVE.with(|live| {
            let mut live = live.borrow_mut();
            live.retain(|tree| tree.strong_count() > 0);
            live.iter().find_map(|weak| {
                let tree = weak.upgrade()?;
                let (names, menu) = {
                    let bridge = tree.bridge.try_borrow().ok()?;
                    bridge.node_actions(id)?
                };
                Some(Actions { tree, node: id, names, menu })
            })
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// A node's own actions and its menu, and the tree they belong to.
struct Actions {
    tree: Rc<Tree>,
    node: NodeId,
    names: Vec<String>,
    menu: bool,
}

fn custom_action(name: &str, tree: &Rc<Tree>, node: NodeId, action: Action, data: Option<ActionData>) -> Retained<NSAccessibilityCustomAction> {
    let tree = Rc::downgrade(tree);
    let block = RcBlock::new(move || -> Bool {
        let Some(tree) = tree.upgrade() else { return Bool::NO };
        tree.request(ActionRequest { action, target_tree: TreeId::ROOT, target_node: node, data: data.clone() });
        Bool::YES
    });
    // `initWithName:handler:` copies the block, which only touches the
    // main thread's tree.
    NSAccessibilityCustomAction::initWithName_handler(NSAccessibilityCustomAction::alloc(), &NSString::from_str(name), Some(&block))
}

/// `accessibilityCustomActions`: the element's `.action(..)`s, in order,
/// then its context menu.
///
/// `accesskit_macos` 0.26 maps no custom actions and no
/// `Action::ShowContextMenu`, so this is added to its element class.
unsafe extern "C" fn custom_actions(object: *mut AnyObject, _cmd: Sel) -> *mut AnyObject {
    let Some(actions) = node_actions(object) else { return null_mut() };
    let mut list: Vec<Retained<NSAccessibilityCustomAction>> = Vec::with_capacity(actions.names.len() + usize::from(actions.menu));
    for (at, name) in actions.names.iter().enumerate() {
        list.push(custom_action(name, &actions.tree, actions.node, Action::CustomAction, Some(ActionData::CustomAction(at as i32))));
    }
    if actions.menu {
        list.push(custom_action(SHOW_MENU, &actions.tree, actions.node, Action::ShowContextMenu, None));
    }
    let array = NSArray::from_retained_slice(&list);
    Retained::autorelease_return(array).cast()
}

static INSTALLED: AtomicBool = AtomicBool::new(false);
static ORIGINAL_ALLOWED: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// `isAccessibilitySelectorAllowed:`: let `accessibilityCustomActions`
/// through on the elements that have actions, as the class does for the
/// selectors it implements itself.
unsafe extern "C" fn selector_allowed(object: *mut AnyObject, cmd: Sel, selector: Sel) -> bool {
    if selector == sel!(accessibilityCustomActions) && node_actions(object).is_some() {
        return true;
    }
    let original = ORIGINAL_ALLOWED.load(Ordering::Relaxed);
    if original.is_null() {
        return false;
    }
    // SAFETY: the implementation `install` replaced, with the signature of
    // `-[PlatformNode isAccessibilitySelectorAllowed:]`.
    let original: unsafe extern "C" fn(*mut AnyObject, Sel, Sel) -> bool = unsafe { mem::transmute(original) };
    unsafe { original(object, cmd, selector) }
}

/// Teach AccessKit's macOS element class to answer
/// `accessibilityCustomActions`. `accesskit_macos` makes the class when
/// the first element is asked for, so this is tried until it is there.
fn install() {
    if INSTALLED.load(Ordering::Relaxed) {
        return;
    }
    let Some(class) = AnyClass::get(c"AccessKitNode") else { return };
    // SAFETY: the class is AccessKit's own element class; the method is
    // new and its encoding is a method returning an object (`@@:`), and
    // the selector check keeps its signature.
    unsafe {
        let custom: unsafe extern "C" fn(*mut AnyObject, Sel) -> *mut AnyObject = custom_actions;
        ffi::class_addMethod(ptr::from_ref(class).cast_mut(), sel!(accessibilityCustomActions), mem::transmute::<_, Imp>(custom), c"@@:".as_ptr());
        let method = ffi::class_getInstanceMethod(ptr::from_ref(class), sel!(isAccessibilitySelectorAllowed:));
        if let Some(method) = method.as_ref()
            && let Some(original) = ffi::method_getImplementation(method)
        {
            ORIGINAL_ALLOWED.store(original as *mut c_void, Ordering::Relaxed);
            let allowed: unsafe extern "C" fn(*mut AnyObject, Sel, Sel) -> bool = selector_allowed;
            ffi::method_setImplementation(method, mem::transmute::<_, Imp>(allowed));
        }
    }
    INSTALLED.store(true, Ordering::Relaxed);
}
