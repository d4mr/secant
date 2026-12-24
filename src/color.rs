//! OKLCH color math: the numeric heart of Secant's theme system.
//!
//! It holds exact Oklab <-> sRGB conversions (Björn Ottosson's published constants), an sRGB gamut probe,
//! and the *aesthetic* constraint curve `C_max(L, H)` that makes every
//! reachable color livable: darks near the gamut ceiling, mids forced dusty,
//! lights creamy. Neon is unreachable by construction.
//!
//! A [`Seed`] is a position on that constrained manifold: hue, lightness and
//! `s`, the *fraction* of the allowed chroma budget. Equal `s` at two hues
//! means equal perceived vividness; equal chroma would not.

/// A color in OKLCH (Oklab in cylindrical form). `l` in 0..=1, `c >= 0`,
/// `h_deg` in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h_deg: f32,
}

// --- sRGB transfer -----------------------------------------------------------

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

// --- Oklab <-> linear sRGB (Ottosson's published matrices) -------------------

pub fn oklab_to_linear_srgb(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    (
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    )
}

pub fn linear_srgb_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l_, m_, s_) = (l.cbrt(), m.cbrt(), s.cbrt());
    (
        0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_,
        1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_,
        0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_,
    )
}

impl Oklch {
    /// Lightness 0 to 1, chroma from 0 (grey) to about 0.3, and hue in degrees.
    pub const fn new(l: f32, c: f32, h_deg: f32) -> Self {
        Oklch { l, c, h_deg }
    }

    /// An achromatic color at lightness `l`.
    pub const fn grey(l: f32) -> Self {
        Oklch { l, c: 0.0, h_deg: 0.0 }
    }

    /// Oklab `(L, a, b)`.
    pub fn to_oklab(self) -> (f32, f32, f32) {
        let h = self.h_deg.to_radians();
        (self.l, self.c * h.cos(), self.c * h.sin())
    }

    pub fn from_oklab(l: f32, a: f32, b: f32) -> Self {
        Oklch {
            l,
            c: a.hypot(b),
            h_deg: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }

    /// Non-linear sRGB components in 0..=1, channel-clamped (callers stay in
    /// gamut by construction; the clamp only absorbs float dust).
    pub fn to_srgb(self) -> (f32, f32, f32) {
        let (l, a, b) = self.to_oklab();
        let (lr, lg, lb) = oklab_to_linear_srgb(l, a, b);
        (
            linear_to_srgb(lr.clamp(0.0, 1.0)),
            linear_to_srgb(lg.clamp(0.0, 1.0)),
            linear_to_srgb(lb.clamp(0.0, 1.0)),
        )
    }

    /// From non-linear sRGB components in 0..=1.
    pub fn from_srgb(r: f32, g: f32, b: f32) -> Self {
        let (l, a, bb) = linear_srgb_to_oklab(
            srgb_to_linear(r.clamp(0.0, 1.0)),
            srgb_to_linear(g.clamp(0.0, 1.0)),
            srgb_to_linear(b.clamp(0.0, 1.0)),
        );
        Self::from_oklab(l, a, bb)
    }

    /// `"#rrggbb"`.
    pub fn to_hex(self) -> String {
        let (r, g, b) = self.to_srgb();
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
    }

    /// Parse `"#rrggbb"` (the leading `#` is optional).
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim_start_matches('#');
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
        Some(Self::from_srgb(byte(0)?, byte(2)?, byte(4)?))
    }
}

// --- Gamut probe -------------------------------------------------------------

/// `(l, c, h)` is inside sRGB iff every linear channel lands in
/// `[-1e-4, 1.0001]` (the epsilon absorbs f32 matrix noise).
pub fn in_gamut(l: f32, c: f32, h_deg: f32) -> bool {
    let h = h_deg.to_radians();
    let (r, g, b) = oklab_to_linear_srgb(l, c * h.cos(), c * h.sin());
    const EPS: f32 = 1e-4;
    let ok = |v: f32| (-EPS..=1.0 + EPS).contains(&v);
    ok(r) && ok(g) && ok(b)
}

