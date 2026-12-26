//! Secant Editor: text buffers, display maps, highlighting, diffs and
//! streamed text, with views built on Secant's public API.
//!
//! The model is headless and testable on its own: [`Buffer`] (a rope with
//! anchors, transactions and an edit log), [`DisplayMap`] (folds, inlays,
//! tabs, soft wrap, blocks), [`Highlighter`] (incremental, per line),
//! [`Editor`] (selections and every editing command) and [`diff`]. The
//! views ([`editor`], [`code_block`]) render only what is on screen.

// Lists of ranges are this crate's currency (edits, selections), so a
// one-range list is not a mistake.
#![allow(clippy::single_range_in_vec_init)]

/// The README's examples, compiled with the crate's.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

pub mod buffer;
pub mod diff;
pub mod display;
mod edge;
pub mod editor;
pub mod keymap;
pub mod markdown;
pub mod selection;
mod sumvec;
pub mod syntax;
#[cfg(feature = "term")]
pub mod terminal;
#[cfg(feature = "workspace")]
pub mod workspace;
pub mod theme;
pub mod view;
#[doc(hidden)]
pub mod testing;

pub use buffer::{Anchor, Bias, Buffer, Change, Edit, EditKind, LineEdit, LineEnding, Point, Snapshot};
pub use display::{DisplayMap, DisplayPoint, DisplayRow};
pub use editor::{ClickModifiers, Command, Editor, Motion, SearchQuery, Viewport};
pub use selection::Sel;
pub use sumvec::SumVec;
pub use syntax::{Highlight, Highlighter, Language};
pub use markdown::{Markdown, MarkdownHandle, MarkdownRevision, MarkdownStyle, markdown, markdown_with};
pub use view::{EditorHandle, EditorRevision, EditorStyle, code_block, editor, editor_with};
#[cfg(feature = "kit")]
pub use view::editor_card;
