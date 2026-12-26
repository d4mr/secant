//! Secant's gestures among UIKit's, by UIKit's own rules.
//!
//! [`TouchGesture`] is a gesture recognizer on the view. It begins when the
//! core says a scroll or a gesture has the fingers, and from then on UIKit
//! keeps them from everyone else: a page under a cut, a sheet around the
//! view, the way back of a navigation controller. When one of those is first,
//! UIKit resets this one, and the core hears that its touches were taken.
//!
//! [`Arbiter`] answers what UIKit asks a delegate: whether a touch is for
//! Secant, and whether a tap on the status bar is.

use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::NSSet;
use objc2_ui_kit::{
    UIEvent, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState, UIHoverGestureRecognizer, UIPanGestureRecognizer,
    UIPointerInteraction, UIPointerInteractionDelegate, UIPointerRegion, UIPointerRegionRequest, UIPointerShape, UIPointerStyle, UIAxis, UIScrollView,
    UIScrollViewDelegate, UITouch,
};
use secant::TouchPhase;

use crate::fingers::{Now, Step, step};
use crate::view::SecantView;

define_class!(
    /// The fingers on the view, as one continuous gesture.
    // SAFETY: the overrides call super where UIGestureRecognizer asks for
    // it; no Drop.
    #[unsafe(super(UIGestureRecognizer, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<SecantView>]
    #[name = "SecantTouchGesture"]
    pub(crate) struct TouchGesture;

    impl TouchGesture {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding to UIGestureRecognizer's implementation.
            let _: () = unsafe { msg_send![super(self), touchesBegan: touches, withEvent: event] };
            self.take(touches, event, TouchPhase::Began);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: as above.
            let _: () = unsafe { msg_send![super(self), touchesMoved: touches, withEvent: event] };
            self.take(touches, event, TouchPhase::Moved);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: as above.
            let _: () = unsafe { msg_send![super(self), touchesEnded: touches, withEvent: event] };
            self.take(touches, event, TouchPhase::Ended);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: as above.
            let _: () = unsafe { msg_send![super(self), touchesCancelled: touches, withEvent: event] };
            self.take(touches, event, TouchPhase::Cancelled);
        }

        /// It is over: by itself, or because another one won. Fingers still
        /// down are nobody's of Secant's any more.
        #[unsafe(method(reset))]
        fn on_reset(&self) {
            // SAFETY: as above.
            let _: () = unsafe { msg_send![super(self), reset] };
            if let Some(owner) = self.ivars().load() {
                owner.gesture_over();
            }
        }

        /// A scroll view under Secant waits, where an edge swipe may begin,
        /// until that is decided.
        #[unsafe(method(shouldBeRequiredToFailByGestureRecognizer:))]
        fn should_be_required_to_fail(&self, other: &UIGestureRecognizer) -> bool {
            let pans = other.downcast_ref::<UIPanGestureRecognizer>().is_some();
            pans && self.ivars().load().is_some_and(|owner| {
                other.view().is_some_and(|view| owner.holds(&view)) && owner.at_gesture_edge(self)
            })
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for TouchGesture {}
);

impl TouchGesture {
    pub fn new(owner: &SecantView, mtm: MainThreadMarker) -> Retained<TouchGesture> {
        let this = TouchGesture::alloc(mtm).set_ivars(Weak::new(owner));
        // SAFETY: UIGestureRecognizer's initializer, without a target.
        unsafe { msg_send![super(this), init] }
    }

    fn began(&self) -> bool {
        matches!(self.state(), UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed)
    }

    fn take(&self, touches: &NSSet<UITouch>, event: &UIEvent, phase: TouchPhase) {
        let Some(owner) = self.ivars().load() else { return };
        let had = owner.recognize(touches, event, phase);
        let (held, _) = owner.recognized();
        let now = match phase {
            _ if held => Now::Held { moved: phase == TouchPhase::Moved },
            TouchPhase::Cancelled => Now::Taken,
            _ => Now::Lifted,
        };
        self.become_(step(self.began(), owner.claim(), had.claim, had.shared, now));
    }

    /// After a frame, which may have been a long press's.
    pub fn after_frame(&self) {
        let Some(owner) = self.ivars().load() else { return };
        let (held, shared) = owner.recognized();
        if held {
            let claim = owner.claim();
            self.become_(step(self.began(), claim, claim, shared, Now::Held { moved: false }));
        }
    }

    fn become_(&self, step: Step) {
        if step == Step::Fail
            && let Some(owner) = self.ivars().load()
        {
            // UIKit sends it nothing more of these fingers.
            owner.gesture_over();
        }
        self.setState(match step {
            Step::Stay => return,
            Step::Begin => UIGestureRecognizerState::Began,
            Step::Change => UIGestureRecognizerState::Changed,
            Step::End => UIGestureRecognizerState::Ended,
            Step::Cancel => UIGestureRecognizerState::Cancelled,
            Step::Fail => UIGestureRecognizerState::Failed,
        });
    }
}

define_class!(
    /// What the view answers UIKit as a delegate, in an object of its own:
    /// the view's own delegate methods stay free for the app.
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<SecantView>]
    #[name = "SecantArbiter"]
    pub(crate) struct Arbiter;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Arbiter {}

    // SAFETY: the signatures are the protocol's.
    unsafe impl UIGestureRecognizerDelegate for Arbiter {
        #[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
        fn should_receive_touch(&self, _: &UIGestureRecognizer, touch: &UITouch) -> bool {
            self.ivars().load().is_some_and(|owner| owner.way(touch).is_some())
        }

        /// A trackpad's scroll over a page is the page's.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            let pans = gesture.downcast_ref::<UIPanGestureRecognizer>().is_some();
            !pans || self.ivars().load().is_some_and(|owner| owner.scrolls_at(gesture))
        }

        /// A pointer hovers while it clicks and scrolls.
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn beside(&self, one: &UIGestureRecognizer, other: &UIGestureRecognizer) -> bool {
            [one, other].iter().any(|gesture| gesture.downcast_ref::<UIHoverGestureRecognizer>().is_some())
        }
    }

    // SAFETY: the signature is the protocol's.
    unsafe impl UIScrollViewDelegate for Arbiter {
        /// The status bar was tapped.
        #[unsafe(method(scrollViewShouldScrollToTop:))]
        fn should_scroll_to_top(&self, _: &UIScrollView) -> bool {
            if let Some(owner) = self.ivars().load() {
                owner.scroll_to_top();
            }
            // That scroll view has nothing to show.
            false
        }
    }

    // SAFETY: the signatures are the protocol's.
    unsafe impl UIPointerInteractionDelegate for Arbiter {
        #[unsafe(method_id(pointerInteraction:regionForRequest:defaultRegion:))]
        fn region(&self, _: &UIPointerInteraction, _: &UIPointerRegionRequest, all: &UIPointerRegion) -> Option<Retained<UIPointerRegion>> {
            use objc2::Message;
            Some(all.retain())
        }

        #[unsafe(method_id(pointerInteraction:styleForRegion:))]
        fn style(&self, _: &UIPointerInteraction, _: &UIPointerRegion) -> Option<Retained<UIPointerStyle>> {
            let beam = self.ivars().load().and_then(|owner| owner.text_height_under_pointer());
            beam.map(|beam| {
                let shape = UIPointerShape::beamWithPreferredLength_axis(beam, UIAxis::Vertical, self.mtm());
                UIPointerStyle::styleWithShape_constrainedAxes(&shape, UIAxis::empty())
            })
        }
    }
);

impl Arbiter {
    pub fn new(owner: &SecantView, mtm: MainThreadMarker) -> Retained<Arbiter> {
        let this = Arbiter::alloc(mtm).set_ivars(Weak::new(owner));
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }
}
