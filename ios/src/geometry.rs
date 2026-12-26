//! Where a view of the host's goes, apart from UIKit: from an element's box,
//! transform and clip to a view in a clipping one.

use secant::Report;
use secant::scene::Clip;

/// How a placed view is given its element's shape. Everything in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    /// The clipping view around it, in the Secant view: the whole of the
    /// element's bounds when nothing cuts it.
    pub window: [f32; 4],
    pub cut: bool,
    pub window_radii: [f32; 4],
    /// The view's own box, of which only the size counts: the element's
    /// before its transform, so that a page scaled is not laid out again.
    pub layout: [f32; 4],
    /// Its middle, in `window`.
    pub center: [f32; 2],
    /// The transform about its middle: a, b, c, d.
    pub turn: [f32; 4],
    pub radii: [f32; 4],
    /// The view lies on another one of the host's.
    pub over: bool,
}

/// `over` says that it lies on another view of the host's. There its own
/// corners show; anywhere else the hole in the drawing decides the shape,
/// and the view reaches a little under its edge, or what is behind shines
/// through between two curves that are not quite the same. So does what cuts
/// it.
pub(crate) fn fit(report: &Report, over: bool) -> Fit {
    let (window, window_radii) = report.clip.map_or((report.rect, [0.0; 4]), |clip| (clip.bounds(), corners(&clip)));
    let [x, y, w, h] = report.layout;
    let [cx, cy] = report.transform.apply([x + w / 2.0, y + h / 2.0]);
    let [a, b, c, d, ..] = report.transform.0;
    // A squircle cuts off less than a circle of its radius does.
    let under = |squircle: bool| move |r: f32| if over { r } else { (if squircle { r * 0.8 } else { r } - 0.5).max(0.0) };
    Fit {
        window,
        cut: report.clip.is_some(),
        window_radii: window_radii.map(under(report.clip.is_some_and(|clip| clip.squircle))),
        layout: [0.0, 0.0, w, h],
        center: [cx - window[0], cy - window[1]],
        turn: [a, b, c, d],
        radii: report.radii.map(under(report.squircle)),
        over,
    }
}

/// The radii a clip's bounds have on the surface: those of its corners that
/// nothing around it cuts away. A clip that is turned has none: its bounds
/// are larger than it, and what is drawn over the view shows the edge.
fn corners(clip: &Clip) -> [f32; 4] {
    let [a, b, c, d, ..] = clip.xf.0;
    if b != 0.0 || c != 0.0 || a <= 0.0 || d <= 0.0 {
        return [0.0; 4];
    }
    let points = |[x, y, w, h]: [f32; 4]| [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let (seen, own) = (points(clip.rect), points(clip.shape));
    std::array::from_fn(|i| {
        let same = (seen[i][0] - own[i][0]).abs() < 0.01 && (seen[i][1] - own[i][1]).abs() < 0.01;
        if same { clip.radii[i] * a.min(d) } else { 0.0 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use secant::scene::Affine;

    fn report(layout: [f32; 4], transform: Affine, clip: Option<Clip>) -> Report {
        Report { name: "page".into(), rect: transform.bounds(layout), layout, transform, clip, radii: [8.0, 8.0, 0.0, 0.0], squircle: false, visible: true }
    }

    /// Where a point of the view ends up on the surface.
    fn on_surface(fit: &Fit, [x, y]: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d] = fit.turn;
        let (x, y) = (x - fit.layout[2] / 2.0, y - fit.layout[3] / 2.0);
        [fit.window[0] + fit.center[0] + a * x + c * y, fit.window[1] + fit.center[1] + b * x + d * y]
    }

    #[test]
    fn every_point_of_the_view_is_where_the_elements_is() {
        let layout = [30.0, 40.0, 200.0, 100.0];
        for transform in [
            Affine::IDENTITY,
            Affine::translate(5.0, -7.0),
            Affine::about([130.0, 90.0], [10.0, 0.0], [0.5, 0.5], 0.0),
            Affine::about([30.0, 40.0], [0.0, 12.0], [1.2, 0.8], 0.4),
        ] {
            let clip = Clip::new([0.0, 60.0, 100.0, 100.0], [20.0; 4], false, Affine::IDENTITY);
            for clip in [None, Some(clip)] {
                let fit = fit(&report(layout, transform, clip), true);
                assert_eq!(fit.layout[2..], layout[2..], "its size is the element's, whatever the transform");
                for [x, y] in [[0.0, 0.0], [200.0, 0.0], [200.0, 100.0], [17.0, 63.0]] {
                    let (is, should) = (on_surface(&fit, [x, y]), transform.apply([layout[0] + x, layout[1] + y]));
                    assert!((is[0] - should[0]).abs() < 1e-3 && (is[1] - should[1]).abs() < 1e-3, "{is:?} is not {should:?}");
                }
            }
        }
    }

    #[test]
    fn a_view_reaches_under_the_edge_of_its_hole_or_shows_its_own() {
        let mut card = report([0.0, 0.0, 100.0, 100.0], Affine::IDENTITY, None);
        for squircle in [false, true] {
            card.squircle = squircle;
            card.radii = [20.0; 4];
            let hole = Clip::new(card.rect, card.radii, squircle, Affine::IDENTITY);
            let under = fit(&card, false);
            // Along the arc of the view's corner, nothing is in the hole.
            let r = under.radii[0];
            for i in 0..=20 {
                let (sin, cos) = (i as f32 / 20.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                let (x, y) = (r - r * cos, r - r * sin);
                assert!(!hole.contains(x + 0.01, y + 0.01) || x < 0.1 || y < 0.1, "{squircle}: {x}, {y}");
            }
            let over = fit(&card, true);
            assert_eq!((over.radii, over.over), (card.radii, true));
        }
    }

    #[test]
    fn a_clip_keeps_the_corners_that_are_still_there() {
        let plain = fit(&report([0.0, 0.0, 10.0, 10.0], Affine::IDENTITY, None), true);
        assert!(!plain.cut && plain.window_radii == [0.0; 4]);
        // A round card scrolled half under a bar: only its lower corners.
        let mut clip = Clip::new([0.0, 0.0, 100.0, 100.0], [10.0, 12.0, 14.0, 16.0], true, Affine::about([0.0; 2], [0.0; 2], [0.5, 0.5], 0.0));
        assert_eq!(corners(&clip), [5.0, 6.0, 7.0, 8.0]);
        clip.rect = [0.0, 50.0, 100.0, 50.0];
        assert_eq!(corners(&clip), [0.0, 0.0, 7.0, 8.0]);
        clip.xf = Affine::about([0.0; 2], [0.0; 2], [1.0, 1.0], 0.3);
        assert_eq!(corners(&clip), [0.0; 4]);
    }
}
