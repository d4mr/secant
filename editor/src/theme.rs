//! Syntax inks: color roles for code, solved against the surface the code
//! sits on, the way core solves its own inks.
//!
//! Core's [`Ink`](secant::theme::Ink) roles cover text (primary, quiet,
//! faint, accent). Code needs a dozen more that are told apart by hue. Each
//! [`SyntaxInk`] is a recipe: a fixed hue (keywords are violet in every
//! theme, strings green), a contrast target, and a fraction of the chroma
//! budget at the solved lightness. The lightness is solved with core's
//! `color::ink_l_for` against the actual background, so every role is
//! legible on every theme; `tests/theme.rs` sweeps the seed manifold to
//! prove it.

use secant::color::{self, Oklch};
use secant::theme::{Paint, Theme};

use crate::syntax::Highlight;

/// A color role for code and editor marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyntaxInk {
    Plain,
    Keyword,
    Type,
    Function,
    String,
    Number,
    Constant,
    Comment,
    Operator,
    Punctuation,
    Property,
    Attribute,
    Variable,
    Heading,
    Link,
    Inserted,
    Deleted,
    Error,
    Warning,
    /// Inlay hints and fold placeholders: text that is not in the buffer.
    Ghost,
    /// Line numbers.
    Gutter,
}

impl SyntaxInk {
    pub const ALL: [SyntaxInk; 21] = [
        SyntaxInk::Plain,
        SyntaxInk::Keyword,
        SyntaxInk::Type,
        SyntaxInk::Function,
        SyntaxInk::String,
        SyntaxInk::Number,
        SyntaxInk::Constant,
        SyntaxInk::Comment,
        SyntaxInk::Operator,
        SyntaxInk::Punctuation,
        SyntaxInk::Property,
        SyntaxInk::Attribute,
        SyntaxInk::Variable,
        SyntaxInk::Heading,
        SyntaxInk::Link,
        SyntaxInk::Inserted,
        SyntaxInk::Deleted,
        SyntaxInk::Error,
        SyntaxInk::Warning,
        SyntaxInk::Ghost,
        SyntaxInk::Gutter,
    ];

    pub fn for_highlight(h: Highlight) -> SyntaxInk {
        match h {
            Highlight::Plain | Highlight::Emphasis => SyntaxInk::Plain,
            Highlight::Keyword | Highlight::ListMarker => SyntaxInk::Keyword,
            Highlight::Type => SyntaxInk::Type,
            Highlight::Function | Highlight::Macro => SyntaxInk::Function,
            Highlight::String | Highlight::Code => SyntaxInk::String,
            Highlight::Escape | Highlight::Number => SyntaxInk::Number,
            Highlight::Constant | Highlight::Lifetime => SyntaxInk::Constant,
            Highlight::Comment | Highlight::Quote => SyntaxInk::Comment,
            Highlight::Operator => SyntaxInk::Operator,
            Highlight::Punctuation => SyntaxInk::Punctuation,
            Highlight::Property => SyntaxInk::Property,
            Highlight::Attribute => SyntaxInk::Attribute,
            Highlight::Variable => SyntaxInk::Variable,
            Highlight::Heading | Highlight::Strong => SyntaxInk::Heading,
            Highlight::Link => SyntaxInk::Link,
        }
    }

    /// `(hue in degrees or None for the theme's own hue, target |Lc|,
    /// fraction of the chroma budget)`.
    fn recipe(self) -> (Option<f32>, f32, f32) {
        match self {
            SyntaxInk::Plain => (None, 80.0, 0.0),
            SyntaxInk::Keyword => (Some(300.0), 72.0, 0.95),
            SyntaxInk::Type => (Some(195.0), 72.0, 0.9),
            SyntaxInk::Function => (Some(250.0), 72.0, 0.9),
            SyntaxInk::String => (Some(140.0), 72.0, 0.9),
            SyntaxInk::Number => (Some(55.0), 72.0, 0.95),
            SyntaxInk::Constant => (Some(30.0), 72.0, 0.9),
            SyntaxInk::Comment => (None, 56.0, 0.25),
            SyntaxInk::Operator => (Some(330.0), 70.0, 0.55),
            SyntaxInk::Punctuation => (None, 64.0, 0.15),
            SyntaxInk::Property => (Some(220.0), 72.0, 0.6),
            SyntaxInk::Attribute => (Some(85.0), 72.0, 0.85),
            SyntaxInk::Variable => (Some(10.0), 72.0, 0.8),
            SyntaxInk::Heading => (Some(265.0), 80.0, 0.7),
            SyntaxInk::Link => (Some(235.0), 72.0, 1.0),
            SyntaxInk::Inserted => (Some(145.0), 72.0, 0.9),
            SyntaxInk::Deleted => (Some(25.0), 72.0, 0.9),
            SyntaxInk::Error => (Some(25.0), 72.0, 1.0),
            SyntaxInk::Warning => (Some(75.0), 72.0, 1.0),
            SyntaxInk::Ghost => (None, 56.0, 0.2),
            SyntaxInk::Gutter => (None, 55.0, 0.15),
        }
    }

