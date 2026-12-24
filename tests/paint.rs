//! Paint capabilities, checked in pixels: gradients, shadows, edges,
//! backdrops, grain, groups, transforms and images.
#![cfg(feature = "gpu")]
// The two mirrors of the GPUI-compatible modes below keep the constants of
// gpui_wgpu's shader (Apache-2.0, see THIRD_PARTY.md) digit for digit, π
// included: rounding them to f32 or naming the constant can change a bit.
#![allow(clippy::excessive_precision, clippy::approx_constant)]

use secant::color::{self, Oklch};
use secant::gpu::{Headless, Image, snapshot};
use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

fn hex(hex: &str) -> Paint {
    Paint::Raw(Oklch::from_hex(hex).unwrap(), 1.0)
}

/// Render a view, `w` x `h` logical at `scale`, on a transparent target.
fn shot(w: f32, h: f32, scale: f32, view: impl Fn(&mut Cx) -> El + 'static) -> Image {
    let mut ui = Ui::new(theme(), view);
    ui.frame(w, h, 0.0);
    snapshot(ui.scene(), w, h, scale).expect("a GPU is available")
}

/// Place `child` at a logical position on an empty stage.
fn at(x: f32, y: f32, child: El) -> El {
    stack().fill_width().fill_height().child(child.offset(x, y))
}

fn alpha(image: &Image, x: u32, y: u32) -> f32 {
    image.pixel(x, y)[3] as f32 / 255.0
}

/// Premultiplied channel value, 0..1.
fn premul(image: &Image, x: u32, y: u32, c: usize) -> f32 {
    let p = image.pixel(x, y);
    p[c] as f32 / 255.0 * p[3] as f32 / 255.0
}

fn erf(x: f32) -> f32 {
    // Abramowitz and Stegun 7.1.26, |error| < 1.5e-7.
    let x = x as f64;
    let t = 1.0 / (1.0 + 0.3275911 * x.abs());
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592)
            * t
            * (-x * x).exp();
    (y * x.signum()) as f32
}

fn phi(x: f32) -> f32 {
    0.5 * (1.0 + erf(x / std::f32::consts::SQRT_2))
}

// --- Gradients -------------------------------------------------------------

