//! What the view does with fingers, a pencil, a pointer and keys.
//!
//! A finger reaches Secant in one of the [`Way`]s: through the gesture
//! recognizer ([`TouchGesture`](crate::gestures::TouchGesture)), which makes
//! Secant's gestures and UIKit's exclude each other, or by a view's own
//! touch methods. A pointer (a mouse or trackpad on iPad) is not a finger:
//! it hovers, has buttons, and scrolls without touching.

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, Message, sel};
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSSet};
use objc2_quartz_core::CACurrentMediaTime;
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIEvent, UIEventButtonMask, UIFontMetrics, UIGestureRecognizer, UIGestureRecognizerState, UIHoverGestureRecognizer, UIKeyModifierFlags,
    UIPanGestureRecognizer, UIPointerInteraction, UIPress, UIScrollTypeMask, UIScrollView, UIScrollViewContentInsetAdjustmentBehavior,
    UITouch, UITouchType, UIView,
};
use secant::prelude::*;
use secant::{Button, Cursor, TouchClaim};

use crate::fingers::{Way, in_order};
use crate::gestures::{Arbiter, TouchGesture};
use crate::glide::Glide;
use crate::places;
use crate::view::SecantView;

/// Points UIKit scrolls for one line of a wheel, as the core counts lines.
const LINE: f64 = 32.0;

/// The recognizers and interactions on the view.
pub(crate) struct Hands {
    pub touch: Retained<TouchGesture>,
    pointer: Retained<UIPointerInteraction>,
    /// A tap on the status bar goes to the one scroll view on screen that
    /// asks for it. This one, which has no height, stands in for the core's.
    top: Retained<UIScrollView>,
    /// UIKit holds its delegates weakly.
    _arbiter: Retained<Arbiter>,
}

/// What Secant had of the fingers just before an event took some away.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Had {
    pub claim: TouchClaim,
    /// Every finger was the host's too.
    pub shared: bool,
}

impl Hands {
    pub fn new(view: &SecantView) -> Hands {
        let mtm = view.mtm();
        let arbiter = Arbiter::new(view, mtm);
        let touch = TouchGesture::new(view, mtm);
        touch.setDelegate(Some(ProtocolObject::from_ref(&*arbiter)));
        // Shared fingers go to the host's view at once, not after a guess.
        touch.setDelaysTouchesBegan(false);
        touch.setDelaysTouchesEnded(false);
        touch.setCancelsTouchesInView(true);
        view.addGestureRecognizer(&touch);

        for kind in [UIScrollTypeMask::Continuous, UIScrollTypeMask::Discrete] {
            let action = if kind == UIScrollTypeMask::Continuous { sel!(secantScroll:) } else { sel!(secantWheel:) };
            // SAFETY: the selectors are the view's and take the recognizer;
            // the target is held weakly.
            let pan = unsafe { UIPanGestureRecognizer::initWithTarget_action(UIPanGestureRecognizer::alloc(mtm), Some(view), Some(action)) };
            pan.setAllowedScrollTypesMask(kind);
            // Scrolls only: fingers are the recognizer's above.
            pan.setAllowedTouchTypes(&NSArray::new());
            pan.setDelegate(Some(ProtocolObject::from_ref(&*arbiter)));
            view.addGestureRecognizer(&pan);
        }
        // SAFETY: as above.
        let hover = unsafe { UIHoverGestureRecognizer::initWithTarget_action(UIHoverGestureRecognizer::alloc(mtm), Some(view), Some(sel!(secantHover:))) };
        hover.setDelegate(Some(ProtocolObject::from_ref(&*arbiter)));
        view.addGestureRecognizer(&hover);
        let pointer = UIPointerInteraction::initWithDelegate(UIPointerInteraction::alloc(mtm), Some(ProtocolObject::from_ref(&*arbiter)));
        view.addInteraction(ProtocolObject::from_ref(&*pointer));

        let top = UIScrollView::new(mtm);
        top.setAccessibilityElementsHidden(true, mtm);
        top.setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
        top.setScrollsToTop(false);
        for edge in [top.topEdgeEffect(), top.leftEdgeEffect(), top.bottomEdgeEffect(), top.rightEdgeEffect()] {
            edge.setHidden(true);
        }
        view.insertSubview_atIndex(&top, 0);
        // SAFETY: held weakly, and kept below.
        unsafe { top.setDelegate(Some(ProtocolObject::from_ref(&*arbiter))) };
        Hands { touch, pointer, top, _arbiter: arbiter }
    }