    /// The contrast this role is solved for.
    pub fn target_lc(self) -> f32 {
        self.recipe().1
    }

    /// The contrast this role is guaranteed to reach on every theme
    /// surface, the way core guarantees its own inks: text (Lc 60) for
    /// code, quiet text (Lc 45) for comments, punctuation, the gutter and
    /// ghost text. Targets are higher; mid-lightness surfaces cannot reach
    /// them with any ink, and there the ink goes as far as it can.
    pub fn guaranteed_lc(self) -> f32 {
        match self {
            SyntaxInk::Comment | SyntaxInk::Gutter | SyntaxInk::Ghost | SyntaxInk::Punctuation => color::LC_QUIET,
            _ => color::LC_TEXT,
        }
    }

    /// Solve this role against a background of lightness `bg_l`.
    pub fn resolve(self, theme: &Theme, bg_l: f32) -> Oklch {
        let (hue, lc, share) = self.recipe();
        let h = hue.unwrap_or(theme.seed().h_deg);
        let (l, _) = color::ink_l_for(bg_l, lc);
        // Code needs more color than surfaces: hues are how roles are told
        // apart. The budget is a fixed chroma, balanced across hues the way
        // core balances surfaces, and kept inside the gamut.
        let budget = (0.15 * color::hue_budget(h)).min(0.92 * color::gamut_max_chroma(l, h));
        let c = if hue.is_none() { 0.012_f32.max(share * theme.surface.c).min(0.04) } else { share * budget };
        Oklch { l, c: c.min(0.9 * color::gamut_max_chroma(l, h)), h_deg: h }
    }

    /// As a paint for `.ink(..)` or `.fill(..)`, solved for `bg_l`.
    pub fn paint(self, theme: &Theme, bg_l: f32) -> Paint {
        Paint::Raw(self.resolve(theme, bg_l), 1.0)
    }
}

/// Washes behind text: selections, the current line, search matches, diff
/// hunks. A wash tints by hue and moves the lightness under the text only a
/// little (toward the ink, where it shows), so inks solved for the surface
/// keep their contrast on it; `tests/theme.rs` holds every role to its
/// guarantee under every wash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wash {
    Selection,
    InactiveSelection,
    CurrentLine,
    Match,
    CurrentMatch,
    BracketMatch,
    Inserted,
    Deleted,
    IndentGuide,
    ActiveIndentGuide,
}

impl Wash {
    /// `(hue or None for the accent hue, or the surface's own hue for a
    /// grey wash, lightness step toward the ink, chroma, alpha)`.
    fn recipe(self, theme: &Theme) -> (f32, f32, f32, f32) {
        let accent = theme.accent.h_deg;
        let own = theme.surface.h_deg;
        match self {
            Wash::Selection => (accent, 0.045, 0.10, 1.0),
            Wash::InactiveSelection => (own, 0.06, 0.015, 1.0),
            Wash::CurrentLine => (own, 0.03, 0.01, 1.0),
            Wash::Match => (85.0, 0.035, 0.06, 1.0),
            Wash::CurrentMatch => (70.0, 0.05, 0.14, 1.0),
            Wash::BracketMatch => (own, 0.22, 0.02, 1.0),
            Wash::Inserted => (145.0, 0.03, 0.07, 1.0),
            Wash::Deleted => (25.0, 0.03, 0.07, 1.0),
            Wash::IndentGuide => (own, 0.10, 0.01, 1.0),
            Wash::ActiveIndentGuide => (own, 0.22, 0.015, 1.0),
        }
    }

    /// The wash as a paint over a surface of lightness `bg_l`.
    pub fn paint(self, theme: &Theme, bg_l: f32) -> Paint {
        Paint::Raw(self.resolve(theme, bg_l), 1.0)
    }

    pub fn resolve(self, theme: &Theme, bg_l: f32) -> Oklch {
        let (h, dl, c, _) = self.recipe(theme);
        let (ink_l, _) = color::ink_l_for(bg_l, 80.0);
        let toward = if ink_l > bg_l { 1.0 } else { -1.0 };
        // Toward the ink shows best, but on mid-lightness surfaces the inks
        // have no contrast to spare; there the wash steps away instead.
        let keeps = |l: f32| SyntaxInk::ALL.iter().all(|ink| color::lc(ink.resolve(theme, bg_l).l, l).abs() >= ink.guaranteed_lc());
        let near = (bg_l + toward * dl).clamp(0.0, 1.0);
        let l = if keeps(near) { near } else { (bg_l - toward * dl).clamp(0.0, 1.0) };
        Oklch { l, c: c.min(0.9 * color::gamut_max_chroma(l, h)), h_deg: h }
    }
}

/// The lightness a wash leaves behind on a surface of lightness `bg_l`
/// (what inks over it actually sit on).
pub fn washed_l(theme: &Theme, wash: Wash, bg_l: f32) -> f32 {
    wash.resolve(theme, bg_l).l
}
