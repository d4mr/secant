//! Elevation: how far a surface floats above the one under it.
//!
//! One light, above and slightly in front. Each level casts three shadows:
//! a tight contact shadow where the surface nearly touches, a key shadow
//! that falls further below as it rises, and a wide ambient one. Every
//! shadow is painted with [`Paint::Shade`], a deeper tone of whatever it
//! falls on, so a card over a blue panel casts a deep blue shadow rather
//! than grey smudge.
//!
//! On dark themes shadows have little to darken, so height is carried by
//! the surface itself: [`lifted`] makes it lighter per level, and a rim of
//! light along the top edge grows with it.

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

use crate::material::rim;

/// The highest level.
pub const MAX_LEVEL: u8 = 5;

/// The shadows for `level` (0 to 5) on this theme.
pub fn elevation_shadows(theme: &Theme, level: u8) -> [Shadow; 3] {
    let n = level.min(MAX_LEVEL) as f32;
    let on = if n > 0.0 { 1.0 } else { 0.0 };
    // Dark surfaces cast shadows that are deeper relative to the surface
    // but cannot go below black: lean on contact and keep ambient soft.
    let (contact, key, ambient) = if theme.dark { (0.55, 0.42, 0.30) } else { (0.20, 0.13, 0.08) };
    let shade = |alpha: f32| Paint::Shade { dl: -0.32, chroma: 1.3, alpha: alpha * on };
    [
        // Contact: tight where the surface nearly touches, letting go (and
        // fading) as it rises.
        Shadow::drop(0.5 + 0.2 * n, 1.0 + 0.4 * n).paint(shade(contact * (1.0 - 0.08 * n))),
        // Key: falls further and softer the higher the surface.
        Shadow::drop(2.0 * n, 2.0 + 4.5 * n).paint(shade(key)),
        // Ambient: wide and faint.
        Shadow::drop(0.8 * n, 9.0 * n).spread(-0.5 * n).paint(shade(ambient)),
    ]
}

/// A surface color for something raised `level` steps: on dark themes,
/// lighter per level (a lit surface), on light ones the raised tone.
pub fn lifted(theme: &Theme, level: u8) -> Paint {
    let n = level.min(MAX_LEVEL) as f32;
    let base = theme.raised;
    if theme.dark {
        let l = (theme.surface.l + 0.03 * (n + 1.0)).min(0.55);
        Paint::Raw(Oklch::new(l, base.c * 1.05, base.h_deg), 1.0)
    } else {
        Paint::Raw(Oklch::new((base.l + 0.008 * n).min(0.985), base.c * (1.0 - 0.08 * n), base.h_deg), 1.0)
    }
}

/// The rim of light along a surface raised `level` (1 to 5) steps:
/// stronger the higher the surface.
pub(crate) fn elevation_rim(theme: &Theme, level: u8) -> Gradient {
    let n = level.min(MAX_LEVEL) as f32;
    let strength = if theme.dark { 0.45 + 0.12 * n } else { 0.35 + 0.08 * n };
    rim(theme.dark, strength)
}

/// The shadows for a floating panel over arbitrary host or web content (pure
/// black to pure white). Uses true black shadows instead of [`Paint::Shade`]
/// so dark pages never pick up a tinted haze outside the border, plus a tight
/// outer contour that keeps the edge crisp over bright white pages and photos:
/// half a point around a dark panel, because a full one reads as a grey band.
pub fn floating_shadows(theme: &Theme, level: u8) -> [Shadow; 4] {
    let n = level.min(MAX_LEVEL) as f32;
    let on = if n > 0.0 { 1.0 } else { 0.0 };
    let contour = Shadow::drop(0.0, 0.0)
        .spread(if theme.dark { 0.5 } else { 1.0 })
        .paint(Paint::black((if theme.dark { 0.42 } else { 0.10 }) * on));
    let (contact, key, ambient) = if theme.dark { (0.52, 0.44, 0.30) } else { (0.18, 0.12, 0.07) };
    [
        contour,
        Shadow::drop(0.5 + 0.2 * n, 1.0 + 0.4 * n).paint(Paint::black(contact * (1.0 - 0.06 * n) * on)),
        Shadow::drop(2.0 * n, 2.0 + 4.5 * n).paint(Paint::black(key * on)),
        Shadow::drop(0.8 * n, 9.0 * n).spread(-0.5 * n).paint(Paint::black(ambient * on)),
    ]
}

/// The inner rim for a floating panel over arbitrary backgrounds.
///
/// In dark themes every edge — top, sides, and bottom — carries a luminous
/// Space-tinted inner rim (floored above 0.14 alpha) so the silhouette stays
/// unmistakably defined against `#000` web pages while the dark outer contour
/// carries `#fff` pages. Light themes keep the standard top-lit rim.
pub(crate) fn floating_rim(theme: &Theme, level: u8) -> Gradient {
    if !theme.dark {
        return elevation_rim(theme, level);
    }
    let n = level.min(MAX_LEVEL) as f32;
    let scale = (0.76 + 0.06 * n).clamp(0.80, 1.06);
    let h = theme.seed().h_deg;
    let c = (theme.surface.c * 0.45).min(0.025);
    let stop = |alpha: f32| Paint::Raw(Oklch::new(0.95, c, h), (alpha * scale).max(0.14).min(0.40));
    Gradient::vertical()
        .stop(0.00, stop(0.30))
        .stop(0.22, stop(0.18))
        .stop(0.80, stop(0.16))
        .stop(1.00, stop(0.22))
}

pub(crate) fn apply(el: El, theme: &Theme, level: u8) -> El {
    let el = el.shadows(elevation_shadows(theme, level));
    if level == 0 {
        return el;
    }
    el.hairline(elevation_rim(theme, level)).border_place(BorderPlace::Inside)
}

pub(crate) fn apply_floating(el: El, theme: &Theme, level: u8) -> El {
    let el = el.shadows(floating_shadows(theme, level));
    if level == 0 {
        return el;
    }
    el.hairline(floating_rim(theme, level)).border_place(BorderPlace::Inside)
}
