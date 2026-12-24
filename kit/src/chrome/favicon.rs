//! A favicon's colors, and the favorite tile colors
//! made from them: the selected tile wears a faint wash of the icon's main
//! color and a thin stroke that runs through all of its colors, left to
//! right (the tile's "diffraction"). Everything here is OKLCH.
//!
//! Extraction looks at no more than about
//! 32×32 samples; pixels under 20% alpha, near black or white (L outside
//! 0.12..=0.94) or nearly gray (C < 0.025) are skipped; the rest fall into
//! 24 hue buckets, each pixel weighing `alpha × (0.25 + 4C)` so a little
//! vivid color outweighs a lot of muted color; a bucket's color is the
//! weighted mean of its pixels; buckets are ranked by weight and kept down
//! to 3.5% of the heaviest, skipping any within 24° of hue of one already
//! kept, up to four.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use secant::color::{Oklch, gamut_max_chroma, lc};
use secant::prelude::*;

/// Up to four of an icon's colors, the most present first. Empty for an
/// icon with no color (transparent, black, white or gray).
///
/// `rgba` is rows of straight (not premultiplied) RGBA, `width × height`.
pub fn favicon_palette(rgba: &[u8], width: usize, height: usize) -> Vec<Oklch> {
    extract(rgba, width, height, false)
}

/// [`favicon_palette`] of a bitmap, worked out once per bitmap and kept
/// (by its identity; the cache is emptied past 256 icons).
pub fn bitmap_palette(icon: &Bitmap) -> Rc<[Oklch]> {
    thread_local! {
        static SEEN: RefCell<HashMap<u64, Rc<[Oklch]>>> = RefCell::new(HashMap::new());
    }
    SEEN.with_borrow_mut(|seen| {
        if let Some(palette) = seen.get(&icon.id()) {
            return palette.clone();
        }
        if seen.len() > 256 {
            seen.clear();
        }
        let palette: Rc<[Oklch]> = extract(icon.pixels(), icon.width() as usize, icon.height() as usize, true).into();
        seen.insert(icon.id(), palette.clone());
        palette
    })
}

fn extract(rgba: &[u8], width: usize, height: usize, premultiplied: bool) -> Vec<Oklch> {
    const BUCKETS: usize = 24;
    #[derive(Clone, Copy, Default)]
    struct Bucket {
        score: f32,
        rgb: [f32; 3],
    }
    if width == 0 || height == 0 || rgba.len() < width.saturating_mul(height).saturating_mul(4) {
        return Vec::new();
    }
    let step = width.max(height).div_ceil(32).max(1);
    let mut buckets = [Bucket::default(); BUCKETS];
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let at = (y * width + x) * 4;
            let pixel = &rgba[at..at + 4];
            let alpha = pixel[3] as f32 / 255.0;
            if alpha < 0.20 {
                continue;
            }
            let straight = if premultiplied { alpha } else { 1.0 };
            let channel = |v: u8| (v as f32 / 255.0 / straight).min(1.0);
            let (r, g, b) = (channel(pixel[0]), channel(pixel[1]), channel(pixel[2]));
            let color = Oklch::from_srgb(r, g, b);
            if !(0.12..=0.94).contains(&color.l) || color.c < 0.025 {
                continue;
            }
            let index = ((color.h_deg / 360.0 * BUCKETS as f32).floor() as usize) % BUCKETS;
            let score = alpha * (0.25 + color.c * 4.0);
            let bucket = &mut buckets[index];
            bucket.score += score;
            bucket.rgb[0] += r * score;
            bucket.rgb[1] += g * score;
            bucket.rgb[2] += b * score;
        }
    }
    let mut ranked: Vec<(f32, Oklch)> = buckets
        .into_iter()
        .filter(|bucket| bucket.score > f32::EPSILON)
        .map(|bucket| (bucket.score, Oklch::from_srgb(bucket.rgb[0] / bucket.score, bucket.rgb[1] / bucket.score, bucket.rgb[2] / bucket.score)))
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let Some(top) = ranked.first().map(|r| r.0) else { return Vec::new() };
    let mut palette: Vec<Oklch> = Vec::with_capacity(4);
    for (score, color) in ranked {
        if score < top * 0.035 {
            break;
        }
        if palette.iter().all(|kept| hue_distance(kept.h_deg, color.h_deg) >= 24.0) {
            palette.push(color);
            if palette.len() == 4 {
                break;
            }
        }
    }
    palette
}

