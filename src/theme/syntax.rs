//! Ink roles told apart by hue: code, diffs, and marks for what is wrong.
//!
//! Each [`Syntax`] role is a recipe: a fixed hue (a keyword is violet in
//! every theme, a string green), a contrast target, and a share of the
//! chroma there is at the lightness that reaches it. The lightness is solved
//! against what the ink sits on, as every ink's is.

use crate::color::{self, Oklch};

/// A color role for code and editor marks. Use it as an ink:
/// `.ink(Syntax::Keyword)`, `Span::ink(Syntax::String)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Syntax {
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
    /// Something wrong: an error's text.
    Error,
    /// The wave under a misspelled word: a line, not letters, so it can be
    /// as light and as red as a line may be.
    Misspelled,
    Warning,
    /// Inlay hints and fold placeholders: text that is not in the buffer.
    Ghost,
    /// Line numbers.
    Gutter,
}

impl Syntax {
    pub const ALL: [Syntax; 22] = [
        Syntax::Plain,
        Syntax::Keyword,
        Syntax::Type,
        Syntax::Function,
        Syntax::String,
        Syntax::Number,
        Syntax::Constant,
        Syntax::Comment,
        Syntax::Operator,
        Syntax::Punctuation,
        Syntax::Property,
        Syntax::Attribute,
        Syntax::Variable,
        Syntax::Heading,
        Syntax::Link,
        Syntax::Inserted,
        Syntax::Deleted,
        Syntax::Error,
        Syntax::Misspelled,
        Syntax::Warning,
        Syntax::Ghost,
        Syntax::Gutter,
    ];

    /// `(hue in degrees or None for the theme's own hue, target |Lc|,
    /// fraction of the chroma budget)`.
    fn recipe(self) -> (Option<f32>, f32, f32) {
        match self {
            Syntax::Plain => (None, 80.0, 0.0),
            Syntax::Keyword => (Some(300.0), 72.0, 0.95),
            Syntax::Type => (Some(195.0), 72.0, 0.9),
            Syntax::Function => (Some(250.0), 72.0, 0.9),
            Syntax::String => (Some(140.0), 72.0, 0.9),
            Syntax::Number => (Some(55.0), 72.0, 0.95),
            Syntax::Constant => (Some(30.0), 72.0, 0.9),
            Syntax::Comment => (None, 56.0, 0.25),
            Syntax::Operator => (Some(330.0), 70.0, 0.55),
            Syntax::Punctuation => (None, 64.0, 0.15),
            Syntax::Property => (Some(220.0), 72.0, 0.6),
            Syntax::Attribute => (Some(85.0), 72.0, 0.85),
            Syntax::Variable => (Some(10.0), 72.0, 0.8),
            Syntax::Heading => (Some(265.0), 80.0, 0.7),
            Syntax::Link => (Some(235.0), 72.0, 1.0),
            Syntax::Inserted => (Some(145.0), 72.0, 0.9),
            Syntax::Deleted => (Some(25.0), 72.0, 0.9),
            Syntax::Error => (Some(25.0), 72.0, 1.0),
            Syntax::Misspelled => (Some(25.0), 45.0, 1.6),
            Syntax::Warning => (Some(75.0), 72.0, 1.0),
            Syntax::Ghost => (None, 56.0, 0.2),
            Syntax::Gutter => (None, 55.0, 0.15),
        }
    }

    /// The contrast this role is solved for.
    pub fn target_lc(self) -> f32 {
        self.recipe().1
    }

    /// The contrast this role reaches on every theme surface: body text
    /// (Lc 60) for code, quiet text (Lc 45) for comments, punctuation, the
    /// gutter and ghost text. Targets are higher; mid-lightness surfaces
    /// cannot reach them with any ink, and there the ink goes as far as it
    /// can. A misspelling's wave reaches what a control's outline does
    /// (Lc 30).
    pub fn guaranteed_lc(self) -> f32 {
        match self {
            Syntax::Misspelled => color::LC_UI,
            Syntax::Comment | Syntax::Gutter | Syntax::Ghost | Syntax::Punctuation => color::LC_QUIET,
            _ => color::LC_TEXT,
        }
    }

    /// The color at lightness `l`, in a theme of hue `own` whose surface has
    /// the chroma `surface_c`.
    pub(super) fn color(self, l: f32, own: f32, surface_c: f32) -> Oklch {
        let (hue, _, share) = self.recipe();
        let h_deg = hue.unwrap_or(own);
        let most = color::gamut_max_chroma(l, h_deg);
        // Code needs more color than surfaces: hues are how roles are told
        // apart. The budget is a fixed chroma, balanced across hues the way
        // surfaces are, and kept inside the gamut.
        let c = match hue {
            None => 0.012_f32.max(share * surface_c).min(0.04),
            Some(h) => share * (0.15 * color::hue_budget(h)).min(0.92 * most),
        };
        Oklch { l, c: c.min(0.9 * most), h_deg }
    }
}
