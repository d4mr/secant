//! The view: its life, its clock, its frames. Its touches are in `input.rs`.
//!
//! [`SecantView`] is a plain `UIView` holding, bottom to top, the host's
//! placed views, a view whose layer Secant draws into, and the text view
//! that stands over the focused field. A host may add views of its own on
//! top.
//!
//! UIKit calls some methods from inside others (becoming first responder
//! asks for the text; setting a frame lays out), so nothing here holds the
//! [`State`] while it calls into UIKit, and every callback borrows with
//! `try_borrow_mut`. A callback that finds it taken is safe to skip: each
//! frame reads the size and the facts again.
//!
//! Metal is off limits in the background: iOS ends an app that submits GPU
//! work there. Each window has a life of its own (its scene's): the link is
//! stopped in the notification that announces the background, which waits
//! for what the GPU was given last, and nothing draws until the one that
//! ends it. That one draws at once, in the transaction the system shows the
//! window with, so the first thing seen is the present state.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, Once};

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGSize};
use objc2_foundation::{
    NSArray, NSNotification, NSNotificationCenter, NSNumber, NSObject, NSObjectNSDelayedPerforming, NSOperationQueue, NSProcessInfoPowerStateDidChangeNotification,
    NSProcessInfoThermalStateDidChangeNotification, NSRunLoop, NSRunLoopCommonModes, NSSet,
};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CAFrameRateRange, CALayer, CAMetalLayer, kCAGravityTopLeft};
use objc2_ui_kit::{UIGestureRecognizer, 
    NSObjectUIAccessibility, UIAccessibilityButtonShapesEnabledStatusDidChangeNotification, UIAccessibilityShouldDifferentiateWithoutColorDidChangeNotification,
    UIAccessibilityInvertColorsStatusDidChangeNotification, UIAccessibilityOnOffSwitchLabelsDidChangeNotification,
    UIAccessibilityPrefersCrossFadeTransitionsStatusDidChangeNotification, UIAccessibilityReduceMotionStatusDidChangeNotification,
    UIAccessibilityReduceTransparencyStatusDidChangeNotification, UIApplicationDidReceiveMemoryWarningNotification, UIEvent, UIHoverGestureRecognizer,
    UIKeyboardAnimationDurationUserInfoKey, UIKeyboardWillChangeFrameNotification, UIPanGestureRecognizer, UIPress, UIPressesEvent, UIResponder, UIScene,
    UISceneActivationState, UISceneDidEnterBackgroundNotification, UISceneWillEnterForegroundNotification, UIScreen, UITouch, UITraitAccessibilityContrast,
    UITraitDisplayGamut, UITraitDisplayScale, UITraitEnvironment, UITraitLayoutDirection, UITraitLegibilityWeight, UITraitPreferredContentSizeCategory,
    UITraitUserInterfaceStyle, UIView,
};
use secant::gpu::{GpuContext, Surface};
use secant::prelude::*;
use secant::{Cursor, Haptic, Report, Reserved, ReservedKind};

use crate::a11y::{Large, SecantElement};
use crate::clock::{Alarm, rates};
use crate::facts::{Facts, Look, resource_trait};
use crate::fingers::Fingers;
use crate::frames::{Log, Report as FrameReport, Sample};
use crate::glide::Glide;
use crate::haptics::Haptics;
use crate::health::{Remedy, Trouble};
use crate::input::Hands;
use crate::keyboard::Keyboard;
use crate::places::{self, Place};
use crate::putting_away::Pusher;
use crate::text::{EditAction, FieldNow, TextView};

/// Ticks in a row with nothing to draw before the link stops. A finger's
/// moves arrive once a frame: stopping at the first quiet tick would stop
/// and start the link through a slow drag, and each start costs a frame.
const IDLE_TICKS: u32 = 4;

/// Frames the GPU may have before a tick is left out. The layer has three
/// drawables: with one on the glass and two under way, the next would keep
/// the main thread waiting for one, and the touches with it.
const FRAMES_AHEAD: usize = 2;

/// What a [`SecantView`] shows and how.
pub struct Options {
    pub(crate) ui: Ui,
    pub(crate) theme: Rc<dyn Fn(Look) -> ThemeSpec>,
    pub(crate) on_look: Option<Rc<dyn Fn(&mut Ui, Look)>>,
}

impl Options {
    /// A view showing `root`, in the theme `theme` picks for the system's
    /// light or dark mode and contrast.
    pub fn new(theme: impl Fn(Look) -> ThemeSpec + 'static, root: impl Fn(&mut Cx) -> El + 'static) -> Options {
        let ui = Ui::new(theme(Look::default()), root);
        Options { ui, theme: Rc::new(theme), on_look: None }
    }

    /// The same with fonts of the app's own, by the name `Font::Family` asks
    /// for. Fails with the name of one that is not a font.
    pub fn with_fonts<'a>(
        theme: impl Fn(Look) -> ThemeSpec + 'static,
        root: impl Fn(&mut Cx) -> El + 'static,
        fonts: &[(&'a str, &'static [u8])],
    ) -> Result<Options, &'a str> {
        let ui = Ui::new_with_fonts(theme(Look::default()), root, fonts)?;
        Ok(Options { ui, theme: Rc::new(theme), on_look: None })
    }

    /// Read and write the app's models: several views, and the host's own
    /// code, share them.
    pub fn models(self, models: &secant::Models) -> Options {
        Options { ui: self.ui.with_models(models), ..self }
    }

    /// Hear how the system looks before the first frame and whenever it
    /// changes, just before the theme does: for what an app provides by it
    /// ([`Ui::set_host_backdrop`], a kit's solid glass).
    pub fn on_look(self, hear: impl Fn(&mut Ui, Look) + 'static) -> Options {
        Options { on_look: Some(Rc::new(hear)), ..self }
    }

    /// Set the `Ui` up before its first frame ([`Ui::provide`] and
    /// the rest).
    pub fn setup(mut self, setup: impl FnOnce(&mut Ui)) -> Options {
        setup(&mut self.ui);
        self
    }
}

