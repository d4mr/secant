//! Pixel discipline: edges, strokes and baselines land on device pixels at
//! every common scale, and host sRGB/HSLA colors come out bit-exact.

use secant::gpu::{Headless, Image};
use secant::pixel::{glyph_origin, snap_rect, snap_stroke};
use secant::prelude::*;

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
const DT: f32 = 1.0 / 120.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn render(view: fn(&mut Cx) -> El, w: f32, h: f32, scale: f32) -> Image {
    let mut ui = Ui::new(theme(), view);
    ui.frame(w, h, DT);
    let mut target = Headless::new().expect("a GPU");
    target.render(ui.scene(), w, h, scale).unwrap()
}

const WHITE: (u8, u8, u8) = (255, 255, 255);

fn white() -> Paint {
    Paint::rgb8(WHITE.0, WHITE.1, WHITE.2)
}

/// Two rects that share an edge, moved to a fractional position. (Layout
/// itself rounds to whole points; transforms, scroll offsets and springs
/// are what put edges between pixels.)
fn adjacent(_: &mut Cx) -> El {
    row()
        .translate(10.3, 0.0)
        .child(el().size(20.0, 20.0).fill(white()))
        .child(el().size(18.0, 20.0).fill(white()))
}

#[test]
fn rect_edges_are_fully_on_or_off_and_neighbours_never_seam() {
    for scale in SCALES {
        let image = render(adjacent, 60.0, 20.0, scale);
        let row = image.height / 2;
        let alphas: Vec<u8> = (0..image.width).map(|x| image.pixel(x, row)[3]).collect();
        assert!(alphas.iter().all(|&a| a == 0 || a == 255), "at {scale}x every pixel is on or off: {alphas:?}");
        let on: Vec<u32> = (0..image.width).filter(|&x| alphas[x as usize] == 255).collect();
        let first = *on.first().unwrap();
        let last = *on.last().unwrap();
        assert_eq!(on.len() as u32, last - first + 1, "at {scale}x the shared edge has no gap");
        // The edges are the rounded device positions of 10.3 and 48.3 pt.
        assert_eq!(first, (10.3 * scale).round() as u32, "at {scale}x");
        assert_eq!(last + 1, (48.3 * scale).round() as u32, "at {scale}x");
    }
}

fn bordered(_: &mut Cx) -> El {
    stack().child(el().offset(4.0, 4.0).translate(0.3, 0.3).size(30.0, 30.0).border(1.0, white()))
}

#[test]
fn borders_are_whole_device_pixels_at_every_scale() {
    for scale in SCALES {
        let image = render(bordered, 40.0, 40.0, scale);
        let y = (20.0 * scale) as u32;
        let solid: Vec<u32> = (0..image.width / 2).filter(|&x| image.pixel(x, y)[3] == 255).collect();
        let partial = (0..image.width / 2).filter(|&x| (1..255).contains(&image.pixel(x, y)[3])).count();
        let expected = snap_stroke(1.0, scale) * scale;
        assert_eq!(partial, 0, "at {scale}x the border has no soft pixels");
        assert_eq!(solid.len() as f32, expected, "at {scale}x a 1 pt border is {expected} px");
        assert_eq!(solid[0], (4.3 * scale).round() as u32, "at {scale}x it starts on the snapped edge");
    }
    assert_eq!([1.0, 1.25, 1.5, 2.0, 3.0].map(|s| snap_stroke(1.0, s) * s), [1.0, 1.0, 1.0, 2.0, 3.0]);
}

fn label_at(y: f32) -> El {
    stack().child(el().offset(3.0, 5.0).translate(0.0, y).child(text("Hamburgefonstiv").ink(white())))
}

#[test]
fn text_baselines_land_on_whole_pixels() {
    let mut target = Headless::new().expect("a GPU");
    for scale in SCALES {
        // Ten nudges across one device pixel: the glyphs are never
        // resampled, so there are at most two pictures, one pixel row apart.
        let mut seen: Vec<Image> = Vec::new();
        for k in 0..10 {
            let nudge = k as f32 * 0.1 / scale;
            let mut ui = Ui::new(theme(), move |_: &mut Cx| label_at(nudge));
            ui.frame(160.0, 40.0, DT);
            let image = target.render(ui.scene(), 160.0, 40.0, scale).unwrap();
            assert!(image.rgba.iter().any(|&b| b > 0), "text drew at {scale}x");
            if !seen.iter().any(|s| s.rgba == image.rgba) {
                seen.push(image);
            }
        }
        assert!(seen.len() <= 2, "at {scale}x sub-pixel nudges made {} different pictures", seen.len());
        if let [a, b] = &seen[..] {
            let row = (a.width * 4) as usize;
            assert_eq!(a.rgba[..a.rgba.len() - row], b.rgba[row..], "at {scale}x the second is the first one pixel lower");
        }
    }
    assert_eq!(glyph_origin(10.3, 20.4, 2.0), (20.0, 2, 41.0));
    assert_eq!(glyph_origin(f32::NAN, f32::INFINITY, 2.0), (0.0, 0, 0.0));
}