#[test]
fn gradients_interpolate_in_oklab() {
    let image = shot(101.0, 10.0, 1.0, |_| {
        el().fill_width().fill_height().fill(Gradient::horizontal().stop(0.0, hex("#ff0000")).stop(1.0, hex("#0000ff")))
    });
    let a = Oklch::from_hex("#ff0000").unwrap().to_oklab();
    let b = Oklch::from_hex("#0000ff").unwrap().to_oklab();
    let mid = color::oklab_to_srgb((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0);
    let want = [mid.0, mid.1, mid.2].map(|v| v * 255.0);
    let got = image.pixel(50, 5);
    for c in 0..3 {
        assert!((got[c] as f32 - want[c]).abs() <= 2.5, "channel {c}: {got:?} vs oklab midpoint {want:?}");
    }
    // Not the muddy sRGB midpoint (128, 0, 128).
    assert!(got[0] > 135 || got[2] > 160, "an sRGB lerp would be {:?}", [128, 0, 128]);
    // The ends are the stops.
    assert!(image.pixel(0, 5)[0] > 245 && image.pixel(100, 5)[2] > 245);
}

/// A stop may sit past either end of the line (CSS): a 30 px box whose
/// stops are at -1 and 2 shows exactly the middle third of a 90 px box with
/// the same two stops at 0 and 1, so one long gradient can be drawn as
/// separate slices.
#[test]
fn stops_past_the_ends_describe_a_slice() {
    let (a, b) = (hex("#1d4ed8"), hex("#f59e0b"));
    let whole = shot(90.0, 4.0, 1.0, move |_| at(0.0, 0.0, el().size(90.0, 4.0).fill(Gradient::horizontal().stop(0.0, a).stop(1.0, b))));
    let slice = shot(30.0, 4.0, 1.0, move |_| at(0.0, 0.0, el().size(30.0, 4.0).fill(Gradient::horizontal().stop(-1.0, a).stop(2.0, b))));
    for x in 0..30 {
        let (w, s) = (whole.pixel(30 + x, 2), slice.pixel(x, 2));
        for c in 0..4 {
            // Dither noise differs by pixel position: one level either way.
            assert!((w[c] as i32 - s[c] as i32).abs() <= 1, "x {x} channel {c}: {w:?} vs {s:?}");
        }
    }
    let ends = shot(30.0, 4.0, 1.0, move |_| at(0.0, 0.0, el().size(30.0, 4.0).fill(Gradient::horizontal().stop(-1.0, a).stop(2.0, b))));
    assert_ne!(ends.pixel(0, 2), ends.pixel(29, 2), "the slice is still a ramp, not one end color");
}

/// `Interpolation::Gpui` on the CPU, adapted from gpui_wgpu's shader: the
/// matrices applied to encoded sRGB, a straight four-component mix, the
/// result written unencoded (premultiplied by the target's blend).
fn gpui_gradient(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let lab = |c: [f32; 4]| {
        let l = (0.4122214708 * c[0] + 0.5363325363 * c[1] + 0.0514459929 * c[2]).powf(1.0 / 3.0);
        let m = (0.2119034982 * c[0] + 0.6806995451 * c[1] + 0.1073969566 * c[2]).powf(1.0 / 3.0);
        let s = (0.0883024619 * c[0] + 0.2817188376 * c[1] + 0.6299787005 * c[2]).powf(1.0 / 3.0);
        [
            0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
            c[3],
        ]
    };
    let (p, q) = (lab(a), lab(b));
    let c: Vec<f32> = (0..4).map(|i| p[i] + (q[i] - p[i]) * t).collect();
    let l = c[0] + 0.3963377774 * c[1] + 0.2158037573 * c[2];
    let m = c[0] - 0.1055613458 * c[1] - 0.0638541728 * c[2];
    let s = c[0] - 0.0894841775 * c[1] - 1.2914855480 * c[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    let rgb = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ];
    let alpha = c[3];
    [rgb[0].clamp(0.0, 1.0) * alpha, rgb[1].clamp(0.0, 1.0) * alpha, rgb[2].clamp(0.0, 1.0) * alpha, alpha]
}

/// `Interpolation::Gpui` draws what it says: encoded sRGB through Oklab's
/// matrices with straight alpha, which is visibly darker mid-ramp than the
/// perceptual default (it skips the transfer function both ways).
#[test]
fn gpui_interpolation_matches_its_mirror() {
    let (a, b) = ([0.95, 0.35, 0.10, 1.0], [0.10, 0.30, 0.85, 0.4]);
    let ramp = move |interpolation: Interpolation| {
        move |_: &mut Cx| {
            at(
                0.0,
                0.0,
                el().size(100.0, 4.0).fill(
                    Gradient::horizontal()
                        .interpolation(interpolation)
                        .stop(0.0, Paint::srgb(a[0], a[1], a[2], a[3]))
                        .stop(1.0, Paint::srgb(b[0], b[1], b[2], b[3])),
                ),
            )
        }
    };
    let gpui = shot(100.0, 4.0, 1.0, ramp(Interpolation::Gpui));
    for x in [0u32, 10, 37, 50, 63, 90, 99] {
        // The mode's t at a pixel center along a horizontal 100 px box.
        let want = gpui_gradient(a, b, (x as f32 + 0.5) / 100.0);
        for (c, want) in want.into_iter().enumerate() {
            let got = premul(&gpui, x, 2, c).max(0.0);
            let got = if c == 3 { alpha(&gpui, x, 2) } else { got };
            assert!((got - want).abs() <= 1.5 / 255.0, "x {x} channel {c}: {got} vs {want}");
        }
    }
    let perceptual = shot(100.0, 4.0, 1.0, ramp(Interpolation::Oklab));
    let mid = |image: &Image| premul(image, 50, 2, 1);
    assert!((mid(&gpui) - mid(&perceptual)).abs() > 4.0 / 255.0, "the two mixes differ mid-ramp");
}

#[test]
fn radial_and_conic_gradients_run_from_their_centers() {
    let image = shot(100.0, 100.0, 1.0, |_| {
        row().fill_width().fill_height().children([
            el().size(50.0, 100.0).fill(Gradient::radial([0.5, 0.5], [0.5, 0.5]).stop(0.0, hex("#ffffff")).stop(1.0, hex("#000000"))),
            el().size(50.0, 100.0).fill(
                Gradient::conic([0.5, 0.5], 0.0).stop(0.0, hex("#000000")).stop(1.0, hex("#ffffff")),
            ),
        ])
    });
    // Radial: white in the middle, darker toward the rim.
    assert!(image.pixel(25, 50)[0] > 240);
    assert!(image.pixel(25, 10)[0] < image.pixel(25, 30)[0]);
    // Conic from 12 o'clock clockwise: dark just right of top, light just left.
    let right_of_top = image.pixel(77, 10)[0];
    let left_of_top = image.pixel(72, 10)[0];
    assert!(right_of_top < 60 && left_of_top > 190, "{right_of_top} {left_of_top}");
    // Halfway round (6 o'clock) is mid grey in Oklab lightness.
    let bottom = image.pixel(75, 95)[0];
    assert!((90..=140).contains(&bottom), "{bottom}");
}

#[test]
fn a_dark_ramp_has_no_bands_on_an_8_bit_target() {
    // L 0.13 -> 0.17 across 1024 px is only a dozen 8-bit levels: rounded
    // without dither, it would show as ~90 px wide flat bands whose mean
    // is off by up to half a level.
    let (from, to) = (Oklch::new(0.13, 0.03, 283.0), Oklch::new(0.17, 0.03, 300.0));
    let image = shot(1024.0, 64.0, 1.0, move |_| {
        el().fill_width().fill_height().fill(
            Gradient::horizontal().stop(0.0, Paint::Raw(from, 1.0)).stop(1.0, Paint::Raw(to, 1.0)),
        )
    });
    let (a, b) = (from.to_oklab(), to.to_oklab());
    let mut worst = 0.0f32;
    let mut worst_rounded = 0.0f32;
    for x in 0..1024u32 {
        let t = (x as f32 + 0.5) / 1024.0;
        let want = color::oklab_to_srgb(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        let want = [want.0, want.1, want.2].map(|v| v * 255.0);
        for (c, want) in want.into_iter().enumerate() {
            let mean = (0..64).map(|y| image.pixel(x, y)[c] as f32).sum::<f32>() / 64.0;
            worst = worst.max((mean - want).abs());
            worst_rounded = worst_rounded.max((want.round() - want).abs());
        }
    }
    assert!(worst_rounded > 0.45, "the ramp is fine enough to band if rounded: {worst_rounded}");
    assert!(worst < 0.3, "dithered column means track the true ramp: off by {worst} levels");
}

/// `.undithered()` turns the noise off: every row of the same dark ramp is
/// identical, and each pixel is the true ramp rounded to its nearest level.
#[test]
fn an_undithered_ramp_is_the_ramp_rounded() {
    let (from, to) = (Oklch::new(0.13, 0.03, 283.0), Oklch::new(0.17, 0.03, 300.0));
    let ramp = move |dither: bool| {
        move |_: &mut Cx| {
            let g = Gradient::horizontal().stop(0.0, Paint::Raw(from, 1.0)).stop(1.0, Paint::Raw(to, 1.0));
            el().fill_width().fill_height().fill(if dither { g } else { g.undithered() })
        }
    };
    let plain = shot(1024.0, 8.0, 1.0, ramp(false));
    let row = |image: &Image, y: u32| (0..1024).map(|x| image.pixel(x, y)).collect::<Vec<_>>();
    for y in 1..8 {
        assert_eq!(row(&plain, 0), row(&plain, y), "row {y} carries no noise");
    }
    let (a, b) = (from.to_oklab(), to.to_oklab());
    for x in 0..1024u32 {
        let t = (x as f32 + 0.5) / 1024.0;
        let want = color::oklab_to_srgb(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        for (c, want) in [want.0, want.1, want.2].into_iter().enumerate() {
            let got = plain.pixel(x, 0)[c] as f32;
            assert!((got - want * 255.0).abs() <= 0.51, "x {x} channel {c}: {got} vs {}", want * 255.0);
        }
    }
    let dithered = shot(1024.0, 8.0, 1.0, ramp(true));
    assert!((1..8).any(|y| row(&dithered, 0) != row(&dithered, y)), "the default still dithers");
}

#[test]
fn borders_take_gradients() {
    let image = shot(60.0, 60.0, 1.0, |_| {
        at(10.0, 10.0, el().size(40.0, 40.0).border(4.0, Gradient::vertical().stop(0.0, Paint::white(1.0)).stop(1.0, Paint::white(0.2))))
    });
    let top = alpha(&image, 30, 11);
    let bottom = alpha(&image, 30, 48);
    assert!(top > 0.9 && bottom < 0.35, "top {top} bottom {bottom}");
    assert_eq!(image.pixel(30, 30)[3], 0, "a border without a fill leaves the middle empty");
}

// --- Shadows ---------------------------------------------------------------

#[test]
fn a_drop_shadow_is_the_exact_gaussian_of_its_box() {
    // A 40x30 box at (40, 40), shadow 0.8 black, offset (3, 6), blur 16
    // (sigma 8), spread 2. Outside the box the target holds only shadow.
    let image = shot(140.0, 140.0, 1.0, |_| {
        at(40.0, 40.0, el().size(40.0, 30.0).fill(hex("#ffffff")).shadow(Shadow::drop(6.0, 16.0).x(3.0).spread(2.0).paint(Paint::black(0.8))))
    });
    let (x0, y0, x1, y1) = (40.0 + 3.0 - 2.0, 40.0 + 6.0 - 2.0, 80.0 + 3.0 + 2.0, 70.0 + 6.0 + 2.0);
    let sigma = 8.0;
    let mut worst = 0.0f32;
    for (px, py) in [(20, 50), (100, 60), (60, 100), (90, 95), (30, 30), (85, 25), (36, 72), (60, 82)] {
        let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
        let want = 0.8 * (phi((x1 - x) / sigma) - phi((x0 - x) / sigma)) * (phi((y1 - y) / sigma) - phi((y0 - y) / sigma));
        worst = worst.max((alpha(&image, px, py) - want).abs());
    }
    assert!(worst <= 1.5 / 255.0, "off the closed form by {} levels", worst * 255.0);
    // Past 3 sigma the shadow is gone: nothing at all is drawn there.
    for (px, py) in [(5, 5), (130, 50), (60, 135)] {
        assert_eq!(image.pixel(px, py)[3], 0);
    }
}

/// `Falloff::Gpui` on the CPU, adapted from gpui_wgpu's `fs_shadow`: alpha at device point `p`
/// (from the shadow rect's center), for half size `half`, one corner radius
/// and deviation `sigma`, all in device pixels.
fn gpui_shadow_alpha(p: [f32; 2], half: [f32; 2], corner: f32, sigma: f32) -> f32 {
    let erf = |v: f32| {
        let a = v.abs();
        let r1 = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
        let r2 = r1 * r1;
        v.signum() - v.signum() / (r2 * r2)
    };
    let gaussian = |x: f32| (-(x * x) / (2.0 * sigma * sigma)).exp() / ((2.0 * 3.1415926f32).sqrt() * sigma);
    let along_x = |x: f32, y: f32| {
        let delta = (half[1] - corner - y.abs()).min(0.0);
        let curved = half[0] - corner + (corner * corner - delta * delta).max(0.0).sqrt();
        let k = 0.5f32.sqrt() / sigma;
        (0.5 + 0.5 * erf((x + curved) * k)) - (0.5 + 0.5 * erf((x - curved) * k))
    };
    let (low, high) = (p[1] - half[1], p[1] + half[1]);
    let (start, end) = ((-3.0 * sigma).clamp(low, high), (3.0 * sigma).clamp(low, high));
    let step = (end - start) / 4.0;
    let mut y = start + step * 0.5;
    let mut alpha = 0.0;
    for _ in 0..4 {
        alpha += along_x(p[0], p[1] - y) * gaussian(y) * step;
        y += step;
    }
    alpha
}

/// `Falloff::Gpui` on a 60x40 rounded box at 2x (black 0.25, offset (0, 1),
/// blur 6, so a deviation of 3 points), shown under its own fill. Matches the
/// CPU mirror everywhere sampled, and differs from the exact falloff.
#[test]
fn gpui_falloff_matches_its_mirror() {
    let scale = 2.0;
    let shadowed = move |falloff: Falloff| {
        move |_: &mut Cx| {
            at(20.0, 20.0, el().size(60.0, 40.0).radius(10.0).shadow(Shadow::drop(1.0, 6.0).falloff(falloff).show_under()))
        }
    };
    let gpui = shot(100.0, 80.0, scale, shadowed(Falloff::Gpui));
    let exact = shot(100.0, 80.0, scale, shadowed(Falloff::Exact));
    // The shadow rect in device pixels: the box moved down 1 pt.
    let (cx, cy, half) = ((20.0 + 30.0) * scale, (20.0 + 1.0 + 20.0) * scale, [30.0 * scale, 20.0 * scale]);
    let mut differs = false;
    for (px, py) in [(30u32, 30u32), (100, 34), (40, 130), (160, 130), (100, 150), (34, 82), (170, 82), (100, 82), (44, 46)] {
        let p = [px as f32 + 0.5 - cx, py as f32 + 0.5 - cy];
        let want = 0.25 * gpui_shadow_alpha(p, half, 10.0 * scale, 3.0 * scale);
        let got = alpha(&gpui, px, py);
        assert!((got - want).abs() <= 1.0 / 255.0, "({px}, {py}): {} vs {} levels", got * 255.0, want * 255.0);
        differs |= gpui.pixel(px, py) != exact.pixel(px, py);
    }
    assert!(differs, "the two falloffs are different curves");
}

#[test]
fn rounded_shadows_match_a_numeric_convolution_per_corner() {
    let radii = [18.0f32, 2.0, 10.0, 0.0];
    let image = shot(120.0, 120.0, 1.0, move |_| {
        at(30.0, 30.0, el().size(60.0, 50.0).radii(radii).fill(hex("#ffffff")).shadow(Shadow::drop(0.0, 12.0).paint(Paint::black(1.0))))
    });
    // Brute-force: the rounded box (radii clockwise from top-left)
    // convolved with a sigma-6 Gaussian, on a 1/4 px grid.
    let sigma = 6.0f32;
    let inside = |x: f32, y: f32| -> bool {
        let (lx, ly) = (x - 30.0, y - 30.0);
        if !(0.0..60.0).contains(&lx) || !(0.0..50.0).contains(&ly) {
            return false;
        }
        let corners = [(radii[0], 0.0, 0.0), (radii[1], 60.0, 0.0), (radii[2], 60.0, 50.0), (radii[3], 0.0, 50.0)];
        for (r, cx, cy) in corners {
            let (ox, oy) = (if cx == 0.0 { r } else { cx - r }, if cy == 0.0 { r } else { cy - r });
            let dx = if cx == 0.0 { ox - lx } else { lx - ox };
            let dy = if cy == 0.0 { oy - ly } else { ly - oy };
            if dx > 0.0 && dy > 0.0 && dx * dx + dy * dy > r * r {
                return false;
            }
        }
        true
    };
    let reference = |x: f32, y: f32| -> f32 {
        let step = 0.25;
        let reach = 4.0 * sigma;
        let mut sum = 0.0;
        let mut weight = 0.0;
        // Midpoints of a 1/4 px grid, so the box edges are not biased.
        let mut v = -reach + step / 2.0;
        while v < reach {
            let mut u = -reach + step / 2.0;
            while u < reach {
                let g = (-(u * u + v * v) / (2.0 * sigma * sigma)).exp();
                weight += g;
                if inside(x + u, y + v) {
                    sum += g;
                }
                u += step;
            }
            v += step;
        }
        sum / weight
    };
    let mut worst = 0.0f32;
    // Around the big top-left corner, the sharp top-right one and the
    // bottom-right one, outside the box.
    for (px, py) in [(26, 26), (31, 24), (24, 33), (93, 27), (94, 84), (88, 85), (25, 85), (60, 86), (60, 24)] {
        let want = reference(px as f32 + 0.5, py as f32 + 0.5);
        worst = worst.max((alpha(&image, px, py) - want).abs());
    }
    assert!(worst <= 2.0 / 255.0, "off the numeric convolution by {} levels", worst * 255.0);
}

/// A rounded box's coverage convolved with a Gaussian, brute force on a
/// 1/4 px grid out to four sigma: `rect` is `[x, y, w, h]`, radii clockwise
/// from top-left.
fn numeric_shadow(rect: [f32; 4], radii: [f32; 4], sigma: f32, x: f32, y: f32) -> f32 {
    let [bx, by, bw, bh] = rect;
    let inside = |x: f32, y: f32| -> bool {
        let (lx, ly) = (x - bx, y - by);
        if !(0.0..bw).contains(&lx) || !(0.0..bh).contains(&ly) {
            return false;
        }
        let corners = [(radii[0], 0.0, 0.0), (radii[1], bw, 0.0), (radii[2], bw, bh), (radii[3], 0.0, bh)];
        for (r, cx, cy) in corners {
            let (ox, oy) = (if cx == 0.0 { r } else { cx - r }, if cy == 0.0 { r } else { cy - r });
            let dx = if cx == 0.0 { ox - lx } else { lx - ox };
            let dy = if cy == 0.0 { oy - ly } else { ly - oy };
            if dx > 0.0 && dy > 0.0 && dx * dx + dy * dy > r * r {
                return false;
            }
        }
        true
    };
    let (step, reach) = (0.25, 4.0 * sigma);
    let (mut sum, mut weight) = (0.0, 0.0);
    let mut v = -reach + step / 2.0;
    while v < reach {
        let mut u = -reach + step / 2.0;
        while u < reach {
            let g = (-(u * u + v * v) / (2.0 * sigma * sigma)).exp();
            weight += g;
            if inside(x + u, y + v) {
                sum += g;
            }
            u += step;
        }
        v += step;
    }
    sum / weight
}

/// A large shadow takes closed forms away from its corners (rows clear of
/// them, and columns four sigma clear of them); those stay on the exact
/// convolution, and meet the integrated corner bands without a seam.
#[test]
fn a_large_rounded_shadow_is_exact_along_its_edges_and_at_its_corners() {
    let (rect, radii, sigma) = ([40.0f32, 40.0, 240.0, 200.0], [16.0f32, 16.0, 16.0, 16.0], 8.0f32);
    let image = shot(320.0, 280.0, 1.0, move |_| {
        at(40.0, 40.0, el().size(240.0, 200.0).radius(16.0).fill(hex("#ffffff")).shadow(Shadow::drop(0.0, 16.0).paint(Paint::black(1.0))))
    });
    let mut worst = (0.0f32, (0, 0));
    // Beside the box at mid-height (rows clear), above and below it at
    // mid-width (columns clear), by a corner (integrated), and along the top
    // edge across where the closed form hands over to the integral.
    let mut points = vec![(30, 140), (20, 140), (290, 120), (160, 30), (160, 252), (100, 34), (34, 34), (286, 246), (36, 60), (57, 38), (60, 37), (262, 243)];
    points.extend((60..110).step_by(3).map(|x| (x, 33)));
    for (px, py) in points {
        let want = numeric_shadow(rect, radii, sigma, px as f32 + 0.5, py as f32 + 0.5);
        let off = (alpha(&image, px, py) - want).abs();
        if off > worst.0 {
            worst = (off, (px, py));
        }
    }
    assert!(worst.0 <= 2.0 / 255.0, "off the numeric convolution by {} levels at {:?}", worst.0 * 255.0, worst.1);
}

#[test]
fn shadows_are_knocked_out_under_translucent_fills_unless_asked() {
    let view = |under: bool| {
        move |_: &mut Cx| {
            let shadow = Shadow::drop(0.0, 16.0).paint(Paint::black(0.8));
            at(20.0, 20.0, el().size(40.0, 40.0).fill(Paint::white(0.2)).shadow(if under { shadow.show_under() } else { shadow }))
        }
    };
    let knocked = shot(80.0, 80.0, 1.0, view(false));
    let shown = shot(80.0, 80.0, 1.0, view(true));
    assert!((alpha(&knocked, 40, 40) - 0.2).abs() < 1.5 / 255.0, "only the fill: {}", alpha(&knocked, 40, 40));
    assert!(alpha(&shown, 40, 40) > 0.5, "the shadow shows through: {}", alpha(&shown, 40, 40));
    // Outside, both have the same shadow.
    assert_eq!(knocked.pixel(15, 40), shown.pixel(15, 40));
}

#[test]
fn inner_shadows_darken_the_rim_inside_only() {
    let image = shot(80.0, 80.0, 1.0, |_| {
        at(20.0, 20.0, el().size(40.0, 40.0).radius(8.0).fill(hex("#ffffff")).shadow(Shadow::inner(4.0, 8.0).paint(Paint::black(0.6))))
    });
    let middle = image.pixel(40, 45)[0];
    let top = image.pixel(40, 21)[0];
    assert!(middle >= 250, "the middle is untouched: {middle}");
    assert!(top < 200, "the top rim is in shade: {top}");
    assert!(image.pixel(40, 58)[0] > top, "light comes from above: the bottom is lighter");
    assert_eq!(image.pixel(40, 15)[3], 0, "nothing is drawn outside");
}

// --- Edges -----------------------------------------------------------------

#[test]
fn corners_are_per_corner_and_squircles_differ_from_circles() {
    let image = shot(120.0, 50.0, 1.0, |_| {
        row().gap(10.0).padding(5.0).children([
            el().size(40.0, 40.0).radii([0.0, 20.0, 0.0, 20.0]).fill(hex("#ffffff")),
            el().size(30.0, 30.0).radius(12.0).fill(hex("#ffffff")),
            el().size(30.0, 30.0).radius(12.0).squircle().fill(hex("#ffffff")),
        ])
    });
    assert_eq!(image.pixel(5, 5)[3], 255, "square top-left");
    assert_eq!(image.pixel(44, 5)[3], 0, "round top-right");
    assert_eq!(image.pixel(44, 44)[3], 255, "square bottom-right");
    assert_eq!(image.pixel(5, 44)[3], 0, "round bottom-left");
    // Same box and radius, round vs squircle: the corners differ.
    let differs = (0..12).flat_map(|y| (0..12).map(move |x| (x, y))).any(|(x, y)| {
        image.pixel(55 + x, 5 + y)[3].abs_diff(image.pixel(95 + x, 5 + y)[3]) > 20
    });
    assert!(differs, "a squircle corner is not a circular arc");
}

#[test]
fn fill_cut_and_clip_agree_on_a_squircle_shape() {
    let shape = |el: El| el.size(50.0, 40.0).radii([16.0, 6.0, 20.0, 10.0]).squircle();
    let fill = shot(70.0, 60.0, 2.0, move |_| at(10.0, 10.0, shape(el()).fill(hex("#ffffff"))));
    let cut = shot(70.0, 60.0, 2.0, move |_| {
        stack().fill_width().fill_height().child(el().fill_width().fill_height().fill(hex("#ffffff"))).child(shape(el()).offset(10.0, 10.0).cut())
    });
    let clip = shot(70.0, 60.0, 2.0, move |_| {
        at(10.0, 10.0, shape(stack()).clip().child(el().size(50.0, 40.0).fill(hex("#ffffff"))))
    });
    let mut edge = 0;
    for y in 0..120 {
        for x in 0..140 {
            let f = fill.pixel(x, y)[3] as i32;
            assert!((f + cut.pixel(x, y)[3] as i32 - 255).abs() <= 1, "fill + cut at ({x},{y})");
            assert!((f - clip.pixel(x, y)[3] as i32).abs() <= 1, "fill vs clip at ({x},{y})");
            if f > 0 && f < 255 {
                edge += 1;
            }
        }
    }
    assert!(edge > 40, "the shape has antialiased edges: {edge}");
}

#[test]
fn hairlines_are_one_device_pixel_at_any_scale() {
    for scale in [1.0f32, 1.5, 2.0, 3.0] {
        let image = shot(60.0, 40.0, scale, |_| at(10.3, 10.3, el().size(30.2, 20.0).hairline(Paint::white(1.0))));
        let row = (25.0 * scale) as u32;
        let lit: Vec<(u32, u8)> = (0..image.width).map(|x| (x, image.pixel(x, row)[3])).filter(|(_, a)| *a > 0).collect();
        assert_eq!(lit.len(), 2, "at {scale}x one column per side: {lit:?}");
        assert!(lit.iter().all(|(_, a)| *a == 255), "at {scale}x fully covered, not smeared: {lit:?}");
        let col = (25.0 * scale) as u32;
        let lit = (0..image.height).filter(|&y| image.pixel(col, y)[3] > 0).count();
        assert_eq!(lit, 2, "at {scale}x one row top and bottom");
    }
}

#[test]
fn borders_sit_inside_centered_or_outside() {
    let columns = |place: BorderPlace| {
        let image = shot(80.0, 80.0, 1.0, move |_| at(20.0, 20.0, el().size(40.0, 40.0).border(4.0, Paint::white(1.0)).border_place(place)));
        (0..40).filter(|&x| image.pixel(x, 40)[3] == 255).collect::<Vec<u32>>()
    };
    assert_eq!(columns(BorderPlace::Inside), (20..24).collect::<Vec<_>>());
    assert_eq!(columns(BorderPlace::Center), (18..22).collect::<Vec<_>>());
    assert_eq!(columns(BorderPlace::Outside), (16..20).collect::<Vec<_>>());
}

// --- Backdrops -------------------------------------------------------------

/// White left of x = 50, black right of it, opaque.
fn edge_stage(child: El) -> El {
    stack()
        .fill_width()
        .fill_height()
        .child(row().fill_width().fill_height().children([el().width(50.0).fill_height().fill(hex("#ffffff")), el().grow().fill_height().fill(hex("#000000"))]))
        .child(child)
}

#[test]
fn backdrop_blur_is_a_gaussian_of_the_asked_radius() {
    for radius in [4.0f32, 12.0, 30.0] {
        let image = shot(100.0, 60.0, 1.0, move |_| edge_stage(el().size(100.0, 60.0).backdrop(Backdrop::blur(radius))));
        let mut worst = 0.0f32;
        for x in 0..100u32 {
            let want = 1.0 - phi((x as f32 + 0.5 - 50.0) / radius);
            // Only where the blur does not reach the box edges.
            if (x as f32) < 3.0 * radius.min(16.0) || x as f32 > 100.0 - 3.0 * radius.min(16.0) {
                continue;
            }
            // Secant blends in non-linear sRGB, and blurs the same way.
            let got = premul(&image, x, 30, 0);
            worst = worst.max((got - want).abs());
        }
        assert!(worst < 2.0 / 255.0, "blur {radius}: profile off the Gaussian by {worst}");
    }
}

#[test]
fn backdrop_blur_does_not_shimmer_when_content_moves_one_pixel() {
    let stage = |shift: f32| {
        move |_: &mut Cx| {
            stack().fill_width().fill_height().fill(hex("#202030")).children([
                el().size(6.0, 70.0).offset(40.0 + shift, 15.0).fill(hex("#ffffff")),
                el().size(20.0, 20.0).offset(70.0 + shift, 30.0).radius(10.0).fill(hex("#ff4060")),
                el().size(1.0, 70.0).offset(100.0 + shift, 15.0).fill(hex("#40ff80")),
                el().size(120.0, 80.0).offset(20.0, 10.0).backdrop(Backdrop::blur(20.0)),
            ])
        }
    };
    for scale in [1.0f32, 2.0] {
        let a = shot(160.0, 100.0, scale, stage(0.0));
        let b = shot(160.0, 100.0, scale, stage(1.0 / scale));
        let mut worst = 0u8;
        for y in (20.0 * scale) as u32..(80.0 * scale) as u32 {
            for x in (30.0 * scale) as u32..(130.0 * scale) as u32 {
                for c in 0..3 {
                    worst = worst.max(b.pixel(x + 1, y)[c].abs_diff(a.pixel(x, y)[c]));
                }
            }
        }
        assert!(worst <= 3, "at {scale}x a one-pixel move changes the blur by {worst} levels, not just moves it");
    }
}

#[test]
fn backdrops_keep_a_transparent_target_transparent_and_premultiplied() {
    let image = shot(120.0, 60.0, 1.0, |_| {
        stack().fill_width().fill_height().children([
            el().size(40.0, 60.0).fill(hex("#3070ff")),
            el().size(120.0, 60.0).backdrop(Backdrop::blur(6.0).saturate(1.5)),
        ])
    });
    assert_eq!(image.pixel(110, 30), [0, 0, 0, 0], "nothing under it, nothing over it");
    assert_eq!(image.pixel(10, 30)[3], 255, "opaque content stays opaque");
    // Across the blurred edge alpha falls smoothly and color stays in range
    // (a straight-alpha read of a premultiplied overflow would saturate).
    let alphas: Vec<u8> = (30..60).map(|x| image.pixel(x, 30)[3]).collect();
    assert!(alphas.windows(2).all(|w| w[1] <= w[0]), "{alphas:?}");
    assert!(alphas.iter().any(|a| *a > 20 && *a < 235));
    for x in 30..60 {
        let [r, g, b, a] = image.pixel(x, 30);
        if a > 8 {
            let blue = Oklch::from_hex("#3070ff").unwrap().to_srgb();
            assert!((b as f32 / 255.0 - blue.2).abs() < 0.12, "x {x}: {r} {g} {b} {a}");
        }
    }
    // Over a flat color a backdrop is that color, not the color over itself.
    let flat = shot(40.0, 40.0, 1.0, |_| {
        stack().fill_width().fill_height().fill(Paint::Raw(Oklch::from_hex("#3070ff").unwrap(), 0.5)).child(el().size(40.0, 40.0).backdrop(Backdrop::blur(8.0)))
    });
    assert!((flat.pixel(20, 20)[3] as i32 - 128).abs() <= 1, "alpha {}", flat.pixel(20, 20)[3]);
}

#[test]
fn backdrops_respect_clips_shapes_and_nesting() {
    // Clipped: a backdrop half outside its clip changes nothing outside.
    let bare = shot(100.0, 60.0, 1.0, |_| edge_stage(el()));
    let clipped = shot(100.0, 60.0, 1.0, |_| {
        edge_stage(stack().size(60.0, 60.0).clip().child(el().size(100.0, 60.0).backdrop(Backdrop::blur(10.0))))
    });
    for x in 61..100 {
        assert_eq!(clipped.pixel(x, 30), bare.pixel(x, 30), "outside the clip at x {x}");
    }
    assert_ne!(clipped.pixel(52, 30), bare.pixel(52, 30), "inside the clip the edge is blurred");
    // Shaped: the corner outside a squircle backdrop is untouched.
    let shaped = shot(100.0, 60.0, 1.0, |_| {
        edge_stage(el().size(60.0, 60.0).offset(20.0, 0.0).radius(24.0).squircle().backdrop(Backdrop::blur(10.0)))
    });
    assert_eq!(shaped.pixel(78, 1), bare.pixel(78, 1));
    // Nested: the inner backdrop sees the outer one's darkening.
    let nested = shot(100.0, 60.0, 1.0, |_| {
        stack().fill_width().fill_height().fill(hex("#ffffff")).child(
            stack()
                .size(80.0, 50.0)
                .offset(10.0, 5.0)
                .backdrop(Backdrop::blur(4.0).tint(Paint::black(0.5)))
                .child(el().size(40.0, 30.0).offset(20.0, 10.0).backdrop(Backdrop::blur(4.0))),
        )
    });
    let inner = nested.pixel(50, 30)[0];
    assert!((100..=150).contains(&inner), "inner backdrop over the darkened outer one: {inner}");
}

/// A glass panel fading in (a popover's opacity spring) blurs what is under
/// it at every step of the fade: the faded group is the full-opacity glass
/// blended over the sharp page, never the sharp page through an empty layer
/// with the blur popping on at the end.
#[test]
fn a_fading_backdrop_blurs_what_is_under_the_fading_group() {
    let stripes = || {
        row().fill_width().fill_height().children((0..30).map(|i| el().width(4.0).fill_height().fill(hex(if i % 2 == 0 { "#ffffff" } else { "#000000" }))))
    };
    let glass = move |opacity: Option<f32>| {
        move |_: &mut Cx| {
            let panel = el().size(80.0, 40.0).backdrop(Backdrop::blur(8.0));
            let panel = match opacity {
                Some(v) => stack().size(80.0, 40.0).offset(20.0, 10.0).opacity(v).child(panel),
                None => stack().size(80.0, 40.0).offset(20.0, 10.0).child(panel),
            };
            stack().fill_width().fill_height().child(stripes()).child(panel)
        }
    };
    let bare = shot(120.0, 60.0, 1.0, move |_| stack().fill_width().fill_height().child(stripes()));
    let full = shot(120.0, 60.0, 1.0, glass(None));
    for v in [0.25f32, 0.5, 0.75] {
        let faded = shot(120.0, 60.0, 1.0, glass(Some(v)));
        let mut worst = 0.0f32;
        for y in 20..40u32 {
            for x in 40..80u32 {
                let (b, f) = (bare.pixel(x, y)[0] as f32, full.pixel(x, y)[0] as f32);
                // The full glass is blurred: mid gray, not a stripe.
                assert!((60.0..=195.0).contains(&f), "opacity 1 at ({x},{y}) is not blurred: {f}");
                let want = v * f + (1.0 - v) * b;
                let got = faded.pixel(x, y)[0] as f32;
                assert_eq!(faded.pixel(x, y)[3], 255, "the faded glass over an opaque page stays opaque");
                worst = worst.max((got - want).abs());
            }
        }
        assert!(worst <= 6.0, "opacity {v}: the faded glass is off the blended blur by {worst} levels");
    }
}

// --- Grain, groups, transforms --------------------------------------------

#[test]
fn grain_moves_with_its_element() {
    let at_x = |x: f32| shot(80.0, 40.0, 1.0, move |_| at(x, 5.0, el().size(30.0, 30.0).fill(hex("#606060")).grain(0.25)));
    let a = at_x(10.0);
    let b = at_x(13.0);
    let mut spread = Vec::new();
    for y in 6..34 {
        for x in 11..39 {
            let (p, q) = (a.pixel(x, y)[0], b.pixel(x + 3, y)[0]);
            assert!(p.abs_diff(q) <= 2, "grain at local ({x},{y}): {p} vs {q}");
            spread.push(p as f32);
        }
    }
    let mean = spread.iter().sum::<f32>() / spread.len() as f32;
    let sd = (spread.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / spread.len() as f32).sqrt();
    assert!(sd > 4.0, "the grain is visible: sd {sd}");
}

#[test]
fn group_opacity_fades_the_group_not_each_child() {
    let image = shot(100.0, 60.0, 1.0, |_| {
        stack().size(100.0, 60.0).opacity(0.5).children([
            el().size(60.0, 40.0).fill(hex("#ff0000")),
            el().size(60.0, 40.0).offset(30.0, 20.0).fill(hex("#0000ff")),
        ])
    });
    // Where they overlap, only the top child shows, at half opacity.
    let [r, g, b, a] = image.pixel(45, 30);
    assert!((a as i32 - 128).abs() <= 1, "alpha {a}");
    assert!(r < 6 && g < 6 && b > 248, "{r} {g} {b}");
}

/// Two overlapping squares, red under blue, in a group at `opacity`,
/// 45 x 30 logical at (x, y).
fn faded_pair(x: f32, y: f32, opacity: f32) -> El {
    stack().size(45.0, 30.0).offset(x, y).opacity(opacity).children([
        el().size(30.0, 20.0).fill(hex("#ff0000")),
        el().size(30.0, 20.0).offset(15.0, 10.0).fill(hex("#0000ff")),
    ])
}

/// The pair at (x, y) at `scale`: the overlap shows only blue, the rest of
/// the red only red, both at `alpha`, and nothing just outside.
fn assert_faded_pair(image: &Image, x: f32, y: f32, scale: f32, alpha: f32, what: &str) {
    let px = |dx: f32, dy: f32| image.pixel(((x + dx) * scale) as u32, ((y + dy) * scale) as u32);
    let want = (alpha * 255.0).round() as i32;
    let [r, g, b, a] = px(22.0, 15.0);
    assert!((a as i32 - want).abs() <= 1 && r < 6 && g < 6 && b > 248, "{what}: overlap {r} {g} {b} {a}");
    for (dx, dy) in [(5.0, 5.0), (0.5, 0.5), (29.5, 0.5), (0.5, 19.5)] {
        let [r, g, b, a] = px(dx, dy);
        assert!((a as i32 - want).abs() <= 1 && r > 248 && g < 6 && b < 6, "{what}: red at {dx} {dy}: {r} {g} {b} {a}");
    }
    assert_eq!(px(-2.0, 5.0)[3], 0, "{what}: left of it");
    assert_eq!(px(40.0, 5.0)[3], 0, "{what}: right of the red, above the blue");
}

#[test]
fn small_group_opacities_share_a_sheet_and_skip_the_canvas() {
    let view = |_: &mut Cx| stack().fill_width().fill_height().children([faded_pair(20.0, 10.0, 0.5), faded_pair(110.0, 55.0, 0.5)]);
    let mut ui = Ui::new(theme(), view);
    ui.frame(170.0, 100.0, 0.0);
    let mut headless = Headless::new().expect("a GPU");
    let image = headless.render(ui.scene(), 170.0, 100.0, 2.0).unwrap();
    let stats = headless.stats();
    assert_eq!((stats.layers, stats.canvas, stats.passes), (2, false, 2), "the sheet, then the target: {stats:?}");
    assert_faded_pair(&image, 20.0, 10.0, 2.0, 0.5, "first");
    assert_faded_pair(&image, 110.0, 55.0, 2.0, 0.5, "second");
}

#[test]
fn group_opacities_that_overlap_or_nest_still_fade_as_groups() {
    // Overlapping bounds: one goes on the sheet, the other through the
    // canvas, and the one drawn later is over the other.
    let image = shot(120.0, 70.0, 2.0, |_| stack().fill_width().fill_height().children([faded_pair(10.0, 10.0, 0.5), faded_pair(40.0, 30.0, 1.0 / 3.0)]));
    assert_faded_pair(&image, 10.0, 10.0, 2.0, 0.5, "under");
    let [r, g, b, a] = image.pixel(2 * (40 + 22), 2 * (30 + 15));
    assert!((a as i32 - 85).abs() <= 1 && r < 6 && g < 6 && b > 248, "over: {r} {g} {b} {a}");
    // Where both groups paint: the later group's red at a third over the
    // earlier one's blue at a half, so alpha 2/3 and red and blue alike.
    let [r, g, b, a] = image.pixel(2 * 47, 2 * 35);
    assert!((a as i32 - 170).abs() <= 2 && (r as i32 - 128).abs() <= 3 && (b as i32 - 128).abs() <= 3 && g < 6, "both: {r} {g} {b} {a}");
    // Nested: the inner group, on the sheet, lands in the outer one's layer.
    let image = shot(120.0, 70.0, 2.0, |_| {
        stack().fill_width().fill_height().child(
            stack().size(100.0, 60.0).offset(5.0, 5.0).opacity(0.5).children([el().size(4.0, 4.0).fill(hex("#00ff00")), faded_pair(30.0, 20.0, 0.5)]),
        )
    });
    assert_faded_pair(&image, 35.0, 25.0, 2.0, 0.25, "nested");
    assert!(image.pixel(12, 12)[1] > 248, "the outer group's own child");
}

#[test]
fn a_backdrop_frame_is_drawn_straight_into_the_target() {
    let render = |after: bool| {
        let mut ui = Ui::new(theme(), move |_| {
            stack().fill_width().fill_height().fill(hex("#334455")).children(
                [Some(el().size(40.0, 40.0).offset(10.25, 10.25).radius(9.0).backdrop(Backdrop::blur(6.0)).fill(Paint::white(0.1))), after.then(|| el().size(20.0, 20.0).offset(30.0, 30.0).fill(hex("#ff0000")))]
                    .into_iter()
                    .flatten(),
            )
        });
        ui.frame(80.0, 80.0, 0.0);
        let mut headless = Headless::new().expect("a GPU");
        let image = headless.render(ui.scene(), 80.0, 80.0, 2.0).unwrap();
        (image, headless.stats())
    };
    let (_, alone) = render(false);
    let (image, after) = render(true);
    assert!(!alone.canvas && alone.chains == 1, "{alone:?}");
    // What the chain reads is drawn into a canvas of just that, and then the
    // whole frame into the target: blur 6 at 2x halves twice, so that
    // canvas (drawn at half size, the first halving), one downsample, two
    // blurs and the target.
    assert_eq!(after.passes, alone.passes, "{after:?}");
    assert_eq!(after.passes, 5, "{after:?}");
    assert_eq!(image.pixel(2 * 45, 2 * 45), [255, 0, 0, 255], "the fill is over the backdrop");
    // Over an opaque stage the backdrop's antialiased rim stays opaque: its
    // erase and additive composite replace the pixels under it exactly.
    for y in 0..160 {
        for x in 0..160 {
            assert_eq!(image.pixel(x, y)[3], 255, "at {x} {y}");
        }
    }
}

#[test]
fn backdrops_are_the_same_with_or_without_the_full_canvas() {
    // Backdrops of every chain depth, one against the target's far corner
    // (where the blur clamps to the target's edge), over stripes.
    let scene = |canvas: bool| {
        move |_: &mut Cx| {
            let stripes = (0..12).map(|i| el().size(8.0, 120.0).offset(16.0 * i as f32, 0.0).fill(hex(if i % 3 == 0 { "#ff4020" } else { "#2060ff" })));
            let tiles = [(1.0, 10.0, 10.0), (4.0, 60.0, 30.0), (20.0, 150.0, 80.0)]
                .map(|(blur, x, y)| el().size(40.0, 40.0).offset(x, y).radius(6.0).backdrop(Backdrop::blur(blur)).fill(Paint::white(0.1)));
            // A group with a group inside cannot go on the sheet, so it puts
            // the frame on the full canvas; it is far from the tiles.
            let nested = stack().size(10.0, 10.0).offset(100.0, 5.0).opacity(0.5).child(el().size(4.0, 4.0).opacity(0.5).child(el().size(4.0, 4.0).fill(hex("#00ff00"))));
            stack().fill_width().fill_height().fill(hex("#101820")).children(canvas.then_some(nested)).children(stripes).children(tiles)
        }
    };
    let render = |canvas: bool| {
        let mut ui = Ui::new(theme(), scene(canvas));
        ui.frame(190.0, 120.0, 0.0);
        let mut headless = Headless::new().expect("a GPU");
        let image = headless.render(ui.scene(), 190.0, 120.0, 2.0).unwrap();
        (image, headless.stats())
    };
    let (direct, stats) = render(false);
    assert!(!stats.canvas && stats.chains == 3, "{stats:?}");
    let (canvas, stats) = render(true);
    // The sheet; the canvas, the group's layer and the canvas again; the
    // three chains (twelve passes) with the first two tiles drawn on the
    // canvas between them; and the blit, the last tile drawn in its pass.
    assert!(stats.canvas, "{stats:?}");
    assert_eq!(stats.passes, 1 + 3 + 12 + 2 + 1, "{stats:?}");
    let mut worst = 0;
    for y in 0..240 {
        for x in 0..380 {
            if (190..230).contains(&x) && y < 40 {
                continue;
            }
            let (a, b) = (direct.pixel(x, y), canvas.pixel(x, y));
            let d = (0..4).map(|c| (a[c] as i32 - b[c] as i32).abs()).max().unwrap();
            worst = worst.max(d);
            assert!(d <= 2, "at {x} {y}: {a:?} vs {b:?}");
        }
    }
    eprintln!("worst channel difference {worst}");
}

#[test]
fn a_backdrop_canvas_drawn_at_half_size_blurs_like_the_full_one() {
    // When every backdrop's blur halves the frame at least once, what they
    // read is drawn straight at half size. Against the same frame on the
    // full-size canvas (which halves it by averaging): stripes, text, a
    // hairline, gradients and shadowed cards (of both falloffs), and a
    // layer on the sheet, all under glass of three chain depths, the first
    // refracting and under the second; then one small pane far from the
    // frame's top left, so the canvas starts away from it.
    let scene = |canvas: bool, far: bool| {
        move |_: &mut Cx| {
            let nested = stack().size(6.0, 6.0).offset(184.0, 114.0).opacity(0.5).child(el().size(4.0, 4.0).opacity(0.5).child(el().size(4.0, 4.0).fill(hex("#00ff00"))));
            let stripes = (0..12).map(|i| el().size(8.0, 120.0).offset(16.0 * i as f32, 0.0).fill(hex(if i % 3 == 0 { "#ff4020" } else { "#2060ff" })));
            if far {
                let pane = el().size(30.0, 20.0).offset(140.0, 80.0).radius(4.0).backdrop(Backdrop::blur(4.0)).fill(Paint::white(0.1));
                return stack().fill_width().fill_height().fill(hex("#101820")).children(canvas.then_some(nested)).children(stripes).child(pane);
            }
            let stripes = (0..12).map(|i| el().size(8.0, 120.0).offset(16.0 * i as f32, 0.0).fill(hex(if i % 3 == 0 { "#ff4020" } else { "#2060ff" })));
            let under = [
                el().size(1.0, 120.0).offset(97.0, 0.0).fill(hex("#ffffff")),
                el().size(60.0, 14.0).offset(8.0, 62.0).child(text("Glass over text")),
                el().size(40.0, 30.0).offset(120.0, 70.0).fill(hex("#ffffff")).shadow(Shadow::drop(4.0, 10.0).paint(Paint::black(0.8))),
                el().size(50.0, 20.0).offset(60.0, 95.0).fill(Gradient::horizontal().stop(0.0, hex("#00ff80")).stop(1.0, hex("#8000ff"))),
                stack().size(30.0, 30.0).offset(150.0, 20.0).opacity(0.6).child(el().size(30.0, 30.0).radius(15.0).fill(hex("#ffff00"))),
                el().size(21.0, 15.0).offset(71.0, 37.0).radius(3.0).fill(hex("#ffffff")).shadow(Shadow::drop(3.0, 6.0).falloff(Falloff::Gpui).paint(Paint::black(0.9))),
                el().size(41.0, 9.0).offset(19.0, 53.0).fill(Gradient::horizontal().interpolation(Interpolation::Gpui).stop(0.0, hex("#ffffff")).stop(1.0, hex("#000000"))),
            ];
            let tiles = [(4.0, 4.0, 52.0, 60.0, 30.0, 8.0), (12.0, 50.0, 20.0, 70.0, 60.0, 0.0), (30.0, 110.0, 50.0, 70.0, 60.0, 0.0)].map(|(blur, x, y, w, h, refract)| {
                el().size(w, h).offset(x, y).radius(6.0).backdrop(Backdrop::blur(blur).refract(refract)).fill(Paint::white(0.1))
            });
            // A group with a group inside cannot go on the sheet, so it puts
            // the frame on the full canvas; it is far from the tiles.
            stack().fill_width().fill_height().fill(hex("#101820")).children(canvas.then_some(nested)).children(stripes).children(under).children(tiles)
        }
    };
    for (scale, far) in [(1.0f32, false), (2.0, false), (1.0, true), (2.0, true)] {
        let render = |canvas: bool| {
            let mut ui = Ui::new(theme(), scene(canvas, far));
            ui.frame(190.0, 120.0, 0.0);
            let mut headless = Headless::new().expect("a GPU");
            let image = headless.render(ui.scene(), 190.0, 120.0, scale).unwrap();
            (image, headless.stats())
        };
        let (half, stats) = render(false);
        assert!(!stats.canvas && stats.chains == if far { 1 } else { 3 }, "{stats:?}");
        let (full, stats) = render(true);
        assert!(stats.canvas, "{stats:?}");
        let mut worst = 0;
        for y in 0..(120.0 * scale) as u32 {
            for x in 0..(190.0 * scale) as u32 {
                if x as f32 >= 180.0 * scale && y as f32 >= 110.0 * scale {
                    continue;
                }
                let (a, b) = (half.pixel(x, y), full.pixel(x, y));
                let d = (0..4).map(|c| (a[c] as i32 - b[c] as i32).abs()).max().unwrap();
                worst = worst.max(d);
            }
        }
        eprintln!("@{scale}x far {far}: worst channel difference {worst}");
        // 3, not 2: blur 4 at 1x, the narrowest blur drawn at half size,
        // where its texels are widest against the blur.
        assert!(worst <= 3, "@{scale}x (far {far}) the half-size canvas differs by {worst} levels");
    }
}

#[derive(Clone, Default)]
struct Moved {
    on: bool,
}

#[test]
fn transforms_and_colors_spring_without_rebuilding() {
    use std::cell::Cell;
    use std::rc::Rc;
    let builds = Rc::new(Cell::new(0));
    let counter = builds.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        counter.set(counter.get() + 1);
        let on = cx.read::<Moved>().on;
        stack().fill_width().fill_height().child(
            el().key("box")
                .size(20.0, 20.0)
                .translate(if on { 100.0 } else { 0.0 }, 0.0)
                .rotate(if on { 90.0 } else { 0.0 })
                .opacity(if on { 0.4 } else { 1.0 })
                .fill(if on { hex("#0000ff") } else { hex("#ff0000") })
                .animate(motion::SMOOTH),
        )
    });
    ui.frame(200.0, 40.0, DT);
    ui.update::<Moved>(|m| m.on = true);
    let mut seen = Vec::new();
    for _ in 0..8 {
        ui.frame(200.0, 40.0, DT);
        let quad = ui.scene().quads().last().unwrap();
        seen.push((quad.xf.0[4], quad.color));
    }
    let (tx, color) = seen[3];
    assert!(tx > 1.0 && tx < 99.0, "mid-flight translate {tx}");
    assert!(color[0] > 0.05 && color[2] > 0.05, "mid-flight color is between red and blue: {color:?}");
    ui.settle(200.0, 40.0, DT, 600);
    let quad = ui.scene().quads().last().unwrap();
    assert!((quad.color[2] - 0.4).abs() < 0.01, "lands on blue at 0.4: {:?}", quad.color);
    assert_eq!(builds.get(), 2, "one build per state change, none per frame");
}

// --- Images ----------------------------------------------------------------

/// `w` x `h`, left half red, right half blue.
fn halves(w: u32, h: u32) -> Bitmap {
    let mut rgba = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(if x < w / 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
    }
    Bitmap::from_rgba(w, h, rgba).unwrap()
}

#[test]
fn images_cover_contain_and_clip_to_their_corners() {
    let wide = halves(200, 100);
    let png = {
        // Round-trip through PNG bytes: the decoder path, not just raw RGBA.
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 200, 100);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(wide.pixels()).unwrap();
        drop(writer);
        Bitmap::from_png(&bytes).unwrap()
    };
    let image = shot(170.0, 60.0, 1.0, move |_| {
        row().gap(10.0).padding(5.0).children([
            image(&png).size(50.0, 50.0).fit(Fit::Cover),
            image(&wide).size(50.0, 50.0).fit(Fit::Contain),
            image(&wide).size(50.0, 50.0).fit(Fit::Cover).radius(14.0),
        ])
    });
    // Cover crops the sides: both halves still meet in the middle.
    assert_eq!(image.pixel(6, 30), [255, 0, 0, 255]);
    assert_eq!(image.pixel(53, 30), [0, 0, 255, 255]);
    assert_eq!(image.pixel(30, 6)[3], 255, "cover fills the whole box");
    // Contain letterboxes: 50x25 centered, empty above.
    assert_eq!(image.pixel(80, 10)[3], 0);
    assert_eq!(image.pixel(66, 30), [255, 0, 0, 255]);
    // The rounded one's corner is cut away, antialiased.
    assert_eq!(image.pixel(115, 5)[3], 0);
    assert_eq!(image.pixel(130, 30)[3], 255);
}