/// Where a platform's assistive technology plugs in: called around every
/// frame, and asked for the view's accessibility elements.
pub trait Access {
    /// Carry out what assistive technology asked since the last frame.
    fn before_frame(&mut self, ui: &mut Ui);
    /// Take in what the frame changed.
    fn after_frame(&mut self, ui: &Ui, view: &UIView);
    /// What the scene has for the view's `accessibilityElements`, `None` to
    /// leave them to UIKit. The view adds the host's own views.
    fn elements(&mut self, view: &UIView) -> Option<Retained<NSArray>>;
    /// What is on top at a point of the view (as a finger that explores the
    /// screen asks), one of `elements`; `None` leaves it to UIKit.
    fn element_at(&self, ui: &Ui, at: CGPoint) -> Option<Retained<AnyObject>> {
        let _ = (ui, at);
        None
    }
    /// Something in the scene keeps the rest out of reach, so the host's
    /// views too.
    fn modal(&self) -> bool {
        false
    }
}

pub(crate) struct State {
    // Declared first, dropped first: it draws into the view's layer.
    surface: Option<Surface>,
    layer: Retained<CALayer>,
    trouble: Trouble,
    pub ui: Ui,
    theme: Rc<dyn Fn(Look) -> ThemeSpec>,
    on_look: Option<Rc<dyn Fn(&mut Ui, Look)>>,
    look: Option<Look>,
    /// Points and device pixels per point, as last laid out.
    size: CGSize,
    scale: f64,
    /// The glass shows the `Ui`'s scene.
    shown: bool,
    /// What the last frame reported, and where the focused field was: a
    /// change moves UIKit's views too.
    reports: Vec<Report>,
    field: Option<[f32; 4]>,
    pub log: Option<Log>,
}

/// What a frame leaves to do once the state is let go.
#[derive(Default)]
struct After {
    haptics: Vec<Haptic>,
    /// The reports, when they changed.
    moved: Option<Vec<Report>>,
    /// The focused field, unless the frame did not get to the glass: then
    /// UIKit's views stay where the last one left them.
    field: Option<Option<FieldNow>>,
    drew: bool,
    animating: bool,
    wake_in: Option<f32>,
}

/// Named by the class, unreachable from outside the crate.
#[derive(Default)]
pub struct Ivars {
    id: Cell<u64>,
    state: RefCell<Option<State>>,
    metal: OnceCell<Retained<MetalView>>,
    pub(crate) text: OnceCell<Retained<TextView>>,
    keyboard: RefCell<Option<Keyboard>>,
    /// The host is making the view first responder.
    takes_keys: Cell<bool>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    /// The screen the link follows.
    screen: Cell<usize>,
    /// The link's range is the one that saves power.
    saving: Cell<bool>,
    running: Cell<bool>,
    /// The link started again since the last tick.
    resumed: Cell<bool>,
    idle: Cell<u32>,
    background: Cell<bool>,
    /// Keep ticking until then for the keyboard.
    keyboard_until: Cell<f64>,
    last_tick: Cell<f64>,
    alarm: Cell<Alarm>,
    pub(crate) hands: OnceCell<Hands>,
    pub(crate) fingers: RefCell<Fingers>,
    /// The pointer's button that is down.
    pub(crate) button: Cell<Option<Button>>,
    pub(crate) glide: RefCell<Option<Glide>>,
    /// The pointer's shape, as UIKit was last told.
    pub(crate) cursor: Cell<Cursor>,
    /// The edges with gestures of Secant's, and who hears of them.
    edges: Cell<[bool; 4]>,
    on_edges: RefCell<Vec<Rc<dyn Fn([bool; 4])>>>,
    haptics: RefCell<Haptics>,
    pub(crate) placed: RefCell<Vec<Place>>,
    told: RefCell<Vec<Rc<dyn Fn(&[Report])>>>,
    access: RefCell<Option<Box<dyn Access>>>,
    large: OnceCell<Retained<Large>>,
}

define_class!(
    /// The layer Secant draws into. Touches and accessibility are its
    /// superview's.
    // SAFETY: UIView has no subclassing requirements beyond calling super;
    // no Drop.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SecantMetalView"]
    pub(crate) struct MetalView;

    impl MetalView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAMetalLayer::class()
        }
    }
);

impl MetalView {
    fn new(mtm: MainThreadMarker) -> Retained<MetalView> {
        // SAFETY: UIView's designated initializer through init.
        let view: Retained<MetalView> = unsafe { msg_send![MetalView::alloc(mtm), init] };
        view.setUserInteractionEnabled(false);
        view.setOpaque(false);
        let layer: Retained<CALayer> = view.layer();
        layer.setOpaque(false);
        // During a rotation the last frame stays at its size, not stretched.
        // SAFETY: a constant string.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        view
    }
}

