//! A host's own views behind the elements that name them.
//!
//! An element with `.cut().report("page")` is a hole; the host's view named
//! `page` is put in it. Views placed here move, and hosts told of a move
//! through [`on_places`](crate::SecantView::on_places) move theirs, in the
//! same Core Animation transaction as the frame that moves the hole.
//!
//! Each placed view lives in a [`Holder`], which cuts it as Secant cuts the
//! element: a layer that clips costs less than a mask, and a view that never
//! changes its superview keeps its page, its focus and its scrolling.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CACornerMask, CATransaction, kCACornerCurveCircular};
use objc2_ui_kit::{UICornerConfiguration, UICornerRadius, UIEvent, UIResponder, UIScrollView, UIView, UIViewAutoresizing};
use secant::Report;

use crate::geometry::{Fit, fit};

define_class!(
    /// What cuts a placed view. It is never touched itself.
    // SAFETY: UIView has no subclassing requirements beyond calling super;
    // no Drop.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SecantHolder"]
    pub(crate) struct Holder;

    impl Holder {
        #[unsafe(method_id(hitTest:withEvent:))]
        fn hit_test(&self, point: CGPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
            // SAFETY: forwarding to UIView's implementation.
            let hit: Option<Retained<UIView>> = unsafe { msg_send![super(self), hitTest: point, withEvent: event] };
            hit.filter(|hit| !std::ptr::eq::<UIView>(&**hit, &**self))
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Holder {}
);

pub(crate) struct Place {
    pub name: String,
    pub view: Retained<UIView>,
    pub holder: Retained<Holder>,
    /// What it was last given.
    fit: Option<Fit>,
    /// The view and its holder have a corner configuration: once they do, it
    /// has the last word over what their layers say.
    configured: [Cell<bool>; 2],
}

impl Place {
    /// Hidden until a frame says where it goes.
    pub fn new(name: &str, view: Retained<UIView>, mtm: MainThreadMarker) -> Place {
        // SAFETY: UIView's designated initializer through init.
        let holder: Retained<Holder> = unsafe { msg_send![Holder::alloc(mtm), init] };
        holder.setHidden(true);
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        view.setAutoresizingMask(UIViewAutoresizing::empty());
        holder.addSubview(&view);
        Place { name: name.to_string(), view, holder, fit: None, configured: Default::default() }
    }

    /// Give the view back as it came, but for its size.
    pub fn remove(self) {
        self.view.setTransform(CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 });
        self.view.removeFromSuperview();
        self.holder.removeFromSuperview();
    }

    pub fn shown(&self) -> bool {
        !self.holder.isHidden()
    }
}

pub(crate) fn rect([x, y, w, h]: [f32; 4]) -> CGRect {
    CGRect { origin: CGPoint { x: x as f64, y: y as f64 }, size: CGSize { width: w as f64, height: h as f64 } }
}

/// One Core Animation transaction from here until it is dropped: the frame
/// that is presented in it and the views that are moved in it land together.
/// Without it that is up to whether the first of them happened to open one.
pub(crate) struct Together(());

impl Together {
    pub fn new() -> Together {
        CATransaction::begin();
        Together(())
    }
}

impl Drop for Together {
    fn drop(&mut self) {
        CATransaction::commit();
    }
}

/// Change layers as they are, with none of Core Animation's own animations.
pub(crate) fn at_once(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

/// Put each placed view where its element is, cut and rounded as it is; hide
/// the ones whose element is gone. `under` is the drawing they go beneath,
/// each over those whose elements are painted before it.
pub(crate) fn sync(places: &mut [Place], reports: &[Report], owner: &UIView, under: &UIView) {
    if places.is_empty() {
        return;
    }
    at_once(|| {
        // Those that are up, in the order they are painted.
        let up: Vec<&Report> = reports.iter().filter(|report| report.visible && places.iter().any(|place| place.name == report.name)).collect();
        for place in &mut *places {
            let at = up.iter().position(|report| report.name == place.name);
            place.holder.setHidden(at.is_none());
            let Some(at) = at else { continue };
            let over = up[..at].iter().any(|under| meet(under.rect, up[at].rect));
            let fit = fit(up[at], over);
            if place.fit == Some(fit) {
                continue;
            }
            place.fit = Some(fit);
            apply(place, &fit);
        }
        order(places, reports, owner, under);
    });
}

fn meet(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn apply(place: &Place, fit: &Fit) {
    let (holder, view) = (&place.holder, &place.view);
    holder.setFrame(rect(fit.window));
    holder.setClipsToBounds(fit.cut);
    round(holder, fit.window_radii, fit.over, &place.configured[1]);
    // The size and the place first: `frame` means nothing under a transform.
    let bounds = CGRect { origin: view.bounds().origin, size: rect(fit.layout).size };
    if view.bounds() != bounds {
        view.setBounds(bounds);
    }
    let [a, b, c, d] = fit.turn.map(f64::from);
    view.setTransform(CGAffineTransform { a, b, c, d, tx: 0.0, ty: 0.0 });
    view.setCenter(CGPoint { x: fit.center[0] as f64, y: fit.center[1] as f64 });
    round(view, fit.radii, fit.over, &place.configured[0]);
    view.setClipsToBounds(fit.radii != [0.0; 4]);
}

/// Top left, top right, bottom right, bottom left.
///
/// By the layer where one radius does: it rounds by circles, as the drawing's
/// hole is. A view on another one tells UIKit instead, whose glass takes its
/// shape from there.
fn round(view: &UIView, radii: [f32; 4], over: bool, configured: &Cell<bool>) {
    let widest = radii.iter().copied().fold(0.0, f32::max);
    let mask = [CACornerMask::LayerMinXMinYCorner, CACornerMask::LayerMaxXMinYCorner, CACornerMask::LayerMaxXMaxYCorner, CACornerMask::LayerMinXMaxYCorner];
    if !over && !configured.get() && radii.iter().all(|r| *r == 0.0 || *r == widest) {
        let layer = view.layer();
        // SAFETY: a constant string.
        layer.setCornerCurve(unsafe { kCACornerCurveCircular });
        layer.setMaskedCorners(radii.iter().zip(mask).filter(|(r, _)| **r > 0.0).fold(CACornerMask::empty(), |all, (_, one)| all | one));
        layer.setCornerRadius(widest as f64);
        return;
    }
    configured.set(true);
    let [a, b, c, d] = radii.map(|r| UICornerRadius::fixedRadius(r as f64));
    view.setCornerConfiguration(&UICornerConfiguration::configurationWithTopLeftRadius_topRightRadius_bottomLeftRadius_bottomRightRadius(
        Some(&a),
        Some(&b),
        Some(&d),
        Some(&c),
    ));
}

/// Stack the views as their elements are painted, moving none that need not.
fn order(places: &[Place], reports: &[Report], owner: &UIView, under: &UIView) {
    let mut wanted: Vec<(usize, &Place)> = places
        .iter()
        .filter_map(|place| Some((reports.iter().position(|report| report.name == place.name)?, place)))
        .collect();
    wanted.sort_by_key(|(at, _)| *at);
    let is: Vec<*const UIView> = owner.subviews().iter().map(|view| Retained::as_ptr(&view)).collect();
    let place_of = |place: &Place| is.iter().position(|view| std::ptr::eq(*view, &raw const **place.holder));
    if wanted.is_sorted_by_key(|(_, place)| place_of(place)) {
        return;
    }
    for (_, place) in wanted {
        owner.insertSubview_belowSubview(&place.holder, under);
    }
}

/// Whether a tap on the status bar would be for this view, or one in it.
pub(crate) fn scrolls_to_top(view: &UIView, depth: usize) -> bool {
    if view.isHidden() {
        return false;
    }
    view.downcast_ref::<UIScrollView>().is_some_and(|scroll| scroll.scrollsToTop() && scroll.isScrollEnabled())
        || depth > 0 && view.subviews().iter().any(|view| scrolls_to_top(&view, depth - 1))
}
