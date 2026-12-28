//! The AppKit backend.
//!
//! Each window is an `NSWindow` whose content is a `SecantView`: an `NSView`
//! subclass backed by a transparent `CAMetalLayer` that core's `Surface`
//! draws into. Under it, for translucent windows, sits an
//! `NSVisualEffectView` (behind-window blur) or, where the OS has it, an
//! `NSGlassEffectView`. The view forwards pointer, scroll and keys, is the
//! input method's `NSTextInputClient`, and is the target of its own display
//! link, which runs while the `Ui` animates and stops when it does not.
//!
//! Callbacks reach the windows through one thread-local `MacApp`. AppKit
//! calls some view methods synchronously from inside others (`setFrame:`
//! calls `setFrameSize:`, `interpretKeyEvents:` calls `insertText:`), so
//! every callback borrows with `try_borrow_mut` and work that calls back
//! into AppKit is done after the borrow ends. A skipped callback is safe:
//! each tick resyncs size and appearance.
//!
//! Each view also serves its window's accessibility tree through
//! AccessKit's macOS adapter (see "Accessibility" below).

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_void};
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, ClassType, DefinedClass, Message, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy,
    NSApplicationDelegate, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSCursor, NSEvent,
    NSEventModifierFlags, NSEventType, NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer, NSMenu, NSMenuItem, NSPanel, NSPasteboard, NSPasteboardTypeString, NSResponder,
    NSApplicationActivationOptions, NSRunningApplication, NSScreen, NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowAnimationBehavior, NSWindowButton, NSWindowCollectionBehavior, NSWindowDelegate,
    NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSNotFound, NSNotification, NSObject, NSPoint, NSRange, NSRangePointer, NSRect,
    NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer, NSUInteger,
};
use objc2_quartz_core::{CALayer, CAMetalDisplayLink, CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate, CAMetalDrawable, CAMetalLayer};
use secant::a11y::macos::MacAccess;
use secant::gpu::{Image, Surface};
use secant::prelude::*;
use secant::{Clipboard, KeyPress, macos_input};

use super::guides::Guides;
use crate::feed::News;
use crate::frames::{FrameLog, FrameSample};
use crate::home::Move;
use crate::remote::Ask;
use crate::script::{Driver, NativePointer, Outcome, Runner, Script};
use crate::stage;
use crate::window::{
    AppearanceMode, Command, Host, SystemMaterial, Titlebar, Translucency, Window, apply_appearance, route_key, run_on_hide, run_on_moved, run_on_show,
};
use crate::{Backend, Pane, Shell};

pub(crate) struct MacBackend;

// ---------------------------------------------------------------------------
// State

/// How a pane's clock ticks.
enum Clock {
    /// Not started (script runs drive every pane from one timer instead).
    None,
    /// A `CADisplayLink` from `-[NSView displayLinkWithTarget:selector:]`
    /// (macOS 14 and later): paced by the window's screen.
    Link(Retained<AnyObject>),
    /// Before macOS 14: a 120 Hz timer, invalidated while idle.
    Timer(Option<Retained<NSTimer>>),
    /// A `CAMetalDisplayLink` (macOS 14 and later; `SECANT_BENCH=pacing`
    /// only, for now): each tick hands over a drawable and the time it
    /// will be shown.
    Metal(Retained<CAMetalDisplayLink>),
}

struct MacPane {
    // Declared first, dropped first: the surface draws into the view's layer.
    surface: Option<Surface>,
    pane: Pane,
    window: Retained<NSWindow>,
    view: Retained<SecantView>,
    effect: Option<Retained<NSVisualEffectView>>,
    dark: bool,
    scale: f64,
    last: Option<Instant>,
    /// Its clock's ticks so far, and the frames of them that reached a
    /// drawable: a live run whose windows show none has a display that is
    /// not taking frames.
    ticks: u64,
    presented: u64,
    cursor: Option<Cursor>,
    clock: Clock,
    running: bool,
    /// Ticks in a row with nothing to draw: the clock stops after
    /// [`IDLE_TICKS`] of them, not at the first, so a drag's events between
    /// frames do not stop and restart it (each restart costs a frame, and
    /// lets a variable-refresh display slow down).
    idle: u32,
    /// Something happened since the last tick.
    poked: bool,
    closed: bool,
    /// The stand-in desktop, not one of the app's windows.
    stage: bool,
    /// Frame pacing and input latency, when asked for.
    log: Option<FrameLog>,
    /// Whether the surface shows the UI's current scene: an unchanged scene
    /// is not presented again.
    shown: bool,
    /// The heads-up display, while shown.
    hud: Option<crate::hud::Hud>,
    /// Late pointer sampling (on unless `SECANT_POINTER_SAMPLE=0`): while
    /// the primary button is held, each frame starts by reading where the
    /// pointer is now rather than drawing the last event's position.
    sample_pointer: bool,
    /// The primary button is held in this window (a real press, not a
    /// script's), and the last position the UI was given.
    held: Option<(f32, f32)>,
    /// `SECANT_BENCH=pacing`, while it runs.
    bench: Option<Bench>,
    /// A script runs this window.
    scripted: bool,
    /// In sight: always, but for a [`Window::panel`] or [`Window::hidden`]
    /// waiting to be summoned.
    up: bool,
    /// A panel drawing its first frame unseen, at launch.
    warming: bool,
    /// A [`Window::hidden`] that is up, but not to be seen before its first
    /// frame is there.
    unseen: bool,
    /// In the person's hand: a [`Window::homing`] window being moved, and
    /// where its window was when they took hold of it.
    hand: Option<(Move, NSPoint)>,
}

/// The pacing benchmark's progress ([`crate::bench`]).
struct Bench {
    configs: Vec<crate::bench::Config>,
    at: usize,
    /// When the current configuration began.
    began: Instant,
    /// When the motion began.
    origin: Instant,
    /// Past the warm-up: the log is this configuration's.
    measuring: bool,
    /// The window's background before the benchmark made it opaque.
    background: Option<Retained<NSColor>>,
}

struct MacApp {
    panes: Vec<MacPane>,
    runner: Option<Runner>,
    script: Option<Script>,
    started: Instant,
    result: Option<Result<(), String>>,
    timer: Option<Retained<NSTimer>>,
    /// The off-screen display a scripted run's windows go to.
    screen: Option<Retained<NSScreen>>,
    /// A live script's pointer events, handed to their views after the
    /// script's tick (outside the app's borrow).
    native: Vec<(Retained<SecantView>, NativePointer, Retained<NSEvent>)>,
    /// A script's window resizes, made after its tick (outside the app's
    /// borrow, so the view draws at the new size at once, as in a live
    /// resize).
    resizes: Vec<(Retained<NSWindow>, NSSize)>,
    /// What a script asked of a panel, done after its tick for the same
    /// reason.
    summons: Vec<(usize, Command)>,
    /// Where home is, while a window is in hand.
    guides: Option<Guides>,
    /// For an app of windows that come and go: its menu, while one that has
    /// a place in the Dock is up, and who was in front before the app was.
    menu: Option<Retained<NSMenu>>,
    before: Option<Retained<NSRunningApplication>>,
    mtm: MainThreadMarker,
}

thread_local! {
    static APP: RefCell<Option<MacApp>> = const { RefCell::new(None) };
}

/// Run `f` on the app if no one else holds it. `None` when it is held
/// (a callback from inside AppKit work the app started) or gone.
fn with_app<R>(f: impl FnOnce(&mut MacApp) -> R) -> Option<R> {
    APP.with(|app| {
        let mut app = app.try_borrow_mut().ok()?;
        app.as_mut().map(f)
    })
}

fn with_pane<R>(index: usize, f: impl FnOnce(&mut MacPane, MainThreadMarker) -> R) -> Option<R> {
    with_app(|app| {
        let mtm = app.mtm;
        app.panes.get_mut(index).filter(|p| !p.closed).map(|p| f(p, mtm))
    })
    .flatten()
}

// ---------------------------------------------------------------------------
// The view

#[derive(Default)]
struct ViewIvars {
    index: Cell<usize>,
    /// The key event an input method is interpreting, for
    /// `doCommandBySelector:`.
    interpreting: RefCell<Option<Retained<NSEvent>>>,
    /// The input method's uncommitted text, while it has somewhere to go.
    composing: RefCell<Option<Composing>>,
}

/// A composition, as the view remembers it for the input method.
struct Composing {
    text: String,
    /// The element that had focus when it was set: it ends when focus moves.
    owner: String,
    /// It sits in the focused field's text, so the field is the record of
    /// it. Otherwise (an `.on_text` view's own document, a secure field that
    /// never shows one) this copy is the only record.
    in_field: bool,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements beyond calling super,
    // which the overrides below do; SecantView does not implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ViewIvars]
    struct SecantView;

