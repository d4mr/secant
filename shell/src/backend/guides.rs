//! The lines that show where a window's home is while the window is in
//! hand: down the screen along both sides of it, and across along its top.
//! See [`crate::home`].
//!
//! They are the system's own layers in a window of their own, right under
//! the one being moved: they cost the app no frame, and cover every screen
//! edge to edge, which a view in the app's window could not.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{NSColor, NSScreen, NSView, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowOrderingMode};
use objc2_core_graphics::{CGColor, CGMutablePath};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CAKeyframeAnimation, CALayer, CAShapeLayer, CATransaction};

/// In points: how wide a dash is, how far it reaches past a crossing (it is
/// as long as a plus sign there, everywhere), and from one to the next.
const WIDTH: f64 = 1.5;
const ARM: f64 = 2.5;
const STEP: f64 = 17.0;
/// Quiet on any desktop: a middle grey, mostly not there.
const GREY: [f64; 2] = [0.5, 0.41];
/// Of the person's accent color, when home has caught it.
const LIT: f64 = 0.55;
/// Seconds: to light up, to stay so, and to go back.
const FLASH: [f64; 3] = [0.2, 0.08, 0.47];
const FADE_IN: f64 = 0.2;
pub(super) const FADE_OUT: f64 = 0.25;

pub(super) struct Guides {
    pub window: Retained<NSWindow>,
    /// Fades all of them, with the hand.
    root: Retained<CALayer>,
    /// Home's sides, its top, and where they cross. The crossings are apart
    /// so that the two lines never lie over each other: they are see-through,
    /// and the middle of the plus would be darker than its arms.
    lines: [Retained<CAShapeLayer>; 3],
    /// The screen and home they are laid out for.
    laid: Option<(NSRect, NSRect)>,
    pub shown: bool,
}

/// Run `f` with changes to layers taking `seconds`.
fn over(seconds: f64, f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(seconds == 0.0);
    CATransaction::setAnimationDuration(seconds);
    f();
    CATransaction::commit();
}

impl Guides {
    /// `window` is an empty borderless one, for these alone.
    pub fn new(window: Retained<NSWindow>, mtm: MainThreadMarker) -> Guides {
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true);
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::Stationary,
        );
        // SAFETY: a BOOL property of NSAccessibility, which NSWindow adopts:
        // there is nothing here to read out.
        unsafe {
            let _: () = msg_send![&*window, setAccessibilityElement: false];
        }
        let view = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), window.frame().size));
        let root = CALayer::new();
        root.setOpacity(0.0);
        let lines = [CAShapeLayer::new(), CAShapeLayer::new(), CAShapeLayer::new()];
        for line in &lines {
            line.setFillColor(Some(&grey()));
            root.addSublayer(line);
        }
        // The layer first, so that the view hosts it and keeps off it.
        view.setLayer(Some(&root));
        view.setWantsLayer(true);
        window.setContentView(Some(&view));
        Guides { window, root, lines, laid: None, shown: false }
    }

    /// Show them for `home` on `screen`, under `above`.
    pub fn show(&mut self, screen: &NSScreen, home: NSRect, above: &NSWindow) {
        let frame = screen.frame();
        if self.laid != Some((frame, home)) {
            self.laid = Some((frame, home));
            self.window.setFrame_display(frame, false);
            over(0.0, || self.lay(frame, home, screen.backingScaleFactor()));
        }
        if !std::mem::replace(&mut self.shown, true) {
            self.window.setLevel(above.level());
            self.window.orderWindow_relativeTo(NSWindowOrderingMode::Below, above.windowNumber());
            over(FADE_IN, || self.root.setOpacity(1.0));
        }
    }

    fn lay(&self, screen: NSRect, home: NSRect, scale: f64) {
        let px = |points: f64| (points * scale).round() as i64;
        let (across, up) = (px(screen.size.width), px(screen.size.height));
        let (left, bottom) = (px(home.origin.x - screen.origin.x), px(home.origin.y - screen.origin.y));
        let (right, top) = (left + px(home.size.width), bottom + px(home.size.height));
        let (wide, arm) = (px(WIDTH).max(1), px(ARM));
        // Just outside it: a window that is home hides none of them.
        let sides = [left - wide, right];
        let dashes = |crossings: &[i64], length: i64| dashes(crossings, length, px(STEP), wide, arm);
        let down = dashes(&[top], up);
        let rects = [
            sides.iter().flat_map(|&x| down.iter().map(move |&(y, long)| [x, y, wide, long])).collect::<Vec<_>>(),
            dashes(&sides, across).into_iter().map(|(x, long)| [x, top, long, wide]).collect(),
            sides.iter().map(|&x| [x, top, wide, wide]).collect(),
        ];
        for (line, rects) in self.lines.iter().zip(rects) {
            let path = CGMutablePath::new();
            for rect in rects {
                let [x, y, w, h] = rect.map(|px| px as f64 / scale);
                // SAFETY: a live path, and no transform.
                unsafe { CGMutablePath::add_rect(Some(&path), std::ptr::null(), NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))) };
            }
            line.setContentsScale(scale);
            line.setPath(Some(&path));
        }
    }

    /// How near home it is each way, 0 to 1.
    pub fn strength(&self, near: [f64; 2]) {
        over(0.0, || {
            for (line, near) in self.lines.iter().zip([near[0], near[1], near[0].max(near[1])]) {
                line.setOpacity(near as f32);
            }
        });
    }

    /// It came home this way: say so, briefly.
    pub fn flash(&self, way: usize) {
        let lit = NSColor::controlAccentColor().colorWithAlphaComponent(LIT).CGColor();
        let grey = grey();
        let flash = CAKeyframeAnimation::animationWithKeyPath(Some(&NSString::from_str("fillColor")));
        let long: f64 = FLASH.iter().sum();
        let ease = NSString::from_str("easeInEaseOut");
        // SAFETY: a CGColor is an object, and what a fill color animates
        // between; the duration and the easing's name are of their types.
        unsafe {
            let object = |color: &CGColor| -> *const AnyObject { (color as *const CGColor).cast() };
            let colors = [&*grey, &*lit, &*lit, &*grey].map(|color| &*object(color));
            let _: () = msg_send![&*flash, setValues: &*NSArray::from_slice(&colors)];
            let _: () = msg_send![&*flash, setDuration: long];
            let ease: Retained<AnyObject> = msg_send![objc2::class!(CAMediaTimingFunction), functionWithName: &*ease];
            let _: () = msg_send![&*flash, setTimingFunctions: &*NSArray::from_retained_slice(&[ease.clone(), ease.clone(), ease])];
        }
        let times = [0.0, FLASH[0] / long, (FLASH[0] + FLASH[1]) / long, 1.0].map(NSNumber::new_f64);
        flash.setKeyTimes(Some(&NSArray::from_retained_slice(&times)));
        for line in [&self.lines[way], &self.lines[2]] {
            line.addAnimation_forKey(&flash, Some(&NSString::from_str("flash")));
        }
    }

    /// Fade them out. The caller orders the window out [`FADE_OUT`] later.
    pub fn fade(&mut self) {
        self.shown = false;
        over(FADE_OUT, || self.root.setOpacity(0.0));
    }
}

