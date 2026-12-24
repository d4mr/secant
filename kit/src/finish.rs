//! Finishes: what a control's body is made of.
//!
//! * Candy: glossy, at a [`Gloss`] intensity. An Oklab gradient body
//!   (lighter at the top, deeper at the bottom), a crisp specular line along
//!   the top inside edge with a narrower band of light under it (both inner
//!   shadows, so they follow the corners whatever the radius), a soft inner
//!   glow of the body's own color, a lit rim, and a contact and key shadow
//!   tinted with the body's hue. Pressed, it sinks: the body darkens, the
//!   highlight dims, the shadows tuck in and it moves down a pixel, all on
//!   a spring.
//! * Sheen: flat, with a soft glow of light low and right of center (a
//!   radial gradient, paler and less colorful than the body) and a hairline;
//!   the default for primary, danger and positive buttons.
//! * In-surface (`in_surface`, not a finish of a base color): a translucent
//!   wash of the surface's own ink and a hairline. Resting controls that
//!   live in their surface (secondary buttons, segmented tracks, list rows,
//!   pills) use it: no shadow, no gloss; hover and press only deepen the
//!   wash.
//!
//! Depth, gloss and shadow are for what is genuinely above its surface
//! (menus, popovers, the one call to action); Candy is an explicit opt-in.
//!
//! * Matte: a nearly flat body with a whisper of gradient, grain, a hairline
//!   edge and a contact shadow. Pressed, it darkens and settles.
//!
//! A finished control owns its whole shadow list, so its elevation is part
//! of the finish: `level` adds the elevation shadows under the finish's own
//! in every state, one level higher on hover and one lower when pressed, so
//! the control rises toward the pointer and settles under the press.
//!
//! Every color comes from the base color handed in, which components take
//! from the theme (its accent, raised tone or a danger hue at the accent's
//! lightness), so finishes follow the seed in light and dark.

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

use crate::elevation::elevation_shadows;

/// A control's body.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn finishes(cx: &mut Cx) -> El {
///     row().gap(12.0).children([
///         button(cx, "Sheen").primary().finish(Finish::Sheen).on_press(|_| {}),
///         button(cx, "Matte").primary().finish(Finish::Matte).on_press(|_| {}),
///         button(cx, "Candy").primary().finish(Finish::CANDY).on_press(|_| {}),
///     ])
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Finish {
    /// Glossy, raised: for the one call to action that is genuinely above
    /// its surface. Opt in; it is not the default look of controls.
    Candy(Gloss),
    /// Nearly flat with grain and a hairline.
    Matte,
    /// Flat, with a soft glow of light through the body and a hairline: a
    /// confident action that still sits in its surface. No shadow, no movement when pressed.
    Sheen,
}

impl Finish {
    /// Candy at its regular gloss.
    pub const CANDY: Finish = Finish::Candy(Gloss::Regular);
}

/// How glossy a candy body is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Gloss {
    /// A quiet gradient and a thin specular line: candy for a dense UI.
    Subtle,
    /// The kit's candy.
    #[default]
    Regular,
    /// A deep gradient, a bright line with a band of light under it, a
    /// stronger glow and a hue-matched shadow: for one hero action.
    Lush,
}

/// The numbers a gloss sets.
struct GlossLook {
    /// Scales the body's top-to-bottom lightness spread.
    gradient: f32,
    /// The specular line's strength.
    line: f32,
    /// The band of light under the line (0: none).
    band: f32,
    /// The inner glow's strength.
    glow: f32,
    /// Scales the tinted drop shadows.
    shadow: f32,
}

impl Gloss {
    pub const ALL: [Gloss; 3] = [Gloss::Subtle, Gloss::Regular, Gloss::Lush];

    fn look(self) -> GlossLook {
        match self {
            Gloss::Subtle => GlossLook { gradient: 0.5, line: 0.45, band: 0.0, glow: 0.15, shadow: 0.7 },
            Gloss::Regular => GlossLook { gradient: 1.0, line: 1.0, band: 0.14, glow: 0.35, shadow: 1.0 },
            Gloss::Lush => GlossLook { gradient: 1.45, line: 1.2, band: 0.32, glow: 0.5, shadow: 1.3 },
        }
    }
}

fn tone(base: Oklch, dl: f32, more: f32) -> Oklch {
    let l = (base.l + dl).clamp(0.0, 0.99);
    let c = (base.c * more).min(0.95 * secant::color::gamut_max_chroma(l, base.h_deg));
    Oklch::new(l, c, base.h_deg)
}