    impl SecantView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            let class = AnyClass::get(c"CAMetalLayer").expect("QuartzCore has CAMetalLayer");
            // SAFETY: +[CAMetalLayer layer] returns a CAMetalLayer, a CALayer.
            let layer: Retained<CALayer> = unsafe { msg_send![class, layer] };
            layer.setOpaque(false);
            layer
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: forwarding to NSView's implementation.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            // Live resize: draw at the new size now, not on the next tick.
            redraw(self.ivars().index.get());
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn did_change_backing(&self) {
            // SAFETY: forwarding to NSView's implementation.
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            redraw(self.ivars().index.get());
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn did_change_appearance(&self) {
            let index = self.ivars().index.get();
            // The system lays its title bar out again for it, once this is
            // over, with its buttons where it has them.
            // SAFETY: the view's own method, which takes nothing.
            let _: () = unsafe { msg_send![self, performSelector: sel!(secantPlaceLights), withObject: None::<&AnyObject>, afterDelay: 0.0f64] };
            with_pane(index, |pane, _| {
                if pane.pane.window.appearance == AppearanceMode::System {
                    let dark = effective_dark(&pane.view);
                    if dark != pane.dark {
                        pane.dark = dark;
                        apply_appearance(&mut pane.pane.ui, &pane.pane.window, dark);
                        start(pane);
                    }
                }
            });
        }

        #[unsafe(method(secantPlaceLights))]
        fn place_lights(&self) {
            let found = with_pane(self.ivars().index.get(), |pane, _| (pane.window.clone(), pane.pane.window.traffic_lights));
            if let Some((window, at)) = found {
                place_traffic_lights(&window, at);
            }
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            // SAFETY: forwarding to NSView's implementation.
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
            for area in self.trackingAreas().iter() {
                self.removeTrackingArea(&area);
            }
            let options = NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            // SAFETY: a plain tracking area owned by this view.
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    NSRect::ZERO,
                    options,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Move);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if !move_window(self.ivars().index.get(), event) {
                self.pointer(event, Pointer::Move);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Leave);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let index = self.ivars().index.get();
            // The last of the way there: moves are told of now and then.
            move_window(index, event);
            let_go(index);
            self.pointer(event, Pointer::Up);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            let drag = self.pointer(event, Pointer::Down);
            // A scripted press never moves or zooms the window: AppKit's
            // window drag follows the person's real pointer, and would carry
            // the window off the off-screen display onto their screen.
            let scripted = with_app(|app| app.script.is_some()).unwrap_or(true);
            let index = self.ivars().index.get();
            if drag && take_hold(index, event) {
                if event.clickCount() == 2 {
                    let_go(index);
                    go_home(index);
                }
            } else if drag && !scripted && let Some(window) = self.window() {
                if event.clickCount() == 2 {
                    window.performZoom(None);
                } else {
                    window.performWindowDragWithEvent(event);
                }
                // The drag ate the mouse-up.
                self.pointer(event, Pointer::Up);
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Down);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Up);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Down);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Up);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Move);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event, Pointer::Move);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            crate::frames::delivered();
            let Some(phase) = macos_input::scroll_phase(event.phase().0 as u64, event.momentumPhase().0 as u64) else {
                return;
            };
            let at = self.convertPoint_fromView(event.locationInWindow(), None);
            let input = Input::Scroll {
                x: at.x as f32,
                y: at.y as f32,
                dx: event.scrollingDeltaX() as f32,
                dy: event.scrollingDeltaY() as f32,
                precise: event.hasPreciseScrollingDeltas(),
                phase,
            };
            let stamp = event.timestamp();
            let used = with_pane(self.ivars().index.get(), |pane, _| {
                note_input(pane, stamp);
                let used = pane.pane.ui.input(input).yes();
                start(pane);
                used
            });
            if used != Some(true) {
                // Nothing in Secant scrolls here: pass it on.
                // SAFETY: forwarding to NSResponder's implementation.
                let _: () = unsafe { msg_send![super(self), scrollWheel: event] };
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let modifiers = macos_input::modifiers(event.modifierFlags().0 as u64);
            let chars = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            // Command-Shift-F: the heads-up display.
            if modifiers.cmd && modifiers.shift && !modifiers.ctrl && !modifiers.alt && chars.eq_ignore_ascii_case("f") {
                with_pane(self.ivars().index.get(), toggle_hud);
                true
            } else {
                // SAFETY: forwarding to NSView's implementation.
                unsafe { msg_send![super(self), performKeyEquivalent: event] }
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            crate::frames::delivered();
            let stamp = event.timestamp();
            with_pane(self.ivars().index.get(), |pane, _| note_input(pane, stamp));
            let modifiers = macos_input::modifiers(event.modifierFlags().0 as u64);
            let text = with_pane(self.ivars().index.get(), |pane, _| pane.pane.ui.text_input_rect().is_some()).unwrap_or(false);
            if macos_input::goes_to_input_method(modifiers, text) {
                let chars = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
                let offered = macos_input::mac_key(event.keyCode(), &chars).is_some_and(|key| macos_input::offered_before_input_method(key, modifiers));
                if offered && self.send_key(event) {
                    return;
                }
                // Text through the input method: insertText:, setMarkedText:
                // or, for command keys, doCommandBySelector:.
                *self.ivars().interpreting.borrow_mut() = Some(event.retain());
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
                *self.ivars().interpreting.borrow_mut() = None;
                return;
            }
            self.send_key(event);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            crate::frames::delivered();
            let modifiers = macos_input::modifiers(event.modifierFlags().0 as u64);
            let chars = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            if let Some(key) = macos_input::mac_key(event.keyCode(), &chars) {
                let stamp = event.timestamp();
                with_pane(self.ivars().index.get(), |pane, _| {
                    note_input(pane, stamp);
                    pane.pane.ui.input(Input::KeyUp { key, modifiers })
                });
            }
        }

        #[unsafe(method(secantTick:))]
        fn tick(&self, sender: Option<&AnyObject>) {
            tick(self.ivars().index.get(), sender.and_then(link_target), None);
        }

        #[unsafe(method(secantWake:))]
        fn wake(&self, _sender: Option<&AnyObject>) {
            with_pane(self.ivars().index.get(), |pane, _| start(pane));
        }

        #[unsafe(method(accessibilityChildren))]
        fn accessibility_children(&self) -> *mut AnyObject {
            let index = self.ivars().index.get();
            match with_access(index, |access| access.view_children(lend_ui(index))).flatten() {
                Some(children) => children.cast(),
                None => {
                    // SAFETY: forwarding to NSView's implementation.
                    let children: Option<Retained<NSArray>> = unsafe { msg_send![super(self), accessibilityChildren] };
                    children.map_or(std::ptr::null_mut(), |c| Retained::autorelease_return(c).cast())
                }
            }
        }

        #[unsafe(method(accessibilityFocusedUIElement))]
        fn accessibility_focused(&self) -> *mut AnyObject {
            let index = self.ivars().index.get();
            with_access(index, |access| access.focused_element(lend_ui(index)))
                .map_or(std::ptr::null_mut(), |focused| focused.cast())
        }

        #[unsafe(method(accessibilityHitTest:))]
        fn accessibility_hit_test(&self, point: NSPoint) -> *mut AnyObject {
            let index = self.ivars().index.get();
            with_access(index, |access| access.hit_test(point.x, point.y, lend_ui(index)))
                .map_or(std::ptr::null_mut(), |hit| hit.cast())
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for SecantView {}

    // SAFETY: the signature matches CAMetalDisplayLinkDelegate's.
    unsafe impl CAMetalDisplayLinkDelegate for SecantView {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn metal_link_update(&self, _link: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
            let index = self.ivars().index.get();
            let period = with_pane(index, |pane, _| refresh_period(&pane.window)).unwrap_or(1.0 / 60.0);
            let drawable = update.drawable();
            // The time the system says this frame reaches the glass (the
            // window server's composite included), not the next vsync.
            tick(index, Some((update.targetPresentationTimestamp(), period)), Some(&drawable));
        }
    }

    // SAFETY: the signatures match NSTextInputClient's.
    unsafe impl NSTextInputClient for SecantView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, replacement: NSRange) {
            let text = plain(string);
            self.ivars().composing.borrow_mut().take();
            if !text.is_empty() {
                with_pane(self.ivars().index.get(), |pane, _| {
                    select_replacement(&mut pane.pane.ui, replacement);
                    pane.pane.ui.input(Input::Commit { text });
                    start(pane);
                });
            }
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, _selector: Sel) {
            // The input method saw a command key (an arrow, delete,
            // return): Secant applies its own conventions to the key.
            let event = self.ivars().interpreting.borrow().clone();
            if let Some(event) = event {
                self.send_key(&event);
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, selected: NSRange, replacement: NSRange) {
            let text = plain(string);
            let selection = if selected.location == NSNotFound as NSUInteger {
                None
            } else {
                macos_input::utf16_to_bytes(&text, selected.location, selected.length)
            };
            let composing = with_pane(self.ivars().index.get(), |pane, _| {
                let ui = &mut pane.pane.ui;
                select_replacement(ui, replacement);
                ui.input(Input::Compose { text: text.clone(), selection });
                let owner = ui.focused_path().filter(|_| !text.is_empty()).map(str::to_string);
                let in_field = ui.focused_field_marked_utf16().is_some();
                start(pane);
                owner.map(|owner| Composing { text, owner, in_field })
            })
            .flatten();
            *self.ivars().composing.borrow_mut() = composing;
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            // Accept the composition as it stands, if it is still going: one
            // that focus moved off was already finished where it was.
            let Some(held) = self.ivars().composing.borrow_mut().take() else { return };
            with_pane(self.ivars().index.get(), |pane, _| {
                let ui = &mut pane.pane.ui;
                let same = ui.focused_path() == Some(held.owner.as_str());
                if same && (!held.in_field || ui.focused_field_marked_utf16().is_some()) {
                    ui.input(Input::Commit { text: held.text });
                    start(pane);
                }
            });
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            with_pane(self.ivars().index.get(), |pane, _| self.marked(&pane.pane.ui).is_some()).unwrap_or(false)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            with_pane(self.ivars().index.get(), |pane, _| self.marked(&pane.pane.ui))
                .flatten()
                .map_or(NSRange::new(NSNotFound as NSUInteger, 0), |(location, length)| NSRange::new(location, length))
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            with_pane(self.ivars().index.get(), |pane, _| pane.pane.ui.focused_field_selection_utf16())
                .flatten()
                .map_or(NSRange::new(0, 0), |(location, length)| NSRange::new(location, length))
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSString>> {
            NSArray::new()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(&self, range: NSRange, actual: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            let text = with_pane(self.ivars().index.get(), |pane, _| {
                pane.pane.ui.focused_field_substring_utf16(range.location, range.length)
            })
            .flatten();
            text.map(|text| {
                if !actual.is_null() {
                    // SAFETY: AppKit passes null or a range to fill in.
                    unsafe { actual.write(NSRange::new(range.location, text.encode_utf16().count())) };
                }
                NSAttributedString::from_nsstring(&NSString::from_str(&text))
            })
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _point: NSPoint) -> NSUInteger {
            NSNotFound as NSUInteger
        }

        /// Where the candidate window goes: the caret or the composed text.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _actual: NSRangePointer) -> NSRect {
            let r = with_pane(self.ivars().index.get(), |pane, _| pane.pane.ui.text_input_rect()).flatten().unwrap_or([0.0; 4]);
            let in_view = NSRect::new(NSPoint::new(r[0] as f64, r[1] as f64), NSSize::new(r[2] as f64, r[3] as f64));
            let in_window = self.convertRect_toView(in_view, None);
            match self.window() {
                Some(window) => window.convertRectToScreen(in_window),
                None => in_window,
            }
        }
    }
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pointer {
    Move,
    Down,
    Up,
    Leave,
}

impl SecantView {
    fn new(mtm: MainThreadMarker, index: usize, frame: NSRect) -> Retained<SecantView> {
        let this = SecantView::alloc(mtm).set_ivars(ViewIvars { index: Cell::new(index), ..ViewIvars::default() });
        // SAFETY: NSView's designated initializer.
        let view: Retained<SecantView> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        view
    }

    /// What is marked now, as `(location, length)` in UTF-16 units. A field
    /// knows where its composition sits in its text. Anything else counts
    /// from zero in a document of its own, for as long as the element that
    /// took the composition keeps focus.
    fn marked(&self, ui: &Ui) -> Option<(usize, usize)> {
        if let Some(range) = ui.focused_field_marked_utf16() {
            return Some(range);
        }
        let held = self.ivars().composing.borrow();
        let held = held.as_ref().filter(|held| !held.in_field && ui.focused_path() == Some(held.owner.as_str()))?;
        Some((0, held.text.encode_utf16().count()))
    }

    /// Whether the view still remembers a composition that has ended: focus
    /// moved, or the field finished it (a press inside it does).
    fn composition_ended(&self, ui: &Ui) -> bool {
        self.ivars().composing.borrow().is_some() && self.marked(ui).is_none()
    }

    /// Forward a pointer event. On a press, returns whether it landed on
    /// bare chrome that should drag the window.
    fn pointer(&self, event: &NSEvent, kind: Pointer) -> bool {
        crate::frames::delivered();
        // In a scripted run the script is the only pointer: a real one
        // passing by must not hover, press or leave anything. A live run's
        // script posts its pointer as the system's.
        if with_app(|app| app.script.as_ref().is_some_and(|s| !s.live)).unwrap_or(false) {
            return false;
        }
        let stamp = event.timestamp();
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let (x, y) = (at.x as f32, at.y as f32);
        let (button, clicks) = pressed(event, kind);
        let modifiers = macos_input::modifiers(event.modifierFlags().0 as u64);
        let press = move |down: bool| Input::PointerButton { x, y, button, down, clicks, modifiers };
        // Asked before the pane is: `with_pane` holds the app.
        let real = with_app(|app| app.script.is_none()).unwrap_or(false);
        with_pane(self.ivars().index.get(), |pane, _| {
            // A panel out of sight still has its tracking area.
            if !pane.up {
                return false;
            }
            note_input(pane, stamp);
            if real && button == secant::Button::Primary {
                match kind {
                    Pointer::Down | Pointer::Move if pane.held.is_some() || kind == Pointer::Down => pane.held = Some((x, y)),
                    Pointer::Up | Pointer::Leave => pane.held = None,
                    _ => {}
                }
            }
            let ui = &mut pane.pane.ui;
            let mut drag = false;
            match kind {
                Pointer::Move => drop(ui.input(Input::PointerMove { x, y })),
                Pointer::Leave => drop(ui.input(Input::PointerLeave)),
                Pointer::Up => drop(ui.input(press(false))),
                Pointer::Down => {
                    ui.input(Input::PointerMove { x, y });
                    // Only areas the view declares (`window_drag`) move the
                    // window; a resize edge, a control or text never does.
                    drag = crate::script::moves_window(ui, pane.pane.window.titlebar, button, x, y);
                    if !drag {
                        ui.input(press(true));
                    }
                }
            }
            sync_cursor(pane);
            start(pane);
            drag
        })
        .unwrap_or(false)
    }

    /// Route a key event to Secant and the window's key hook. True if
    /// either handled it.
    fn send_key(&self, event: &NSEvent) -> bool {
        let modifiers = macos_input::modifiers(event.modifierFlags().0 as u64);
        let chars = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
        let Some(key) = macos_input::mac_key(event.keyCode(), &chars) else { return false };
        // SAFETY: -[NSEvent charactersByApplyingModifiers:] (macOS 10.15+)
        // on a key event, with no modifiers.
        let bare: Option<Retained<NSString>> =
            unsafe { msg_send![event, charactersByApplyingModifiers: NSEventModifierFlags(0)] };
        let unmodified = bare.and_then(|s| macos_input::unmodified_char(&s.to_string()));
        let press = KeyPress { key, modifiers, repeat: event.isARepeat(), unmodified };
        let index = self.ivars().index.get();
        let routed = with_pane(index, |pane, _| {
            let routed = route_key(&mut pane.pane.ui, &pane.pane.window, index, pane.dark, pane.pane.material, press);
            start(pane);
            routed
        });
        let Some((handled, commands)) = routed else { return false };
        // Outside the borrow: these call back into the view.
        apply_commands(index, commands);
        handled.yes()
    }
}

/// The button a pointer event is of, and which click in a row it is.
fn pressed(event: &NSEvent, kind: Pointer) -> (secant::Button, u8) {
    // `clickCount` throws for an event that is not a button's or a move's:
    // through a build that aborts on panic, that ends the app as the pointer
    // leaves the window, and through others the leaving is lost.
    match kind {
        Pointer::Leave => (secant::Button::Primary, 1),
        _ => (macos_input::button(event.buttonNumber() as i64), event.clickCount().clamp(1, 255) as u8),
    }
}

/// Select what an input method's replacement range names, so the text it
/// sends next replaces it (the accent menu swapping the letter just typed).
fn select_replacement(ui: &mut Ui, replacement: NSRange) {
    if replacement.location != NSNotFound as NSUInteger {
        ui.focused_field_select_utf16(replacement.location, replacement.length);
    }
}

/// The plain string of an `NSString` or `NSAttributedString`.
fn plain(string: &AnyObject) -> String {
    if let Some(attributed) = string.downcast_ref::<NSAttributedString>() {
        return attributed.string().to_string();
    }
    string.downcast_ref::<NSString>().map(|s| s.to_string()).unwrap_or_default()
}

fn effective_dark(view: &NSView) -> bool {
    let appearance = view.effectiveAppearance();
    // SAFETY: the appearance names are AppKit constants.
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
    let best = appearance.bestMatchFromAppearancesWithNames(&names);
    // SAFETY: as above.
    best.is_some_and(|name| &*name == unsafe { NSAppearanceNameDarkAqua })
}

fn sync_cursor(pane: &mut MacPane) {
    let cursor = pane.pane.ui.cursor();
    if pane.cursor == Some(cursor) {
        return;
    }
    pane.cursor = Some(cursor);
    let name = std::ffi::CString::new(macos_input::cursor(cursor)).expect("no NUL in selector names");
    let selector = Sel::register(&name);
    // SAFETY: every selector in the table is an NSCursor class method
    // returning an NSCursor.
    let shown: Option<Retained<NSCursor>> = unsafe { msg_send![NSCursor::class(), performSelector: selector] };
    if let Some(shown) = shown {
        shown.set();
    }
}

// ---------------------------------------------------------------------------
// Frames and the clock

/// Device pixels for the view's current bounds and scale.
fn sync_size(pane: &mut MacPane) -> (f32, f32) {
    let bounds = pane.view.bounds().size;
    let scale = pane.window.backingScaleFactor();
    let (w, h) = (((bounds.width * scale).round() as u32).max(1), ((bounds.height * scale).round() as u32).max(1));
    if scale != pane.scale
        && let Some(layer) = pane.view.layer()
    {
        layer.setContentsScale(scale);
    }
    pane.scale = scale;
    if let Some(surface) = &mut pane.surface
        && surface.size() != (w, h)
    {
        surface.resize(w, h);
        pane.shown = false;
        // A live resize is the person's drag: the frame that shows the new
        // size answers the mouse event that asked for it.
        if pane.view.inLiveResize()
            && let Some(event) = NSApplication::sharedApplication(MainThreadMarker::from(&*pane.view)).currentEvent()
        {
            note_input(pane, event.timestamp());
        }
    }
    (bounds.width as f32, bounds.height as f32)
}

/// Draw one frame of `dt` seconds: carry out accessibility requests first,
/// send what the frame changed in the accessibility tree after.
fn draw(pane: &mut MacPane, dt: f32, target: Option<(f64, f64)>, drawable: Option<&ProtocolObject<dyn CAMetalDrawable>>) {
    let start = uptime();
    // Frames that reached the glass since the last: their input's latency.
    if let (Some(surface), Some(log)) = (&pane.surface, &mut pane.log) {
        log.presented(&surface.take_presented());
    }
    let (w, h) = sync_size(pane);
    let index = pane.view.ivars().index.get();
    access_requests(index, &mut pane.pane.ui);
    pane.pane.ui.set_pixel_scale(pane.scale as f32);
    // A script's windows need not be key to be looked at as if they were.
    // A panel is up only while it has the keyboard, and its first frame is
    // drawn just before it gets it.
    let panel = pane.pane.window.panel && pane.up;
    pane.pane.ui.set_window_active(pane.scripted || panel || pane.window.isKeyWindow());
    take_feeds(pane);
    pane.pane.ui.frame(w, h, dt);
    let mut present = None;
    // A scene the surface already shows is not presented again: it would
    // cost a drawable and a vsync for the same pixels.
    let fresh = pane.pane.ui.changed() || !pane.shown;
    let mut hud_time = 0.0;
    if fresh && let Some(surface) = &mut pane.surface {
        // Timestamps only while something reads them.
        surface.measure_gpu(pane.log.is_some() || pane.hud.is_some());
        let hud_start = uptime();
        let overlay = match (&mut pane.hud, &pane.log) {
            (Some(hud), Some(log)) => Some(hud.frame(&log.hud(), w, h, pane.scale as f32)),
            _ => None,
        };
        hud_time = uptime() - hud_start;
        let scene = pane.pane.ui.scene();
        pane.shown = match drawable {
            // SAFETY: the drawable is the pane's layer's, from its
            // CAMetalDisplayLink, alive for this call.
            Some(drawable) => unsafe {
                surface.present_drawable(scene, overlay, pane.scale as f32, std::ptr::from_ref(drawable).cast_mut().cast())
            },
            None => surface.present_at(scene, overlay, pane.scale as f32, target.map(|(at, _)| at)),
        };
        if pane.shown {
            present = Some(surface.timing());
            pane.presented += 1;
        }
    }
    if let Some(log) = &mut pane.log {
        match present {
            Some(_) => log.frame(FrameSample { start, end: uptime(), target, presentation: drawable.is_some(), ui: pane.pane.ui.frame_times(), hud: hud_time, present }),
            None => log.unchanged(),
        }
    }
    access_update(index, &pane.pane.ui, pane.scale);
}

/// Hand the frames that came for this window to its renderer. Core does not
/// count them as a change to the scene, so they ask to be presented here.
fn take_feeds(pane: &mut MacPane) {
    let Some(surface) = &mut pane.surface else { return };
    for feed in &pane.pane.window.feeds {
        let news = feed.bind(|texture, frame| match frame {
            // SAFETY: the feed holds what keeps the surface alive.
            Some(frame) => unsafe { surface.set_io_surface(texture, frame) },
            None => {
                surface.remove_texture(texture);
                Ok(*texture)
            }
        });
        if news != News::Nothing {
            pane.shown = false;
        }
        if news == News::Shape {
            pane.pane.ui.waker().wake();
        }
    }
}

/// Seconds on the clock `NSEvent.timestamp` and `CADisplayLink` use.
fn uptime() -> f64 {
    objc2_foundation::NSProcessInfo::processInfo().systemUptime()
}

fn redraw(index: usize) {
    with_pane(index, |pane, _| {
        if pane.surface.is_some() {
            draw(pane, 0.0, None, None);
            start(pane);
        }
    });
    after_frames();
}

/// Input arrived for this pane, stamped `at` (seconds on the uptime clock).
fn note_input(pane: &mut MacPane, at: f64) {
    if let Some(log) = &mut pane.log {
        log.event(at, uptime());
    }
}

/// The display's frame period, from its screen's top rate.
fn refresh_period(window: &NSWindow) -> f64 {
    let fps = window.screen().map_or(60, |s| s.maximumFramesPerSecond()).max(1);
    1.0 / fps as f64
}

/// The vsync a display link's tick is drawing for, and the frame period.
fn link_target(sender: &AnyObject) -> Option<(f64, f64)> {
    // SAFETY: NSObject's respondsToSelector:.
    let link: bool = unsafe { msg_send![sender, respondsToSelector: sel!(targetTimestamp)] };
    if !link {
        return None;
    }
    // SAFETY: CADisplayLink's timestamp properties (CFTimeInterval).
    let (now, target): (f64, f64) = unsafe { (msg_send![sender, timestamp], msg_send![sender, targetTimestamp]) };
    Some((target, target - now))
}

/// A display-link (or timer) tick for one pane; a `CAMetalDisplayLink`'s
/// hands over the drawable to draw into.
fn tick(index: usize, target: Option<(f64, f64)>, drawable: Option<&ProtocolObject<dyn CAMetalDrawable>>) {
    let done = with_pane(index, |pane, _| {
        if matches!(pane.clock, Clock::None) {
            return false;
        }
        let now = Instant::now();
        let dt = pane.last.map_or(1.0 / 60.0, |last| now.duration_since(last).as_secs_f32()).min(1.0 / 20.0);
        pane.last = Some(now);
        pane.ticks += 1;
        sample_pointer(pane);
        bench_motion(pane);
        draw(pane, dt, target, drawable);
        if pane.pane.ui.animating() || std::mem::take(&mut pane.poked) {
            pane.idle = 0;
        } else {
            pane.idle += 1;
            if pane.idle >= IDLE_TICKS {
                stop(pane);
            }
        }
        bench_step(pane)
    });
    warmed(index);
    after_frames();
    if done == Some(true)
        && let Some(mtm) = MainThreadMarker::new()
    {
        finish(mtm, Ok(()));
    }
}

/// `SECANT_BENCH=pacing`: move the window's content for this frame, and
/// present it whatever changed.
fn bench_motion(pane: &mut MacPane) {
    let Some(bench) = &pane.bench else { return };
    if !crate::bench::motion() {
        return;
    }
    let phase = crate::bench::phase(bench.origin.elapsed().as_secs_f64());
    if let Some(motion) = pane.pane.window.bench_motion.clone() {
        motion(&mut pane.pane.ui, phase);
    }
    // A target that moves on its own, read as the frame starts, as a held
    // pointer is: its latency to the glass is a drag's.
    note_input(pane, uptime());
    pane.shown = false;
    pane.poked = true;
}

/// `SECANT_BENCH=pacing`, after a frame: start measuring past the
/// warm-up, and at the end of a configuration print its line and go on to
/// the next. True when the last one is done.
fn bench_step(pane: &mut MacPane) -> bool {
    let Some(bench) = &mut pane.bench else { return false };
    let elapsed = bench.began.elapsed().as_secs_f64();
    if !bench.measuring && elapsed >= crate::bench::WARMUP {
        bench.measuring = true;
        let name = format!("{} {}: {}", pane.pane.window.title, bench.at + 1, bench.configs[bench.at].name());
        pane.log = Some(FrameLog::new(false, &name));
    }
    if elapsed < crate::bench::seconds() {
        return false;
    }
    let config = bench.configs[bench.at];
    let report = pane.log.as_ref().map(FrameLog::report).unwrap_or_default();
    eprintln!("{}", crate::bench::line(bench.at + 1, bench.configs.len(), &config, &report));
    bench.at += 1;
    if bench.at == bench.configs.len() {
        return true;
    }
    let next = bench.configs[bench.at];
    bench.began = Instant::now();
    bench.measuring = false;
    apply_bench(pane, next);
    false
}

/// Put a benchmark configuration in place: the pacing and clock, and the
/// blur or an opaque window.
fn apply_bench(pane: &mut MacPane, config: crate::bench::Config) {
    let opaque = !config.blur;
    let changed = pane.window.isOpaque() != opaque;
    // The view lives in the blur's view: hidden, the blur would hide it
    // too, and a hidden view's display link stops. Opaque, the view is the
    // window's content alone; with the blur, back inside it.
    if changed && let Some(effect) = &pane.effect {
        let frame = pane.view.frame();
        pane.view.removeFromSuperview();
        if opaque {
            pane.window.setContentView(Some(&pane.view));
        } else {
            pane.window.setContentView(Some(effect));
            effect.addSubview(&pane.view);
            pane.view.setFrame(frame);
        }
    }
    if let Some(bench) = &mut pane.bench
        && bench.background.is_none()
    {
        bench.background = Some(pane.window.backgroundColor());
    }
    pane.window.setOpaque(opaque);
    if opaque {
        pane.window.setBackgroundColor(Some(&NSColor::blackColor()));
    } else if let Some(color) = pane.bench.as_ref().and_then(|b| b.background.clone()) {
        pane.window.setBackgroundColor(Some(&color));
    }
    if let Some(layer) = pane.view.layer() {
        layer.setOpaque(opaque);
    }
    // The view moved: a new clock, made where it is now.
    if changed {
        drop_clock(pane);
    }
    apply_pacing(pane, config);
    // The surface's configure makes the layer translucent again.
    if let Some(layer) = pane.view.layer() {
        layer.setOpaque(opaque || config.layer_opaque);
    }
    if let Some(layer) = pane.view.layer().and_then(|l| l.downcast::<CAMetalLayer>().ok()) {
        // SAFETY: kCGColorSpaceSRGB, a constant CFString CoreGraphics exports.
        let name = unsafe { objc2_core_graphics::kCGColorSpaceSRGB };
        let srgb = config.srgb.then(|| objc2_core_graphics::CGColorSpace::with_name(Some(name))).flatten();
        layer.setColorspace(srgb.as_deref());
    }
    pane.hud = config.hud.then(crate::hud::Hud::new);
    pane.shown = false;
    start(pane);
}

/// Give the pane its clock and the surface its pacing ([`crate::bench::choice`],
/// or a benchmark's configuration). The clock is left paused.
fn apply_pacing(pane: &mut MacPane, config: crate::bench::Config) {
    let (link, pacing, min_hz) = (config.link, config.pacing, config.min_hz);
    let metal = link == crate::bench::Link::Metal && AnyClass::get(c"CAMetalDisplayLink").is_some() && pane.view.layer().is_some();
    // A CAMetalDisplayLink owns its layer's drawable count: the old one
    // goes before the surface is configured, the new one comes after. A
    // view's display link stays (it may be the one calling).
    let keep = !metal && matches!(pane.clock, Clock::Link(_) | Clock::Timer(_));
    if keep {
        if let Some(surface) = &mut pane.surface {
            surface.set_pacing(secant::gpu::Pacing { handed: false, ..pacing });
        }
        if let Clock::Link(link) = &pane.clock {
            ask_full_rate(link, &pane.view, min_hz);
        }
        return;
    }
    drop_clock(pane);
    if let Some(surface) = &mut pane.surface {
        surface.set_pacing(secant::gpu::Pacing { handed: metal, ..pacing });
    }
    pane.clock = match metal.then(|| make_metal_clock(&pane.view, pacing.drawables, min_hz)).flatten() {
        Some(clock) => clock,
        None => {
            if metal && let Some(surface) = &mut pane.surface {
                surface.set_pacing(secant::gpu::Pacing { handed: false, ..pacing });
            }
            make_clock(&pane.view, min_hz)
        }
    };
}

/// Stop and let go of the pane's clock.
fn drop_clock(pane: &mut MacPane) {
    match std::mem::replace(&mut pane.clock, Clock::None) {
        // SAFETY: CADisplayLink's invalidate.
        Clock::Link(link) => unsafe {
            let _: () = msg_send![&*link, invalidate];
        },
        Clock::Metal(link) => link.invalidate(),
        Clock::Timer(Some(timer)) => timer.invalidate(),
        _ => {}
    }
    pane.running = false;
}

/// A `CAMetalDisplayLink` on the view's layer, ticking the view, with
/// `drawables - 1` frames of latency. None before macOS 14.
fn make_metal_clock(view: &SecantView, drawables: u32, min_hz: Option<u32>) -> Option<Clock> {
    AnyClass::get(c"CAMetalDisplayLink")?;
    let layer = view.layer()?;
    let layer = layer.downcast::<CAMetalLayer>().ok()?;
    let link = CAMetalDisplayLink::initWithMetalLayer(CAMetalDisplayLink::alloc(), &layer);
    link.setDelegate(Some(ProtocolObject::from_ref(view)));
    link.setPreferredFrameLatency((drawables.max(2) - 1) as f32);
    link.setPreferredFrameRateRange(rate_range(view, min_hz));
    // SAFETY: the main run loop, in the common modes, as the view's link.
    unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
    link.setPaused(true);
    Some(Clock::Metal(link))
}

/// Unless `SECANT_POINTER_SAMPLE=0`, while the person holds the primary
/// button in this window: give the UI where the pointer is now, as the
/// frame starts, rather than leave it at the last event (AppKit hands
/// over a drag's events once a frame, a few ms after they happen). Never in
/// a scripted run: the pointer there is the person's, not the script's.
fn sample_pointer(pane: &mut MacPane) {
    let Some(last) = pane.held else { return };
    if !pane.sample_pointer || NSEvent::pressedMouseButtons() & 1 == 0 {
        return;
    }
    let screen = NSEvent::mouseLocation();
    let in_window = pane.window.convertPointFromScreen(screen);
    let at = pane.view.convertPoint_fromView(in_window, None);
    let (x, y) = (at.x as f32, at.y as f32);
    if (x, y) != last {
        pane.held = Some((x, y));
        // The position as of now: this frame's input, read as it starts.
        note_input(pane, uptime());
        pane.pane.ui.input(Input::PointerMove { x, y });
    }
}

/// Show or hide the heads-up display; it needs the frame log.
fn toggle_hud(pane: &mut MacPane, _: MainThreadMarker) {
    pane.hud = match pane.hud.take() {
        Some(_) => None,
        None => {
            if pane.log.is_none() {
                pane.log = Some(FrameLog::rolling(false, &pane.pane.window.title));
            }
            Some(crate::hud::Hud::new())
        }
    };
    pane.shown = false;
    start(pane);
}

/// Ticks with nothing to draw before the clock stops: half a second at
/// 120 Hz.
const IDLE_TICKS: u32 = 60;

/// Keep ticking: something changed.
fn start(pane: &mut MacPane) {
    // Out of sight there is nothing to draw for; showing it draws.
    if !pane.up && !pane.warming {
        return;
    }
    pane.poked = true;
    pane.idle = 0;
    if pane.running {
        return;
    }
    pane.running = true;
    pane.last = None;
    match &mut pane.clock {
        Clock::None => {}
        // SAFETY: CADisplayLink's `paused` property.
        Clock::Link(link) => unsafe {
            let _: () = msg_send![&**link, setPaused: false];
        },
        Clock::Metal(link) => link.setPaused(false),
        Clock::Timer(timer) => {
            if timer.is_none() {
                *timer = Some(repeating_timer(&pane.view, sel!(secantTick:)));
            }
        }
    }
}

/// Nothing moves: stop ticking, and wake for the caret's next blink.
fn stop(pane: &mut MacPane) {
    pane.running = false;
    match &mut pane.clock {
        Clock::None => return,
        // SAFETY: CADisplayLink's `paused` property.
        Clock::Link(link) => unsafe {
            let _: () = msg_send![&**link, setPaused: true];
        },
        Clock::Metal(link) => link.setPaused(true),
        Clock::Timer(timer) => {
            if let Some(timer) = timer.take() {
                timer.invalidate();
            }
        }
    }
    // SAFETY: NSObject's delayed-perform methods, targeting our own view.
    unsafe {
        let _: () = msg_send![NSObject::class(), cancelPreviousPerformRequestsWithTarget: &*pane.view];
        if let Some(delay) = pane.pane.ui.wake_in() {
            let none: Option<&AnyObject> = None;
            let _: () = msg_send![&*pane.view, performSelector: sel!(secantWake:), withObject: none, afterDelay: delay.max(0.001) as f64];
        }
    }
}

fn repeating_timer(target: &AnyObject, selector: Sel) -> Retained<NSTimer> {
    // SAFETY: the target answers `selector` with one object argument.
    let timer = unsafe {
        NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(1.0 / 120.0, target, selector, None, true)
    };
    // SAFETY: adding a timer to the main run loop in the common modes, so
    // it fires during live resize and menu tracking too.
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    timer
}

/// The rates a clock asks for: the display's top rate (120 Hz on
/// ProMotion) preferred and the most, at least `min_hz` (at most the top),
/// else two thirds of it.
fn rate_range(view: &SecantView, min_hz: Option<u32>) -> objc2_quartz_core::CAFrameRateRange {
    let max = view.window().and_then(|w| w.screen()).map_or(60, |s| s.maximumFramesPerSecond()).max(60) as f32;
    let minimum = min_hz.map_or(max * 2.0 / 3.0, |hz| (hz as f32).clamp(1.0, max));
    objc2_quartz_core::CAFrameRateRange { minimum, maximum: max, preferred: max }
}

/// Ask the link for the display's full refresh rather than leave the rate
/// to the system ([`rate_range`]).
fn ask_full_rate(link: &AnyObject, view: &SecantView, min_hz: Option<u32>) {
    let range = rate_range(view, min_hz);
    // SAFETY: CADisplayLink's preferredFrameRateRange (macOS 14+, as is
    // -[NSView displayLinkWithTarget:selector:], which made the link).
    unsafe {
        let _: () = msg_send![link, setPreferredFrameRateRange: range];
    }
}

fn make_clock(view: &SecantView, min_hz: Option<u32>) -> Clock {
    if view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
        // SAFETY: -[NSView displayLinkWithTarget:selector:] (macOS 14+),
        // checked above; the view answers secantTick:.
        let link: Option<Retained<AnyObject>> =
            unsafe { msg_send![view, displayLinkWithTarget: view, selector: sel!(secantTick:)] };
        if let Some(link) = link {
            // SAFETY: CADisplayLink's run-loop registration.
            unsafe {
                let _: () = msg_send![&*link, addToRunLoop: &*NSRunLoop::mainRunLoop(), forMode: NSRunLoopCommonModes];
                let _: () = msg_send![&*link, setPaused: true];
            }
            ask_full_rate(&link, view, min_hz);
            return Clock::Link(link);
        }
    }
    Clock::Timer(None)
}

// ---------------------------------------------------------------------------
// Commands from hooks and scripts

fn apply_commands(index: usize, commands: Vec<Command>) {
    for command in commands {
        let Some((window, effect)) = with_pane(index, |pane, _| (pane.window.clone(), pane.effect.clone())) else { return };
        match command {
            Command::Appearance(mode) => {
                set_window_appearance(&window, mode);
                with_pane(index, |pane, _| {
                    pane.pane.window.appearance = mode;
                    let dark = match mode {
                        AppearanceMode::Dark => true,
                        AppearanceMode::Light => false,
                        AppearanceMode::System => effective_dark(&pane.view),
                    };
                    pane.dark = dark;
                    apply_appearance(&mut pane.pane.ui, &pane.pane.window, dark);
                    start(pane);
                });
            }
            Command::Material(material) => {
                if let Some(effect) = effect {
                    effect.setMaterial(NSVisualEffectMaterial(material.code() as isize));
                }
                with_pane(index, |pane, _| pane.pane.material = material);
            }
            // `performClose:` wants a close button, which a panel has not, and
            // only puts away a window that comes and goes.
            Command::Close if with_pane(index, |pane, _| pane.pane.window.summoned()) == Some(true) => window.close(),
            Command::Close => window.performClose(None),
            Command::Show(asked) => match with_pane(index, |pane, _| pane.pane.window.hidden) {
                Some(true) => show_window(index, asked),
                _ => show_panel(index, asked),
            },
            Command::Hide => match with_pane(index, |pane, _| pane.pane.window.hidden) {
                Some(true) => hide_window(index),
                _ => hide_panel(index),
            },
            Command::GoHome => go_home(index),
        }
    }
}

/// Keep a panel ready out of sight: on screen, wholly transparent and deaf
/// to the pointer. A window ordered out has no drawables, and gets its first
/// a refresh or more after it is ordered in, so a panel that waited there
/// would come up empty.
fn stand_by(index: usize) {
    if let Some(window) = with_pane(index, |pane, _| pane.window.clone()) {
        window.setAlphaValue(0.0);
        window.setIgnoresMouseEvents(true);
        in_accessibility(&window, false);
        window.orderFrontRegardless();
    }
}

/// Whether assistive apps are told of a window: not of one out of sight.
fn in_accessibility(window: &NSWindow, yes: bool) {
    // SAFETY: a BOOL property of NSAccessibility, which NSWindow adopts.
    unsafe {
        let _: () = msg_send![window, setAccessibilityElement: yes];
    }
}

/// A panel's first frame is drawn, which builds the GPU's pipelines and the
/// glyphs: rest until it is summoned.
fn warmed(index: usize) {
    let seen = with_pane(index, |pane, _| (pane.shown && std::mem::take(&mut pane.unseen)).then(|| pane.window.clone()));
    if let Some(window) = seen.flatten() {
        window.setAlphaValue(1.0);
    }
    with_pane(index, |pane, _| {
        if pane.warming && pane.shown {
            pane.warming = false;
            if !pane.up {
                stop(pane);
            }
        }
    });
}

/// Bring a panel up: draw it as it should look, then let it be seen. The
/// frame goes out in the Core Animation transaction this turn of the run
/// loop ends with, so what it showed last is not seen first.
fn show_panel(index: usize, asked: Option<f64>) {
    let fresh = with_pane(index, |pane, mtm| {
        if !pane.pane.window.panel || pane.up {
            return None;
        }
        pane.up = true;
        note_input(pane, asked.unwrap_or_else(uptime));
        if !pane.scripted {
            place(&pane.window, &pane.pane.window, visible_frame(mtm, NSScreen::mainScreen(mtm).as_deref()));
        }
        let commands = run_on_show(&mut pane.pane.ui, &pane.pane.window, index, pane.dark, pane.pane.material);
        Some((pane.window.clone(), pane.scripted, commands))
    })
    .flatten();
    let Some((window, scripted, commands)) = fresh else { return };
    apply_commands(index, commands);
    // The hook may have thought better of it.
    if with_pane(index, |pane, _| pane.up) != Some(true) {
        return;
    }
    let transaction = |on: bool| {
        with_pane(index, |pane, _| {
            if let Some(surface) = &mut pane.surface {
                surface.set_transaction(on);
            }
        });
    };
    transaction(true);
    redraw(index);
    transaction(false);
    window.setAlphaValue(1.0);
    in_accessibility(&window, true);
    // A script's is on the off-screen display, never key (`confined` sees to
    // it) and deaf to the person's pointer.
    if !scripted {
        window.setIgnoresMouseEvents(false);
        window.makeKeyAndOrderFront(None);
    }
}

/// Take a panel out of sight; the app in front has the keyboard again.
fn hide_panel(index: usize) {
    let_go(index);
    let window = with_pane(index, |pane, _| {
        if !pane.pane.window.panel || !std::mem::take(&mut pane.up) {
            return None;
        }
        // A press or a drag does not outlive the panel.
        pane.held = None;
        pane.pane.ui.input(Input::PointerLeave);
        stop(pane);
        let commands = run_on_hide(&mut pane.pane.ui, &pane.pane.window, index, pane.dark, pane.pane.material);
        Some((pane.window.clone(), commands))
    })
    .flatten();
    if let Some((window, commands)) = window {
        // Only a window ordered out gives the keyboard back.
        window.orderOut(None);
        stand_by(index);
        apply_commands(index, commands);
    }
}

/// Bring up a window that is [`Window::hidden`], or to the front if it is up.
/// It is wholly transparent until what it shows now is on screen ([`warmed`]).
fn show_window(index: usize, asked: Option<f64>) {
    let found = with_pane(index, |pane, _| {
        let fresh = !std::mem::replace(&mut pane.up, true);
        note_input(pane, asked.unwrap_or_else(uptime));
        let commands = if fresh {
            (pane.unseen, pane.shown) = (true, false);
            run_on_show(&mut pane.pane.ui, &pane.pane.window, index, pane.dark, pane.pane.material)
        } else {
            Vec::new()
        };
        (pane.window.clone(), pane.scripted, fresh, commands)
    });
    let Some((window, scripted, fresh, commands)) = found else { return };
    if fresh {
        window.setAlphaValue(0.0);
    }
    if scripted {
        // On the off-screen display, never key and deaf to the pointer.
        window.setIgnoresMouseEvents(true);
        window.orderFrontRegardless();
    } else {
        present_app();
        window.makeKeyAndOrderFront(None);
    }
    with_pane(index, |pane, _| start(pane));
    apply_commands(index, commands);
}

/// Put a window that is [`Window::hidden`] away: what closing it does.
fn hide_window(index: usize) {
    let_go(index);
    let found = with_pane(index, |pane, _| {
        if !std::mem::take(&mut pane.up) {
            return None;
        }
        (pane.held, pane.unseen) = (None, false);
        pane.pane.ui.input(Input::PointerLeave);
        stop(pane);
        let commands = run_on_hide(&mut pane.pane.ui, &pane.pane.window, index, pane.dark, pane.pane.material);
        Some((pane.window.clone(), pane.scripted, commands))
    });
    let Some((window, scripted, commands)) = found.flatten() else { return };
    window.orderOut(None);
    if !scripted {
        retire_app();
    }
    apply_commands(index, commands);
    if over()
        && let Some(mtm) = MainThreadMarker::new()
    {
        finish(mtm, Ok(()));
    }
}

/// Whether no window is left, but for ones that are away and that nothing
/// can ask for any more.
fn over() -> bool {
    with_app(|app| {
        let mut panes = app.panes.iter().filter(|p| !p.stage);
        panes.clone().any(|p| p.closed) && panes.all(|p| p.closed || p.pane.window.hidden && !p.up)
    }) == Some(true)
}

/// An app of windows that come and go is in the Dock, with a menu bar, while
/// one that is no panel is up; and in front, as it was just asked for.
fn present_app() {
    let Some((menu, mtm)) = with_app(|app| (app.menu.clone(), app.mtm)) else { return };
    let app = NSApplication::sharedApplication(mtm);
    if let Some(menu) = menu {
        app.setMainMenu(Some(&menu));
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    }
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// The last such window is gone: out of the Dock again, and whoever was in
/// front before is in front. macOS leaves an app that closed its last window
/// the active one, with nothing on screen.
fn retire_app() {
    let left = with_app(|app| {
        let up = app.panes.iter().any(|p| p.up && !p.closed && !p.pane.window.panel);
        (app.menu.is_some() && !up).then(|| (app.before.take(), app.mtm))
    });
    let Some((before, mtm)) = left.flatten() else { return };
    let app = NSApplication::sharedApplication(mtm);
    if app.isActive()
        && let Some(before) = before
    {
        app.yieldActivationToApplication(&before);
        before.activateWithOptions(NSApplicationActivationOptions(0));
    }
    app.setMainMenu(None);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
}

/// Where the pointer is, as a point with y down from the primary screen's
/// top. The person's is asked for now, not read from the event, whose place
/// is in a window that has moved since. A script's is where it would be had
/// the window stayed `from` where it was.
fn pointer_now(event: &NSEvent, from: Option<NSPoint>) -> NSPoint {
    match from {
        None => NSEvent::mouseLocation(),
        Some(from) => {
            let at = event.locationInWindow();
            NSPoint::new(from.x + at.x, from.y + at.y)
        }
    }
}

/// A press where the view lets its window be moved by: take hold of it, if
/// it has a home. False when it has none, and moves as the system moves it.
fn take_hold(index: usize, event: &NSEvent) -> bool {
    with_app(|app| {
        let screen = screen_at(app, None);
        let mtm = app.mtm;
        let Some(pane) = app.panes.get_mut(index).filter(|pane| pane.pane.window.homing) else { return false };
        let frame = pane.window.frame();
        let at = pointer_now(event, pane.scripted.then_some(frame.origin));
        let screen = screen.or_else(|| pane.window.screen());
        let home = home_frame(&pane.window, &pane.pane.window, visible_frame(mtm, screen.as_deref()));
        // A frame must not take the pointer to be in the view meanwhile.
        pane.held = None;
        pane.hand = Some((Move::new((at.x, -at.y), top_left(frame), top_left(home)), frame.origin));
        true
    })
    .unwrap_or(false)
}

/// A frame's top-left, y down.
fn top_left(frame: NSRect) -> (f64, f64) {
    (frame.origin.x, -(frame.origin.y + frame.size.height))
}

/// The screen a point is on; a script's is the one its run uses.
fn screen_at(app: &MacApp, at: Option<NSPoint>) -> Option<Retained<NSScreen>> {
    if app.script.is_some() {
        return app.screen.clone();
    }
    let at = at.unwrap_or_else(NSEvent::mouseLocation);
    let on = |f: NSRect| at.x >= f.origin.x && at.x <= f.origin.x + f.size.width && at.y >= f.origin.y && at.y <= f.origin.y + f.size.height;
    NSScreen::screens(app.mtm).iter().find(|screen| on(screen.frame()))
}

/// The pointer moved with the window in hand. False when it is not.
fn move_window(index: usize, event: &NSEvent) -> bool {
    crate::frames::delivered();
    let moved = with_app(|app| {
        let mtm = app.mtm;
        let (scripted, from) = {
            let pane = app.panes.get(index)?;
            (pane.scripted, pane.hand.as_ref()?.1)
        };
        let at = pointer_now(event, scripted.then_some(from));
        let screen = screen_at(app, Some(at));
        let pane = app.panes.get_mut(index)?;
        let screen = screen.or_else(|| pane.window.screen())?;
        let home = home_frame(&pane.window, &pane.pane.window, screen.visibleFrame());
        let Some(moved) = pane.hand.as_mut()?.0.to((at.x, -at.y), top_left(home)) else { return Some(None) };
        pane.pane.window.away = moved.away;
        let window = pane.window.clone();
        // A script's stays on its own display, like all its windows.
        let guides = app.guides.get_or_insert_with(|| {
            let window = make_window(mtm, home, NSWindowStyleMask::Borderless, scripted.then_some(&*screen), false);
            // SAFETY: the app owns it, and never closes it.
            unsafe { window.setReleasedWhenClosed(false) };
            Guides::new(window, mtm)
        });
        guides.show(&screen, home, &window);
        guides.strength(moved.guides);
        for way in 0..2 {
            if moved.caught[way] {
                guides.flash(way);
            }
        }
        let tap = !scripted && moved.caught.contains(&true);
        Some(Some((window, NSPoint::new(moved.at.0, -moved.at.1), tap)))
    })
    .flatten();
    let Some(moved) = moved else { return false };
    if let Some((window, top_left, tap)) = moved {
        window.setFrameTopLeftPoint(top_left);
        if tap {
            NSHapticFeedbackManager::defaultPerformer()
                .performFeedbackPattern_performanceTime(NSHapticFeedbackPattern::Alignment, NSHapticFeedbackPerformanceTime::Now);
        }
    }
    true
}

/// The window is let go, wherever it is.
fn let_go(index: usize) {
    let moved = with_app(|app| {
        let (hand, _) = app.panes.get_mut(index)?.hand.take()?;
        if let Some(guides) = app.guides.as_mut().filter(|guides| guides.shown) {
            guides.fade();
        }
        hand.begun().then_some(())
    });
    if moved.flatten().is_none() {
        return;
    }
    // Once they have faded, unless they are wanted again by then.
    let gone = block2::RcBlock::new(|_: std::ptr::NonNull<NSTimer>| {
        let window = with_app(|app| app.guides.as_ref().filter(|guides| !guides.shown).map(|guides| guides.window.clone()));
        if let Some(window) = window.flatten() {
            window.orderOut(None);
        }
    });
    // SAFETY: the block only touches the main thread's app, on whose run
    // loop the timer is.
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(super::guides::FADE_OUT + 0.05, false, &gone);
        NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
    tell_moved(index);
}

fn tell_moved(index: usize) {
    let commands = with_pane(index, |pane, _| run_on_moved(&mut pane.pane.ui, &pane.pane.window, index, pane.dark, pane.pane.material));
    apply_commands(index, commands.unwrap_or_default());
}

/// Put a window that has a home back there.
fn go_home(index: usize) {
    let there = with_app(|app| {
        let (mtm, on) = (app.mtm, app.screen.clone());
        let pane = app.panes.get_mut(index).filter(|pane| pane.pane.window.homing)?;
        pane.hand = None;
        pane.pane.window.away = (0.0, 0.0);
        let screen = on.or_else(|| pane.window.screen());
        Some((pane.window.clone(), home_frame(&pane.window, &pane.pane.window, visible_frame(mtm, screen.as_deref())), pane.up))
    });
    let Some((window, home, seen)) = there.flatten() else { return };
    window.setFrame_display_animate(home, true, seen);
    tell_moved(index);
}

/// Do what a window's [`crate::Remote`] was asked, on the main thread.
fn answer_remote(index: usize) {
    let asks = with_pane(index, |pane, _| pane.pane.window.remote.as_ref().map(crate::Remote::take)).flatten().unwrap_or_default();
    for ask in asks {
        let up = with_pane(index, |pane, _| pane.up).unwrap_or(false);
        let command = match ask {
            Ask::Show(at) => Command::Show(at),
            Ask::Toggle(_) if up => Command::Hide,
            Ask::Toggle(at) => Command::Show(at),
            Ask::Hide => Command::Hide,
            Ask::GoHome => Command::GoHome,
            Ask::Close => Command::Close,
        };
        apply_commands(index, vec![command]);
    }
}

fn set_window_appearance(window: &NSWindow, mode: AppearanceMode) {
    // SAFETY: the appearance names are AppKit constants.
    let named = |dark: bool| unsafe {
        NSAppearance::appearanceNamed(if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua })
    };
    match mode {
        AppearanceMode::System => window.setAppearance(None),
        AppearanceMode::Light => window.setAppearance(named(false).as_deref()),
        AppearanceMode::Dark => window.setAppearance(named(true).as_deref()),
    }
}

// ---------------------------------------------------------------------------
// Windows

fn rgb(color: Oklch) -> Retained<NSColor> {
    let (r, g, b) = color.to_srgb();
    NSColor::colorWithSRGBRed_green_blue_alpha(r as f64, g as f64, b as f64, 1.0)
}

const FALLBACK_FRAME: NSRect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0));