define_class!(
    /// A Secant surface in a UIKit app. See the crate's docs.
    // SAFETY: the overrides call super where UIView asks for it; no Drop.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "SecantView"]
    pub struct SecantView;

    impl SecantView {
        #[unsafe(method(didMoveToWindow))]
        fn did_move_to_window(&self) {
            // SAFETY: forwarding to UIView's implementation.
            let _: () = unsafe { msg_send![super(self), didMoveToWindow] };
            if self.window().is_some() {
                self.attach();
            } else {
                self.detach();
            }
        }

        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            // SAFETY: forwarding to UIView's implementation.
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            // Read here, so that UIKit lays out again when they change.
            let reserved = self.reserved_regions();
            self.with_state(|state| state.ui.set_reserved(&reserved));
            self.sync();
        }

        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_changed(&self) {
            // SAFETY: forwarding to UIView's implementation.
            let _: () = unsafe { msg_send![super(self), safeAreaInsetsDidChange] };
            self.sync();
        }

        #[unsafe(method_id(hitTest:withEvent:))]
        fn hit_test(&self, point: CGPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
            self.hit(point, event)
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.own_touches(touches, event, TouchPhase::Began);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.own_touches(touches, event, TouchPhase::Moved);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.own_touches(touches, event, TouchPhase::Ended);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.own_touches(touches, event, TouchPhase::Cancelled);
        }

        /// Keys come here with no field focused (once the host makes the
        /// view first responder), and up from the text view with one. Only
        /// then: a web page placed in the view that opens a menu hands the
        /// keys to the nearest view around it that says yes, and the
        /// keyboard would come up for nobody.
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            self.ivars().takes_keys.get()
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.ivars().takes_keys.set(true);
            // SAFETY: forwarding to UIResponder's implementation.
            let became = unsafe { msg_send![super(self), becomeFirstResponder] };
            self.ivars().takes_keys.set(false);
            became
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !self.keys(presses, true) {
                // SAFETY: forwarding to UIResponder's implementation.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !self.keys(presses, false) {
                // SAFETY: forwarding to UIResponder's implementation.
                let _: () = unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] };
            }
        }

        #[unsafe(method_id(accessibilityElements))]
        fn accessibility_elements(&self) -> Option<Retained<NSArray>> {
            let served = self.ivars().access.try_borrow_mut().ok().and_then(|mut access| {
                let access = access.as_mut()?;
                Some((access.elements(self)?, access.modal()))
            });
            match served {
                Some((elements, true)) => Some(elements),
                Some((elements, false)) => Some(self.with_host_views(elements)),
                // SAFETY: forwarding to UIView's implementation.
                None => unsafe { msg_send![super(self), accessibilityElements] },
            }
        }

        #[unsafe(method_id(accessibilityHitTest:withEvent:))]
        fn accessibility_hit_test(&self, point: CGPoint, event: Option<&UIEvent>) -> Option<Retained<AnyObject>> {
            let on_top = self.ivars().access.try_borrow().ok().and_then(|access| self.peek(|ui| access.as_ref()?.element_at(ui, point))?);
            on_top.or_else(|| {
                // A view of the host's. Not an element of the scene's: by
                // UIKit's count one is there, but something covers it.
                // SAFETY: forwarding to UIView's implementation.
                let found: Option<Retained<AnyObject>> = unsafe { msg_send![super(self), accessibilityHitTest: point, withEvent: event] };
                found.filter(|found| found.downcast_ref::<SecantElement>().is_none())
            })
        }

        /// Two fingers, twice, anywhere: what the screen is for.
        #[unsafe(method(accessibilityPerformMagicTap))]
        fn magic_tap(&self) -> bool {
            self.with_ui(|ui| ui.magic_tap().yes()).unwrap_or(false)
        }

        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn gesture_should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            self.ivars().large.get().is_none_or(|large| large.may_begin(gesture))
        }

        #[unsafe(method(secantTick:))]
        fn on_tick(&self, link: &CADisplayLink) {
            self.tick(link.timestamp(), link.targetTimestamp());
        }

        #[unsafe(method(secantAlarm))]
        fn on_alarm(&self) {
            self.call_off();
            self.start();
        }

        #[unsafe(method(secantHover:))]
        fn on_hover(&self, gesture: &UIHoverGestureRecognizer) {
            self.hover(gesture);
        }

        #[unsafe(method(secantScroll:))]
        fn on_scroll(&self, pan: &UIPanGestureRecognizer) {
            self.scroll(pan);
        }

        #[unsafe(method(secantWheel:))]
        fn on_wheel(&self, pan: &UIPanGestureRecognizer) {
            self.wheel(pan);
        }

        #[unsafe(method(secantTraits))]
        fn on_traits(&self) {
            self.sync();
        }

        #[unsafe(method(secantSettings:))]
        fn on_settings(&self, _: &NSNotification) {
            self.sync();
        }

        /// The keyboard's animation begins at the end of the transaction
        /// that announces it, and lasts as long as it says.
        #[unsafe(method(secantKeyboard:))]
        fn on_keyboard(&self, note: &NSNotification) {
            // SAFETY: a constant string.
            let key = unsafe { UIKeyboardAnimationDurationUserInfoKey };
            let lasts = note.userInfo().and_then(|info| info.objectForKey(key)?.downcast::<NSNumber>().ok()).map_or(0.0, |n| n.doubleValue());
            self.ivars().keyboard_until.set(CACurrentMediaTime() + lasts);
            self.start();
        }

        #[unsafe(method(secantBackground:))]
        fn on_background(&self, note: &NSNotification) {
            if self.is_in(note) {
                self.ivars().background.set(true);
                self.stop();
                self.with_state(|state| {
                    if let Some(surface) = &mut state.surface {
                        surface.wait_until_scheduled();
                    }
                    // Memory an app in the background holds is what gets it
                    // ended.
                    state.trim();
                });
            }
        }

        #[unsafe(method(secantForeground:))]
        fn on_foreground(&self, note: &NSNotification) {
            if self.is_in(note) {
                self.ivars().background.set(false);
                self.sync();
            }
        }

        #[unsafe(method(secantMemory:))]
        fn on_memory(&self, _: &NSNotification) {
            self.with_state(State::release);
            self.start();
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for SecantView {}
);

thread_local! {
    /// The views alive, for wakes from other threads, which can carry a
    /// number across but not a view.
    static VIEWS: RefCell<HashMap<u64, Weak<SecantView>>> = RefCell::new(HashMap::new());
}

