//! Themes: one seed in, a whole legible palette out.
//!
//! Views never name a literal color. They name a [`Tok`] (a surface role) or
//! an [`Ink`] (a text/mark role), and the theme resolves it. Three properties
//! hold for EVERY seed and both appearances, and `tests/color.rs` sweeps the
//! whole manifold to prove them:
//!
//! 1. every resolved color is inside sRGB;
//! 2. every tone takes the aesthetic chroma budget at its OWN lightness, so
//!    nothing goes neon;
//! 3. ink is resolved against the lightness of the surface it actually sits
//!    on, so primary text reaches [`LC_TEXT`](crate::color::LC_TEXT) on every theme surface.
//!
//! Property 3 is why inks are not fixed colors: `Ink::Primary` on the base
//! surface, on a raised card and on an accent button are three different
//! colors, each solved for its own background.

use crate::color::{self, Oklch, Seed};

mod syntax;

pub use syntax::Syntax;

/// Light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

/// The whole input of a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSpec {
    pub seed: Seed,
    pub appearance: Appearance,
}

/// A surface role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tok {
    /// The base surface: the seed itself.
    Surface,
    /// One step toward the viewer: cards, popovers, the active row.
    Raised,
    /// One step away: wells, tracks, inset fields.
    Sunken,
    /// The identity color: primary buttons, focus rings, the active mark.
    Accent,
    /// Translucent wash laid over a surface while the pointer is on it.
    Hover,
    /// Translucent wash while pressed.
    Press,
    /// Hairlines and outlines.
    Border,
}

/// A text or mark role. Resolved against the surface it sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ink {
    /// Body text and primary marks.
    Primary,
    /// Secondary text.
    Quiet,
    /// Placeholders, disabled marks.
    Faint,
    /// Links and emphasized marks in the identity hue.
    Accent,
    /// The keyboard focus ring: the identity hue, solved for the surface
    /// around the focused element so it stays visible on every surface,
    /// accent buttons included.
    Focus,
    /// Code and editor marks, told apart by hue.
    Syntax(Syntax),
}

impl Ink {
    /// The contrast this role is solved for, on the scale of [`lc`](crate::color::lc).
    pub fn target_lc(self) -> f32 {
        match self {
            Ink::Primary => 82.0,
            Ink::Quiet | Ink::Accent => color::LC_TEXT,
            Ink::Faint => color::LC_QUIET,
            Ink::Focus => color::LC_QUIET + 5.0,
            Ink::Syntax(syntax) => syntax.target_lc(),
        }
    }

    /// The contrast this role is guaranteed to reach on theme surfaces.
    pub fn guaranteed_lc(self) -> f32 {
        match self {
            Ink::Faint => color::LC_QUIET,
            Ink::Focus => color::LC_UI + 10.0,
            Ink::Syntax(syntax) => syntax.guaranteed_lc(),
            _ => color::LC_TEXT,
        }
    }

    /// A number of its own, for keeping solved inks by.
    fn code(self) -> u32 {
        match self {
            Ink::Primary => 0,
            Ink::Quiet => 1,
            Ink::Faint => 2,
            Ink::Accent => 3,
            Ink::Focus => 4,
            Ink::Syntax(syntax) => 5 + syntax as u32,
        }
    }
}

/// What an element is painted with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Clear,
    Tok(Tok),
    Ink(Ink),
    /// An escape hatch for content colors (favicons, user data). Not themed,
    /// not audited.
    Raw(Oklch, f32),
    /// A plain sRGB color the host chose itself, non-linear, straight alpha,
    /// components 0..=1. Drawn bit-exactly: no round trip through Oklch
    /// (8-bit components come out as the same 8 bits). Inks on it are still
    /// solved against its lightness. Not themed, not audited. Build it with
    /// [`Paint::rgb8`], [`Paint::rgba8`], [`Paint::srgb`] or [`Paint::hsla`].
    Rgba([f32; 4]),
    /// The color of whatever this sits on, moved by `dl` in lightness and
    /// `chroma` times as colorful, at opacity `alpha`. A shadow painted with
    /// `Shade { dl: -0.2, chroma: 1.3, alpha: 0.4 }` is a deeper tone of the
    /// surface it falls on rather than a flat grey.
    Shade { dl: f32, chroma: f32, alpha: f32 },
}

impl Paint {
    /// White at this opacity. A content color, like `Raw`.
    pub fn white(alpha: f32) -> Paint {
        Paint::Raw(Oklch::new(1.0, 0.0, 0.0), alpha)
    }