/// Maximum sRGB-gamut chroma at `(L, H)`: binary search, 24 iterations,
/// hi = 0.4 (no sRGB hue exceeds C 0.4).
pub fn gamut_max_chroma(l: f32, h_deg: f32) -> f32 {
    let (mut lo, mut hi) = (0.0_f32, 0.4_f32);
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if in_gamut(l, mid, h_deg) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

// --- The constraint curve C_max(L, H) ---------------------------------------

/// Base chroma budget `B(L)`: piecewise-linear anchors, blue/violet reference
/// (`k = 1`). Peak in the rich-dark band (L 0.28–0.38), hard taper through the
/// neon-prone mids, gentle in the light band, backed off near black.
const B_ANCHORS: [(f32, f32); 10] = [
    (0.08, 0.022),
    (0.13, 0.045),
    (0.20, 0.080),
    (0.28, 0.105),
    (0.38, 0.105),
    (0.50, 0.080),
    (0.62, 0.062),
    (0.75, 0.055),
    (0.85, 0.050),
    (0.93, 0.035),
];

/// Hue correction `k(H)`: piecewise-linear on the hue circle (wrap-around).
/// Yellows/lime carry the harshest penalty; blues and violets get the full
/// budget.
const K_ANCHORS: [(f32, f32); 11] = [
    (25.0, 0.80),
    (55.0, 0.75),
    (85.0, 0.60),
    (110.0, 0.55),
    (145.0, 0.65),
    (175.0, 0.80),
    (230.0, 0.95),
    (265.0, 1.00),
    (300.0, 1.00),
    (330.0, 0.90),
    (355.0, 0.85),
];

/// The lightness domain of the constraint curve.
pub const L_MIN: f32 = 0.08;
pub const L_MAX: f32 = 0.93;

/// The base budget `B(L)`. L outside the curve's domain clamps to the end
/// anchors.
pub fn base_budget(l: f32) -> f32 {
    let first = B_ANCHORS[0];
    let last = B_ANCHORS[B_ANCHORS.len() - 1];
    if l <= first.0 {
        return first.1;
    }
    if l >= last.0 {
        return last.1;
    }
    for pair in B_ANCHORS.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if l <= x1 {
            return y0 + (y1 - y0) * (l - x0) / (x1 - x0);
        }
    }
    last.1
}

/// The hue correction `k(H)`, wrap-around linear between anchors.
pub fn hue_budget(h_deg: f32) -> f32 {
    let mut h = h_deg.rem_euclid(360.0);
    let first = K_ANCHORS[0];
    if h < first.0 {
        h += 360.0;
    }
    let wrap = (first.0 + 360.0, first.1);
    let mut prev = K_ANCHORS[0];
    for &anchor in K_ANCHORS.iter().skip(1).chain(std::iter::once(&wrap)) {
        if h <= anchor.0 {
            let (x0, y0) = prev;
            let (x1, y1) = anchor;
            return y0 + (y1 - y0) * (h - x0) / (x1 - x0);
        }
        prev = anchor;
    }
    1.0
}

/// The aesthetic ceiling: `min(k(H)·B(L), 0.96·gamut_max_chroma(L, H))`.
pub fn c_max(l: f32, h_deg: f32) -> f32 {
    (hue_budget(h_deg) * base_budget(l)).min(0.96 * gamut_max_chroma(l, h_deg))
}

/// The most budget a light color may take. The curve is drawn for dark
/// surfaces. The same share of it at a light one reads as grey.
pub const LIGHT_FULL: f32 = 1.8;

/// The end of the saturation dial at lightness `l`: 1 for dark and middle
/// colors, [`LIGHT_FULL`] in the light band.
pub fn full(l: f32) -> f32 {
    1.0 + (LIGHT_FULL - 1.0) * ((l - 0.62) / (LIGHT_BAND.0 - 0.62)).clamp(0.0, 1.0)
}