#[test]
fn snapping_is_explicit_and_survives_hostile_numbers() {
    for scale in SCALES {
        let r = snap_rect([10.3, 7.7, 20.35, 3.3], [0.25, 0.5], scale);
        for edge in [r[0] + 0.25, r[0] + r[2] + 0.25, r[1] + 0.5, r[1] + r[3] + 0.5] {
            let px = edge * scale;
            assert!((px - px.round()).abs() < 1e-3, "{edge} at {scale}x");
        }
    }
    let nan = snap_rect([f32::NAN, 0.0, 1.0, 1.0], [0.0, 0.0], 2.0);
    assert!(nan[0].is_nan(), "a hostile rect passes through unchanged");
    assert_eq!(snap_rect([1.3, 0.0, 1.0, 1.0], [0.0, 0.0], 0.0)[0], 1.3);
    assert_eq!(snap_stroke(f32::NAN, 2.0), 0.0);
    assert_eq!(snap_stroke(-1.0, 2.0), 0.0);
}

/// A line of a third of a point is a pixel at 2x and at 3x wherever it
/// lies, so no divider of a list is missing.
#[test]
fn a_thin_line_shows_wherever_it_lies() {
    for scale in [2.0, 3.0] {
        for n in 0..40 {
            let r = snap_rect([4.0, 52.0 * n as f32 + n as f32 * 0.07, 80.0, 1.0 / 3.0], [0.0, 0.0], scale);
            assert!((r[3] * scale - 1.0).abs() < 1e-3, "row {n} at {scale}: {}", r[3] * scale);
        }
    }
    assert_eq!(snap_rect([0.0, 0.45, 9.0, 0.2], [0.0, 0.0], 2.0)[3], 0.0);
}

/// An edge exactly halfway between two device pixels goes toward zero;
/// anything off the midpoint rounds to the nearest pixel.
#[test]
fn midpoints_round_toward_zero() {
    // 0.25 pt at 2x is 0.5 px: the edge stays on pixel 0. 1.25 pt is 2.5 px: 2.
    assert_eq!(snap_rect([0.25, 1.25, 1.0, 1.0], [0.0, 0.0], 2.0)[..2], [0.0, 1.0]);
    // Under a negative translation the midpoint goes toward zero too.
    let r = snap_rect([0.0, 0.0, 1.0, 1.0], [-1.25, 0.0], 2.0);
    assert_eq!((r[0] - 1.25) * 2.0, -2.0);
    // Just past the midpoint rounds away.
    assert_eq!(snap_rect([0.26, 0.0, 1.0, 1.0], [0.0, 0.0], 2.0)[0] * 2.0, 1.0);
    // A 1 pt stroke at 1.5x is one pixel, a 1.5 pt one is two (2.25 px).
    assert_eq!(snap_stroke(1.0, 1.5) * 1.5, 1.0);
    assert_eq!(snap_stroke(1.5, 1.5) * 1.5, 2.0);
}

