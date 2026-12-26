//! The software keyboard's height, frame by frame, as UIKit animates it.
//!
//! An invisible view is pinned to the window's keyboard layout guide. UIKit
//! moves it with the keyboard, in the keyboard's own animation, and its
//! presentation layer says where it is now: no curve is copied, and a
//! keyboard dragged away by a finger is followed too.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_foundation::NSArray;
use objc2_ui_kit::{NSObjectUIAccessibility, NSLayoutConstraint, UIView};

pub(crate) struct Keyboard {
    probe: Retained<UIView>,
    /// The inset read last, and when.
    last: Option<(f64, f64)>,
}

impl Keyboard {
    pub fn new(view: &UIView, mtm: MainThreadMarker) -> Keyboard {
        let probe = UIView::new(mtm);
        probe.setUserInteractionEnabled(false);
        // UIKit then skips it, so the view's elements do too.
        probe.setAccessibilityElementsHidden(true, mtm);
        probe.setTranslatesAutoresizingMaskIntoConstraints(false);
        view.insertSubview_atIndex(&probe, 0);
        let guide = view.keyboardLayoutGuide();
        // The guide rests on the view's own bottom edge, so that no
        // keyboard is an inset of 0.
        guide.setUsesBottomSafeArea(false);
        let constraints = [
            probe.topAnchor().constraintEqualToAnchor(&guide.topAnchor()),
            probe.bottomAnchor().constraintEqualToAnchor(&view.bottomAnchor()),
            probe.leadingAnchor().constraintEqualToAnchor(&view.leadingAnchor()),
            probe.widthAnchor().constraintEqualToConstant(1.0),
        ];
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&constraints), mtm);
        Keyboard { probe, last: None }
    }

    /// The inset for a frame shown `lead` seconds after `now`, and whether
    /// the keyboard is still moving.
    ///
    /// The presentation layer answers for now; the frame is seen a little
    /// later, when the keyboard is further along. Its speed since the last
    /// reading carries it there, never past where it is going.
    pub fn inset(&mut self, view: &UIView, now: f64, lead: f64) -> (f32, bool) {
        let height = view.bounds().size.height;
        let inset = |top: f64| (height - top).clamp(0.0, height);
        let layer = self.probe.layer();
        let goal = inset(layer.frame().origin.y);
        // SAFETY: read on the main thread and let go at once.
        let here = unsafe { layer.presentationLayer() }.map_or(goal, |shown| inset(shown.frame().origin.y));
        let moving = (here - goal).abs() > 0.01;
        let ahead = match self.last {
            Some((at, was)) if moving && now > at && now - at < 0.05 => {
                let speed = (here - was) / (now - at);
                (here + speed * lead).clamp(here.min(goal), here.max(goal))
            }
            _ => here,
        };
        self.last = moving.then_some((now, here));
        (if moving { ahead as f32 } else { goal as f32 }, moving)
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        debug_assert!(MainThreadMarker::new().is_some());
        let _ = self.probe.mtm();
    }
}