#[test]
fn the_image_atlas_evicts_when_full_and_keeps_drawing() {
    let solid = |r: u8, g: u8, b: u8| Bitmap::from_rgba(1000, 1000, [r, g, b, 255].repeat(1000 * 1000)).unwrap();
    let bitmaps: Vec<Bitmap> = (0..6).map(|i| solid(40 * i as u8, 255 - 40 * i as u8, 128)).collect();
    let mut headless = Headless::new().expect("a GPU");
    for frame in 0..3 {
        let pair = [bitmaps[frame * 2].clone(), bitmaps[frame * 2 + 1].clone()];
        let shown = pair.clone();
        let mut ui = Ui::new(theme(), move |_| row().children(shown.iter().map(|b| image(b).size(250.0, 250.0))));
        ui.frame(500.0, 250.0, 0.0);
        let image = headless.render(ui.scene(), 500.0, 250.0, 4.0).unwrap();
        for (i, bitmap) in pair.iter().enumerate() {
            let want = &bitmap.pixels()[..4];
            assert_eq!(&image.pixel(500 + 1000 * i as u32, 500)[..], want, "frame {frame} image {i}");
        }
        let stats = headless.stats();
        assert_eq!(stats.image_evictions, if frame < 2 { 0 } else { 1 }, "frame {frame}: {stats:?}");
    }
    // The first image goes up twice: once at 1024, again when the atlas grows.
    assert_eq!(headless.stats().image_uploads, 7);
}