/// The GPU device every view in the process draws with, until it is lost.
static CONTEXT: Mutex<Option<GpuContext>> = Mutex::new(None);

pub(crate) fn context() -> Result<GpuContext, String> {
    let mut context = CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(context) = context.as_ref().filter(|context| !context.is_lost()) {
        return Ok(context.clone());
    }
    let made = GpuContext::new()?;
    made.outlive_errors();
    Ok(context.insert(made).clone())
}

/// Low Power Mode and heat are the process's, and are announced on a queue
/// of the system's: one observer brings them to the main one, for all views.
fn follow_power() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let changed = block2::RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
            let views: Vec<_> = VIEWS.with(|views| views.borrow().values().filter_map(Weak::load).collect());
            views.iter().for_each(|view| view.sync());
        });
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: constant names; the block runs on the main queue, where
        // the views are.
        unsafe {
            for name in [NSProcessInfoPowerStateDidChangeNotification, NSProcessInfoThermalStateDidChangeNotification] {
                // Never taken off again: it goes with the process.
                std::mem::forget(center.addObserverForName_object_queue_usingBlock(Some(name), None, Some(&NSOperationQueue::mainQueue()), &changed));
            }
        }
    });
}

impl SecantView {
    /// A view that takes over `options`' `Ui`. It draws once it is in a
    /// window and has a size.
    pub fn new(options: Options, mtm: MainThreadMarker) -> Retained<SecantView> {
        let this = SecantView::alloc(mtm).set_ivars(Ivars::default());
        // SAFETY: UIView's designated initializer through init.
        let view: Retained<SecantView> = unsafe { msg_send![super(this), init] };
        let Options { mut ui, theme, on_look } = options;
        ui.set_clipboard(crate::pasteboard::Pasteboard);
        let waker = ui.waker();
        ui.set_speller(crate::spelling::Spelling::new(mtm, waker));
        ui.set_native_caret(true);
        let id = VIEWS.with(|views| {
            let mut views = views.borrow_mut();
            views.retain(|_, view| view.load().is_some());
            let id = (1..).find(|id| !views.contains_key(id)).expect("fewer than 2^64 views");
            views.insert(id, Weak::from_retained(&view));
            id
        });
        ui.set_wake_host(move || {
            dispatch2::DispatchQueue::main().exec_async(move || {
                let view = VIEWS.with(|views| views.borrow().get(&id).and_then(Weak::load));
                if let Some(view) = view {
                    view.start();
                }
            });
        });
        let ivars = view.ivars();
        ivars.id.set(id);
        let metal = MetalView::new(mtm);
        *ivars.state.borrow_mut() = Some(State {
            surface: None,
            layer: metal.layer(),
            trouble: Trouble::default(),
            ui,
            theme,
            on_look,
            look: None,
            size: CGSize { width: 0.0, height: 0.0 },
            scale: 0.0,
            shown: false,
            reports: Vec::new(),
            field: None,
            log: None,
        });

        view.setMultipleTouchEnabled(true);
        view.setOpaque(false);
        view.addSubview(&metal);
        let _ = ivars.metal.set(metal);
        let text = TextView::new(&view, mtm);
        view.addSubview(&text);
        let _ = ivars.text.set(text);
        *ivars.keyboard.borrow_mut() = Some(Keyboard::new(&view, mtm));
        Pusher::add_to(&view, mtm);
        let _ = ivars.large.set(Large::add_to(&view, mtm));
        let _ = ivars.hands.set(Hands::new(&view));
        follow_power();
        view.observe();
        view.set_access(crate::a11y::access(crate::a11y::Words::default()));
        view
    }

    /// The view placed as `name`, while it shows.
    pub(crate) fn placed(&self, name: &str) -> Option<Retained<UIView>> {
        let placed = self.ivars().placed.try_borrow().ok()?;
        placed.iter().find(|place| place.name == name && place.shown()).map(|place| place.view.clone())
    }

    /// The view UIKit types into, once it does.
    pub(crate) fn text_view(&self) -> Option<Retained<TextView>> {
        self.ivars().text.get().filter(|text| text.isFirstResponder()).cloned()
    }

    /// The scene's elements, among them the views placed in its holes, and
    /// then what else the host has in this view: UIKit asks a view that
    /// names its elements for nothing else.
    fn with_host_views(&self, elements: Retained<NSArray>) -> Retained<NSArray> {
        let placed = self.ivars().placed.borrow();
        let ours = |view: &UIView| {
            view.downcast_ref::<MetalView>().is_some() || view.downcast_ref::<TextView>().is_some() || placed.iter().any(|place| std::ptr::eq::<UIView>(&**place.holder, view))
        };
        let mtm = self.mtm();
        let theirs: Vec<Retained<AnyObject>> =
            self.subviews().into_iter().filter(|view| !view.isHidden() && !view.accessibilityElementsHidden(mtm) && !ours(view)).map(|view| view.into_super().into_super().into()).collect();
        if theirs.is_empty() {
            return elements;
        }
        NSArray::from_retained_slice(&elements.iter().chain(theirs).collect::<Vec<_>>())
    }

