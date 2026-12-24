//! A thin safe binding to [libghostty-vt](https://github.com/ghostty-org/ghostty)
//! (MIT), pinned in `GHOSTTY_COMMIT`, and a pty.
//!
//! * [`Terminal`]: parsing, screens, scrollback, reflow, modes, selection,
//!   hyperlinks, paste, query replies. All libghostty; nothing here
//!   interprets an escape sequence.
//! * [`RenderState`] and [`Grid`]: the viewport as plain owned data,
//!   re-read only where libghostty says rows changed.
//! * [`KeyEncoder`] and [`MouseEncoder`]: keys and mouse events in whatever
//!   protocol the program asked for.
//! * [`pty::Pty`]: a program on a pseudo-terminal, read on a background
//!   thread.
//!
//! libghostty's handles are not thread-safe, so [`Terminal`] and the
//! encoders are neither `Send` nor `Sync`: they live on the thread that
//! draws. The pty's threads only move bytes.
//!
//! The library is built once by `editor/term/fetch-libghostty.sh` into the
//! target directory; this crate's build script only links it and
//! generates bindings from its headers, and fails with that instruction
//! when it is missing.

#[allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unnecessary_transmutes, clippy::all)]
pub mod sys {
    include!(concat!(env!("OUT_DIR"), "/ghostty_vt.rs"));
}

pub mod input;
pub mod pty;
pub mod vt;

pub use input::{Action, Geometry, Key, KeyEncoder, Mods, MouseAction, MouseButton, MouseEncoder};
pub use vt::{Cell, Cursor, CursorStyle, Error, Glyph, Grid, Mark, Mode, Paste, PromptEvent, PromptKind, RenderState, Rgb, Row, Screen, Scroll, Scrollbar, Selection, Terminal, Underline, Wide, flags};