/// Scale a body's lightness offsets (top to bottom, state shift included)
/// toward the base color until a label can reach its guaranteed contrast
/// over the whole span: a gradient that crosses into lightnesses no ink
/// can serve is flattened just enough, never the label left illegible.
fn legible(base: Oklch, offsets: [f32; 3]) -> [f32; 3] {
    let mut k = 1.0;
    for _ in 0..20 {
        let ls = offsets.map(|o| (base.l + o * k).clamp(0.0, 0.99));
        let lo = ls.iter().copied().fold(1.0, f32::min);
        let hi = ls.iter().copied().fold(0.0, f32::max);
        let (_, lc) = secant::color::ink_l_for_range(lo, hi, Ink::Primary.target_lc());
        if lc >= Ink::Primary.guaranteed_lc() + 0.25 {
            return offsets.map(|o| o * k);
        }
        k *= 0.75;
    }
    [0.0; 3]
}

fn solid(color: Oklch) -> Paint {
    Paint::Raw(color, 1.0)
}

/// The candy look at a press depth: 0 resting, 0.5 hovered (lifted a
/// little), 1 pressed.
/// The elevation shadows for a finished control at a press depth, or none
/// when it sits flat.
fn lift(theme: &Theme, level: u8, state: f32) -> Vec<Shadow> {
    if level == 0 {
        return Vec::new();
    }
    let at = if state >= 1.0 {
        level - 1
    } else if state > 0.0 {
        level + 1
    } else {
        level
    };
    elevation_shadows(theme, at).to_vec()
}

fn candy(el: El, theme: &Theme, base: Oklch, gloss: Gloss, state: f32, level: u8) -> El {
    let g = gloss.look();
    let press = state.max(0.0) - 0.5;
    let press = press.max(0.0) * 2.0;
    let hover = if (state - 0.5).abs() < 1e-3 { 1.0 } else { 0.0 };
    let shift = 0.025 * hover - 0.05 * press;
    let [t, m, b] = legible(base, [0.075 * g.gradient + shift, shift, -0.055 * g.gradient + shift]);
    let top = tone(base, t, 0.92);
    let mid = tone(base, m, 1.0);
    let bottom = tone(base, b, 1.08);
    let glow = tone(base, 0.16, 0.9);
    let shadow = tone(base, if theme.dark { -0.35 } else { -0.28 }, 1.1);
    let highlight = (if theme.dark { 0.42 } else { 0.62 } * g.line).min(0.9) * (1.0 - 0.6 * press);
    let band = g.band * (1.0 - 0.7 * press);
    el.fill(Gradient::vertical().stop(0.0, solid(top)).stop(0.55, solid(mid)).stop(1.0, solid(bottom)))
        .shadows(lift(theme, level, state).into_iter().chain([
            // Under it: contact and key, tinted with the body's own hue.
            Shadow::drop(1.0 - 0.6 * press, 2.0 - press).paint(Paint::Raw(shadow, (0.55 - 0.15 * press) * g.shadow.min(1.0))),
            Shadow::drop(4.0 - 3.0 * press, 10.0 - 6.0 * press).paint(Paint::Raw(shadow, ((0.32 - 0.12 * press) * g.shadow).min(0.6))),
            // Inside it: the specular line along the top, a narrower band
            // of light under it, the glow of the body's light around the
            // edge, a little shade along the bottom. Inner shadows, so all
            // of them follow the corners.
            Shadow::inner(1.2, 1.0).paint(Paint::white(highlight)),
            Shadow::inner(3.5, 2.5).spread(-0.5).paint(Paint::white(band)),
            Shadow::inner(0.0, 9.0).spread(1.0).paint(Paint::Raw(glow, g.glow * (1.0 - 0.5 * press))),
            Shadow::inner(-1.5, 3.0).paint(Paint::Raw(shadow, 0.22 + 0.1 * press)),
        ]))
        .hairline(
            Gradient::vertical()
                .stop(0.0, Paint::white(0.55 * g.line.min(1.0) * (1.0 - 0.5 * press)))
                .stop(0.6, Paint::white(0.04))
                .stop(1.0, Paint::Raw(shadow, 0.25)),
        )
        .border_place(BorderPlace::Inside)
        .translate(0.0, press)
}

