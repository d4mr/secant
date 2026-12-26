//! What code is painted with: core's syntax inks
//! ([`secant::theme::Syntax`]), and washes behind text. Inks are painted as
//! [`Ink::Syntax`](secant::theme::Ink::Syntax), so they are solved against
//! whatever the code sits on and are part of the theme's own audit.

use secant::color::{self, Oklch};
use secant::theme::{Ink, Paint, Theme};

use crate::syntax::Highlight;

pub use secant::theme::Syntax as SyntaxInk;

/// The ink of a highlight.
pub fn ink_for(h: Highlight) -> SyntaxInk {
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

/// `ink` on a surface of lightness `bg_l`.
pub fn ink_on(theme: &Theme, ink: SyntaxInk, bg_l: f32) -> Oklch {
    theme.ink(Ink::Syntax(ink), bg_l).color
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
        let keeps = |l: f32| SyntaxInk::ALL.iter().all(|ink| color::lc(ink_on(theme, *ink, bg_l).l, l).abs() >= ink.guaranteed_lc());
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