#[test]
fn images_are_stored_at_the_size_they_are_drawn() {
    let big = halves(512, 512);
    let mut headless = Headless::new().expect("a GPU");
    let mut ui = Ui::new(theme(), move |_| row().children((0..40).map(|_| image(&big).size(16.0, 16.0))));
    ui.frame(640.0, 16.0, 0.0);
    let image = headless.render(ui.scene(), 640.0, 16.0, 2.0).unwrap();
    // 40 copies of a 512 px image at 32 device px: one 32 px upload.
    assert_eq!(headless.stats().image_uploads, 1);
    assert_eq!(headless.stats().image_bytes, 32 * 32 * 4, "stored at 32 px, not 512");
    // And it is still the image, filtered rather than aliased.
    assert_eq!(image.pixel(4, 16)[0], 255);
    assert_eq!(image.pixel(28, 16)[2], 255);
}

#[test]
fn a_plain_scene_is_one_pass_and_one_draw() {
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).gap(8.0).children((0..30).map(|i| {
            el().height(20.0).fill_width().radius(6.0).fill(Tok::Raised).hairline(Tok::Border).shadow(Shadow::drop(1.0, 3.0)).child(text(format!("row {i}")))
        }))
    });
    ui.frame(300.0, 900.0, 0.0);
    let mut headless = Headless::new().expect("a GPU");
    headless.render(ui.scene(), 300.0, 900.0, 2.0).unwrap();
    let stats = headless.stats();
    assert_eq!((stats.passes, stats.draw_calls, stats.chains, stats.canvas), (1, 1, 0, false), "{stats:?}");
}