/// The visible frame (Cocoa coordinates, origin bottom-left) of `screen`,
/// or of the main screen.
fn visible_frame(mtm: MainThreadMarker, screen: Option<&NSScreen>) -> NSRect {
    match screen {
        Some(screen) => screen.visibleFrame(),
        None => NSScreen::mainScreen(mtm).map_or(FALLBACK_FRAME, |s| s.visibleFrame()),
    }
}

fn screen_frame(mtm: MainThreadMarker, screen: Option<&NSScreen>) -> NSRect {
    match screen {
        Some(screen) => screen.frame(),
        None => NSScreen::mainScreen(mtm).map_or(FALLBACK_FRAME, |s| s.frame()),
    }
}

/// The screen with the menu bar, whose top-left is the origin of global
/// (Quartz) coordinates.
fn primary_frame(mtm: MainThreadMarker) -> NSRect {
    NSScreen::screens(mtm).firstObject().map_or(FALLBACK_FRAME, |s| s.frame())
}

/// The variable naming the off-screen display scripted runs open on.
pub(crate) const OFFSCREEN_VAR: &str = "SECANT_OFFSCREEN_DISPLAY";

/// `NSScreenNumber` (the CGDirectDisplayID) of `screen`.
fn display_id(screen: &NSScreen) -> Option<u32> {
    // SAFETY: deviceDescription is an NSDictionary; NSScreenNumber's value
    // is an NSNumber.
    unsafe {
        let description: Retained<AnyObject> = msg_send![screen, deviceDescription];
        let key = NSString::from_str("NSScreenNumber");
        let number: Option<Retained<AnyObject>> = msg_send![&*description, objectForKey: &*key];
        number.map(|n| {
            let id: u32 = msg_send![&*n, unsignedIntValue];
            id
        })
    }
}