fn grey() -> objc2_core_foundation::CFRetained<CGColor> {
    CGColor::new_generic_rgb(GREY[0], GREY[0], GREY[0], GREY[1])
}

/// A line's dashes, each `(from, long)`, in pixels: one has its middle on
/// each crossing, and leaves out the crossing itself, `wide` pixels from
/// there on. Between two crossings the step gives a little, so that both
/// come out even.
fn dashes(crossings: &[i64], length: i64, step: i64, wide: i64, arm: i64) -> Vec<(i64, i64)> {
    let (Some(&first), Some(&last)) = (crossings.first(), crossings.last()) else { return Vec::new() };
    let mut whole = Vec::new();
    whole.extend((1..).map(|k| first - k * step).take_while(|&at| at + wide + arm > 0));
    whole.extend((1..).map(|k| last + k * step).take_while(|&at| at - arm < length));
    for pair in crossings.windows(2) {
        let (from, room) = (pair[0], (pair[1] - pair[0]) as f64);
        let steps = (room / step as f64).round().max(1.0);
        whole.extend((1..steps as i64).map(|k| from + (room * k as f64 / steps).round() as i64));
    }
    let arms = crossings.iter().flat_map(|&at| [(at - arm, arm), (at + wide, arm)]);
    whole.into_iter().map(|at| (at - arm, wide + 2 * arm)).chain(arms).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_crossing_is_in_the_middle_of_a_plus() {
        // Home 720 points wide, at two pixels each.
        let (step, wide, arm) = (34, 3, 5);
        let mut found = dashes(&[501, 1944], 3456, step, wide, arm);
        found.sort();
        for at in [501, 1944] {
            assert!(found.contains(&(at - arm, arm)) && found.contains(&(at + wide, arm)), "arms of one length either side of {at}");
        }
        let whole: Vec<i64> = found.iter().filter(|d| d.1 == wide + 2 * arm).map(|d| d.0 + arm).chain([501, 1944]).collect();
        let mut whole = whole;
        whole.sort();
        assert!(whole.windows(2).all(|w| (w[1] - w[0] - step).abs() <= 1), "steps all but alike: {whole:?}");
        assert!(whole[0] < step && *whole.last().unwrap() > 3456 - step, "edge to edge");
    }

    #[test]
    fn one_crossing_has_the_same_step_both_ways() {
        let mut found: Vec<i64> = dashes(&[100], 200, 20, 2, 3).iter().map(|d| d.0).collect();
        found.sort();
        assert_eq!(found, [-3, 17, 37, 57, 77, 97, 102, 117, 137, 157, 177, 197]);
    }
}