    /// Black at this opacity. A content color, like `Raw`.
    pub fn black(alpha: f32) -> Paint {
        Paint::Raw(Oklch::new(0.0, 0.0, 0.0), alpha)
    }

    /// An exact sRGB color from 8-bit components.
    pub fn rgb8(r: u8, g: u8, b: u8) -> Paint {
        Paint::rgba8(r, g, b, 255)
    }

    /// An exact sRGB color from 8-bit components and alpha.
    pub fn rgba8(r: u8, g: u8, b: u8, a: u8) -> Paint {
        let c = |v: u8| v as f32 / 255.0;
        Paint::Rgba([c(r), c(g), c(b), c(a)])
    }

    /// An exact sRGB color, components 0..=1 (non-linear), straight alpha.
    pub fn srgb(r: f32, g: f32, b: f32, a: f32) -> Paint {
        let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        Paint::Rgba([c(r), c(g), c(b), c(a)])
    }

    /// HSLA with every part in 0..1 (hue in turns), as GPUI's `Hsla` has
    /// it. The conversion is GPUI's too, so a color given in that form
    /// comes out as the same sRGB bits.
    pub fn hsla(h: f32, s: f32, l: f32, a: f32) -> Paint {
        let [r, g, b] = hsl_to_rgb(h, s, l);
        Paint::srgb(r, g, b, a)
    }
}

/// HSL to sRGB, adapted from gpui's `color.rs` (Apache-2.0, see
/// `THIRD_PARTY.md`). Another order of operations can round to different
/// bits.
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let cm = c + m;
    let xm = x + m;
    let (r, g, b) = match (h * 6.0).floor() as i32 {
        0 | 6 => (cm, xm, m),
        1 => (xm, cm, m),
        2 => (m, cm, xm),
        3 => (m, xm, cm),
        4 => (xm, m, cm),
        _ => (cm, m, xm),
    };
    [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]
}

/// What a paint is resolved against: the band of lightness behind it (one
/// point when that is a known opaque surface) and a representative color for
/// [`Paint::Shade`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub lo: f32,
    pub hi: f32,
    pub color: Oklch,
}

impl Under {
    /// An opaque surface of this color.
    pub fn solid(color: Oklch) -> Under {
        Under { lo: color.l, hi: color.l, color }
    }

    /// The middle of the band.
    pub fn mid(&self) -> f32 {
        (self.lo + self.hi) * 0.5
    }

    /// This band with a surface of `color` at opacity `alpha` laid over it.
    pub fn under(self, color: Oklch, alpha: f32) -> Under {
        let alpha = alpha.clamp(0.0, 1.0);
        let (lo, hi) = color::effective_range(color.l, alpha, self.lo, self.hi);
        let shown = if alpha >= 0.5 { color } else { self.color };
        Under { lo, hi, color: Oklch { l: (lo + hi) * 0.5, ..shown } }
    }
}

impl From<Tok> for Paint {
    fn from(tok: Tok) -> Self {
        Paint::Tok(tok)
    }
}

impl From<Syntax> for Ink {
    fn from(syntax: Syntax) -> Self {
        Ink::Syntax(syntax)
    }
}

impl From<Syntax> for Paint {
    fn from(syntax: Syntax) -> Self {
        Paint::Ink(Ink::Syntax(syntax))
    }
}

impl From<Ink> for Paint {
    fn from(ink: Ink) -> Self {
        Paint::Ink(ink)
    }
}

impl From<Oklch> for Paint {
    fn from(color: Oklch) -> Self {
        Paint::Raw(color, 1.0)
    }
}

/// A resolved color: OKLCH plus straight alpha, and the exact sRGB it came
/// from when it was given as sRGB ([`Paint::Rgba`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolved {
    pub color: Oklch,
    pub alpha: f32,
    /// Exact non-linear sRGB, drawn instead of `color` when present.
    pub srgb: Option<[f32; 3]>,
}

impl Resolved {
    pub const CLEAR: Resolved = Resolved { color: Oklch::grey(0.0), alpha: 0.0, srgb: None };

    pub const fn of(color: Oklch, alpha: f32) -> Resolved {
        Resolved { color, alpha, srgb: None }
    }

    /// Non-linear sRGB, straight: the exact color when there is one.
    pub fn rgb(self) -> [f32; 3] {
        match self.srgb {
            Some(rgb) => rgb,
            None => {
                let (r, g, b) = self.color.to_srgb();
                [r, g, b]
            }
        }
    }