/// Where a scripted run's windows go: the display `SECANT_OFFSCREEN_DISPLAY`
/// names. Without one a scripted run refuses, unless the script said
/// `onscreen(true)`, so that nobody's work is covered by windows they did
/// not open. A live run opens where the system puts it.
fn target_screen(mtm: MainThreadMarker, script: Option<&Script>) -> Result<Option<Retained<NSScreen>>, String> {
    let Some(script) = script else { return Ok(None) };
    let screens = NSScreen::screens(mtm);
    let ids: Vec<u32> = screens.iter().filter_map(|s| display_id(&s)).collect();
    match std::env::var(OFFSCREEN_VAR) {
        Ok(value) => {
            let wanted: u32 = value.trim().parse().map_err(|_| {
                format!("{OFFSCREEN_VAR}={value:?} is not a display number. Set it from tools/vdisplay/ensure.sh's \"display\" field.")
            })?;
            screens.iter().find(|s| display_id(s) == Some(wanted)).map(Some).ok_or_else(|| {
                format!(
                    "{OFFSCREEN_VAR}={wanted} names no connected display (these are: {ids:?}). The off-screen display \
                     may have stopped: run tools/vdisplay/ensure.sh and use the \"display\" it prints."
                )
            })
        }
        Err(_) if script.onscreen => Ok(None),
        Err(_) => Err(format!(
            "a scripted run opens its windows on an off-screen display, so they never cover anyone's work, \
             and {OFFSCREEN_VAR} is not set. Start one and point at it:\n\n  \
             export {OFFSCREEN_VAR}=$(tools/vdisplay/ensure.sh | sed 's/.*\"display\":\\([0-9]*\\).*/\\1/')\n\n\
             or render without windows (SECANT_SHELL=headless), or pass --onscreen (Script::onscreen) to use the real screen."
        )),
    }
}