    fn observe(&self) {
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: the selectors are this class's and take a notification;
        // the center keeps the observer weakly. The names are constants.
        unsafe {
            for (name, selector) in [
                (UISceneDidEnterBackgroundNotification, sel!(secantBackground:)),
                (UISceneWillEnterForegroundNotification, sel!(secantForeground:)),
                (UIApplicationDidReceiveMemoryWarningNotification, sel!(secantMemory:)),
                (UIAccessibilityReduceMotionStatusDidChangeNotification, sel!(secantSettings:)),
                (UIAccessibilityReduceTransparencyStatusDidChangeNotification, sel!(secantSettings:)),
                (UIAccessibilityShouldDifferentiateWithoutColorDidChangeNotification, sel!(secantSettings:)),
                (UIAccessibilityButtonShapesEnabledStatusDidChangeNotification, sel!(secantSettings:)),
                (UIAccessibilityOnOffSwitchLabelsDidChangeNotification, sel!(secantSettings:)),
                (UIAccessibilityInvertColorsStatusDidChangeNotification, sel!(secantSettings:)),
                (UIAccessibilityPrefersCrossFadeTransitionsStatusDidChangeNotification, sel!(secantSettings:)),
                (UIKeyboardWillChangeFrameNotification, sel!(secantKeyboard:)),
            ] {
                center.addObserver_selector_name_object(self, selector, Some(name), None);
            }
            let mut traits: Vec<&AnyObject> = vec![
                UITraitUserInterfaceStyle::class().as_ref(),
                UITraitPreferredContentSizeCategory::class().as_ref(),
                UITraitAccessibilityContrast::class().as_ref(),
                UITraitDisplayScale::class().as_ref(),
                UITraitDisplayGamut::class().as_ref(),
                UITraitLegibilityWeight::class().as_ref(),
                UITraitLayoutDirection::class().as_ref(),
            ];
            traits.extend(resource_trait().map(|class| AsRef::<AnyObject>::as_ref(class)));
            let traits = NSArray::from_slice(&traits);
            let _: Retained<AnyObject> = msg_send![self, registerForTraitChanges: &*traits, withAction: sel!(secantTraits)];
        }
    }

    pub(crate) fn with_state<R>(&self, f: impl FnOnce(&mut State) -> R) -> Option<R> {
        self.ivars().state.try_borrow_mut().ok()?.as_mut().map(f)
    }

    /// Use the `Ui`: push facts in, read state, focus something. The view
    /// draws what changed. `None` when called from inside the `Ui` itself (a
    /// handler or a view).
    pub fn with_ui<R>(&self, f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        self.pass_time();
        let result = self.with_state(|state| f(&mut state.ui));
        self.start();
        result
    }

    /// Read from the `Ui` without asking for a frame. `None` when called
    /// from inside it.
    pub fn peek<R>(&self, f: impl FnOnce(&Ui) -> R) -> Option<R> {
        self.ivars().state.try_borrow().ok()?.as_ref().map(|state| f(&state.ui))
    }

    /// Ask for a frame, for a host that changed a model the `Ui` reads.
    pub fn wake(&self) {
        self.start();
    }

    /// Keep `view` behind the element that reports `name`: it goes under the
    /// Metal layer, follows the element's box, corners, transform and the
    /// scroll areas that cut it, in the same transaction as each frame, and
    /// hides with it. Show it through a `.cut()`: a `UIVisualEffectView` for
    /// the system's glass, a web view for a page. One that takes touches
    /// gets those Secant leaves; what Secant only might want (a card around
    /// a page that swipes away) goes to both, and is taken from the view
    /// once Secant's gesture begins.
    ///
    /// The view gets the element's size as laid out: an element that is
    /// scaled scales its view and does not lay it out again.
    pub fn place(&self, name: &str, view: &UIView) {
        self.unplace(name);
        let metal = self.ivars().metal.get().expect("made with the view");
        let place = Place::new(name, view.retain(), self.mtm());
        self.insertSubview_belowSubview(&place.holder, metal);
        self.ivars().placed.borrow_mut().push(place);
        self.replace();
    }

    /// Take the view placed as `name` out again.
    pub fn unplace(&self, name: &str) {
        let mut placed = self.ivars().placed.borrow_mut();
        if let Some(at) = placed.iter().position(|place| place.name == name) {
            let place = placed.remove(at);
            drop(placed);
            place.remove();
        }
    }

    /// The view placed as `name`: for an accessibility element that stands
    /// where its content does.
    pub fn placed_view(&self, name: &str) -> Option<Retained<UIView>> {
        self.ivars().placed.borrow().iter().find(|place| place.name == name).map(|place| place.view.clone())
    }

    /// Hear where every element with `.report(name)` is, whenever one moves:
    /// for a host whose views are not inside this one. What it moves in the
    /// call lands on the glass with the frame that moved the element.
    pub fn on_places(&self, hear: impl Fn(&[Report]) + 'static) {
        self.ivars().told.borrow_mut().push(Rc::new(hear));
        self.replace();
    }

    /// Whether an edge pan of Secant's could start at the top, right, bottom
    /// and left of the view.
    pub fn gesture_edges(&self) -> [bool; 4] {
        self.ivars().edges.get()
    }

    /// Hear of a change of [`gesture_edges`](SecantView::gesture_edges), and
    /// of the edges there are now. A view controller answers
    /// `preferredScreenEdgesDeferringSystemGestures` by it, so that the first
    /// swipe from there is the app's and not the system's.
    pub fn on_gesture_edges(&self, hear: impl Fn([bool; 4]) + 'static) {
        hear(self.gesture_edges());
        self.ivars().on_edges.borrow_mut().push(Rc::new(hear));
    }

    /// Say the places again with the next frame.
    fn replace(&self) {
        self.with_state(|state| {
            state.reports.clear();
            state.shown = false;
        });
        self.start();
    }

    /// The commands the edit menu of a field shows beside the system's.
    pub fn set_edit_actions(&self, actions: Vec<EditAction>) {
        if let Some(text) = self.ivars().text.get() {
            text.set_actions(actions);
        }
    }

    /// Plug assistive technology in ([`Access`]).
    pub fn set_access(&self, access: Box<dyn Access>) {
        *self.ivars().access.borrow_mut() = Some(access);
        self.start();
    }