    /// Non-linear sRGB with premultiplied alpha.
    pub fn premultiplied(self) -> [f32; 4] {
        let [r, g, b] = self.rgb();
        [r * self.alpha, g * self.alpha, b * self.alpha, self.alpha]
    }

    /// `"#rrggbb"`.
    pub fn hex(self) -> String {
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        let [r, g, b] = self.rgb();
        format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
    }
}

/// Chroma carried by neutral inks: enough of the seed's hue that greys look
/// chosen rather than default.
const INK_TINT_C: f32 = 0.012;

/// Every color of a theme, worked out from its [`ThemeSpec`].
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub spec: ThemeSpec,
    /// Whether the resolved surface is dark (mid-band seeds make this differ
    /// from the requested appearance being merely a preference).
    pub dark: bool,
    pub surface: Oklch,
    pub raised: Oklch,
    pub sunken: Oklch,
    pub accent: Oklch,
    seed: Seed,
}

/// Inks solved lately. Solving one bisects a contrast curve, and every text
/// asks for its own in every frame, mostly the same few.
const SOLVED_INKS: usize = 256;

type InkKey = (Ink, [u32; 4]);

thread_local! {
    static SOLVED: std::cell::RefCell<Vec<Option<(InkKey, Resolved)>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A tone at lightness `l` carrying fraction `s` of the aesthetic budget.
/// Outside the seed domain, fade chroma toward black or white so even
/// the deepest seed has room for a distinct sunken tone.
fn tone(l: f32, s: f32, h_deg: f32) -> Oklch {
    if l < color::L_MIN {
        let l = l.max(0.0);
        let mut tone = color::constrain(color::L_MIN, s, h_deg);
        tone.l = l;
        tone.c = (tone.c * (l / color::L_MIN)).min(0.96 * color::gamut_max_chroma(l, h_deg));
        return tone;
    }
    if l <= color::L_MAX {
        return color::constrain(l, s, h_deg);
    }
    let l = l.min(0.985);
    let fade = ((1.0 - l) / (1.0 - color::L_MAX)).clamp(0.0, 1.0);
    let c = (s.clamp(0.0, 1.0) * color::c_max(color::L_MAX, h_deg) * fade)
        .min(0.96 * color::gamut_max_chroma(l, h_deg));
    Oklch { l, c, h_deg: h_deg.rem_euclid(360.0) }
}

/// The best contrast any ink can reach on a background of lightness `l`.
fn best_lc(l: f32) -> f32 {
    color::lc(color::INK_L_DARKEST, l)
        .abs()
        .max(color::lc(color::INK_L_LIGHTEST, l).abs())
}

/// Around L 0.63–0.73 neither black nor white ink reaches Lc 60: a surface
/// there cannot carry body text. Move a lightness out of that band in the
/// direction `toward_light`, by the smallest step that restores legibility.
fn legible_l(mut l: f32, toward_light: bool) -> f32 {
    let step = if toward_light { 0.004 } else { -0.004 };
    for _ in 0..80 {
        if best_lc(l) >= color::LC_TEXT + 1.0 {
            break;
        }
        l += step;
    }
    l
}

/// Lightness steps between a surface and its raised and sunken neighbors.
const RAISE_DARK: f32 = 0.05;
const RAISE_LIGHT: f32 = 0.035;
const SINK_DARK: f32 = 0.035;
const SINK_LIGHT: f32 = 0.04;

/// A surface is dark when light ink is the legible polarity on it.
fn is_dark(l: f32) -> bool {
    color::lc(color::INK_L_LIGHTEST, l).abs() > color::lc(color::INK_L_DARKEST, l).abs()
}

impl Theme {
    /// Work out every color of the theme that follows from `spec`.
    pub fn resolve(spec: ThemeSpec) -> Self {
        let want_dark = spec.appearance == Appearance::Dark;
        let seed = color::seed_for_appearance(spec.seed, want_dark);
        // Leave the band where no ink is legible, in the direction of the
        // requested appearance. Then make room for the neighboring tone on
        // the dead band's side, so raised and sunken never collapse onto the
        // surface: a dark surface must leave room above it for raised, a
        // light one room below it for sunken.
        let mut surface_l = legible_l(seed.l, !want_dark);
        let dark = is_dark(surface_l);
        surface_l = if dark {
            legible_l(surface_l + RAISE_DARK, false) - RAISE_DARK
        } else {
            legible_l(surface_l - SINK_LIGHT, true) + SINK_LIGHT
        };
        let (s, h) = (seed.s, seed.h_deg);
        let surface = tone(surface_l, s, h);
        // Raised is always toward the light (a lit card), sunken away from
        // it. Each takes the chroma budget at its own lightness.
        let raised = tone(surface_l + if dark { RAISE_DARK } else { RAISE_LIGHT }, s, h);
        let sunken = tone(surface_l - if dark { SINK_DARK } else { SINK_LIGHT }, s, h);
        let mut accent = color::accent(surface, dark);
        if color::lc(accent.l, surface.l).abs() < color::LC_UI + 5.0 {
            let (l, _) = color::ink_l_for(surface.l, color::LC_UI + 10.0);
            accent = Oklch {
                l,
                c: accent.c.min(0.9 * color::gamut_max_chroma(l, accent.h_deg)),
                h_deg: accent.h_deg,
            };
        }
        // An accent must itself carry text (a primary button's label).
        accent.l = legible_l(accent.l, dark);
        accent.c = accent.c.min(0.9 * color::gamut_max_chroma(accent.l, accent.h_deg));
        Theme { spec, dark, surface, raised, sunken, accent, seed: Seed { l: surface_l, ..seed } }
    }

    /// The seed as resolved for this appearance.
    pub fn seed(&self) -> Seed {
        self.seed
    }

    /// Resolve a surface role.
    pub fn tok(&self, tok: Tok) -> Resolved {
        let wash = |alpha: f32| Resolved::of(Oklch::grey(if self.dark { 1.0 } else { 0.0 }), alpha);
        let solid = |color: Oklch| Resolved::of(color, 1.0);
        match tok {
            Tok::Surface => solid(self.surface),
            Tok::Raised => solid(self.raised),
            Tok::Sunken => solid(self.sunken),
            Tok::Accent => solid(self.accent),
            Tok::Hover => wash(if self.dark { 0.07 } else { 0.05 }),
            Tok::Press => wash(if self.dark { 0.12 } else { 0.09 }),
            Tok::Border => wash(if self.dark { 0.14 } else { 0.12 }),
        }
    }

    /// Resolve an ink role against a background of lightness `bg_l`.
    pub fn ink(&self, ink: Ink, bg_l: f32) -> Resolved {
        self.ink_at(ink, color::ink_l_for(bg_l, ink.target_lc()).0)
    }

    /// An ink role at the lightness it was solved to.
    fn ink_at(&self, ink: Ink, l: f32) -> Resolved {
        let h_deg = self.seed.h_deg;
        let c = match ink {
            Ink::Syntax(syntax) => return Resolved::of(syntax.color(l, h_deg, self.surface.c), 1.0),
            Ink::Accent | Ink::Focus => (1.6 * self.surface.c).max(0.10),
            _ => INK_TINT_C,
        }
        .min(0.9 * color::gamut_max_chroma(l, h_deg));
        Resolved::of(Oklch { l, c, h_deg }, 1.0)
    }

    /// Resolve an ink role so it is legible over every background lightness
    /// in `[lo, hi]`: what a translucent surface over unknown content needs.
    /// With `lo == hi` this is [`Theme::ink`].
    pub fn ink_over(&self, ink: Ink, lo: f32, hi: f32) -> Resolved {
        let key = (ink, [lo, hi, self.seed.h_deg, self.surface.c].map(f32::to_bits));
        let mix = key.1.iter().fold(ink.code(), |mix, bits| (mix ^ bits).wrapping_mul(0x9E37_79B1).rotate_left(13));
        let at = mix as usize % SOLVED_INKS;
        SOLVED.with_borrow_mut(|solved| {
            if let Some((held, resolved)) = solved.get(at).copied().flatten()
                && held == key
            {
                return resolved;
            }
            let resolved = self.solve_ink(ink, lo, hi);
            solved.resize(SOLVED_INKS, None);
            solved[at] = Some((key, resolved));
            resolved
        })
    }

    fn solve_ink(&self, ink: Ink, lo: f32, hi: f32) -> Resolved {
        self.ink_at(ink, color::ink_l_for_range(lo, hi, ink.target_lc()).0)
    }

    /// Resolve any paint. `bg_l` is the lightness of what is behind it.
    pub fn paint(&self, paint: Paint, bg_l: f32) -> Resolved {
        self.paint_over(paint, Under { lo: bg_l, hi: bg_l, color: Oklch::grey(bg_l) })
    }

    /// Resolve any paint over what is behind it: inks are solved against the
    /// whole band, shades take its color.
    pub fn paint_over(&self, paint: Paint, under: Under) -> Resolved {
        match paint {
            Paint::Clear => Resolved::CLEAR,
            Paint::Tok(tok) => self.tok(tok),
            Paint::Ink(ink) => self.ink_over(ink, under.lo, under.hi),
            Paint::Raw(color, alpha) => Resolved::of(color, alpha),
            Paint::Rgba([r, g, b, a]) => Resolved { color: Oklch::from_srgb(r, g, b), alpha: a, srgb: Some([r, g, b]) },
            Paint::Shade { dl, chroma, alpha } => {
                let base = under.color;
                let l = (base.l + dl).clamp(0.0, 1.0);
                let c = (base.c * chroma.max(0.0)).min(0.96 * color::gamut_max_chroma(l, base.h_deg));
                Resolved::of(Oklch { l, c, h_deg: base.h_deg }, alpha.clamp(0.0, 1.0))
            }
        }
    }

    /// Perceptual blend between two themes, for animated theme changes.
    pub fn lerp(from: &Theme, to: &Theme, t: f32) -> Theme {
        let mix = |a: Oklch, b: Oklch| color::lerp(a, b, t);
        let surface = mix(from.surface, to.surface);
        Theme {
            spec: if t < 0.5 { from.spec } else { to.spec },
            dark: is_dark(surface.l),
            surface,
            raised: mix(from.raised, to.raised),
            sunken: mix(from.sunken, to.sunken),
            accent: mix(from.accent, to.accent),
            seed: Seed {
                l: surface.l,
                s: from.seed.s + (to.seed.s - from.seed.s) * t.clamp(0.0, 1.0),
                h_deg: surface.h_deg,
            },
        }
    }

    /// Every ink role on every solid surface role, with the contrast it
    /// reaches; the syntax roles on every surface but the accent, where no
    /// code is set. This is what the manifold sweep asserts on; apps can run
    /// it on a user's custom theme before accepting it.
    pub fn audit(&self) -> Vec<AuditRow> {
        let surfaces = [Tok::Surface, Tok::Raised, Tok::Sunken, Tok::Accent];
        let inks = [Ink::Primary, Ink::Quiet, Ink::Faint, Ink::Accent, Ink::Focus];
        let mut rows = Vec::new();
        for surface in surfaces {
            let bg = self.tok(surface).color;
            let syntax = Syntax::ALL.into_iter().filter(|_| surface != Tok::Accent).map(Ink::Syntax);
            for ink in inks.into_iter().chain(syntax) {
                let resolved = self.ink(ink, bg.l).color;
                rows.push(AuditRow {
                    surface,
                    ink,
                    lc: color::lc(resolved.l, bg.l).abs(),
                    required: ink.guaranteed_lc(),
                    in_gamut: color::in_gamut(resolved.l, resolved.c, resolved.h_deg)
                        && color::in_gamut(bg.l, bg.c, bg.h_deg),
                });
            }
        }
        rows
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AuditRow {
    pub surface: Tok,
    pub ink: Ink,
    pub lc: f32,
    pub required: f32,
    pub in_gamut: bool,
}

impl AuditRow {
    pub fn passes(&self) -> bool {
        self.in_gamut && self.lc + 0.5 >= self.required
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kept ink is the ink solved for this theme and this ground.
    #[test]
    fn a_kept_ink_is_the_one_solved() {
        let inks = [Ink::Primary, Ink::Quiet, Ink::Faint, Ink::Accent, Ink::Focus, Ink::Syntax(Syntax::String), Ink::Syntax(Syntax::Error)];
        for round in 0..2 {
            for n in 0..400 {
                let part = |by: usize| (n * by % 101) as f32 / 101.0;
                let theme = Theme::resolve(ThemeSpec { seed: Seed::new(part(7), part(13), 360.0 * part(29)), appearance: Appearance::Dark });
                let (lo, hi) = (part(3).min(part(5)), part(3).max(part(5)));
                for ink in inks {
                    assert_eq!(theme.ink_over(ink, lo, hi), theme.solve_ink(ink, lo, hi), "{round} {n} {ink:?}");
                }
            }
        }
    }
}