fn matte(el: El, theme: &Theme, base: Oklch, state: f32, level: u8) -> El {
    let press = (state.max(0.0) - 0.5).max(0.0) * 2.0;
    let hover = if (state - 0.5).abs() < 1e-3 { 1.0 } else { 0.0 };
    let shift = if theme.dark { 0.03 } else { 0.015 } * hover - 0.035 * press;
    let [t, _, b] = legible(base, [0.012 + shift, shift, -0.014 + shift]);
    let top = tone(base, t, 1.0);
    let bottom = tone(base, b, 1.0);
    let edge = if theme.dark { Paint::white(0.10) } else { Paint::black(0.10) };
    let shade = Paint::Shade { dl: -0.3, chroma: 1.2, alpha: (if theme.dark { 0.5 } else { 0.16 }) * (1.0 - 0.5 * press) };
    el.fill(Gradient::vertical().stop(0.0, solid(top)).stop(1.0, solid(bottom)))
        .shadows(lift(theme, level, state).into_iter().chain([Shadow::drop(1.0 - 0.5 * press, 2.0 - press).paint(shade)]))
        .hairline(edge)
        .border_place(BorderPlace::Inside)
        .grain(if theme.dark { 0.11 } else { 0.02 })
        .translate(0.0, 0.5 * press)
}

fn sheen(el: El, theme: &Theme, base: Oklch, state: f32, level: u8) -> El {
    sheen_lit(el, theme, base, state, level, 1.0)
}

/// The sheen with its glow at `lit` (0: flat, the body's color throughout
/// with a faint fall of light; 1: the full glow). The gradient keeps its
/// shape at every `lit`, so a spring can take it from one to the other.
fn sheen_lit(el: El, theme: &Theme, base: Oklch, state: f32, level: u8, lit: f32) -> El {
    let press = (state.max(0.0) - 0.5).max(0.0) * 2.0;
    let hover = if (state - 0.5).abs() < 1e-3 { 1.0 } else { 0.0 };
    let shift = 0.03 * hover - 0.04 * press;
    // The glow's heart, its shoulder and the body away from it. The glow
    // is far lighter and less colorful than the body: light, not more
    // paint.
    let mix = |glow: f32, flat: f32| flat + (glow - flat) * lit;
    let [heart, shoulder, edge] =
        legible(base, [mix(0.12, -0.02) + shift, mix(0.04, -0.03) + shift, mix(-0.06, -0.04) + shift]);
    el.fill(
        // Centered low and right; wide enough that the left edge is all
        // body and the right edge still catches some light.
        Gradient::radial([0.72, 0.85], [0.78, 1.7])
            .stop(0.0, solid(tone(base, heart, mix(0.45, 1.0))))
            .stop(0.45, solid(tone(base, shoulder, mix(0.75, 1.0))))
            .stop(1.0, solid(tone(base, edge, 1.0))),
    )
    .shadows(lift(theme, level, state))
    .hairline(Paint::white(if theme.dark { 0.10 } else { 0.22 }))
    .border_place(BorderPlace::Inside)
}

fn at(el: El, theme: &Theme, finish: Finish, base: Oklch, state: f32, level: u8) -> El {
    match finish {
        Finish::Candy(gloss) => candy(el, theme, base, gloss, state, level),
        Finish::Matte => matte(el, theme, base, state, level),
        Finish::Sheen => sheen(el, theme, base, state, level),
    }
}

pub(crate) fn apply(el: El, theme: &Theme, finish: Finish, base: Oklch, level: u8) -> El {
    let level = level.min(crate::elevation::MAX_LEVEL - 1);
    let (hover_theme, press_theme) = (theme.clone(), theme.clone());
    at(el, theme, finish, base, 0.0, level)
        .hover(move |el| at(el, &hover_theme, finish, base, 0.5, level))
        .pressed(move |el| at(el, &press_theme, finish, base, 1.0, level))
        .animate(motion::SNAPPY)
}

/// A sheen that is flat until the pointer is inside the hover group
/// `group` (an element marked `.group(group)` around it), then glows: the
/// update notice's "Restart and Update" lights while the pointer is in the
/// notice. Pressed, it settles as any sheen does.
pub(crate) fn apply_lit_by(el: El, theme: &Theme, base: Oklch, level: u8, group: &str) -> El {
    let level = level.min(crate::elevation::MAX_LEVEL - 1);
    let (lit_theme, press_theme) = (theme.clone(), theme.clone());
    sheen_lit(el, theme, base, 0.0, level, 0.0)
        .group_hover(group, move |el| sheen_lit(el, &lit_theme, base, 0.0, level, 1.0))
        .pressed(move |el| sheen_lit(el, &press_theme, base, 1.0, level, 1.0))
        // Quick: it goes flat the frame the pointer leaves.
        .animate(LIT)
}