    /// Time every frame and input from now on, or stop. Measuring costs two
    /// small GPU passes a frame.
    pub fn measure(&self, on: bool) {
        self.with_state(|state| {
            state.log = on.then(Log::default);
            if let Some(surface) = &mut state.surface {
                surface.measure_gpu(on);
            }
        });
    }

    /// What was measured since [`measure`](SecantView::measure) began.
    pub fn frame_report(&self) -> Option<FrameReport> {
        self.with_state(|state| Some(state.log.as_ref()?.report())).flatten()
    }

    /// Whether the display link is running: false while nothing moves.
    pub fn ticking(&self) -> bool {
        self.ivars().running.get()
    }

    // -- the window, the size and the facts ------------------------------

    fn attach(&self) {
        let ivars = self.ivars();
        let scene = self.window().and_then(|window| window.windowScene());
        ivars.background.set(scene.is_some_and(|scene| scene.activationState() == UISceneActivationState::Background));
        ivars.running.set(false);
        self.with_state(|state| state.shown = false);
        self.sync();
    }

    fn detach(&self) {
        let ivars = self.ivars();
        if let Some(link) = ivars.link.take() {
            link.invalidate();
        }
        ivars.running.set(false);
        // SAFETY: plain messaging; no request pending is fine.
        unsafe { NSObject::cancelPreviousPerformRequestsWithTarget(self) };
        self.call_off();
        self.let_go();
        // It may be back at once, or never: it draws at once if it is.
        self.with_state(State::trim);
    }

    /// Whether a scene's notification is about the window this is in.
    fn is_in(&self, note: &NSNotification) -> bool {
        let scene = self.window().and_then(|window| window.windowScene());
        let about = note.object().and_then(|object| object.downcast::<UIScene>().ok());
        matches!((scene, about), (Some(scene), Some(about)) if std::ptr::eq::<UIScene>(&**scene, &*about))
    }

    /// A display link of the screen the window is on, at the pace the phone
    /// has the power for.
    fn follow_screen(&self, screen: &UIScreen, save_power: bool) {
        let ivars = self.ivars();
        let is = std::ptr::from_ref(screen) as usize;
        let new = ivars.link.borrow().is_none() || ivars.screen.get() != is;
        if new {
            // The link keeps its target alive: it lives only while the view
            // is in a window.
            // SAFETY: the selector is this class's and takes the link.
            let link = unsafe { screen.displayLinkWithTarget_selector(self, sel!(secantTick:)) };
            let Some(link) = link else { return };
            link.setPaused(!ivars.running.get());
            // SAFETY: the main run loop; its common modes, so that frames go
            // on while a scroll view of the host's tracks a finger.
            unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
            ivars.screen.set(is);
            if let Some(old) = ivars.link.replace(Some(link)) {
                old.invalidate();
            }
        }
        if ivars.saving.replace(save_power) != save_power || new {
            let [low, high, wanted] = rates(save_power);
            if let Some(link) = &*ivars.link.borrow() {
                link.setPreferredFrameRateRange(CAFrameRateRange::new(low, high, wanted));
            }
        }
    }

    /// Follow the view's size, scale, safe area and settings, and draw now
    /// if the size changed or nothing of the scene is up: the frame lands
    /// with the layout that asked for it, in a rotation, on a phone being
    /// opened, on coming back to the app.
    pub(crate) fn sync(&self) {
        let (Some(metal), Some(window)) = (self.ivars().metal.get(), self.window()) else { return };
        let bounds = self.bounds();
        if metal.frame() != bounds {
            // At its size at once, also while UIKit animates this view's.
            places::at_once(|| metal.setFrame(bounds));
            if let Some(hands) = self.ivars().hands.get() {
                hands.lay_out(bounds.size.width);
            }
        }
        // Read again on the way back. The system also asks for the other
        // appearance here, for the app switcher's pictures.
        if self.ivars().background.get() {
            return;
        }
        let facts = Facts::read(self);
        // SAFETY: reading a trait on the main thread.
        let points = unsafe { self.traitCollection().displayScale() }.max(1.0);
        let screen = window.windowScene().map_or_else(|| window.screen(), |scene| scene.screen());
        // Under Display Zoom a point is not the pixels the trait says: a
        // layer at the panel's own scale is not resampled.
        let scale = if screen.scale() == points { screen.nativeScale() } else { points };
        self.follow_screen(&screen, facts.preferences.save_power);
        let stale = self.with_state(|state| {
            if state.layer.contentsScale() != scale {
                state.layer.setContentsScale(scale);
            }
            facts.tell(&mut state.ui);
            if state.look != Some(facts.look) {
                state.look = Some(facts.look);
                if let Some(hear) = &state.on_look {
                    hear(&mut state.ui, facts.look);
                }
                let theme = (state.theme)(facts.look);
                state.ui.set_theme(theme);
            }
            (state.size, state.scale) = (bounds.size, scale);
            state.resize();
            state.surface.is_some() && !state.shown
        });
        if stale == Some(true) {
            self.pass_time();
            let now = CACurrentMediaTime();
            self.frame(now, now, true);
        }
        self.start();
    }

    /// The folds and covered parts of the view, where the system has them
    /// (iOS 27.1). UIKit lays the view out again when they change, because
    /// they are read in `layoutSubviews`.
    fn reserved_regions(&self) -> Vec<Reserved> {
        let Some(kinds) = AnyClass::get(c"UIViewReservedRegionKind") else { return Vec::new() };
        let mut all = Vec::new();
        // SAFETY: UIKit's API since iOS 27.1, which has the class; the
        // selectors and types are those of its headers.
        unsafe {
            let responds: bool = msg_send![self, respondsToSelector: sel!(reservedRegionsOfKind:)];
            if !responds {
                return all;
            }
            let covered: Retained<AnyObject> = msg_send![kinds, occlusionRegionKind];
            let division: Retained<AnyObject> = msg_send![kinds, divisionRegionKind];
            for (kind, name) in [(ReservedKind::Covered, covered), (ReservedKind::Division, division)] {
                let regions: Retained<NSArray<AnyObject>> = msg_send![self, reservedRegionsOfKind: &*name];
                for region in regions.iter() {
                    let frame: objc2_core_foundation::CGRect = msg_send![&*region, frame];
                    let rect = [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height].map(|v| v as f32);
                    all.push(Reserved { kind, rect });
                }
            }
        }
        all
    }