define_class!(
    // SAFETY: NSWindow has no subclassing requirements; the override only
    // returns its argument. No Drop.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    struct PinnedWindow;

    impl PinnedWindow {
        /// Stay where we are put: AppKit otherwise drags a titled window
        /// back onto the main display.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain_frame(&self, frame: NSRect, _screen: Option<&NSScreen>) -> NSRect {
            frame
        }
    }
);

/// A window with `content` size on `screen` (a plain one where the system
/// likes, or one pinned to `screen` for a scripted run).
/// Whether `frame` lies wholly within `bounds` (both Cocoa rects).
fn inside(frame: NSRect, bounds: NSRect) -> bool {
    frame.origin.x >= bounds.origin.x
        && frame.origin.y >= bounds.origin.y
        && frame.origin.x + frame.size.width <= bounds.origin.x + bounds.size.width
        && frame.origin.y + frame.size.height <= bounds.origin.y + bounds.size.height
}

/// The gate every scripted run's windows pass, when they open and on every
/// tick after: each must be on the off-screen display and wholly inside it.
/// A window that is not (pushed out by a size or a position, or moved by
/// anything) ends the run, its windows taken off screen at once.
fn confined(app: &MacApp) -> Result<(), String> {
    let Some(script) = &app.script else { return Ok(()) };
    // Never the active app: that takes the person's keyboard focus, and
    // their window manager would move its windows to their workspace.
    let ns = NSApplication::sharedApplication(app.mtm);
    // An app macOS may never activate: an accessory app is handed
    // activation when the person quits the app in front of it.
    if ns.activationPolicy() != NSApplicationActivationPolicy::Prohibited {
        return Err(format!("a scripted run must be an app macOS never activates (policy {:?})", ns.activationPolicy()));
    }
    // SAFETY: NSRunningApplication's processIdentifier (pid_t).
    let frontmost = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| unsafe {
        let pid: i32 = msg_send![&*a, processIdentifier];
        pid
    });
    if ns.isActive() || frontmost == Some(std::process::id() as i32) {
        return Err(format!(
            "a scripted run became the active application; it must never take focus (active {}, frontmost pid {frontmost:?}, \
             ours {}, {:.2} s into the run)",
            ns.isActive(),
            std::process::id(),
            app.started.elapsed().as_secs_f64()
        ));
    }
    let Some(screen) = &app.screen else {
        return if script.onscreen { Ok(()) } else { Err("a scripted run has no off-screen display to keep its windows on".into()) };
    };
    let wanted = display_id(screen);
    // One that is away is on no display, and `show_window` has yet to put
    // it on one.
    for pane in app.panes.iter().filter(|p| !p.closed && (p.up || !p.pane.window.hidden)) {
        let on = pane.window.screen().and_then(|s| display_id(&s));
        let frame = pane.window.frame();
        if on != wanted || !inside(frame, screen.frame()) {
            return Err(format!(
                "window {:?} left the off-screen display {wanted:?} (on {on:?} at {frame:?}, the display is {:?}); \
                 the run stopped and took its windows off screen. Keep windows' sizes and positions within the display.",
                pane.pane.window.title,
                screen.frame()
            ));
        }
    }
    Ok(())
}

/// Above ordinary and floating windows and the menu bar (24), under menus
/// (101): `NSStatusWindowLevel`.
const PANEL_LEVEL: isize = 25;

/// Take every window of the run off screen, now.
fn hide_all(app: &MacApp) {
    for pane in &app.panes {
        pane.window.orderOut(None);
    }
}

fn make_window(mtm: MainThreadMarker, content: NSRect, style: NSWindowStyleMask, screen: Option<&NSScreen>, panel: bool) -> Retained<NSWindow> {
    match screen {
        None if panel => {
            let style = style | NSWindowStyleMask::NonactivatingPanel;
            // SAFETY: as below, on AppKit's subclass for panels.
            let window: Retained<NSPanel> = unsafe {
                msg_send![NSPanel::alloc(mtm), initWithContentRect: content, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
            };
            window.setFloatingPanel(true);
            // It is up while it has the keyboard, not while its app is the
            // active one: it never is.
            window.setHidesOnDeactivate(false);
            window.setBecomesKeyOnlyIfNeeded(false);
            window.setLevel(PANEL_LEVEL);
            window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            Retained::into_super(window)
        }
        // SAFETY: designated initialiser; the window is released explicitly.
        None => unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), content, style, NSBackingStoreType::Buffered, false)
        },
        Some(screen) => {
            // SAFETY: as above, on the subclass, with the screen the rect
            // is relative to.
            let window: Retained<PinnedWindow> = unsafe {
                msg_send![PinnedWindow::alloc(mtm), initWithContentRect: content, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false, screen: screen]
            };
            Retained::into_super(window)
        }
    }
}

/// Put the traffic lights at `(x, y)` points from the window's top-left
/// (`y` their centre line when `centred`).
fn place_traffic_lights(window: &NSWindow, at: Option<(f64, f64, bool)>) {
    let Some((x, y, centred)) = at else { return };
    let buttons: Vec<_> = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
        .into_iter()
        .filter_map(|b| window.standardWindowButton(b))
        .collect();
    let Some(first) = buttons.first() else { return };
    let spacing = match buttons.get(1) {
        Some(second) => second.frame().origin.x - first.frame().origin.x,
        None => 20.0,
    };
    let height = first.frame().size.height;
    let y = if centred { y - height / 2.0 } else { y };
    // The buttons live in the title bar view; grow its container so they
    // can sit lower than the system's 28 points.
    // SAFETY: walking AppKit's own view hierarchy.
    let (Some(titlebar), window_height) = (unsafe { first.superview() }, window.frame().size.height) else { return };
    // SAFETY: as above.
    if let Some(container) = unsafe { titlebar.superview() } {
        let wanted = (y * 2.0 + height).max(28.0);
        let mut frame = container.frame();
        frame.size.height = wanted;
        frame.origin.y = window_height - wanted;
        container.setFrame(frame);
    }
    let bar = titlebar.frame().size.height;
    for (i, button) in buttons.iter().enumerate() {
        let origin = NSPoint::new(x + spacing * i as f64, bar - y - height);
        button.setFrameOrigin(origin);
    }
}

/// Each traffic light's centre, in points from the window's top-left.
fn traffic_light_centres(window: &NSWindow) -> Vec<(f32, f32)> {
    let height = window.frame().size.height;
    [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
        .into_iter()
        .filter_map(|b| window.standardWindowButton(b))
        .map(|button| {
            let rect = button.convertRect_toView(button.bounds(), None);
            ((rect.origin.x + rect.size.width / 2.0) as f32, (height - rect.origin.y - rect.size.height / 2.0) as f32)
        })
        .collect()
}

fn open_window(
    mtm: MainThreadMarker,
    pane: &Pane,
    index: usize,
    scripted: bool,
    screen: Option<&NSScreen>,
) -> (Retained<NSWindow>, Retained<SecantView>, Option<Retained<NSVisualEffectView>>) {
    let spec = &pane.window;
    let mut style = NSWindowStyleMask::Titled;
    if !spec.panel {
        style |= NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    }
    if spec.resizable {
        style |= NSWindowStyleMask::Resizable;
    }
    if spec.titlebar == Titlebar::Transparent {
        style |= NSWindowStyleMask::FullSizeContentView;
    }
    let content = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(spec.size.0, spec.size.1));
    let window = make_window(mtm, content, style, screen, spec.panel);
    // SAFETY: the window is owned by the pane and closed before release.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(&spec.title));
    if spec.titlebar == Titlebar::Transparent {
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    }
    if spec.panel {
        // The system fades and scales windows in over a fifth of a second:
        // a panel is wanted now.
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        // Titled, for the system's corners and shadow, with none of the title.
        for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(button) = window.standardWindowButton(button) {
                button.setHidden(true);
            }
        }
    }
    if spec.homing {
        // The system would move it by its title bar, transparent or not,
        // with no thought of home.
        window.setMovable(false);
    }
    if let Some((w, h)) = spec.min_size {
        window.setContentMinSize(NSSize::new(w, h));
    }
    set_window_appearance(&window, spec.appearance);

    let view = SecantView::new(mtm, index, content);
    let mut effect = None;
    let translucency = match spec.translucency {
        Translucency::Glass if AnyClass::get(c"NSGlassEffectView").is_none() => {
            eprintln!("secant-shell: this macOS has no NSGlassEffectView; {:?} uses the system blur", spec.title);
            Translucency::SystemBlur
        }
        other => other,
    };
    match translucency {
        Translucency::None => {
            window.setBackgroundColor(Some(&rgb(pane.ui.theme().surface)));
            window.setContentView(Some(&view));
        }
        Translucency::SystemBlur => {
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), content);
            blur.setMaterial(NSVisualEffectMaterial(pane.material.code() as isize));
            blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            // Always active, so the window keeps its depth when it is not key.
            blur.setState(NSVisualEffectState::Active);
            blur.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
            window.setContentView(Some(&blur));
            blur.addSubview(&view);
            effect = Some(blur);
        }
        Translucency::Glass => {
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            let class = AnyClass::get(c"NSGlassEffectView").expect("checked above");
            // SAFETY: NSGlassEffectView is an NSView with a contentView
            // property (macOS 26+), checked for at run time.
            let glass: Retained<NSView> = unsafe {
                let glass: Retained<NSView> = msg_send![msg_send![class, alloc], initWithFrame: content];
                let _: () = msg_send![&*glass, setContentView: &*view];
                glass
            };
            glass.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
            window.setContentView(Some(&glass));
        }
    }

    // Place it.
    if spec.position.is_none() && screen.is_none() && !spec.homing {
        window.center();
    } else {
        place(&window, spec, visible_frame(mtm, screen));
    }
    if spec.hidden {
        // The system fades a window out as it goes, and one asked for again
        // before that is over would be faded out with it, for good.
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        // On the space the person is on, not the one it was last seen on.
        window.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace);
    }
    if spec.summoned() {
        // Out of sight until it is summoned: see `stand_by`.
    } else if scripted {
        // The script is the only input: the person's real pointer passing
        // over the window must not hover, press or leave anything.
        window.setIgnoresMouseEvents(true);
        // Never shown unless it fits the display it is on; `confined` then
        // ends the run.
        if screen.is_none_or(|screen| inside(window.frame(), screen.frame())) {
            window.orderFrontRegardless();
        }
    } else {
        window.makeKeyAndOrderFront(None);
    }
    window.makeFirstResponder(Some(&view));
    place_traffic_lights(&window, spec.traffic_lights);
    (window, view, effect)
}