    /// Stand for the status bar across the top of the view: scrolled a
    /// little, or UIKit has nothing to ask about.
    pub fn lay_out(&self, width: f64) {
        self.top.setFrame(CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width, height: 0.0 } });
        self.top.setContentSize(CGSize { width, height: 2.0 });
        self.top.setContentOffset(CGPoint { x: 0.0, y: 2.0 });
    }

    /// Whether the core would take a tap on the status bar.
    pub fn takes_top(&self, takes: bool) {
        if self.top.scrollsToTop() != takes {
            self.top.setScrollsToTop(takes);
        }
    }
}

fn modifiers(flags: UIKeyModifierFlags) -> Modifiers {
    Modifiers {
        shift: flags.contains(UIKeyModifierFlags::Shift),
        ctrl: flags.contains(UIKeyModifierFlags::Control),
        alt: flags.contains(UIKeyModifierFlags::Alternate),
        cmd: flags.contains(UIKeyModifierFlags::Command),
    }
}

fn address(touch: &UITouch) -> usize {
    std::ptr::from_ref(touch) as usize
}

impl SecantView {
    // -- where a touch goes ------------------------------------------------

    /// From the top: the app's own views over the drawing, the text view,
    /// the drawing, and the views placed under it.
    pub(crate) fn hit(&self, point: CGPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
        if self.isHidden() || !self.isUserInteractionEnabled() || self.alpha() < 0.01 || !self.pointInside_withEvent(point, event) {
            return None;
        }
        let (x, y) = (point.x as f32, point.y as f32);
        let inside = |view: &UIView| view.hitTest_withEvent(self.convertPoint_toView(point, Some(view)), event);
        let mut shared = false;
        for view in self.subviews().to_vec().into_iter().rev() {
            if self.is_text(&view) {
                let text = self.ivars().text.get().filter(|text| text.takes(self, x, y));
                if let Some(hit) = text.and_then(|text| inside(text)) {
                    return Some(hit);
                }
            } else if self.is_drawing(&view) {
                // Busy means a frame is being made: the touch is for Secant
                // to sort out rather than for a page to act on.
                let (takes, shares) = self.peek(|ui| (ui.takes_touch_at(x, y), ui.shares_touch_at(x, y))).unwrap_or((true, false));
                if takes && !shares {
                    return Some(self.retain().into_super());
                }
                shared = shares;
            } else if let Some(hit) = inside(&view) {
                return Some(hit);
            }
        }
        shared.then(|| self.retain().into_super())
    }

    /// Whether this is one of the placed views, or in one.
    pub(crate) fn holds(&self, view: &UIView) -> bool {
        self.ivars().placed.borrow().iter().any(|place| view.isDescendantOfView(&place.holder))
    }

    fn at(&self, gesture: &UIGestureRecognizer) -> (f32, f32) {
        let at = gesture.locationInView(Some(self));
        (at.x as f32, at.y as f32)
    }

    pub(crate) fn at_gesture_edge(&self, gesture: &UIGestureRecognizer) -> bool {
        let (x, y) = self.at(gesture);
        self.peek(|ui| ui.starts_edge_gesture_at(x, y)).unwrap_or(false)
    }