    // -- the clock ---------------------------------------------------------

    /// While the link rested, time passed with nothing moving.
    pub(crate) fn pass_time(&self) {
        if !self.ivars().running.get() {
            self.with_state(|state| state.ui.idle_until(CACurrentMediaTime()));
        }
    }

    pub(crate) fn start(&self) {
        let ivars = self.ivars();
        ivars.idle.set(0);
        if ivars.running.get() || ivars.background.get() {
            return;
        }
        if let Some(link) = &*ivars.link.borrow() {
            ivars.running.set(true);
            ivars.resumed.set(true);
            link.setPaused(false);
        }
    }

    fn stop(&self) {
        let ivars = self.ivars();
        ivars.running.set(false);
        if let Some(link) = &*ivars.link.borrow() {
            link.setPaused(true);
        }
    }

    fn tick(&self, now: f64, target: f64) {
        let ivars = self.ivars();
        if ivars.background.get() || self.window().is_none() {
            return self.stop();
        }
        if ivars.resumed.take() {
            self.with_state(|state| state.ui.idle_until(now));
            ivars.last_tick.set(0.0);
        }
        // Behind: the frames under way show first, and the next tick takes
        // in all the input until then.
        if self.with_state(State::is_behind) == Some(true) {
            crate::log::frame_skipped();
            return;
        }
        self.frame(now, target, false);
        ivars.last_tick.set(now);
    }

    /// Input came. A finger landing while nothing moved is answered now:
    /// the link's first tick is a frame or two away.
    pub(crate) fn answer(&self, began: bool) {
        let ivars = self.ivars();
        let resting = !ivars.running.get();
        self.start();
        if began && resting && ivars.running.get() {
            ivars.resumed.set(false);
            ivars.last_tick.set(0.0);
            let now = CACurrentMediaTime();
            self.frame(now, now, false);
        }
    }

    /// Draw one frame for `target`, and carry out what it asks of UIKit in
    /// the same transaction. `in_step` waits for that transaction even if
    /// nothing of UIKit's moves with it: UIKit itself is moving this view.
    fn frame(&self, now: f64, target: f64, in_step: bool) {
        let ivars = self.ivars();
        let _together = places::Together::new();
        crate::log::frame_begins();
        let begun = CACurrentMediaTime();
        let mut keyboard_moving = false;
        if let Ok(mut keyboard) = ivars.keyboard.try_borrow_mut()
            && let Some(keyboard) = &mut *keyboard
        {
            let (inset, moving) = keyboard.inset(self, begun, (target - begun).max(0.0));
            keyboard_moving = moving || begun < ivars.keyboard_until.get();
            self.with_state(|state| state.ui.set_keyboard_inset(inset));
        }
        let gliding = self.glide(target);
        let last = ivars.last_tick.get();
        let interval = (last > 0.0).then_some(now - last);
        if let Ok(mut access) = ivars.access.try_borrow_mut()
            && let Some(access) = &mut *access
        {
            self.with_state(|state| access.before_frame(&mut state.ui));
        }
        let Some(after) = self.with_state(|state| state.draw(target, interval, begun, in_step)) else { return crate::log::frame_ends(false) };

        for haptic in after.haptics {
            ivars.haptics.borrow_mut().play(haptic, self);
        }
        if let Some(reports) = &after.moved {
            self.move_placed(reports);
            // Called with nothing borrowed: a host may place or wake here.
            let told: Vec<_> = ivars.told.borrow().clone();
            told.iter().for_each(|hear| hear(reports));
        }
        if let (Some(text), Some(field)) = (ivars.text.get(), after.field) {
            text.follow(field);
        }
        if let Ok(mut access) = ivars.access.try_borrow_mut()
            && let Some(access) = &mut *access
        {
            self.peek(|ui| access.after_frame(ui, self));
        }
        self.follow_hands();
        let edges = self.peek(|ui| ui.gesture_edges()).unwrap_or(ivars.edges.get());
        if ivars.edges.replace(edges) != edges {
            let told: Vec<_> = ivars.on_edges.borrow().clone();
            told.iter().for_each(|hear| hear(edges));
        }
        crate::log::frame_ends(after.drew);
        if after.animating || keyboard_moving || gliding {
            ivars.idle.set(0);
            return;
        }
        ivars.idle.set(ivars.idle.get() + 1);
        // A frame the GPU still has may fail, and is then drawn again.
        let finished = self.with_state(|state| state.surface.as_ref().is_none_or(|surface| surface.frames_in_flight() == 0)).unwrap_or(false);
        if ivars.idle.get() >= IDLE_TICKS && finished && ivars.running.get() {
            self.stop();
            if let Some(wait) = after.wake_in {
                self.wake_later(wait.max(0.0) as f64);
            }
        }
    }

    /// Start the link again in `wait` seconds, unless it will be earlier.
    fn wake_later(&self, wait: f64) {
        let mut alarm = self.ivars().alarm.get();
        if alarm.wants(CACurrentMediaTime() + wait) {
            // SAFETY: the selector is this class's and takes nothing.
            unsafe {
                NSObject::cancelPreviousPerformRequestsWithTarget(self);
                self.performSelector_withObject_afterDelay_inModes(sel!(secantAlarm), None, wait, &NSArray::from_slice(&[NSRunLoopCommonModes]));
            }
        }
        self.ivars().alarm.set(alarm);
    }