/// The chroma of dial value `s`. Up to 1 it is that share of [`c_max`]. Past
/// it, only light colors go on, as far as the gamut lets them.
fn chroma(l: f32, s: f32, h_deg: f32) -> f32 {
    let s = s.clamp(0.0, full(l));
    if s <= 1.0 {
        return s * c_max(l, h_deg);
    }
    (s * hue_budget(h_deg) * base_budget(l)).min(0.96 * gamut_max_chroma(l, h_deg))
}

/// The dial value of chroma `c`: what [`constrain`] makes `c` from, held to
/// the end of the dial.
pub fn dial(l: f32, c: f32, h_deg: f32) -> f32 {
    let ceiling = c_max(l, h_deg);
    if ceiling < 1e-4 {
        return 0.0;
    }
    let s = c / ceiling;
    if s <= 1.0 {
        return s.max(0.0);
    }
    (c / (hue_budget(h_deg) * base_budget(l))).clamp(1.0, full(l))
}

/// The control manifold -> a concrete, always-in-gamut color:
/// `OKLCH(L, s·C_max(L, H), H)` with L clamped into the curve's domain and `s`
/// into `0..=`[`full`].
pub fn constrain(l: f32, s: f32, h_deg: f32) -> Oklch {
    let l = l.clamp(L_MIN, L_MAX);
    let h_deg = h_deg.rem_euclid(360.0);
    Oklch {
        l,
        c: chroma(l, s, h_deg),
        h_deg,
    }
}

// --- Seeds -------------------------------------------------------------------

/// The lightness band a seed may take (airy to deep).
pub const SEED_L_MAX: f32 = L_MAX;
pub const SEED_L_MIN: f32 = L_MIN;

/// A position on the control manifold: the three continuous controls of ONE
/// theme seed. Distinct from [`Oklch`], which is the concrete color a
/// position resolves to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seed {
    /// Seed lightness, in [`SEED_L_MIN`]..=[`SEED_L_MAX`].
    pub l: f32,
    /// Saturation dial 0..=[`full`]: the fraction of `C_max(l, h)` taken.
    pub s: f32,
    /// OKLCH hue, degrees.
    pub h_deg: f32,
}

impl Seed {
    /// Lightness (held to the range a theme can take), fullness 0 to 1 (more
    /// for a light color, see [`full`]), and hue in degrees.
    pub fn new(l: f32, s: f32, h_deg: f32) -> Self {
        let l = l.clamp(SEED_L_MIN, SEED_L_MAX);
        Seed {
            l,
            s: s.clamp(0.0, full(l)),
            h_deg: h_deg.rem_euclid(360.0),
        }
    }

    /// The concrete, always-in-gamut color at this position.
    pub fn color(&self) -> Oklch {
        constrain(self.l, self.s, self.h_deg)
    }

    /// Project an arbitrary color onto the manifold: lightness clamps into
    /// the seed band, hue is preserved exactly, chroma projects radially onto
    /// the dial (the perceptually gentlest correction).
    pub fn project(raw: Oklch) -> Self {
        let l = raw.l.clamp(SEED_L_MIN, SEED_L_MAX);
        Seed { l, s: dial(l, raw.c, raw.h_deg), h_deg: raw.h_deg.rem_euclid(360.0) }
    }

    /// Parse a `"#rrggbb"` color and project it onto the manifold.
    pub fn from_hex(hex: &str) -> Option<Self> {
        Oklch::from_hex(hex).map(Self::project)
    }
}

// --- Harmony between seeds ---------------------------------------------------
//
// Constraining each seed individually is not enough to make an ARRANGEMENT
// look designed. Extra colors are derived from a primary through an explicit
// harmony relationship: adjacent seeds sit one legal hue step apart, and every
// seed stays within a depth band and a vividness band of the primary.