/// Put a window where it asked to be on a screen's `visible` part, or a third
/// of the way down its middle.
fn place(window: &NSWindow, spec: &Window, visible: NSRect) {
    let mut frame = home_frame(window, spec, visible);
    if spec.away != (0.0, 0.0) {
        // Moved from there, but never off a screen smaller than the last.
        let within = |at: f64, from: f64, room: f64| at.min(from + room).max(from);
        frame.origin.x = within(frame.origin.x + spec.away.0, visible.origin.x, visible.size.width - frame.size.width);
        frame.origin.y = within(frame.origin.y - spec.away.1, visible.origin.y, visible.size.height - frame.size.height);
    }
    window.setFrame_display(frame, false);
}

/// Where a window goes on a screen's `visible` part if nobody moved it.
fn home_frame(window: &NSWindow, spec: &Window, visible: NSRect) -> NSRect {
    let mut frame = window.frame();
    let (x, y) = spec.position.unwrap_or((
        ((visible.size.width - frame.size.width) / 2.0).max(0.0),
        ((visible.size.height - frame.size.height) / 3.0).max(0.0),
    ));
    // On whole points, as AppKit puts it: home is where it can be.
    frame.origin = NSPoint::new((visible.origin.x + x).round(), (visible.origin.y + visible.size.height - y - frame.size.height).round());
    frame
}

/// A borderless window over the whole screen the run uses, drawing the stage.
fn open_stage(mtm: MainThreadMarker, index: usize, screen: Option<&NSScreen>) -> (Retained<NSWindow>, Retained<SecantView>) {
    let frame = screen_frame(mtm, screen);
    let window = make_window(mtm, NSRect::new(NSPoint::new(0.0, 0.0), frame.size), NSWindowStyleMask::Borderless, screen, false);
    // SAFETY: as above.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setIgnoresMouseEvents(true);
    let view = SecantView::new(mtm, index, NSRect::new(NSPoint::new(0.0, 0.0), frame.size));
    window.setContentView(Some(&view));
    window.setFrame_display(frame, true);
    window.orderFrontRegardless();
    (window, view)
}

fn attach_surface(pane: &mut MacPane) -> Result<(), String> {
    let bounds = pane.view.bounds().size;
    let scale = pane.window.backingScaleFactor();
    pane.scale = scale;
    let layer = pane.view.layer().ok_or("the view has no layer; it must want one (setWantsLayer)")?;
    layer.setContentsScale(scale);
    let ptr = Retained::as_ptr(&layer) as *mut c_void;
    let (w, h) = (((bounds.width * scale).round() as u32).max(1), ((bounds.height * scale).round() as u32).max(1));
    // SAFETY: the layer is the view's CAMetalLayer; the view outlives the
    // surface (the pane drops the surface first).
    pane.surface = Some(unsafe { Surface::from_core_animation_layer(ptr, w, h)? });
    Ok(())
}

// ---------------------------------------------------------------------------
// Accessibility

thread_local! {
    /// Each window's accessibility tree, by pane index; `None` for the
    /// stage. Kept outside `APP`: VoiceOver asks for the tree from inside
    /// AppKit calls, sometimes while `APP` is held (a script step, a
    /// resize), and it must get an answer then too.
    static ACCESS: RefCell<Vec<Option<MacAccess>>> = const { RefCell::new(Vec::new()) };
}

fn new_access(view: &Retained<SecantView>) -> MacAccess {
    let ptr = Retained::as_ptr(view) as *mut c_void;
    let waking = view.clone();
    // SAFETY: a live NSView on the main thread (the adapter retains it
    // weakly); the pane keeps it alive longer than the adapter, which is
    // dropped before the windows close.
    unsafe { MacAccess::new(ptr, true, move || wake_soon(&waking)) }
}

/// Run the view's `secantWake:` once the current AppKit call returns.
fn wake_soon(view: &SecantView) {
    let none: Option<&AnyObject> = None;
    // SAFETY: NSObject's delayed perform, targeting our own view.
    unsafe {
        let _: () = msg_send![view, performSelector: sel!(secantWake:), withObject: none, afterDelay: 0.0f64];
    }
}

/// How a pane lends its `Ui` to the adapter: not at all while `APP` is held,
/// and the adapter then shows a placeholder until the next frame.
fn lend_ui(index: usize) -> impl FnMut(&mut dyn FnMut(&Ui, f64)) {
    move |read| {
        with_pane(index, |pane, _| read(&pane.pane.ui, pane.scale));
    }
}

/// Run `f` on a pane's accessibility tree, if it has one.
fn with_access<R>(index: usize, f: impl FnOnce(&MacAccess) -> R) -> Option<R> {
    ACCESS.with(|cell| {
        let all = cell.try_borrow().ok()?;
        Some(f(all.get(index)?.as_ref()?))
    })
}

/// Before a frame: carry out the pane's queued requests.
fn access_requests(index: usize, ui: &mut Ui) {
    with_access(index, |access| access.apply_requests(ui));
}

/// After a frame: send the adapter what changed.
fn access_update(index: usize, ui: &Ui, scale: f64) {
    with_access(index, |access| access.update(ui, scale));
}

/// What follows frames, with no borrow of `APP` held: AppKit may call back
/// into the views from either.
fn after_frames() {
    end_stale_compositions();
    raise_access_events();
}

/// Forget compositions that ended without the input method's knowing, and
/// tell it, so its next keystroke starts afresh instead of continuing them
/// in whatever has focus now.
fn end_stale_compositions() {
    let ended: Vec<Retained<SecantView>> = with_app(|app| {
        let open = app.panes.iter().filter(|pane| !pane.closed);
        open.filter(|pane| pane.view.composition_ended(&pane.pane.ui)).map(|pane| pane.view.clone()).collect()
    })
    .unwrap_or_default();
    for view in ended {
        // Forgotten first: discarding may call back `unmarkText`.
        view.ivars().composing.borrow_mut().take();
        if let Some(context) = view.inputContext() {
            context.discardMarkedText();
        }
    }
}

/// Post the queued notifications. Call with no borrow of `APP` held:
/// VoiceOver may ask for the tree while they are posted.
fn raise_access_events() {
    ACCESS.with(|cell| {
        if let Ok(all) = cell.try_borrow() {
            all.iter().flatten().for_each(MacAccess::raise_events);
        }
    });
}

// ---------------------------------------------------------------------------
// The app delegate

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the signatures match NSApplicationDelegate's.
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _note: &NSNotification) {
            // A panel comes up without its app, so nothing but panels asks
            // for the front.
            let quiet = with_app(|app| app.script.is_some() || app.panes.iter().all(|p| p.pane.window.summoned())).unwrap_or(true);
            if !quiet {
                let app = NSApplication::sharedApplication(self.mtm());
                #[allow(deprecated)]
                app.activateIgnoringOtherApps(true);
            }
        }

        #[unsafe(method(applicationWillBecomeActive:))]
        fn will_become_active(&self, _note: &NSNotification) {
            // Still the app before this one.
            let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
            // SAFETY: NSRunningApplication's processIdentifier (pid_t).
            let other = front.filter(|front| unsafe {
                let pid: i32 = msg_send![&**front, processIdentifier];
                pid != std::process::id() as i32
            });
            if other.is_some() {
                with_app(|app| app.before = other);
            }
        }
    }

    // SAFETY: the signatures match NSWindowDelegate's.
    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, window: &NSWindow) -> Bool {
            let found = with_app(|app| app.panes.iter().position(|p| std::ptr::eq(Retained::as_ptr(&p.window), window) && p.pane.window.hidden));
            if let Some(index) = found.flatten() {
                hide_window(index);
                return Bool::NO;
            }
            Bool::YES
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, note: &NSNotification) {
            let closing = note.object();
            with_app(|app| {
                for pane in &mut app.panes {
                    if closing_is(&closing, &pane.window) {
                        pane.closed = true;
                        if let Clock::Link(link) = &pane.clock {
                            // SAFETY: CADisplayLink's invalidate; it retains the view.
                            unsafe { let _: () = msg_send![&**link, invalidate]; }
                        }
                        pane.surface = None;
                        if let Some(remote) = &pane.pane.window.remote {
                            remote.disconnect();
                        }
                        pane.pane.window.feeds.iter().for_each(crate::Feed::disconnect);
                    }
                }
            });
            retire_app();
            if over() {
                finish(self.mtm(), Ok(()));
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, note: &NSNotification) {
            key_changed(&note.object());
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, note: &NSNotification) {
            key_changed(&note.object());
            // A panel without the keyboard is in the way.
            let panel = with_app(|app| {
                let found = app.panes.iter().position(|p| closing_is(&note.object(), &p.window));
                found.filter(|&i| app.panes[i].pane.window.panel && !app.panes[i].scripted)
            });
            if let Some(index) = panel.flatten() {
                hide_panel(index);
            }
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, note: &NSNotification) {
            let resized = note.object();
            let found = with_app(|app| {
                app.panes.iter().find(|p| closing_is(&resized, &p.window)).map(|p| (p.window.clone(), p.pane.window.traffic_lights))
            })
            .flatten();
            if let Some((window, at)) = found {
                place_traffic_lights(&window, at);
            }
        }
    }

    impl Delegate {
        #[unsafe(method(secantScriptTick:))]
        fn script_tick(&self, _timer: Option<&AnyObject>) {
            script_tick(self.mtm());
        }

        #[unsafe(method(secantQuit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            // An app that is only here while such a window is up is gone, to
            // whoever quits it, when the window is: the rest of it stays.
            let up = with_app(|app| {
                let hidden = app.panes.iter().enumerate().filter(|(_, p)| p.pane.window.hidden && p.up && !p.closed);
                app.menu.is_some().then(|| hidden.map(|(index, _)| index).collect::<Vec<_>>())
            });
            match up.flatten() {
                Some(up) => up.into_iter().for_each(hide_window),
                None => finish(self.mtm(), Ok(())),
            }
        }
    }
);

fn closing_is(object: &Option<Retained<AnyObject>>, window: &Retained<NSWindow>) -> bool {
    object.as_deref().is_some_and(|o| std::ptr::eq(o as *const AnyObject, Retained::as_ptr(window).cast()))
}

/// Draw a window that got or lost the keyboard: `draw` tells its `Ui`.
fn key_changed(window: &Option<Retained<AnyObject>>) {
    with_app(|app| app.panes.iter_mut().filter(|pane| !pane.closed && closing_is(window, &pane.window)).for_each(start));
}

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Delegate> {
        let this = Delegate::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// What a [`secant::Waker`] calls from any thread: hops to the main thread
/// and restarts its pane's clock.
struct WakeIvars {
    index: usize,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop. Its only
    // ivar is an immutable index, so it may be used from any thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[ivars = WakeIvars]
    struct WakeTarget;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for WakeTarget {}

    impl WakeTarget {
        #[unsafe(method(secantWake:))]
        fn wake(&self, _sender: Option<&AnyObject>) {
            // Delivered on the main thread (see `wake_host`).
            with_pane(self.ivars().index, |pane, _| start(pane));
        }

        #[unsafe(method(secantRemote:))]
        fn remote(&self, _sender: Option<&AnyObject>) {
            // The same way.
            answer_remote(self.ivars().index);
        }
    }
);

/// The wake host for pane `index`: performs `secantWake:` on the main
/// thread in the common modes, so a wake lands during live resize too. Its
/// remote's comes the same way, with `secantRemote:`.
fn wake_host(index: usize, selector: Sel) -> impl Fn() + Send + Sync + 'static {
    let this = WakeTarget::alloc().set_ivars(WakeIvars { index });
    // SAFETY: NSObject's init.
    let target: Retained<WakeTarget> = unsafe { msg_send![super(this), init] };
    move || {
        // SAFETY: NSObject's main-thread perform; the target answers
        // both selectors with one object argument, and Foundation retains it
        // until the call runs.
        unsafe {
            let modes = NSArray::from_slice(&[NSRunLoopCommonModes]);
            let none: Option<&AnyObject> = None;
            let _: () = msg_send![
                &*target,
                performSelectorOnMainThread: selector,
                withObject: none,
                waitUntilDone: false,
                modes: &*modes
            ];
        }
    }
}

/// Stop the run loop with `result`. `-[NSApplication stop:]` takes effect
/// after the next event, so post one.
fn finish(mtm: MainThreadMarker, result: Result<(), String>) {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut()
            && let Some(app) = app.as_mut()
            && app.result.is_none()
        {
            app.result = Some(result);
        }
    });
    let app = NSApplication::sharedApplication(mtm);
    app.stop(None);
    let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags(0),
        0.0,
        0,
        None,
        0,
        0,
        0,
    );
    if let Some(event) = event {
        app.postEvent_atStart(&event, true);
    }
}