pub(crate) fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// How a selected favorite is colored from its icon's palette.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Diffraction {
    /// The plate: the main color, barely there (chroma at most 0.028).
    /// Dark: a light wash (L 0.82 at 30%). Light: a darkening wash would
    /// make the selected tile the dullest in a grid of white ones, so it
    /// is their selected plate, tinted (L 0.98 at 90%). `None` for a colorless
    /// icon (the tile keeps its plain selected plate).
    pub wash: Option<Paint>,
    /// The stroke's colors, left to right, each at a legible chroma. Dark:
    /// at one lightness. Light: as light as the color can be and still read
    /// on the plate ([`light_stroke_l`]), so an orange stays orange. One
    /// color (the theme's accent) for a colorless icon.
    pub stroke: Vec<Paint>,
}

/// How much contrast a light frame's stroke keeps against its plate: the
/// point where a thin line of color still reads as an edge.
const LIGHT_STROKE_LC: f32 = 40.0;
/// The lightness a light frame's stroke stays within. Above, yellow and
/// orange wash out on the plate; below, they turn brown.
const LIGHT_STROKE_L: (f32, f32) = (0.52, 0.74);

/// The stroke's lightness for `color` on a plate of lightness `plate_l`: the
/// color's own, within [`LIGHT_STROKE_L`], darkened only as far as it takes
/// to read.
fn light_stroke_l(color: Oklch, plate_l: f32) -> f32 {
    let (floor, ceiling) = LIGHT_STROKE_L;
    let mut l = color.l.clamp(floor, ceiling);
    while l > floor && lc(l, plate_l).abs() < LIGHT_STROKE_LC {
        l = (l - 0.01).max(floor);
    }
    l
}

/// How wide the selected tile's stroke is (inside its edge).
pub(crate) const STROKE: f32 = 1.25;

/// `surface_l` is the lightness the tile sits on
/// ([`effective_surface_l`](super::effective_surface_l)).
pub(crate) fn diffraction(palette: &[Oklch], dark: bool, accent: Oklch, surface_l: f32) -> Diffraction {
    let (wash_l, wash_a, border_a) = if dark { (0.82, 0.30, 0.92) } else { (0.98, 0.90, 0.86) };
    let wash = palette.first().map(|top| Paint::Raw(Oklch::new(wash_l, top.c.min(0.028), top.h_deg), wash_a));
    let plate_l = surface_l + (wash_l - surface_l) * wash_a;
    let mut stroke: Vec<Paint> = palette
        .iter()
        .filter(|color| color.c >= 0.025)
        .map(|color| {
            let (border_l, most) = if dark { (0.70, 0.14) } else { (light_stroke_l(*color, plate_l), 0.19) };
            let c = color.c.clamp(0.055, most).min(gamut_max_chroma(border_l, color.h_deg) * 0.92);
            Paint::Raw(Oklch::new(border_l, c, color.h_deg), border_a)
        })
        .collect();
    if stroke.is_empty() {
        stroke.push(Paint::Raw(accent, 1.0));
    }
    Diffraction { wash, stroke }
}