/// Legal adjacent-hue interval for an analogous arrangement, degrees.
pub const HARMONY_ANALOGOUS: (f32, f32) = (25.0, 45.0);
/// Legal adjacent-hue interval for a soft-complement arrangement, degrees.
/// Deliberately short of 180°: the exact opposite of a hue reads as vibration.
pub const HARMONY_SOFT_COMPLEMENT: (f32, f32) = (145.0, 170.0);
/// Maximum |ΔL| any seed may hold against the primary.
pub const HARMONY_L_BAND: f32 = 0.08;
/// Maximum |Δs| any seed may hold against the primary.
pub const HARMONY_S_BAND: f32 = 0.12;
/// The default step when an arrangement grows its second seed.
pub const HARMONY_DEFAULT_STEP: f32 = 36.0;

/// Shortest circular distance from `b` to `a`, degrees in [-180, 180).
pub fn hue_delta(a: f32, b: f32) -> f32 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// Snap a raw adjacent-hue step onto the nearest legal harmony interval,
/// preserving its direction. A step already inside an interval passes through
/// exactly.
pub fn snap_harmony_step(raw_step_deg: f32) -> f32 {
    let sign = if raw_step_deg < 0.0 { -1.0 } else { 1.0 };
    let magnitude = raw_step_deg.abs().min(180.0);
    if magnitude < 1.0 {
        return sign * HARMONY_DEFAULT_STEP;
    }
    let snap_into = |(lo, hi): (f32, f32)| magnitude.clamp(lo, hi);
    let analogous = snap_into(HARMONY_ANALOGOUS);
    let complement = snap_into(HARMONY_SOFT_COMPLEMENT);
    let snapped = if (magnitude - analogous).abs() <= (magnitude - complement).abs() {
        analogous
    } else {
        complement
    };
    sign * snapped
}

fn arrangement_step(seeds: &[Seed], anchor: usize) -> f32 {
    if seeds.len() < 2 {
        return HARMONY_DEFAULT_STEP;
    }
    let (from, index) = if anchor == 0 { (1, 1.0) } else { (anchor, anchor as f32) };
    snap_harmony_step(hue_delta(seeds[from].h_deg, seeds[0].h_deg) / index)
}

/// Project a seed arrangement onto the harmony constraint, holding `anchor`
/// (the seed being manipulated) fixed in hue and moving the others. The
/// primary (index 0) always keeps its own depth and vividness.
pub fn harmonize(seeds: &mut [Seed], anchor: usize) {
    if seeds.len() < 2 {
        if let Some(seed) = seeds.first_mut() {
            *seed = Seed::new(seed.l, seed.s, seed.h_deg);
        }
        return;
    }
    let anchor = anchor.min(seeds.len() - 1);
    let step = arrangement_step(seeds, anchor);
    seeds[0] = Seed::new(seeds[0].l, seeds[0].s, seeds[0].h_deg);
    let primary = seeds[0];
    let (l_lo, l_hi) = (
        (primary.l - HARMONY_L_BAND).max(SEED_L_MIN),
        (primary.l + HARMONY_L_BAND).min(SEED_L_MAX),
    );
    let (s_lo, s_hi) = (
        (primary.s - HARMONY_S_BAND).max(0.0),
        (primary.s + HARMONY_S_BAND).min(1.0),
    );
    for (index, seed) in seeds.iter_mut().enumerate().skip(1) {
        seed.h_deg = (primary.h_deg + step * index as f32).rem_euclid(360.0);
        seed.l = seed.l.clamp(l_lo, l_hi);
        seed.s = seed.s.clamp(s_lo, s_hi);
    }
}

/// The next seed a harmonic arrangement grows into: the primary's depth and
/// vividness carried forward at the arrangement's own hue step.
pub fn next_harmonic(seeds: &[Seed]) -> Option<Seed> {
    let primary = *seeds.first()?;
    let step = arrangement_step(seeds, seeds.len().saturating_sub(1));
    Some(Seed {
        l: primary.l,
        s: primary.s,
        h_deg: (primary.h_deg + step * seeds.len() as f32).rem_euclid(360.0),
    })
}