    /// No wake is wanted any more, or it came.
    fn call_off(&self) {
        let mut alarm = self.ivars().alarm.get();
        alarm.clear();
        self.ivars().alarm.set(alarm);
    }

    fn move_placed(&self, reports: &[Report]) {
        let ivars = self.ivars();
        let metal = ivars.metal.get().expect("made with the view");
        // Held by nobody meanwhile: moving a view can run code of the app's
        // that places another.
        let mut placed = ivars.placed.take();
        places::sync(&mut placed, reports, self, metal);
        let more = ivars.placed.replace(placed);
        ivars.placed.borrow_mut().extend(more);
    }

    /// Take the keyboard to a field that input just focused, before the
    /// event that did it is over.
    pub(crate) fn follow_focus(&self) {
        if let Some(text) = self.ivars().text.get()
            && let Some(now) = self.peek(FieldNow::read).flatten()
            && !text.is_over(&now)
        {
            text.follow(Some(now));
        }
    }

    pub(crate) fn is_text(&self, view: &UIView) -> bool {
        self.ivars().text.get().is_some_and(|text| std::ptr::eq::<UIView>(&***text, view))
    }

    pub(crate) fn is_drawing(&self, view: &UIView) -> bool {
        self.ivars().metal.get().is_some_and(|metal| std::ptr::eq::<UIView>(&***metal, view))
    }
}

impl State {
    /// The surface at the view's size, made when there is one to make.
    fn resize(&mut self) {
        let pixels = |points: f64| (points * self.scale).round().max(0.0) as u32;
        let (width, height) = (pixels(self.size.width), pixels(self.size.height));
        if width == 0 || height == 0 {
            return;
        }
        if let Some(surface) = &mut self.surface {
            if surface.size() != (width, height) {
                surface.resize(width, height);
                self.shown = false;
            }
            return;
        }
        let made = context().and_then(|context| {
            let layer = Retained::as_ptr(&self.layer).cast_mut().cast();
            // SAFETY: a CAMetalLayer (the Metal view's layer class), kept
            // here as long as the surface is.
            unsafe { Surface::from_core_animation_layer_in(&context, layer, width, height) }
        });
        match made {
            Ok(mut surface) => {
                surface.measure_gpu(self.log.is_some());
                self.surface = Some(surface);
                self.shown = false;
            }
            // Tried again when the view is next laid out or shown.
            Err(error) => crate::log::error(&format!("no Metal surface: {error}")),
        }
    }

    /// Do what the last frame's fate asks for.
    fn recover(&mut self, now: f64) {
        let Some(failure) = self.surface.as_mut().and_then(Surface::take_failure) else { return };
        crate::log::error(&failure.message);
        self.shown = false;
        let remedy = self.trouble.note(now, failure.lost);
        if remedy != Remedy::Redraw {
            self.surface = None;
            *CONTEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        if remedy == Remedy::Remake {
            self.resize();
        }
    }

    /// Whether the GPU has all the frames it should.
    fn is_behind(&mut self) -> bool {
        let behind = self.surface.as_ref().is_some_and(|surface| surface.frames_in_flight() >= FRAMES_AHEAD);
        if behind && let Some(log) = &mut self.log {
            log.skip();
        }
        behind
    }

    /// Give back everything that can be made again.
    fn release(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.release();
        }
        self.ui.release_memory();
        self.shown = false;
    }

    fn trim(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.trim();
        }
        // Drawn again in full by the next frame.
        self.shown = false;
    }

    fn draw(&mut self, target: f64, interval: Option<f64>, begun: f64, in_step: bool) -> After {
        self.recover(begun);
        if let (Some(surface), Some(log)) = (&self.surface, &mut self.log) {
            log.shown(&surface.take_presented());
            log.tick();
        }
        self.ui.set_pixel_scale(self.scale as f32);
        self.ui.frame_at(self.size.width as f32, self.size.height as f32, target);
        let ui_time = CACurrentMediaTime() - begun;

        let moved = self.ui.reports() != self.reports;
        let field = FieldNow::read(&self.ui);
        let rect = field.as_ref().map(|field| field.rect);
        // What UIKit has to move goes with the frame that moves the rest:
        // if there was no drawable for that one, with the next.
        let mut landed = true;
        let mut drew = false;
        if (self.ui.changed() || !self.shown)
            && let Some(surface) = &mut self.surface
        {
            // Views of UIKit's move with this frame: present it in their
            // transaction. A frame nothing waits on goes straight out.
            surface.set_transaction(in_step || moved || rect != self.field);
            self.shown = surface.present_at(self.ui.scene(), None, self.scale as f32, Some(target));
            (landed, drew) = (self.shown, self.shown);
            if let Some(log) = self.log.as_mut().filter(|_| drew) {
                let timing = surface.timing();
                let sample = Sample {
                    interval,
                    ui: ui_time,
                    acquire: timing.acquire.as_secs_f64(),
                    encode: timing.encode.as_secs_f64(),
                    submit: timing.submit.as_secs_f64(),
                    total: CACurrentMediaTime() - begun,
                    gpu: timing.gpu.map(|t| t.as_secs_f64()),
                };
                log.frame(sample, timing.frame, target);
            }
        }
        if landed {
            self.field = rect;
            if moved {
                self.reports = self.ui.reports().to_vec();
            }
        }
        After {
            haptics: self.ui.take_haptics(),
            moved: (landed && moved).then(|| self.reports.clone()),
            field: landed.then_some(field),
            drew,
            // A frame that found no drawable is tried again.
            animating: self.ui.animating() || !landed,
            wake_in: self.ui.wake_in(),
        }
    }
}
