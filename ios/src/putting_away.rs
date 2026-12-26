//! The keyboard pushed down by a finger, as a conversation's scroll view
//! lets it.
//!
//! UIKit moves its keyboard with a finger for one kind of view only: a
//! scroll view with a `keyboardDismissMode`, by its pan gesture. So the
//! Secant view keeps an empty one, which nobody sees and whose pan gesture
//! sits on the Secant view beside Secant's own touches. It begins only where
//! the scroll area under the finger says
//! [`KeyboardDismiss::Interactive`](secant::KeyboardDismiss::Interactive).

use objc2::rc::{Retained, Weak};
use objc2::runtime::NSObjectProtocol;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGSize;
use objc2_foundation::NSObject;
use objc2_ui_kit::{NSObjectUIAccessibility, UIGestureRecognizer, UIGestureRecognizerDelegate, UIResponder, UIScrollView, UIScrollViewKeyboardDismissMode, UIView};
use secant::KeyboardDismiss;

use crate::view::SecantView;

define_class!(
    // SAFETY: the overrides are of the gesture delegate's methods, which a
    // scroll view is its own pan gesture's delegate for; no Drop.
    #[unsafe(super(UIScrollView, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<SecantView>]
    #[name = "SecantKeyboardScroller"]
    pub(crate) struct Pusher;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Pusher {}

    // SAFETY: the types are the protocol's.
    unsafe impl UIGestureRecognizerDelegate for Pusher {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            self.may_push(gesture)
        }

        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn with_others(&self, _: &UIGestureRecognizer, _: &UIGestureRecognizer) -> bool {
            true
        }
    }
);

impl Pusher {
    fn may_push(&self, gesture: &UIGestureRecognizer) -> bool {
        let Some(view) = self.ivars().load() else { return false };
        let at = gesture.locationInView(Some(&view));
        view.peek(|ui| ui.focused_field_traits().is_some() && ui.keyboard_dismiss_at(at.x as f32, at.y as f32) == KeyboardDismiss::Interactive).unwrap_or(false)
    }

    /// Put one under everything in `view`, with its gesture on `view`.
    pub fn add_to(view: &SecantView, mtm: MainThreadMarker) {
        let this = Pusher::alloc(mtm).set_ivars(Weak::new(view));
        // SAFETY: UIView's designated initializer through init.
        let pusher: Retained<Pusher> = unsafe { msg_send![super(this), init] };
        pusher.setKeyboardDismissMode(UIScrollViewKeyboardDismissMode::Interactive);
        pusher.setScrollsToTop(false);
        pusher.setAccessibilityElementsHidden(true, mtm);
        pusher.setShowsVerticalScrollIndicator(false);
        // It never moves by itself, and has to have somewhere to go.
        pusher.setAlwaysBounceVertical(true);
        pusher.setContentSize(CGSize { width: 1.0, height: 1.0 });
        view.insertSubview_atIndex(&pusher, 0);
        pusher.setFrame(view.bounds());
        pusher.setAutoresizingMask(objc2_ui_kit::UIViewAutoresizing::FlexibleWidth | objc2_ui_kit::UIViewAutoresizing::FlexibleHeight);
        let pan = pusher.panGestureRecognizer();
        // Secant goes on hearing the finger.
        pan.setCancelsTouchesInView(false);
        pan.setDelaysTouchesBegan(false);
        pan.setDelaysTouchesEnded(false);
        view.addGestureRecognizer(&pan);
    }
}