/// The stroke as one fill: a single color, or a left-to-right gradient
/// through the colors at even steps, mixed in Oklab.
pub(crate) fn stroke_fill(stroke: &[Paint]) -> Fill {
    match stroke {
        [one] => (*one).into(),
        many => {
            let last = (many.len() - 1).max(1) as f32;
            many.iter().enumerate().fold(Gradient::horizontal(), |g, (i, paint)| g.stop(i as f32 / last, *paint)).into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(colors: &[([u8; 4], usize)]) -> Vec<u8> {
        colors.iter().flat_map(|&(rgba, n)| std::iter::repeat_n(rgba, n).flatten()).collect()
    }

    fn has_hue(palette: &[Oklch], hue: f32) -> bool {
        palette.iter().any(|c| hue_distance(c.h_deg, hue) < 22.0)
    }

    #[test]
    fn a_little_vivid_color_outweighs_a_lot_of_gray() {
        let rgba = pixels(&[([128, 128, 128, 255], 2), ([255, 0, 0, 255], 1), ([0, 255, 0, 0], 1)]);
        let palette = favicon_palette(&rgba, 4, 1);
        assert_eq!(palette.len(), 1, "{palette:?}");
        assert!(has_hue(&palette, 29.0), "red: {palette:?}");
    }

    #[test]
    fn colorless_icons_have_no_palette() {
        assert!(favicon_palette(&[0, 0, 255, 0, 0, 255, 0, 8], 2, 1).is_empty(), "transparent");
        assert!(favicon_palette(&pixels(&[([30, 30, 30, 255], 4)]), 4, 1).is_empty(), "near black");
        assert!(favicon_palette(&pixels(&[([250, 250, 250, 255], 4)]), 4, 1).is_empty(), "near white");
        assert!(favicon_palette(&pixels(&[([120, 124, 128, 255], 4)]), 4, 1).is_empty(), "gray");
        assert!(favicon_palette(&[], 0, 0).is_empty(), "nothing");
        assert!(favicon_palette(&[1, 2, 3], 4, 4).is_empty(), "too few bytes");
    }

    /// Icons of strong colors (RGBA), most present first.
    #[test]
    fn strong_icons_give_their_hues() {
        // Red, blue, green, yellow. Smaller accents survive.
        let four = pixels(&[([0xea, 0x43, 0x35, 0xff], 8), ([0x42, 0x85, 0xf4, 0xff], 4), ([0x34, 0xa8, 0x53, 0xff], 3), ([0xfb, 0xbc, 0x04, 0xff], 2)]);
        let palette = favicon_palette(&four, 17, 1);
        assert_eq!(palette.len(), 4, "{palette:?}");
        assert!(hue_distance(palette[0].h_deg, 28.0) < 22.0, "red first: {palette:?}");
        for hue in [264.0, 145.0, 85.0] {
            assert!(has_hue(&palette, hue), "{hue} in {palette:?}");
        }
        // One green on black.
        let green = pixels(&[([0x1e, 0xd7, 0x60, 0xff], 6), ([0, 0, 0, 0xff], 10)]);
        let palette = favicon_palette(&green, 16, 1);
        assert_eq!(palette.len(), 1, "{palette:?}");
        assert!(has_hue(&palette, 150.0), "{palette:?}");
        // Orange and a purple-blue; the orange dominates.
        let two = pixels(&[([0xff, 0x98, 0x00, 0xff], 9), ([0x59, 0x2a, 0xcb, 0xff], 4), ([0xff, 0x40, 0x40, 0xff], 2)]);
        let palette = favicon_palette(&two, 15, 1);
        assert!(has_hue(&palette[..1], 65.0), "orange first: {palette:?}");
        assert!(has_hue(&palette, 290.0), "{palette:?}");
        // Two reds 10° apart are one color.
        let reds = pixels(&[([0xe0, 0x20, 0x20, 0xff], 4), ([0xe0, 0x30, 0x10, 0xff], 4)]);
        assert_eq!(favicon_palette(&reds, 8, 1).len(), 1);
        // A trace below 3.5% of the main color's weight is dropped.
        let trace = pixels(&[([0x20, 0x60, 0xe0, 0xff], 64), ([0x20, 0xc0, 0x40, 0xff], 1)]);
        assert_eq!(favicon_palette(&trace, 65, 1).len(), 1);
    }

    #[test]
    fn large_icons_are_sampled_and_premultiplied_ones_read_straight() {
        // 256 px: sampled every 8th pixel (32 across).
        let rgba = pixels(&[([0x10, 0x80, 0xf0, 0xff], 256 * 256)]);
        assert!(has_hue(&favicon_palette(&rgba, 256, 256), 255.0));
        // A half-transparent blue, premultiplied, is still the same blue.
        let straight = Bitmap::from_rgba(1, 1, vec![0x20, 0x60, 0xe0, 0x80]).unwrap();
        let opaque = Bitmap::from_rgba(1, 1, vec![0x20, 0x60, 0xe0, 0xff]).unwrap();
        let (a, b) = (bitmap_palette(&straight)[0], bitmap_palette(&opaque)[0]);
        assert!(hue_distance(a.h_deg, b.h_deg) < 2.0 && (a.l - b.l).abs() < 0.03, "{a:?} vs {b:?}");
    }

    #[test]
    fn a_bitmap_is_read_once() {
        let icon = Bitmap::from_rgba(1, 1, vec![0xff, 0x40, 0x20, 0xff]).unwrap();
        let first = bitmap_palette(&icon);
        assert!(Rc::ptr_eq(&first, &bitmap_palette(&icon)), "cached by identity");
        assert!(Rc::ptr_eq(&first, &bitmap_palette(&icon.clone())), "a clone is the same bitmap");
    }

    #[test]
    fn the_selected_tile_is_washed_and_stroked_in_the_icon_colors() {
        let accent = Oklch::new(0.6, 0.15, 265.0);
        let palette = [Oklch::new(0.6, 0.20, 28.0), Oklch::new(0.6, 0.18, 264.0)];
        for dark in [true, false] {
            let d = diffraction(&palette, dark, accent, if dark { 0.2 } else { 0.86 });
            let Some(Paint::Raw(wash, alpha)) = d.wash else { panic!("a wash") };
            assert_eq!(wash.l, if dark { 0.82 } else { 0.98 });
            assert!(wash.c <= 0.028 && hue_distance(wash.h_deg, 28.0) < 0.5, "faint and the main hue: {wash:?}");
            assert_eq!(alpha, if dark { 0.30 } else { 0.90 });
            assert_eq!(d.stroke.len(), 2);
            for (paint, hue) in d.stroke.iter().zip([28.0, 264.0]) {
                let Paint::Raw(c, _) = paint else { panic!() };
                let most = if dark { 0.14 } else { 0.19 };
                assert!(hue_distance(c.h_deg, hue) < 0.5 && (0.055..=most).contains(&c.c) && secant::color::in_gamut(c.l, c.c, c.h_deg), "{c:?}");
            }
        }
        let plain = diffraction(&[], true, accent, 0.2);
        assert_eq!(plain.wash, None, "a colorless icon keeps the plain plate");
        assert_eq!(plain.stroke, vec![Paint::Raw(accent, 1.0)], "and an accent stroke");
    }

    /// A strong orange on a light frame: at a fixed L 0.46 it would be the
    /// brown #935736. Solved against the plate it stays a bright orange,
    /// and still reads as an edge there.
    #[test]
    fn a_bright_icon_stays_bright_on_a_light_frame() {
        let orange = Oklch::from_srgb(0xf2 as f32 / 255.0, 0x65 as f32 / 255.0, 0x22 as f32 / 255.0);
        for surface in [0.74, 0.86, 0.95] {
            let d = diffraction(&[orange], false, Oklch::new(0.6, 0.15, 265.0), surface);
            let Paint::Raw(c, _) = d.stroke[0] else { panic!() };
            assert!(c.l >= 0.62, "lit, not brown, on {surface}: {c:?}");
            assert!(c.c >= 0.15, "vivid on {surface}: {c:?}");
            assert!(hue_distance(c.h_deg, orange.h_deg) < 0.5, "its own hue: {c:?}");
            let plate = surface + (0.98 - surface) * 0.90;
            assert!(lc(c.l, plate).abs() >= LIGHT_STROKE_LC - 0.5, "reads on {plate}: {c:?}");
        }
    }

    /// A color too pale to read on the plate darkens only as far as it
    /// must; a deep one is not pushed lighter than the floor.
    #[test]
    fn the_light_stroke_is_solved_within_its_band() {
        let yellow = Oklch::new(0.90, 0.17, 100.0);
        let l = light_stroke_l(yellow, 0.97);
        assert!(l <= LIGHT_STROKE_L.1 && lc(l, 0.97).abs() >= LIGHT_STROKE_LC, "{l}");
        assert_eq!(light_stroke_l(Oklch::new(0.30, 0.12, 264.0), 0.97), LIGHT_STROKE_L.0);
    }

    /// Dark frames keep one stroke lightness.
    #[test]
    fn dark_frames_keep_the_measured_stroke() {
        let d = diffraction(&[Oklch::new(0.6, 0.20, 28.0)], true, Oklch::new(0.6, 0.15, 265.0), 0.2);
        let Paint::Raw(c, a) = d.stroke[0] else { panic!() };
        assert_eq!((c.l, c.c, a), (0.70, 0.14, 0.92));
    }
}