// --- Appearance bands --------------------------------------------------------

/// The dark seed band.
pub const DARK_BAND: (f32, f32) = (SEED_L_MIN, 0.45);
/// The light seed band.
pub const LIGHT_BAND: (f32, f32) = (0.72, SEED_L_MAX);

/// Re-project a seed across the appearance bands preserving relative depth:
/// a seed in the *opposite* band moves (same H, same s, chroma re-derived
/// through the curve at the new L); a seed already band-matched, or in the
/// mid band, passes through unchanged.
pub fn seed_for_appearance(seed: Seed, dark: bool) -> Seed {
    let (dark_lo, dark_hi) = DARK_BAND;
    let (light_lo, light_hi) = LIGHT_BAND;
    let l = if dark {
        if (light_lo..=light_hi).contains(&seed.l) {
            let u = ((light_hi - seed.l) / (light_hi - light_lo)).clamp(0.0, 1.0);
            dark_lo + u * (dark_hi - dark_lo)
        } else {
            seed.l
        }
    } else if (dark_lo..=dark_hi).contains(&seed.l) {
        let u = ((seed.l - dark_lo) / (dark_hi - dark_lo)).clamp(0.0, 1.0);
        light_hi - u * (light_hi - light_lo)
    } else {
        seed.l
    };
    Seed { l, s: seed.s.min(full(l)), ..seed }
}

// --- Interpolation -----------------------------------------------------------

/// Below this chroma a color is treated as achromatic in [`lerp`]: its hue is
/// quantization noise, so blends must not sweep through it.
pub const ACHROMATIC_EPS: f32 = 0.005;

/// Perceptual blend between two colors. L and C interpolate linearly; hue
/// takes the shortest arc. Achromatic endpoints hold the other end's hue.
/// Chroma projects onto the gamut at the blended `(L, H)`, because two
/// in-gamut endpoints do not guarantee an in-gamut path.
pub fn lerp(a: Oklch, b: Oklch, t: f32) -> Oklch {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let a_achromatic = a.c < ACHROMATIC_EPS;
    let b_achromatic = b.c < ACHROMATIC_EPS;
    let h_deg = if a_achromatic && !b_achromatic {
        b.h_deg
    } else if b_achromatic {
        a.h_deg
    } else {
        let mut dh = (b.h_deg - a.h_deg).rem_euclid(360.0);
        if dh > 180.0 {
            dh -= 360.0;
        }
        (a.h_deg + dh * t).rem_euclid(360.0)
    };
    let l = a.l + (b.l - a.l) * t;
    let c = (a.c + (b.c - a.c) * t).min(gamut_max_chroma(l, h_deg));
    Oklch { l, c, h_deg }
}

// --- Contrast (APCA-approximate, all in oklch L) -----------------------------
//
// For pure greys Oklab's L is exactly Y^(1/3), so an achromatic APCA
// approximation maps cleanly onto L; chroma has negligible contrast effect,
// so ink/surface pairs are judged by their L alone.

/// The least contrast for text, on the scale of [`lc`].
pub const LC_TEXT: f32 = 60.0;
/// The least contrast for large or secondary text.
pub const LC_QUIET: f32 = 45.0;
/// The least contrast for parts of controls.
pub const LC_UI: f32 = 30.0;

/// Signed APCA-approximate lightness contrast between ink and background,
/// both given as oklch L. Positive = dark ink on a lighter background.
pub fn lc(l_ink: f32, l_bg: f32) -> f32 {
    let y_ink = l_ink.clamp(0.0, 1.0).powi(3);
    let y_bg = l_bg.clamp(0.0, 1.0).powi(3);
    if y_bg >= y_ink {
        1.14 * (y_bg.powf(0.56) - y_ink.powf(0.57)) * 100.0
    } else {
        1.14 * (y_bg.powf(0.65) - y_ink.powf(0.62)) * 100.0
    }
}