#[test]
fn backdrops_that_see_the_same_thing_share_one_chain() {
    let mut ui = Ui::new(theme(), |_| {
        stack().fill_width().fill_height().fill(hex("#334455")).children(
            (0..8).map(|i| el().size(30.0, 30.0).offset(10.0, 10.0 + 100.0 * i as f32).radius(8.0).backdrop(Backdrop::blur(10.0)).fill(Paint::white(0.1))),
        )
    });
    ui.frame(60.0, 820.0, 0.0);
    let mut headless = Headless::new().expect("a GPU");
    headless.render(ui.scene(), 60.0, 820.0, 2.0).unwrap();
    let stats = headless.stats();
    assert_eq!(stats.chains, 1, "eight tiles, one blur: {stats:?}");
    // Each tile's fill lands within the next one's blur reach when they are
    // close: then the next tile must see it, and gets its own chain.
    let mut ui = Ui::new(theme(), |_| {
        stack().fill_width().fill_height().fill(hex("#334455")).children(
            (0..3).map(|i| el().size(30.0, 30.0).offset(10.0, 10.0 + 40.0 * i as f32).backdrop(Backdrop::blur(10.0)).fill(Paint::white(0.1))),
        )
    });
    ui.frame(60.0, 140.0, 0.0);
    headless.render(ui.scene(), 60.0, 140.0, 2.0).unwrap();
    assert_eq!(headless.stats().chains, 3);
}