fn menu(mtm: MainThreadMarker, delegate: &Delegate) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let app_item = NSMenuItem::new(mtm);
    bar.addItem(&app_item);
    let app_menu = NSMenu::new(mtm);
    let item = |title: &str, action: Sel, key: &str| {
        // SAFETY: a plain menu item with an action selector.
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key))
        }
    };
    let quit = item("Quit", sel!(secantQuit:), "q");
    // SAFETY: the delegate answers secantQuit: and outlives the menu.
    unsafe { quit.setTarget(Some(delegate)) };
    app_menu.addItem(&item("Close Window", sel!(performClose:), "w"));
    app_menu.addItem(&item("Minimize", sel!(performMiniaturize:), "m"));
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    app_menu.addItem(&quit);
    app_item.setSubmenu(Some(&app_menu));
    bar
}

// ---------------------------------------------------------------------------
// Scripts

struct MacDriver<'a> {
    app: &'a mut MacApp,
}

impl MacDriver<'_> {
    fn apply(&mut self, window: usize, commands: Vec<Command>) {
        for command in commands {
            let pane = &mut self.app.panes[window];
            match command {
                Command::Appearance(mode) => {
                    set_window_appearance(&pane.window, mode);
                    pane.pane.window.appearance = mode;
                    let dark = match mode {
                        AppearanceMode::Dark => true,
                        AppearanceMode::Light => false,
                        AppearanceMode::System => effective_dark(&pane.view),
                    };
                    pane.dark = dark;
                    apply_appearance(&mut pane.pane.ui, &pane.pane.window, dark);
                }
                Command::Material(material) => {
                    if let Some(effect) = &pane.effect {
                        effect.setMaterial(NSVisualEffectMaterial(material.code() as isize));
                    }
                    pane.pane.material = material;
                }
                Command::Close => {
                    pane.closed = true;
                    pane.surface = None;
                    pane.window.orderOut(None);
                }
                Command::Show(_) | Command::Hide | Command::GoHome => self.app.summons.push((window, command)),
            }
        }
    }
}

impl Driver for MacDriver<'_> {
    fn count(&self) -> usize {
        self.app.panes.iter().filter(|p| !p.stage).count()
    }

    fn ui(&mut self, window: usize) -> &mut Ui {
        &mut self.app.panes[window].pane.ui
    }

    fn host(&mut self, window: usize, f: &dyn Fn(&mut Host)) {
        let mut commands = Vec::new();
        let pane = &mut self.app.panes[window];
        let mut host = Host { ui: &mut pane.pane.ui, index: window, dark: pane.dark, material: pane.pane.material, commands: &mut commands };
        f(&mut host);
        self.apply(window, commands);
    }

    fn key(&mut self, window: usize, press: KeyPress) {
        let pane = &mut self.app.panes[window];
        let (_, commands) = route_key(&mut pane.pane.ui, &pane.pane.window, window, pane.dark, pane.pane.material, press);
        self.apply(window, commands);
    }

    fn solo(&mut self, window: usize) {
        for (i, pane) in self.app.panes.iter().enumerate() {
            if pane.stage || pane.closed {
                continue;
            }
            if i == window {
                pane.window.orderFrontRegardless();
            } else {
                pane.window.orderOut(None);
            }
        }
    }

    fn place(&mut self, window: usize, x: f64, y: f64) {
        let visible = visible_frame(self.app.mtm, self.app.screen.as_deref());
        let pane = &self.app.panes[window];
        let mut frame = pane.window.frame();
        frame.origin.x = visible.origin.x + x.clamp(0.0, 1.0) * (visible.size.width - frame.size.width).max(0.0);
        frame.origin.y = visible.origin.y + (1.0 - y.clamp(0.0, 1.0)) * (visible.size.height - frame.size.height).max(0.0);
        pane.window.setFrame_display(frame, true);
        pane.window.orderFrontRegardless();
    }

    fn moves_window(&mut self, window: usize, x: f32, y: f32) -> bool {
        let pane = &self.app.panes[window];
        crate::script::moves_window(&pane.pane.ui, pane.pane.window.titlebar, secant::Button::Primary, x, y)
    }

    fn resize(&mut self, window: usize, width: f64, height: f64) {
        let pane = &self.app.panes[window];
        self.app.resizes.push((pane.window.clone(), NSSize::new(width.max(1.0), height.max(1.0))));
    }

    fn logical_size(&self, window: usize) -> (f32, f32) {
        let size = self.app.panes[window].view.bounds().size;
        (size.width as f32, size.height as f32)
    }

    fn native_pointer(&mut self, window: usize, kind: NativePointer, x: f32, y: f32) -> bool {
        if !self.app.script.as_ref().is_some_and(|s| s.live) {
            return false;
        }
        let pane = &self.app.panes[window];
        let at = pane.view.convertPoint_toView(NSPoint::new(x as f64, y as f64), None);
        let kind = match kind {
            NativePointer::Down => NSEventType::LeftMouseDown,
            NativePointer::Drag => NSEventType::LeftMouseDragged,
            NativePointer::Up => NSEventType::LeftMouseUp,
        };
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            at,
            NSEventModifierFlags(0),
            uptime(),
            pane.window.windowNumber(),
            None,
            0,
            1,
            1.0,
        );
        let Some(event) = event else { return false };
        // Straight to the view, as AppKit hands it a real one: through the
        // application or the window, a press on an inactive app's window
        // activates the app, taking the person's keyboard focus (and their
        // window manager moves it to their workspace).
        let kind = match event.r#type() {
            NSEventType::LeftMouseDown => NativePointer::Down,
            NSEventType::LeftMouseUp => NativePointer::Up,
            _ => NativePointer::Drag,
        };
        self.app.native.push((pane.view.clone(), kind, event));
        true
    }

    fn grab(&mut self, window: usize, margin: Option<f64>) -> Result<Image, String> {
        let pane = &self.app.panes[window];
        match margin {
            Some(margin) => capture::composite(pane.window.frame(), margin, self.app.mtm),
            None => capture::window(pane.window.windowNumber() as u32, pane.window.frame(), self.app.mtm),
        }
        .ok_or_else(|| {
            format!(
                "window {window} could not be captured: CGWindowListCreateImage is missing or refused. \
                 On this macOS, run headless (SECANT_SHELL=headless) for offscreen captures."
            )
        })
    }
}

/// How long a live run's windows may go without showing a single frame
/// before the run stops: the display they are on is not taking frames
/// (no clock ticks, or no drawables), and every measure the run took would
/// read zero.
const NO_FRAMES: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether a run `elapsed` in has windows (the frames each `presented`) on
/// a display taking no frames.
fn stalled(live: bool, elapsed: std::time::Duration, mut presented: impl Iterator<Item = u64>) -> bool {
    live && elapsed > NO_FRAMES && presented.all(|n| n == 0)
}

/// The session dictionary's CGSSessionScreenIsLocked.
pub(crate) fn screen_locked() -> bool {
    use objc2_foundation::{NSDictionary, NSNumber, NSString};
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *mut c_void;
    }
    // SAFETY: a +1 CFDictionary or null; CFDictionary bridges to
    // NSDictionary, and the Retained releases it.
    let Some(session) = (unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary().cast::<NSDictionary<NSString, AnyObject>>()) }) else {
        return false;
    };
    session
        .objectForKey(&NSString::from_str("CGSSessionScreenIsLocked"))
        .and_then(|v| v.downcast::<NSNumber>().ok())
        .is_some_and(|n| n.boolValue())
}

fn stalled_display(ticks: u64) -> String {
    stalled_message(ticks, screen_locked())
}

fn stalled_message(ticks: u64, locked: bool) -> String {
    if locked {
        return format!("a live run's windows showed no frame in {NO_FRAMES:?}: {}", crate::SCREEN_LOCKED);
    }
    let on = std::env::var(OFFSCREEN_VAR).map_or_else(|_| "the window's display".to_string(), |id| format!("display {id} ({OFFSCREEN_VAR})"));
    let why = if ticks == 0 { "its clock never ticked".to_string() } else { format!("its clock ticked {ticks} times but no drawable came: the window reads as occluded there, or the display takes none") };
    format!(
        "a live run's windows showed no frame in {NO_FRAMES:?} ({why}): {on} is not taking frames, so nothing \
         would be measured. A stale off-screen display does this: restart it (tools/vdisplay/stop.sh, then \
         ensure.sh) and use the \"display\" ensure.sh prints."
    )
}

fn script_tick(mtm: MainThreadMarker) {
    let (live, count) = with_app(|app| (app.script.as_ref().is_some_and(|s| s.live), app.panes.len())).unwrap_or_default();
    let finished = with_app(|app| {
        if let Err(problem) = confined(app) {
            hide_all(app);
            return Some(Err(problem));
        }
        let live = app.script.as_ref().is_some_and(|s| s.live);
        for pane in app.panes.iter_mut().filter(|p| !p.closed) {
            if live && !matches!(pane.clock, Clock::None) {
                // Its own clock draws it, started by what happens to it as
                // in an app; the script only acts.
                continue;
            }
            if pane.pane.window.hidden && !pane.up {
                continue;
            }
            draw(pane, 1.0 / 60.0, None, None);
            sync_cursor(pane);
        }
        let open = || app.panes.iter().filter(|p| !p.closed);
        if stalled(live, app.started.elapsed(), open().map(|p| p.presented)) {
            let ticks = open().map(|p| p.ticks).sum();
            hide_all(app);
            return Some(Err(stalled_display(ticks)));
        }
        let mut runner = app.runner.take()?;
        let timeout = app.script.as_ref().map_or(std::time::Duration::from_secs(20), |s| s.timeout);
        let result = runner.tick(&mut MacDriver { app });
        let frames = runner.outcome.frames;
        app.runner = Some(runner);
        match result {
            Ok(true) => Some(Ok(())),
            Ok(false) if app.started.elapsed() > timeout => Some(Err(format!(
                "the script did not finish within {timeout:?} ({frames} frames). Shorten it, or raise `Script::timeout`."
            ))),
            Ok(false) => None,
            Err(problem) => Some(Err(problem)),
        }
    })
    .flatten();
    for (view, kind, event) in with_app(|app| std::mem::take(&mut app.native)).unwrap_or_default() {
        match kind {
            NativePointer::Down => view.pointer(&event, Pointer::Down) && take_hold(view.ivars().index.get(), &event),
            NativePointer::Drag => move_window(view.ivars().index.get(), &event) || view.pointer(&event, Pointer::Move),
            NativePointer::Up => {
                let index = view.ivars().index.get();
                move_window(index, &event);
                let_go(index);
                view.pointer(&event, Pointer::Up)
            }
        };
    }
    for (window, size) in with_app(|app| std::mem::take(&mut app.resizes)).unwrap_or_default() {
        window.setContentSize(size);
    }
    for (index, command) in with_app(|app| std::mem::take(&mut app.summons)).unwrap_or_default() {
        apply_commands(index, vec![command]);
    }
    if !live {
        // A live window's own clock sees to it.
        (0..count).for_each(warmed);
    }
    after_frames();
    if let Some(result) = finished {
        finish(mtm, result);
    }
}

// ---------------------------------------------------------------------------
// The backend

