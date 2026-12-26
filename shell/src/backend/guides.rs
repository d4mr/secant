//! The lines that show where a window's home is while the window is in
//! hand: down the screen along both sides of it, and across along its top.
//! See [`crate::home`].
//!
//! They are the system's own layers in a window of their own, right under
//! the one being moved: they cost the app no frame, and cover every screen
//! edge to edge, which a view in the app's window could not.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{NSColor, NSScreen, NSView, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowOrderingMode};
use objc2_core_graphics::{CGColor, CGMutablePath};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CAKeyframeAnimation, CALayer, CAShapeLayer, CATransaction};

const WIDTH: f64 = 2.0;
/// Drawn, then not, in points.
const DASH: [f64; 2] = [8.0, 12.0];
/// Seconds.
const FADE_IN: f64 = 0.2;
pub(super) const FADE_OUT: f64 = 0.25;
/// How strong a guide is as long as nothing is caught on it, and how much
/// stronger for a moment when something is.
const STRENGTH: f32 = 0.72;
const FLASH: f64 = 0.28;

pub(super) struct Guides {
    pub window: Retained<NSWindow>,
    /// Fades all of them, with the hand.
    root: Retained<CALayer>,
    /// Home's sides, and its top.
    lines: [Retained<CALayer>; 2],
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
        let lines = [CALayer::new(), CALayer::new()];
        for line in &lines {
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
        let (left, bottom) = (home.origin.x - screen.origin.x, home.origin.y - screen.origin.y);
        let (right, top) = (left + home.size.width, bottom + home.size.height);
        let NSSize { width, height } = screen.size;
        // Just outside it: a window that is home hides none of them.
        let out = WIDTH / 2.0;
        // Down and across from the screen's top-left, so that the dashes
        // begin whole there.
        let sides = [left - out, right + out].map(|x| [(x, height), (x, 0.0)]);
        let across = [[(0.0, top + out), (width, top + out)]];
        for (line, paths) in self.lines.iter().zip([&sides[..], &across[..]]) {
            // SAFETY: the layer is this module's; its sublayers are too.
            unsafe { line.setSublayers(None) };
            for path in paths {
                // Dark under light: one of them shows on any desktop.
                for (white, alpha, spread) in [(0.0, 0.28, 1.0), (1.0, 0.5, 0.0)] {
                    line.addSublayer(&dashes(path, white, alpha, spread, scale));
                }
            }
        }
    }

    /// How near home it is each way, 0 to 1.
    pub fn strength(&self, near: [f64; 2]) {
        over(0.0, || {
            for (line, near) in self.lines.iter().zip(near) {
                line.setOpacity(STRENGTH * near as f32);
            }
        });
    }

    /// It came home this way: say so, briefly.
    pub fn flash(&self, way: usize) {
        let numbers = |values: [f64; 4]| NSArray::from_retained_slice(&values.map(NSNumber::new_f64));
        let flash = CAKeyframeAnimation::animationWithKeyPath(Some(&NSString::from_str("opacity")));
        flash.setAdditive(true);
        // SAFETY: numbers, as an opacity's values are.
        unsafe {
            let values = numbers([0.0, FLASH, FLASH, 0.0]);
            let _: () = msg_send![&*flash, setValues: &*values];
            let _: () = msg_send![&*flash, setDuration: 0.7f64];
        }
        flash.setKeyTimes(Some(&numbers([0.0, 0.17, 0.43, 1.0])));
        self.lines[way].addAnimation_forKey(&flash, Some(&NSString::from_str("flash")));
    }

    /// Fade them out. The caller orders the window out [`FADE_OUT`] later.
    pub fn fade(&mut self) {
        self.shown = false;
        over(FADE_OUT, || self.root.setOpacity(0.0));
    }
}

/// A dashed line, `spread` wider all round than the plain one.
fn dashes(path: &[(f64, f64); 2], white: f64, alpha: f64, spread: f64, scale: f64) -> Retained<CAShapeLayer> {
    let shape = CAShapeLayer::new();
    shape.setContentsScale(scale);
    let line = CGMutablePath::new();
    // SAFETY: a live path, and no transform.
    unsafe {
        CGMutablePath::move_to_point(Some(&line), std::ptr::null(), path[0].0, path[0].1);
        CGMutablePath::add_line_to_point(Some(&line), std::ptr::null(), path[1].0, path[1].1);
    }
    shape.setPath(Some(&line));
    shape.setFillColor(None);
    shape.setStrokeColor(Some(&CGColor::new_generic_rgb(white, white, white, alpha)));
    shape.setLineWidth(WIDTH + spread);
    let dash = [DASH[0] + spread, DASH[1] - spread].map(NSNumber::new_f64);
    shape.setLineDashPattern(Some(&NSArray::from_retained_slice(&dash)));
    shape.setLineDashPhase(spread / 2.0);
    shape
}