/// A hover, focus or press look appears in the frame the state begins,
/// even on an animated element, and only fades when it ends (about
/// 140 ms): a highlight that eases in trails the pointer.
#[test]
fn state_looks_appear_at_once_and_fade_out() {
    let mut ui = Ui::new(theme(), |_| {
        stack().fill_width().fill_height().child(
            el().key("b")
                .size(60.0, 30.0)
                .offset(10.0, 10.0)
                .fill(hex("#202020"))
                .hover(|s| s.fill(hex("#808080")))
                .pressed(|s| s.fill(hex("#ffffff")).scale(0.97))
                .on_press(|_| {})
                .animate(motion::SNAPPY),
        )
    });
    let color = |ui: &Ui| ui.scene().quads().last().unwrap().color[0];
    ui.frame(100.0, 60.0, DT);
    let rest = color(&ui);
    ui.input(Input::PointerMove { x: 30.0, y: 20.0 });
    ui.frame(100.0, 60.0, DT);
    let hover = color(&ui);
    ui.frame(100.0, 60.0, 0.5);
    assert!((color(&ui) - hover).abs() < 1e-4, "the first hovered frame already shows the whole hover look: {hover} then {}", color(&ui));
    ui.input(Input::PointerDown { x: 30.0, y: 20.0 });
    ui.frame(100.0, 60.0, DT);
    let pressed = color(&ui);
    assert!((ui.scene().quads().last().unwrap().xf.0[0] - 0.97).abs() < 1e-4, "the press scale lands at once");
    ui.frame(100.0, 60.0, 0.5);
    assert!((color(&ui) - pressed).abs() < 1e-4, "and so does the press look");
    ui.input(Input::PointerUp { x: 30.0, y: 20.0 });
    ui.input(Input::PointerMove { x: 95.0, y: 55.0 });
    ui.frame(100.0, 60.0, DT);
    let leaving = color(&ui);
    assert!(leaving > rest + 1e-3 && leaving < pressed, "leaving fades: {rest} < {leaving} < {pressed}");
    // Gone within about 240 ms (STATE_OUT = 0.24 s).
    for _ in 0..18 {
        ui.frame(100.0, 60.0, DT);
    }
    assert!((color(&ui) - rest).abs() < 2e-3, "faded out by 300 ms: {} vs {rest}", color(&ui));
}