/// How fast a group-lit sheen lights and goes flat.
const LIT: Spring = Spring::new(0.05, 0.0);

/// How strongly an in-surface control washes its surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wash {
    pub rest: Paint,
    pub hover: Paint,
    pub press: Paint,
    /// A selected control (a chosen segment, the current row).
    pub selected: Paint,
    pub rim: Paint,
}

/// The in-surface wash for this theme: white over dark surfaces, black
/// over light ones.
pub fn wash(theme: &Theme) -> Wash {
    let ink = |a: f32| if theme.dark { Paint::white(a) } else { Paint::black(a * 0.6) };
    Wash { rest: ink(0.08), hover: ink(0.13), press: ink(0.18), selected: ink(0.15), rim: ink(0.12) }
}

/// A control that lives in its surface: the theme's wash and a hairline,
/// deepening on hover and press. No shadow, no gloss, no movement.
pub fn in_surface(el: El, theme: &Theme) -> El {
    let w = wash(theme);
    el.fill(w.rest)
        .hairline(w.rim)
        .border_place(BorderPlace::Inside)
        .hover(move |s| s.fill(w.hover))
        .pressed(move |s| s.fill(w.press))
        .animate(motion::SNAPPY)
}

/// How long the drift's band takes to move on by one wave.
pub const DRIFT_PERIOD: f32 = 4.5;
/// The distance between the drift's bands, in points: about one band in
/// view on a sidebar-wide button.
const DRIFT_WAVE: f32 = 140.0;
/// How far round the hue wheel the drift's second hue sits from the base,
/// in OKLCH degrees: from a blue (about 255) to a violet (about 295).
const DRIFT_TURN: f32 = 40.0;
/// How opaque the band is at its centre.
const DRIFT_ALPHA: f32 = 0.85;

/// The drift's second hue for a body of `base`: [`DRIFT_TURN`] on round the
/// wheel, a little lighter and a little more colourful, inside the gamut.
pub fn drift_hue(base: Oklch) -> Oklch {
    let l = (base.l + 0.06).min(0.92);
    let h = (base.h_deg + DRIFT_TURN).rem_euclid(360.0);
    let c = (base.c.max(0.04) * 1.15).min(0.96 * secant::color::gamut_max_chroma(l, h));
    Oklch::new(l, c, h)
}

/// Drift: a band of a second hue ([`drift_hue`] of `base`) moving
/// continuously across a control, so its color changes under the eye.
/// Put it first among a clipped control's
/// children: it is pinned to the control's left, top and bottom, passes the
/// pointer through and is decorative. A strip three waves long, banded
/// every wave, slides right by one wave each [`DRIFT_PERIOD`] and starts
/// over a wave back, so the loop has no seam.
///
/// `still` (Reduce Motion): no motion, the band rests right of centre where
/// the sheen's glow is. Core runs a cycle only while it can be seen (on
/// screen and unclipped), and building it only while its control shows
/// keeps it from running behind a closed panel.
pub fn drift(base: Oklch, still: bool) -> El {
    let second = drift_hue(base);
    let mut band = Gradient::horizontal();
    for k in 0..=6 {
        let alpha = if k % 2 == 1 { DRIFT_ALPHA } else { 0.0 };
        band = band.stop(k as f32 / 6.0, Paint::Raw(second, alpha));
    }
    let strip = el()
        .key("drift")
        .left(0.0)
        .top(0.0)
        .bottom(0.0)
        .width(3.0 * DRIFT_WAVE)
        .fill(band)
        .pass_through()
        .decorative();
    if still {
        // The first band's centre (half a wave in) about 126 points across:
        // 70% of a sidebar-wide button, where the sheen glows.
        strip.translate(0.4 * DRIFT_WAVE, 0.0)
    } else {
        strip.translate(-DRIFT_WAVE, 0.0).cycle(motion::Cycle::Sweep { period: DRIFT_PERIOD, distance: DRIFT_WAVE })
    }
}