impl Backend for MacBackend {
    fn name(&self) -> &'static str {
        "appkit"
    }

    fn run(&mut self, shell: Shell) -> Result<Outcome, String> {
        let mtm = MainThreadMarker::new().ok_or(
            "secant-shell must run on the main thread: AppKit only works there. In a test, set `harness = false` \
             for that test target so `main` runs on the main thread.",
        )?;
        if APP.with(|app| app.borrow().is_some()) {
            return Err("secant-shell is already running in this process; one `run` at a time.".into());
        }
        let Shell { panes, script } = shell;
        let scripted = script.is_some();
        // A live script runs the windows on their own clocks, as an app.
        let live = script.as_ref().is_some_and(|s| s.live);
        if live && std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
            return Err("a live script runs real windows on the window system's clock; it runs only with SECANT_LIVE=1, \
                        and only on the off-screen display."
                .into());
        }
        let screen = target_screen(mtm, script.as_ref())?;
        // Nothing but panels: no Dock icon, and no menu, whose keys (quit,
        // close, minimize) would work in a panel that shows none of them.
        // One that is `Window::hidden` brings both with it (`present_app`).
        let summoned = panes.iter().all(|pane| pane.window.summoned());
        let some_hidden = panes.iter().any(|pane| pane.window.hidden);
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(if scripted {
            // A scripted run stays out of the Dock and can never be the
            // active app: not even when the person quits the app in front
            // and macOS hands activation to the next one (an accessory app
            // takes it). Its input goes to its views directly, never by
            // way of a key window.
            NSApplicationActivationPolicy::Prohibited
        } else if summoned {
            NSApplicationActivationPolicy::Accessory
        } else {
            NSApplicationActivationPolicy::Regular
        });
        let delegate = Delegate::new(mtm);
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        if !summoned {
            app.setMainMenu(Some(&menu(mtm, &delegate)));
        }

        let mut mac_panes = Vec::new();
        // The stage first, so the app's windows open above it.
        let stage = script.as_ref().is_some_and(|s| s.stage);
        let count = panes.len();
        let mut stage_pane = None;
        if stage {
            let spec = panes[0].ui.theme().spec;
            let (window, view) = open_stage(mtm, count, screen.as_deref());
            stage_pane = Some(MacPane {
                surface: None,
                pane: Pane { window: Window::new("stage"), ui: Ui::new(spec, stage::view), material: SystemMaterial::default() },
                window,
                view,
                effect: None,
                dark: true,
                scale: 2.0,
                last: None,
                ticks: 0,
                presented: 0,
                cursor: None,
                clock: Clock::None,
                running: false,
                idle: 0,
                poked: false,
                closed: false,
                stage: true,
                log: None,
                shown: false,
                hud: None,
                sample_pointer: false,
                held: None,
                bench: None,
                scripted,
                up: true,
                warming: false,
                unseen: false,
                hand: None,
            });
        }
        for (index, pane) in panes.into_iter().enumerate() {
            let (window, view, effect) = open_window(mtm, &pane, index, scripted, screen.as_deref());
            window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            mac_panes.push(MacPane {
                up: !pane.window.summoned(),
                warming: false,
                unseen: false,
                hand: None,
                surface: None,
                pane,
                window,
                view,
                effect,
                dark: false,
                scale: 2.0,
                last: None,
                ticks: 0,
                presented: 0,
                cursor: None,
                clock: Clock::None,
                running: false,
                idle: 0,
                poked: false,
                closed: false,
                stage: false,
                log: None,
                shown: false,
                hud: None,
                sample_pointer: false,
                held: None,
                bench: None,
                scripted,
            });
        }
        mac_panes.extend(stage_pane);
        for (index, pane) in mac_panes.iter_mut().enumerate() {
            attach_surface(pane)?;
            if !pane.stage {
                pane.dark = match pane.pane.window.appearance {
                    AppearanceMode::Dark => true,
                    AppearanceMode::Light => false,
                    AppearanceMode::System => effective_dark(&pane.view),
                };
                apply_appearance(&mut pane.pane.ui, &pane.pane.window, pane.dark);
                pane.pane.ui.set_clipboard(Pasteboard);
                pane.pane.ui.set_wake_host(wake_host(index, sel!(secantWake:)));
                if let Some(remote) = &pane.pane.window.remote {
                    remote.connect(wake_host(index, sel!(secantRemote:)));
                }
                for feed in &pane.pane.window.feeds {
                    feed.connect(wake_host(index, sel!(secantWake:)));
                }
                let waker = pane.pane.ui.waker();
                pane.pane.ui.set_speller(super::spelling::Spelling::new(waker));
                if !scripted || live {
                    apply_pacing(pane, crate::bench::choice(AnyClass::get(c"CAMetalDisplayLink").is_some()));
                }
                if live {
                    pane.log = Some(FrameLog::new(FrameLog::wanted(), &pane.pane.window.title));
                } else if !scripted && (FrameLog::wanted() || crate::hud::wanted()) {
                    pane.log = Some(FrameLog::rolling(FrameLog::wanted(), &pane.pane.window.title));
                }
                // A live run shows it when asked (on the off-screen display).
                if !scripted || live {
                    pane.hud = crate::hud::wanted().then(crate::hud::Hud::new);
                }
                if !scripted {
                    pane.sample_pointer = std::env::var("SECANT_POINTER_SAMPLE").as_deref() != Ok("0");
                }
                // The benchmark measures the first window, with the HUD on
                // (in a live run too, on the off-screen display).
                if (!scripted || live) && index == 0 && crate::bench::wanted() {
                    let configs = crate::bench::chosen();
                    let first = configs[0];
                    pane.bench = Some(Bench { configs, at: 0, began: Instant::now(), origin: Instant::now(), measuring: false, background: None });
                    pane.hud = Some(crate::hud::Hud::new());
                    pane.log = Some(FrameLog::new(false, &pane.pane.window.title));
                    apply_bench(pane, first);
                }
            }
        }
        // The stage is scenery, not part of the app: no tree.
        let access: Vec<Option<MacAccess>> =
            mac_panes.iter().map(|pane| (!pane.stage).then(|| new_access(&pane.view))).collect();
        ACCESS.with(|cell| *cell.borrow_mut() = access);
        let runner = script.as_ref().map(Runner::new);
        APP.with(|cell| {
            *cell.borrow_mut() = Some(MacApp {
                panes: mac_panes,
                runner,
                script,
                started: Instant::now(),
                result: None,
                timer: None,
                screen,
                native: Vec::new(),
                resizes: Vec::new(),
                summons: Vec::new(),
                guides: None,
                menu: (summoned && some_hidden).then(|| menu(mtm, &delegate)),
                before: None,
                mtm,
            })
        });
        if let Some(Err(problem)) = with_app(|app| confined(app).inspect_err(|_| hide_all(app))) {
            with_app(|app| app.panes.iter().for_each(|p| p.window.close()));
            APP.with(|app| app.borrow_mut().take());
            return Err(problem);
        }
        for index in 0..count {
            if with_pane(index, |pane, _| pane.pane.window.panel) == Some(true) {
                stand_by(index);
            }
        }
        if scripted {
            let timer = repeating_timer(&delegate, sel!(secantScriptTick:));
            with_app(|app| app.timer = Some(timer));
        }
        if !scripted || live {
            for index in 0..count {
                with_pane(index, |pane, _| {
                    // Out of sight and on no screen, it has no frame to draw.
                    if pane.pane.window.hidden {
                        return;
                    }
                    pane.warming = !pane.up;
                    draw(pane, 0.0, None, None);
                    start(pane);
                });
            }
            after_frames();
        }

        app.run();

        // Tear down: surfaces before views, then the windows.
        let state = APP.with(|cell| cell.borrow_mut().take()).ok_or("the shell's state vanished")?;
        if let Some(timer) = &state.timer {
            timer.invalidate();
        }
        let MacApp { panes, runner, result, .. } = state;
        let reports: Vec<Option<crate::FrameReport>> =
            panes.iter().filter(|p| !p.stage).map(|p| p.log.as_ref().map(FrameLog::report)).collect();
        let lights = panes.iter().filter(|p| !p.stage).map(|p| traffic_light_centres(&p.window)).find(|l| !l.is_empty()).unwrap_or_default();
        ACCESS.with(|cell| cell.borrow_mut().clear());
        for mut pane in panes {
            if let Clock::Link(link) = &pane.clock {
                // SAFETY: CADisplayLink's invalidate.
                unsafe {
                    let _: () = msg_send![&**link, invalidate];
                }
            }
            for d in pane.pane.ui.diagnostics() {
                eprintln!("shell: diagnostic in {:?}: {d}", pane.pane.window.title);
            }
            pane.surface = None;
            pane.window.setDelegate(None);
            pane.window.orderOut(None);
            pane.window.close();
        }
        app.setDelegate(None);
        result.unwrap_or(Ok(()))?;
        let mut outcome = runner.map(|r| r.outcome).unwrap_or_default();
        outcome.backend = "appkit";
        outcome.frames_report = reports.into_iter().next().flatten();
        outcome.traffic_lights = lights;
        Ok(outcome)
    }
}

/// `NSPasteboard`, for Secant's copy and paste.
struct Pasteboard;

impl Clipboard for Pasteboard {
    fn read(&mut self) -> Option<String> {
        let board = NSPasteboard::generalPasteboard();
        // SAFETY: NSPasteboardTypeString is an AppKit constant.
        board.stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string())
    }

    fn write(&mut self, text: String) {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        // SAFETY: as above.
        board.setString_forType(&NSString::from_str(&text), unsafe { NSPasteboardTypeString });
    }
}

// ---------------------------------------------------------------------------
// Capture

mod capture {
    use super::*;

    type WindowListCreateImage = unsafe extern "C" fn(NSRect, u32, u32, u32) -> *mut c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageGetWidth(image: *mut c_void) -> usize;
        fn CGImageGetHeight(image: *mut c_void) -> usize;
        fn CGImageRelease(image: *mut c_void);
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGColorSpaceRelease(space: *mut c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits: usize,
            row: usize,
            space: *mut c_void,
            info: u32,
        ) -> *mut c_void;
        fn CGContextDrawImage(context: *mut c_void, rect: NSRect, image: *mut c_void);
        fn CGContextRelease(context: *mut c_void);
    }

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }

    /// The SDK marks `CGWindowListCreateImage` unavailable in favor of
    /// ScreenCaptureKit, but it still captures this process's own windows
    /// without screen-recording permission, so look it up at run time.
    fn create_image() -> Option<WindowListCreateImage> {
        const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
        let name: &CStr = c"CGWindowListCreateImage";
        // SAFETY: dlsym with a NUL-terminated name.
        let symbol = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
        // SAFETY: the symbol, when present, has this signature.
        (!symbol.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, WindowListCreateImage>(symbol) })
    }

    /// What is on screen around `frame` (Cocoa coordinates), `margin`
    /// points out: the window, the system's blur of what is behind it, and
    /// whatever of ours lies underneath (the stage).
    pub(super) fn composite(frame: NSRect, margin: f64, mtm: MainThreadMarker) -> Option<Image> {
        let primary = primary_frame(mtm).size.height;
        let bounds = NSRect::new(
            NSPoint::new(frame.origin.x - margin, primary - (frame.origin.y + frame.size.height) - margin),
            NSSize::new(frame.size.width + 2.0 * margin, frame.size.height + 2.0 * margin),
        );
        // 1: kCGWindowListOptionOnScreenOnly; 0: kCGNullWindowID; 0: default image.
        grab(bounds, 1, 0, 0)
    }

    /// The window alone, transparent where it is translucent. The bounds
    /// are the window's own frame: the null rectangle lets the window
    /// server pick them, and it has returned sizes a few pixels off.
    pub(super) fn window(number: u32, frame: NSRect, mtm: MainThreadMarker) -> Option<Image> {
        let primary = primary_frame(mtm).size.height;
        let bounds = NSRect::new(NSPoint::new(frame.origin.x, primary - (frame.origin.y + frame.size.height)), frame.size);
        // 8: kCGWindowListOptionIncludingWindow; 1: kCGWindowImageBoundsIgnoreFraming.
        grab(bounds, 8, number, 1)
    }

    fn grab(bounds: NSRect, option: u32, window: u32, image_option: u32) -> Option<Image> {
        let create = create_image()?;
        // SAFETY: CoreGraphics calls on an image we own and release.
        unsafe {
            let image = create(bounds, option, window, image_option);
            if image.is_null() {
                return None;
            }
            let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
            let mut rgba = vec![0u8; width * height * 4];
            let space = CGColorSpaceCreateDeviceRGB();
            // kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big: RGBA bytes.
            let info = 1 | (4 << 12);
            let context = CGBitmapContextCreate(rgba.as_mut_ptr().cast(), width, height, 8, width * 4, space, info);
            if !context.is_null() {
                let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width as f64, height as f64));
                CGContextDrawImage(context, rect, image);
                CGContextRelease(context);
            }
            CGColorSpaceRelease(space);
            CGImageRelease(image);
            if context.is_null() {
                return None;
            }
            for pixel in rgba.chunks_exact_mut(4) {
                let a = pixel[3] as f32 / 255.0;
                if a > 0.0 && a < 1.0 {
                    for c in &mut pixel[..3] {
                        *c = (*c as f32 / a).round().min(255.0) as u8;
                    }
                }
            }
            Some(Image { width: width as u32, height: height as u32, rgba })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A live run stops once its windows have gone two seconds without
    /// showing a frame, and not before, nor once any window showed one, nor
    /// when the script drives the frames.
    #[test]
    fn a_live_run_on_a_display_with_no_frames_stops() {
        use std::time::Duration;
        let s = |ms| Duration::from_millis(ms);
        assert!(stalled(true, s(2001), [0, 0].into_iter()));
        assert!(!stalled(true, s(1999), [0, 0].into_iter()), "too soon");
        assert!(!stalled(true, s(5000), [0, 3].into_iter()), "one window showed frames");
        assert!(!stalled(false, s(5000), [0].into_iter()), "a scripted clock");
        assert!(stalled_message(0, false).contains("ensure.sh"), "says how to fix it");
        assert!(stalled_message(0, false).contains("never ticked") && stalled_message(5, false).contains("no drawable"), "says which");
        assert!(stalled_message(5, true).contains(crate::SCREEN_LOCKED), "a locked screen, said as such");
    }

    #[test]
    fn a_window_reaching_past_the_display_is_outside_it() {
        let display = NSRect::new(NSPoint::new(2056.0, -1117.0), NSSize::new(1728.0, 1117.0));
        let at = |x: f64, y: f64, w: f64, h: f64| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        assert!(inside(at(2096.0, -1000.0, 1000.0, 700.0), display));
        assert!(inside(display, display));
        assert!(!inside(at(2000.0, -1000.0, 1000.0, 700.0), display), "past the left edge");
        assert!(!inside(at(3200.0, -1000.0, 700.0, 700.0), display), "past the right edge");
        assert!(!inside(at(2096.0, -500.0, 500.0, 700.0), display), "past the top");
        assert!(!inside(at(2096.0, -1200.0, 500.0, 300.0), display), "past the bottom");
    }

    /// Every window comes from `make_window`, which puts a scripted run's on
    /// the off-screen display; the run checks them with `confined` before
    /// it starts and on every script tick; and a scripted press never hands
    /// the window to AppKit's window drag. A new way to open or move a
    /// window has to come through here.
    /// Every handler of the person's input (pointer, scroll, keys; a live
    /// resize's steps) stamps the frame log, so input-to-screen covers real
    /// input, not only a script's drag: a new handler has to as well.
    #[test]
    fn every_input_handler_stamps_the_frame_log() {
        let source = include_str!("macos.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let handlers = [
            "mouseMoved:", "mouseDragged:", "mouseExited:", "mouseUp:", "mouseDown:", "rightMouseDown:", "rightMouseUp:",
            "otherMouseDown:", "otherMouseUp:", "rightMouseDragged:", "otherMouseDragged:", "scrollWheel:", "keyDown:", "keyUp:",
        ];
        for handler in handlers {
            let at = code.find(&format!("#[unsafe(method({handler}))]")).unwrap_or_else(|| panic!("{handler} handled"));
            let body = &code[at..];
            let body = &body[..body[1..].find("#[unsafe(method").map_or(body.len(), |end| end + 1)];
            assert!(
                body.contains("note_input(") || body.contains("self.pointer(event"),
                "{handler} does not stamp the frame log"
            );
        }
        let pointer = &code[code.find("fn pointer(&self").unwrap()..];
        assert!(pointer[..pointer.find("\n    }\n").unwrap()].contains("note_input(pane, stamp)"), "pointer events stamp the log");
        let methods = code.matches("#[unsafe(method(").filter(|_| true).count();
        assert!(methods > handlers.len());
        let resize = &code[code.find("fn sync_size(").unwrap()..];
        assert!(resize[..resize.find("\n}\n").unwrap()].contains("note_input("), "a live resize's steps stamp the log");
        let note = &code[code.find("fn note_input(").unwrap()..];
        assert!(note[..note.find("\n}\n").unwrap()].contains("log.event(at, uptime())"));
    }

    /// AppKit throws when an exit event is asked for its clicks.
    #[test]
    fn a_pointer_that_leaves_is_not_asked_for_its_clicks() {
        // SAFETY: a plain event, of no window, tracking area or user data.
        let left = unsafe {
            NSEvent::enterExitEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_trackingNumber_userData(
                NSEventType::MouseExited,
                NSPoint::new(1.0, 2.0),
                NSEventModifierFlags(0),
                0.0,
                0,
                None,
                0,
                0,
                std::ptr::null_mut(),
            )
        }
        .expect("an exit event");
        assert_eq!(pressed(&left, Pointer::Leave), (secant::Button::Primary, 1));
    }

    #[test]
    fn every_window_passes_the_off_screen_gate() {
        let source = include_str!("macos.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("initWithContentRect").count(), 3, "windows are made only in make_window");
        assert!(code.contains("None if panel =>"), "a scripted panel is a pinned window like any other");
        assert_eq!(code.matches("= make_window(mtm,").count(), 3, "open_window and open_stage, given the run's screen, and the guides");
        assert!(code.contains("NSWindowStyleMask::Borderless, scripted.then_some(&*screen), false)"), "a scripted run's guides are on its screen");
        let hand = &code[code.find("fn screen_at(").unwrap()..];
        assert!(hand[..hand.find("\n}\n").unwrap()].contains("return app.screen.clone()"), "a scripted window is moved on the run's screen only");
        assert_eq!(code.matches("confined(app)").count(), 2, "checked before the run starts and on every script tick");
        assert!(code.contains("if drag && !scripted"), "a scripted press never moves the window");
        assert!(!code.contains("CGEventPost"), "synthetic input goes to this app's own queue, never the system's");
        assert!(!code.contains("CGWarpMouseCursorPosition"), "the person's pointer is never moved");
    }
}