#[test]
fn instant_hover_exit_only_affects_the_opted_in_subtree() {
    let mut ui = Ui::new(theme(), |_| {
        let tile = || el().size(40., 40.).fill(hex("#202020"))
            .hover(|s| s.fill(hex("#808080"))).animate(motion::SNAPPY);
        row().fill_width().fill_height().child(stack().size(40., 40.).instant_hover_exit().child(tile())).child(tile())
    });
    let colors = |ui: &Ui| ui.scene().quads().map(|q| q.color[0]).collect::<Vec<_>>();
    ui.frame(120., 60., DT);
    let rest = colors(&ui);
    for x in [20., 60., 100.] {
        ui.input(Input::PointerMove { x, y: 20. });
        ui.frame(120., 60., DT);
        let shown = colors(&ui);
        if x == 20. {
            assert!(shown[0] > rest[0]);
        } else {
            assert_eq!(shown[0], rest[0]);
            assert!(shown[1] > rest[1]);
        }
    }
}

#[test]
fn fading_to_clear_keeps_highlight_lightness() {
    let mut ui = Ui::new(theme(), |_| {
        stack().fill_width().fill_height().child(
            el().key("row")
                .size(80.0, 32.0)
                .fill(Paint::Clear)
                .hover(|s| s.fill(Paint::white(0.20)))
                .on_press(|_| {})
                .animate_look(motion::SNAPPY),
        )
    });
    ui.frame(100.0, 60.0, DT);
    ui.input(Input::PointerMove { x: 20.0, y: 16.0 });
    ui.frame(100.0, 60.0, DT);
    let hovered = ui.scene().quads().last().unwrap().color;
    assert!(hovered[3] > 0.19 && (hovered[0] / hovered[3]) > 0.99, "hovered white highlight: {hovered:?}");
    ui.input(Input::PointerMove { x: 95.0, y: 55.0 });
    for step in 0..4 {
        ui.frame(100.0, 60.0, DT);
        let c = ui.scene().quads().last().unwrap().color;
        assert!(c[3] > 0.01 && c[3] < hovered[3], "step {step} fading alpha: {c:?}");
        assert!(
            (c[0] / c[3]) > 0.99 && (c[1] / c[3]) > 0.99 && (c[2] / c[3]) > 0.99,
            "step {step} must stay pure white while fading out (premultiplied): {c:?}"
        );
    }
}