/// HSLA to sRGB, written out independently.
fn hsl_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h * 6.0).floor() as i32 {
        0 | 6 => (c + m, x + m, m),
        1 => (x + m, c + m, m),
        2 => (m, c + m, x + m),
        3 => (m, x + m, c + m),
        4 => (x + m, m, c + m),
        _ => (c + m, m, x + m),
    };
    [r, g, b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

const SWATCHES: [(u8, u8, u8); 4] = [(37, 141, 203), (1, 2, 3), (250, 128, 7), (128, 128, 129)];
const HSLAS: [(f32, f32, f32); 3] = [(0.58, 0.72, 0.47), (0.02, 0.9, 0.5), (0.91, 0.33, 0.21)];

fn swatches(_: &mut Cx) -> El {
    let mut r = row();
    for (red, green, blue) in SWATCHES {
        r = r.child(el().size(10.0, 10.0).fill(Paint::rgb8(red, green, blue)));
    }
    for (h, s, l) in HSLAS {
        r = r.child(el().size(10.0, 10.0).fill(Paint::hsla(h, s, l, 1.0)));
    }
    r.child(el().size(10.0, 10.0).border(4.0, Paint::rgb8(9, 99, 199)))
}

#[test]
fn host_srgb_and_hsla_colors_are_bit_exact() {
    for scale in [1.0, 2.0] {
        let image = render(swatches, 80.0, 10.0, scale);
        let at = |i: u32, dx: f32| image.pixel(((i as f32 * 10.0 + dx) * scale) as u32, (5.0 * scale) as u32);
        for (i, (r, g, b)) in SWATCHES.into_iter().enumerate() {
            assert_eq!(at(i as u32, 5.0), [r, g, b, 255], "rgb8 swatch {i} at {scale}x");
        }
        for (j, (h, s, l)) in HSLAS.into_iter().enumerate() {
            let [r, g, b] = hsl_rgb(h, s, l);
            assert_eq!(at((SWATCHES.len() + j) as u32, 5.0), [r, g, b, 255], "hsla swatch {j} at {scale}x");
        }
        assert_eq!(at(7, 1.0), [9, 99, 199, 255], "an exact border color at {scale}x");
    }
    // The tree reports the exact color too.
    let mut ui = Ui::new(theme(), swatches);
    ui.frame(80.0, 10.0, DT);
    assert!(ui.tree_json().to_string().contains("#258dcb"), "{}", ui.tree_json());
}

#[derive(Clone, Default)]
struct Lit(bool);

fn toggled(cx: &mut Cx) -> El {
    let lit = cx.read::<Lit>().0;
    el().size(10.0, 10.0).animate(secant::motion::SMOOTH).fill(if lit { Paint::rgb8(200, 30, 90) } else { Paint::rgb8(20, 160, 40) })
}

#[test]
fn an_exact_color_springs_through_oklab_and_lands_exact() {
    let mut ui = Ui::new(theme(), toggled);
    ui.frame(10.0, 10.0, DT);
    let mut target = Headless::new().expect("a GPU");
    assert_eq!(target.render(ui.scene(), 10.0, 10.0, 1.0).unwrap().pixel(5, 5), [20, 160, 40, 255]);
    ui.provide(Lit(true));
    ui.frame(10.0, 10.0, DT);
    let mid = target.render(ui.scene(), 10.0, 10.0, 1.0).unwrap().pixel(5, 5);
    assert_ne!(mid, [200, 30, 90, 255], "mid-flight it shows the blend");
    assert_ne!(mid, [20, 160, 40, 255]);
    for _ in 0..600 {
        ui.frame(10.0, 10.0, DT);
    }
    assert!(!ui.animating());
    assert_eq!(target.render(ui.scene(), 10.0, 10.0, 1.0).unwrap().pixel(5, 5), [200, 30, 90, 255]);
}

/// Floats an 8-bit swatch cannot express: an Oklch round trip moves them
/// by a few ulps, the exact path does not move them at all.
const FLOATS: [[f32; 3]; 4] = [[0.123_456_7, 0.765_432_1, 0.333_333_3], [0.9, 0.1, 0.45], [0.0, 0.0, 0.002], [1.0, 0.999, 0.5]];

fn floats(_: &mut Cx) -> El {
    let mut r = row();
    for [red, green, blue] in FLOATS {
        r = r.child(el().size(10.0, 10.0).fill(Paint::srgb(red, green, blue, 1.0)));
    }
    r
}

#[test]
fn exact_floats_reach_the_scene_untouched() {
    let theme = secant::theme::Theme::resolve(theme());
    for [r, g, b] in FLOATS {
        assert_eq!(theme.paint(Paint::srgb(r, g, b, 1.0), 0.5).premultiplied(), [r, g, b, 1.0]);
        assert_eq!(theme.paint(Paint::srgb(r, g, b, 0.5), 0.5).premultiplied(), [r * 0.5, g * 0.5, b * 0.5, 0.5]);
    }
    let mut ui = Ui::new(theme_spec(), floats);
    ui.frame(40.0, 10.0, DT);
    let colors: Vec<[f32; 4]> = ui.scene().quads().map(|q| q.color).filter(|c| c[3] > 0.0).collect();
    assert_eq!(colors, FLOATS.map(|[r, g, b]| [r, g, b, 1.0]).to_vec(), "drawn colors are the host's floats");
}

fn theme_spec() -> ThemeSpec {
    theme()
}