    /// How the recognizer gets a touch, `None` for one that is not its.
    pub(crate) fn way(&self, touch: &UITouch) -> Option<Way> {
        if touch.r#type() == UITouchType::IndirectPointer {
            return None;
        }
        let view = touch.view()?;
        if std::ptr::eq::<UIView>(&*view, &**self) {
            return Some(Way::Own);
        }
        let at = touch.locationInView(Some(self));
        let shares = || self.peek(|ui| ui.shares_touch_at(at.x as f32, at.y as f32)).unwrap_or(false);
        (self.holds(&view) && shares()).then_some(Way::Shared)
    }

    // -- fingers -----------------------------------------------------------

    /// Every sample UIKit has of a finger since its last event.
    fn samples(&self, touch: &UITouch, event: Option<&UIEvent>, id: u64, phase: TouchPhase, all: &mut Vec<Touch>) {
        let place = |touch: &UITouch| {
            let at = touch.preciseLocationInView(Some(self));
            (at.x as f32, at.y as f32)
        };
        // The last one of them is `touch`.
        let samples = event.filter(|_| matches!(phase, TouchPhase::Moved | TouchPhase::Ended)).and_then(|event| event.coalescedTouchesForTouch(touch));
        if let Some(samples) = samples {
            let before = samples.count().saturating_sub(1);
            for sample in samples.iter().take(before) {
                let (x, y) = place(&sample);
                all.push(Touch::new(id, TouchPhase::Moved, x, y, sample.timestamp()));
            }
        }
        // The last prediction: UIKit makes them about a frame ahead.
        let predicted = event
            .filter(|_| matches!(phase, TouchPhase::Began | TouchPhase::Moved))
            .and_then(|event| event.predictedTouchesForTouch(touch)?.lastObject())
            .map(|ahead| place(&ahead));
        let (x, y) = place(touch);
        all.push(Touch { predicted, ..Touch::new(id, phase, x, y, touch.timestamp()) });
    }

    /// Hand samples to the core in the order they happened. Returns whose
    /// the fingers were before the last of them left.
    fn feed(&self, samples: Vec<Touch>) -> TouchClaim {
        self.end_glide();
        self.pass_time();
        let handled = CACurrentMediaTime();
        let began = samples.iter().any(|touch| touch.phase == TouchPhase::Began);
        if let Some(last) = samples.last() {
            crate::log::touch(handled - last.time);
        }
        let had = self
            .with_state(|state| {
                let mut had = state.ui.touch_claim();
                for touch in in_order(samples) {
                    if matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                        had = state.ui.touch_claim();
                    }
                    if let Some(log) = &mut state.log {
                        log.input(touch.time, handled);
                    }
                    state.ui.input(Input::Touch(touch));
                }
                had
            })
            .unwrap_or_default();
        self.follow_focus();
        self.answer(began);
        had
    }

    /// The recognizer's fingers.
    pub(crate) fn recognize(&self, touches: &NSSet<UITouch>, event: &UIEvent, phase: TouchPhase) -> Had {
        let mut samples = Vec::new();
        for touch in touches.iter() {
            let object = address(&touch);
            let id = if phase == TouchPhase::Began {
                self.way(&touch).map(|way| self.ivars().fingers.borrow_mut().begin(object, way))
            } else {
                self.ivars().fingers.borrow().id(object)
            };
            if let Some(id) = id {
                self.samples(&touch, Some(event), id, phase, &mut samples);
            }
        }
        let (_, shared) = self.recognized();
        let claim = self.feed(samples);
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            let mut fingers = self.ivars().fingers.borrow_mut();
            for touch in touches.iter() {
                fingers.end(address(&touch));
            }
        }
        Had { claim, shared }
    }

    /// Whether the recognizer has fingers, and whether all are the host's
    /// too.
    pub(crate) fn recognized(&self) -> (bool, bool) {
        self.ivars().fingers.borrow().recognized()
    }

    pub(crate) fn claim(&self) -> TouchClaim {
        self.peek(|ui| ui.touch_claim()).unwrap_or(TouchClaim::Undecided)
    }

    /// The recognizer gave its fingers up, or lost them to another.
    pub(crate) fn gesture_over(&self) {
        let gone = self.ivars().fingers.borrow_mut().take_recognized();
        if !gone.is_empty() {
            let now = CACurrentMediaTime();
            self.feed(gone.into_iter().map(|id| Touch::new(id, TouchPhase::Cancelled, 0.0, 0.0, now)).collect());
        }
    }

    /// Fingers that come by a view's own touch methods: the text view's.
    pub(crate) fn touches(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: TouchPhase) {
        let mut samples = Vec::new();
        for touch in touches.iter() {
            let object = address(&touch);
            let mut fingers = self.ivars().fingers.borrow_mut();
            let id = match phase {
                TouchPhase::Began => Some(fingers.begin(object, Way::View)),
                _ if fingers.way(object) != Some(Way::View) => None,
                TouchPhase::Moved => fingers.id(object),
                TouchPhase::Ended | TouchPhase::Cancelled => fingers.end(object),
            };
            drop(fingers);
            if let Some(id) = id {
                self.samples(&touch, event, id, phase, &mut samples);
            }
        }
        if !samples.is_empty() {
            self.feed(samples);
        }
    }

    /// This view's own touch methods. UIKit asks recognizers first, so a
    /// finger here that the recognizer has is known already; one that it has
    /// not came down after it was done with the others.
    pub(crate) fn own_touches(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: TouchPhase) {
        let theirs = NSSet::<UITouch>::from_retained_slice(
            &touches
                .iter()
                .filter(|touch| {
                    if touch.r#type() == UITouchType::IndirectPointer {
                        self.click(touch, event, phase);
                        return false;
                    }
                    let way = self.ivars().fingers.borrow().way(address(touch));
                    !matches!(way, Some(Way::Own | Way::Shared))
                })
                .collect::<Vec<_>>(),
        );
        self.touches(&theirs, event, phase);
    }

    /// Fingers, a pointer and a scroll of a view that leaves its window are
    /// over: UIKit says nothing more of them.
    pub(crate) fn let_go(&self) {
        self.end_glide();
        let ivars = self.ivars();
        ivars.fingers.borrow_mut().clear();
        ivars.button.take();
        self.with_state(|state| {
            state.ui.cancel_touches();
            state.ui.input(Input::PointerLeave);
        });
    }

    // -- a pointer -----------------------------------------------------------

    /// A mouse or trackpad button. UIKit makes a touch of it.
    fn click(&self, touch: &UITouch, event: Option<&UIEvent>, phase: TouchPhase) {
        let at = touch.locationInView(Some(self));
        let (x, y) = (at.x as f32, at.y as f32);
        let held = &self.ivars().button;
        let button = |button, down| Input::PointerButton {
            x,
            y,
            button,
            down,
            clicks: touch.tapCount().clamp(1, 255) as u8,
            modifiers: event.map_or(Modifiers::NONE, |event| modifiers(event.modifierFlags())),
        };
        let input = match phase {
            TouchPhase::Began => {
                let secondary = event.is_some_and(|event| event.buttonMask().contains(UIEventButtonMask::Secondary));
                let which = if secondary { Button::Secondary } else { Button::Primary };
                held.set(Some(which));
                Some(button(which, true))
            }
            TouchPhase::Moved => held.get().map(|_| Input::PointerMove { x, y }),
            TouchPhase::Ended => held.take().map(|which| button(which, false)),
            // Another gesture's: the press is over, and nothing was clicked.
            TouchPhase::Cancelled => held.take().map(|_| Input::PointerLeave),
        };
        self.end_glide();
        if let Some(input) = input {
            self.with_ui(|ui| ui.input(input));
            self.answer(phase == TouchPhase::Began);
        }
    }

    pub(crate) fn hover(&self, gesture: &UIHoverGestureRecognizer) {
        let (x, y) = self.at(gesture);
        let over = matches!(gesture.state(), UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed);
        self.with_ui(|ui| ui.input(if over { Input::PointerMove { x, y } } else { Input::PointerLeave }));
    }

    /// Whether the core scrolls where this gesture is.
    pub(crate) fn scrolls_at(&self, gesture: &UIGestureRecognizer) -> bool {
        let (x, y) = self.at(gesture);
        self.peek(|ui| ui.takes_touch_at(x, y)).unwrap_or(false)
    }

    /// Two fingers on a trackpad.
    pub(crate) fn scroll(&self, pan: &UIPanGestureRecognizer) {
        let (x, y) = self.at(pan);
        let phase = match pan.state() {
            UIGestureRecognizerState::Began => ScrollPhase::Began,
            UIGestureRecognizerState::Changed => ScrollPhase::Changed,
            UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => ScrollPhase::Ended,
            _ => return,
        };
        let by = pan.translationInView(Some(self));
        pan.setTranslation_inView(CGPoint { x: 0.0, y: 0.0 }, Some(self));
        self.end_glide();
        self.with_ui(|ui| ui.input(Input::Scroll { x, y, dx: by.x as f32, dy: by.y as f32, precise: true, phase }));
        if pan.state() == UIGestureRecognizerState::Ended {
            let speed = pan.velocityInView(Some(self));
            *self.ivars().glide.borrow_mut() = Glide::new((x, y), (speed.x, speed.y), CACurrentMediaTime());
        }
    }

    /// A mouse's wheel: notches, which the core animates.
    pub(crate) fn wheel(&self, pan: &UIPanGestureRecognizer) {
        if !matches!(pan.state(), UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed) {
            return;
        }
        let (x, y) = self.at(pan);
        let by = pan.translationInView(Some(self));
        pan.setTranslation_inView(CGPoint { x: 0.0, y: 0.0 }, Some(self));
        self.end_glide();
        let (dx, dy) = ((by.x / LINE) as f32, (by.y / LINE) as f32);
        self.with_ui(|ui| ui.input(Input::Scroll { x, y, dx, dy, precise: false, phase: ScrollPhase::Wheel }));
    }

    /// Something else begins: what still glides stands still.
    fn end_glide(&self) {
        if let Some(Glide { at: (x, y), .. }) = self.ivars().glide.take() {
            self.with_state(|state| state.ui.input(Input::Scroll { x, y, dx: 0.0, dy: 0.0, precise: true, phase: ScrollPhase::MomentumEnded }));
        }
    }

    /// Carry a trackpad's scroll on to a frame at `target`. True while it
    /// goes.
    pub(crate) fn glide(&self, target: f64) -> bool {
        let mut gliding = self.ivars().glide.borrow_mut();
        let Some(glide) = &mut *gliding else { return false };
        let (x, y) = glide.at;
        let ((dx, dy), going) = glide.step(target);
        let phase = if going { ScrollPhase::Momentum } else { ScrollPhase::MomentumEnded };
        self.with_state(|state| state.ui.input(Input::Scroll { x, y, dx, dy, precise: true, phase }));
        if !going {
            *gliding = None;
        }
        going
    }

    /// How tall a text beam the pointer is, where it is one.
    pub(crate) fn text_height_under_pointer(&self) -> Option<f64> {
        self.peek(|ui| ui.cursor() == Cursor::Text)?.then(|| UIFontMetrics::defaultMetrics().scaledValueForValue(22.0))
    }

    // -- after a frame -------------------------------------------------------

    /// What UIKit's gestures, its pointer and the status bar go by.
    pub(crate) fn follow_hands(&self) {
        let ivars = self.ivars();
        let Some(hands) = ivars.hands.get() else { return };
        hands.touch.after_frame();
        let Some((cursor, scrolled)) = self.peek(|ui| (ui.cursor(), ui.can_scroll_to_top())) else { return };
        if ivars.cursor.replace(cursor) != cursor {
            hands.pointer.invalidate();
        }
        // UIKit does nothing where two views want the tap: a page's own
        // comes first.
        let page = || ivars.placed.borrow().iter().any(|place| place.shown() && places::scrolls_to_top(&place.view, 2));
        hands.takes_top(scrolled && !page());
    }

    pub(crate) fn scroll_to_top(&self) {
        self.with_ui(|ui| ui.scroll_to_top());
    }

    // -- keys ----------------------------------------------------------------

    /// Hardware keys. True if Secant took them all.
    pub(crate) fn keys(&self, presses: &NSSet<UIPress>, down: bool) -> bool {
        let mut all = presses.count() > 0;
        for press in presses.iter() {
            let key = press.key(self.mtm()).and_then(|key| crate::keys::press(&key));
            let field = self.peek(|ui| ui.focused_field_traits().is_some()).unwrap_or(false);
            let Some(key) = key else {
                all = false;
                continue;
            };
            if field {
                // The app's handlers and shortcuts, then the field's own.
                let taken = down && self.with_ui(|ui| ui.offer_key(key).yes() || crate::keys::edits_in_secant(&key) && ui.input(Input::Key(key)).yes()).unwrap_or(false);
                self.follow_focus();
                all &= taken;
                continue;
            }
            let input = if down { Input::Key(key) } else { Input::KeyUp { key: key.key, modifiers: key.modifiers } };
            all &= self.with_ui(|ui| ui.input(input).yes()).unwrap_or(false);
        }
        all
    }
}