/// The effective background L of a surface (L `surface_l`, opacity `alpha`)
/// composited over a backdrop of L `backdrop_l`.
pub fn effective_l(surface_l: f32, alpha: f32, backdrop_l: f32) -> f32 {
    let alpha = alpha.clamp(0.0, 1.0);
    alpha * surface_l + (1.0 - alpha) * backdrop_l
}

/// Worst-case |Lc| of `ink_l` over a translucent surface across EVERY
/// backdrop (what is behind a glass surface is unknowable).
pub fn worst_case_lc(surface_l: f32, alpha: f32, ink_l: f32) -> f32 {
    let lo = effective_l(surface_l, alpha, 0.0);
    let hi = effective_l(surface_l, alpha, 1.0);
    if (lo..=hi).contains(&ink_l) {
        return 0.0;
    }
    lc(ink_l, lo).abs().min(lc(ink_l, hi).abs())
}

/// The darkest and lightest ink lightness the system will produce.
pub const INK_L_DARKEST: f32 = 0.16;
pub const INK_L_LIGHTEST: f32 = 0.985;

/// The ink lightness that reaches `target_lc` against a background of
/// lightness `bg_l`, staying as close to the background as the target allows
/// (so quiet inks are quiet, not maximal). The polarity is whichever side can
/// reach more contrast. Returns the ink L and the |Lc| actually achieved,
/// which is below `target_lc` only when neither polarity can reach it.
pub fn ink_l_for(bg_l: f32, target_lc: f32) -> (f32, f32) {
    let dark_best = lc(INK_L_DARKEST, bg_l).abs();
    let light_best = lc(INK_L_LIGHTEST, bg_l).abs();
    let (extreme, best) = if dark_best >= light_best {
        (INK_L_DARKEST, dark_best)
    } else {
        (INK_L_LIGHTEST, light_best)
    };
    if best <= target_lc {
        return (extreme, best);
    }
    // |Lc| grows monotonically as the ink moves from the background toward
    // the extreme, so bisect for the nearest ink that meets the target.
    let (mut near, mut far) = (bg_l, extreme);
    for _ in 0..24 {
        let mid = (near + far) * 0.5;
        if lc(mid, bg_l).abs() >= target_lc {
            far = mid;
        } else {
            near = mid;
        }
    }
    (far, lc(far, bg_l).abs())
}

// --- Accent ------------------------------------------------------------------

/// The seed-chroma band across which [`accent`] moves from the theme's ink
/// to the lifted seed hue.
pub const ACCENT_NEUTRAL_C: (f32, f32) = (0.015, 0.035);

/// The identity color for focus rings and primary buttons: the seed's hue
/// lifted to a legible lightness, chroma boosted 1.6× with a 0.10 floor and a
/// 0.9·gamut ceiling. A near-neutral seed has no hue worth lifting, so below
/// [`ACCENT_NEUTRAL_C`] the accent blends continuously into the theme's ink.
pub fn accent(seed: Oklch, dark: bool) -> Oklch {
    let l = if dark { 0.72 } else { 0.46 };
    let c = (1.6 * seed.c).max(0.10).min(0.9 * gamut_max_chroma(l, seed.h_deg));
    let colored = Oklch { l, c, h_deg: seed.h_deg };
    let ink = Oklch { l: if dark { 0.92 } else { 0.22 }, c: 0.0, h_deg: seed.h_deg };
    let (lo, hi) = ACCENT_NEUTRAL_C;
    let t = ((seed.c - lo) / (hi - lo)).clamp(0.0, 1.0);
    lerp(ink, colored, t * t * (3.0 - 2.0 * t))
}

// --- Identity ramp -----------------------------------------------------------

/// Lightness anchors of an identity ramp, light to dark.
pub const RAMP_L: [f32; 4] = [0.88, 0.66, 0.42, 0.26];
/// Vividness floor for the ramp: an identity mark that resolves to grey
/// identifies nothing.
pub const RAMP_MIN_S: f32 = 0.45;