/// A change made from the keyboard lands in the next frame, colors,
/// opacity and boxes alike: `Act::at_once`. The same change made without
/// it springs, so the test can tell the two apart.
fn keyed_change_frames(at_once: bool) -> (f32, f32, f32) {
    let mut ui = Ui::new(theme(), move |cx| {
        let on = cx.state("on", || false);
        let lit = on.get(cx);
        stack().fill_width().fill_height().child(
            el().key("b")
                .size(if lit { 80.0 } else { 40.0 }, 30.0)
                .offset(10.0, 10.0)
                .fill(hex(if lit { "#ffffff" } else { "#202020" }))
                .opacity(if lit { 1.0 } else { 0.5 })
                .on_press(move |act| {
                    if at_once {
                        act.at_once();
                    }
                    on.set(act, true);
                })
                .animate(motion::SNAPPY),
        )
    });
    ui.frame(100.0, 60.0, DT);
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    ui.input(Input::PointerUp { x: 20.0, y: 20.0 });
    ui.input(Input::PointerMove { x: 95.0, y: 55.0 });
    ui.frame(100.0, 60.0, DT);
    let q = ui.scene().quads().last().unwrap();
    (q.color[0], q.color[3], q.rect[2])
}

#[test]
fn keyboard_changes_land_at_once() {
    let (color, alpha, width) = keyed_change_frames(true);
    assert!((color - 1.0).abs() < 1e-3, "the color lands in the first frame: {color}");
    assert!((alpha - 1.0).abs() < 1e-3, "and the opacity: {alpha}");
    assert!((width - 80.0).abs() < 1e-3, "and the box: {width}");
    let (color, _, width) = keyed_change_frames(false);
    assert!(color < 0.9 && width < 79.0, "without it the same change springs: {color} {width}");
}

/// A press made with Enter on the focused element lands at once and says
/// so (`Act::by_keys`); the same press made with the pointer springs.
fn press_frames(by_keys: bool) -> (f32, bool) {
    use std::cell::Cell;
    use std::rc::Rc;
    let keyed = Rc::new(Cell::new(false));
    let seen = keyed.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let on = cx.state("on", || false);
        let lit = on.get(cx);
        let seen = seen.clone();
        stack().fill_width().fill_height().child(
            el().key("b")
                .size(40.0, 30.0)
                .offset(10.0, 10.0)
                .fill(hex(if lit { "#ffffff" } else { "#202020" }))
                .focusable()
                .focus_ring(false)
                .on_press(move |act| {
                    seen.set(act.by_keys());
                    on.set(act, true);
                })
                .animate(motion::SNAPPY),
        )
    });
    ui.frame(100.0, 60.0, DT);
    if by_keys {
        ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
        ui.frame(100.0, 60.0, DT);
        ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    } else {
        ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
        ui.input(Input::PointerUp { x: 20.0, y: 20.0 });
        ui.input(Input::PointerMove { x: 95.0, y: 55.0 });
    }
    ui.frame(100.0, 60.0, DT);
    let q = ui.scene().quads().find(|q| (q.rect[2] - 40.0).abs() < 0.5).unwrap().color[0];
    (q, keyed.get())
}

#[test]
fn a_keyboard_press_lands_at_once_and_knows_it() {
    let (color, keyed) = press_frames(true);
    assert!(keyed, "Enter's press is by keys");
    assert!((color - 1.0).abs() < 1e-3, "and lands in its first frame: {color}");
    let (color, keyed) = press_frames(false);
    assert!(!keyed, "a click is not");
    assert!(color < 0.9, "and springs: {color}");
}

#[test]
fn hover_and_press_restyle_without_rebuilding() {
    use std::cell::Cell;
    use std::rc::Rc;
    let builds = Rc::new(Cell::new(0));
    let counter = builds.clone();
    let mut ui = Ui::new(theme(), move |_| {
        counter.set(counter.get() + 1);
        stack().fill_width().fill_height().child(
            el().key("b")
                .size(60.0, 30.0)
                .offset(10.0, 10.0)
                .fill(hex("#202020"))
                .hover(|s| s.fill(hex("#808080")))
                .pressed(|s| s.fill(hex("#ffffff")).translate(0.0, 1.0))
                .on_press(|_| {}),
        )
    });
    let color = |ui: &Ui| ui.scene().quads().last().unwrap().color[0];
    ui.frame(100.0, 60.0, DT);
    let rest = color(&ui);
    ui.input(Input::PointerMove { x: 30.0, y: 20.0 });
    ui.frame(100.0, 60.0, DT);
    let hover = color(&ui);
    ui.input(Input::PointerDown { x: 30.0, y: 20.0 });
    ui.frame(100.0, 60.0, DT);
    let pressed = color(&ui);
    assert!(rest < hover && hover < pressed, "{rest} {hover} {pressed}");
    assert_eq!(ui.scene().quads().last().unwrap().xf.0[5], 1.0);
    // Dragged off while held: no longer pressed, still not hovered.
    ui.input(Input::PointerMove { x: 95.0, y: 55.0 });
    ui.frame(100.0, 60.0, DT);
    assert_eq!(color(&ui), rest);
    assert_eq!(builds.get(), 1, "states restyle without rebuilding");
}