/// Four identity tones for a seed, light to dark. Every tone runs through
/// [`constrain`], so it takes the aesthetic budget at ITS own lightness.
pub fn ramp(seed: Seed) -> [Oklch; 4] {
    let s = seed.s.max(RAMP_MIN_S);
    RAMP_L.map(|l| constrain(l, s, seed.h_deg))
}

// --- Ranges of unknown backdrops -----------------------------------------------
//
// What sits behind a translucent surface, a cut or a blurred backdrop is often
// not one color but anything within a band of lightness. Ink on it has to be
// legible at both ends of that band.

/// The lightness band `[lo, hi]` a surface of lightness `surface_l` and
/// opacity `alpha` shows when composited over a backdrop anywhere in
/// `[backdrop_lo, backdrop_hi]`.
pub fn effective_range(surface_l: f32, alpha: f32, backdrop_lo: f32, backdrop_hi: f32) -> (f32, f32) {
    let a = effective_l(surface_l, alpha, backdrop_lo);
    let b = effective_l(surface_l, alpha, backdrop_hi);
    (a.min(b), a.max(b))
}

/// The lightness band a blurred backdrop takes after `brightness` (an Oklab L
/// multiplier) and a remap of L into `[lo, hi]`. Blur only averages, so it
/// never widens the band; saturation does not touch L.
pub fn backdrop_range(under: (f32, f32), brightness: f32, remap: (f32, f32)) -> (f32, f32) {
    let bright = |l: f32| (l * brightness).clamp(0.0, 1.0);
    let map = |l: f32| remap.0 + bright(l) * (remap.1 - remap.0);
    let (a, b) = (map(under.0), map(under.1));
    (a.min(b), a.max(b))
}

/// Worst-case |Lc| of an ink of lightness `ink_l` over any background in
/// `[lo, hi]`.
pub fn lc_over_range(ink_l: f32, lo: f32, hi: f32) -> f32 {
    if (lo..=hi).contains(&ink_l) {
        return 0.0;
    }
    lc(ink_l, lo).abs().min(lc(ink_l, hi).abs())
}

/// [`ink_l_for`] over a band of backgrounds: the ink lightness that reaches
/// `target_lc` against EVERY background lightness in `[lo, hi]`, as close to
/// the band as the target allows. Dark ink is judged against the darkest
/// end, light ink against the lightest. Returns the ink L and the worst-case
/// |Lc| reached, below `target_lc` only when neither polarity can reach it.
pub fn ink_l_for_range(lo: f32, hi: f32, target_lc: f32) -> (f32, f32) {
    let (lo, hi) = (lo.min(hi).clamp(0.0, 1.0), hi.max(lo).clamp(0.0, 1.0));
    if hi - lo < 1e-5 {
        return ink_l_for(lo, target_lc);
    }
    let dark_best = lc_over_range(INK_L_DARKEST, lo, hi);
    let light_best = lc_over_range(INK_L_LIGHTEST, lo, hi);
    let (near, extreme, best) = if dark_best >= light_best {
        (lo, INK_L_DARKEST, dark_best)
    } else {
        (hi, INK_L_LIGHTEST, light_best)
    };
    if best <= target_lc {
        return (extreme, best);
    }
    let (mut near, mut far) = (near, extreme);
    for _ in 0..24 {
        let mid = (near + far) * 0.5;
        if lc_over_range(mid, lo, hi) >= target_lc {
            far = mid;
        } else {
            near = mid;
        }
    }
    (far, lc_over_range(far, lo, hi))
}

/// Oklab `(L, a, b)` to non-linear sRGB, channel-clamped.
pub fn oklab_to_srgb(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let (r, g, bb) = oklab_to_linear_srgb(l, a, b);
    (linear_to_srgb(r.clamp(0.0, 1.0)), linear_to_srgb(g.clamp(0.0, 1.0)), linear_to_srgb(bb.clamp(0.0, 1.0)))
}
