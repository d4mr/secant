//! A terminal view on libghostty-vt ([`secant_term`]): libghostty parses,
//! keeps the screens, scrollback and modes, selects, and encodes keys,
//! mouse and pastes; Secant draws the cell grid through the mono text path,
//! forwards input, and runs the pty.
//!
//! ```no_run
//! use secant::prelude::*;
//! use secant_editor::terminal::{TerminalHandle, terminal};
//!
//! let handle = TerminalHandle::spawn(secant_term::pty::Pty::shell()).unwrap();
//! let view = handle.clone();
//! let theme = ThemeSpec { seed: Seed::new(0.2, 0.4, 250.0), appearance: Appearance::Dark };
//! let mut ui = Ui::new(theme, move |cx| terminal(cx, &view));
//! ui.frame(800.0, 500.0, 0.0);
//! ```
//!
//! Without a pty ([`TerminalHandle::new`]) the view shows whatever is fed
//! to [`TerminalHandle::write`], an agent's tool output say, and keys
//! collect in [`TerminalHandle::take_input`].

use std::cell::RefCell;
use std::io;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use secant::a11y::TextCells;
use secant::color::{self, Oklch};
use secant::prelude::*;
use secant::text::{Font, LINE_HEIGHT, Span, mono_advance, shape_line_in};
use secant::theme::Theme;
use secant_term::pty::{Pty, PtyEvent, Size, Waker};
use secant_term::{
    Action, Cell, CursorStyle, Geometry, Glyph, Grid, KeyEncoder, Mode, Mods, MouseAction, MouseButton, MouseEncoder, Paste, RenderState,
    Rgb, Row, Scroll, Screen, Selection, Terminal, Underline, Wide, flags,
};

use crate::theme::Wash;

mod fonts;
mod sprite;

/// How the terminal looks.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalStyle {
    pub font_size: f32,
    /// Row height as a multiple of the font size.
    pub line_height: f32,
    /// Space around the grid.
    pub padding: f32,
    pub surface: Tok,
    /// Lines of scrollback to keep (libghostty keeps whole pages, so a few
    /// more survive).
    pub scrollback: usize,
    /// ⌥ sends Alt (ESC-prefixed keys) instead of typing characters.
    pub option_as_alt: bool,
    /// Solve the 16 ANSI colors for this theme's surface, so every one stays
    /// legible in light and dark. Off: libghostty's palette as is.
    pub themed_palette: bool,
    /// Font families to set the grid in, first choice first: the first one
    /// installed and monospaced sets the cell size and draws the text.
    /// None of them (or an empty list): the system monospaced font (SF
    /// Mono on macOS).
    pub fonts: &'static [&'static str],
    /// Families tried, in order, for a character the grid's font lacks
    /// (Nerd Font icons in the private use area, say), before the system's
    /// own fallback. Symbols from them are scaled to fit the cells they may
    /// take and centred there; they never change the cell size.
    pub fallback_fonts: &'static [&'static str],
}

/// The fallback families a terminal tries for characters its font lacks:
/// the Nerd Font symbol fonts, then patched Nerd Fonts often installed
/// alone.
pub const NERD_FONT_FALLBACK: &[&str] = &[
    "Symbols Nerd Font Mono",
    "Symbols Nerd Font",
    "Hack Nerd Font Mono",
    "JetBrainsMono Nerd Font Mono",
    "MesloLGS Nerd Font Mono",
    "MesloLGS NF",
    "FiraCode Nerd Font Mono",
    "CaskaydiaCove Nerd Font Mono",
];

impl Default for TerminalStyle {
    fn default() -> TerminalStyle {
        TerminalStyle {
            font_size: 13.0,
            line_height: 1.35,
            padding: 8.0,
            surface: Tok::Surface,
            scrollback: 10_000,
            option_as_alt: false,
            themed_palette: true,
            fonts: &[],
            fallback_fonts: NERD_FONT_FALLBACK,
        }
    }
}

impl TerminalStyle {
    /// A cell's width and height in points: from the first usable family
    /// of [`fonts`](TerminalStyle::fonts), else the system mono font.
    pub fn cell_size(&self) -> (f32, f32) {
        let m = Metrics::of(self);
        (m.cell_w, m.cell_h)
    }
}

/// Bumping it rebuilds every terminal view; [`TerminalHandle::notify`]
/// rebuilds only that terminal's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerminalRevision(pub u64);

/// Cell metrics for a style.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Metrics {
    cell_w: f32,
    cell_h: f32,
    /// From a cell's top to its text's: text keeps Secant's own line
    /// height, which sends printable ASCII down the mono grid path (no
    /// shaper), and sits centered in the taller cell.
    text_dy: f32,
    font_size: f32,
    pad: f32,
    /// The grid's font: the first usable family of the style's, else the
    /// system mono font.
    font: Font,
    fallback: &'static [&'static str],
    /// Light box-drawing lines.
    line: f32,
}

impl Metrics {
    fn of(style: &TerminalStyle) -> Metrics {
        let size = style.font_size.max(4.0);
        let font = style.fonts.iter().copied().find(|f| fonts::usable(f)).map_or(Font::Mono, Font::Family);
        let cell_w = match font {
            Font::Mono => mono_advance(size, 400.0).unwrap_or_else(|| shape_line_in("M", Font::Mono, size, 400.0).width),
            other => shape_line_in("M", other, size, 400.0).width,
        }
        .max(1.0);
        let cell_h = (size * style.line_height.max(1.0)).round().max(1.0);
        Metrics {
            cell_w,
            cell_h,
            text_dy: (cell_h - size * LINE_HEIGHT) / 2.0,
            font_size: size,
            pad: style.padding.max(0.0),
            font,
            fallback: style.fallback_fonts,
            line: (size / 13.0).round().max(1.0),
        }
    }

    /// The cell under a point in the element, clamped to the grid.
    fn cell_at(&self, x: f32, y: f32, cols: u16, rows: u16) -> (u16, u16) {
        let col = ((x - self.pad) / self.cell_w).floor().clamp(0.0, cols.saturating_sub(1) as f32);
        let row = ((y - self.pad) / self.cell_h).floor().clamp(0.0, rows.saturating_sub(1) as f32);
        (col as u16, row as u16)
    }

    fn geometry(&self, cols: u16, rows: u16) -> Geometry {
        Geometry {
            width: (cols as f32 * self.cell_w + 2.0 * self.pad).round() as u32,
            height: (rows as f32 * self.cell_h + 2.0 * self.pad).round() as u32,
            cell_width: self.cell_w.round().max(1.0) as u32,
            cell_height: self.cell_h.round().max(1.0) as u32,
            padding_left: self.pad.round() as u32,
            padding_top: self.pad.round() as u32,
        }
    }
}

/// The colors the grid is drawn with, from the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Colors {
    surface: Rgb,
    ink: Rgb,
    selection: Paint,
    link: Paint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    /// Mouse reports go to the program; the button held.
    Report(MouseButton),
    /// Selecting from this cell.
    Select { anchor: (u16, u16), moved: bool },
}

type LinkHandler = Rc<dyn Fn(&str)>;

struct Inner {
    /// Names this terminal's view scope, so terminals side by side keep
    /// their own state.
    id: u64,
    term: Terminal,
    render: RenderState,
    grid: Grid,
    keys: KeyEncoder,
    mouse: MouseEncoder,
    pty: Option<Pty>,
    /// The UIs showing this terminal: the pty's reader thread wakes them
    /// after output, so no view polls.
    wakers: Arc<Mutex<Vec<secant::Waker>>>,
    /// Bytes for the program when there is no pty.
    input: Vec<u8>,
    exit: Option<Option<i32>>,
    style: TerminalStyle,
    metrics: Metrics,
    colors: Option<Colors>,
    /// Drawn rows, rebuilt only when libghostty reports them changed.
    row_els: Vec<Vec<El>>,
    drag: Option<Drag>,
    /// Fractional rows of scroll not yet applied.
    scroll_rest: f32,
    /// The link under the pointer: its cell and URI.
    hover_link: Option<((u16, u16), String)>,
    /// Text an input method is composing, drawn at the cursor.
    compose: String,
    on_link: Option<LinkHandler>,
    /// The state each view of this terminal reads, touched to rebuild it.
    revisions: Vec<State<()>>,
    focused: bool,
    window_active: bool,
    /// Rows built since creation (for tests and benchmarks).
    rows_built: u64,
    /// Times a view of this terminal was built.
    builds: u64,
    bytes_in: u64,
}

/// A terminal and (optionally) the program it runs. Cheap to clone; all
/// clones are the same terminal. Lives on the UI thread.
#[derive(Clone)]
pub struct TerminalHandle(Rc<RefCell<Inner>>);

impl TerminalHandle {
    /// A terminal without a program: feed it with [`write`](Self::write).
    pub fn new(cols: u16, rows: u16) -> Result<TerminalHandle, secant_term::Error> {
        let style = TerminalStyle::default();
        let mut term = Terminal::new(cols, rows)?;
        term.set_scrollback_lines(Some(style.scrollback))?;
        // Grapheme clustering (mode 2027) on, as in Ghostty: a ZWJ emoji
        // sequence or a combining mark is one cell, shaped whole. Programs
        // can turn it off.
        term.write(b"\x1b[?2027h");
        Ok(TerminalHandle(Rc::new(RefCell::new(Inner {
            id: NEXT_ID.with(|n| {
                let id = n.get();
                n.set(id + 1);
                id
            }),
            term,
            render: RenderState::new()?,
            grid: Grid::default(),
            keys: KeyEncoder::new()?,
            mouse: MouseEncoder::new()?,
            pty: None,
            wakers: Arc::default(),
            input: Vec::new(),
            exit: None,
            metrics: Metrics::of(&style),
            style,
            colors: None,
            row_els: Vec::new(),
            drag: None,
            scroll_rest: 0.0,
            hover_link: None,
            compose: String::new(),
            on_link: None,
            revisions: Vec::new(),
            focused: false,
            window_active: true,
            rows_built: 0,
            builds: 0,
            bytes_in: 0,
        }))))
    }

    /// Run `command` on a pseudo-terminal (80×24 until the view lays out).
    pub fn spawn(command: Command) -> io::Result<TerminalHandle> {
        Self::spawn_with(command, None)
    }

    /// [`spawn`](Self::spawn), with a waker the pty's reader thread also
    /// calls after output arrives. Not needed to see output: every UI that
    /// shows the terminal is woken through its [`secant::Waker`].
    pub fn spawn_with(command: Command, waker: Option<Waker>) -> io::Result<TerminalHandle> {
        let handle = TerminalHandle::new(80, 24).map_err(io::Error::other)?;
        let wakers = handle.0.borrow().wakers.clone();
        let wake: Waker = Arc::new(move || {
            if let Some(waker) = &waker {
                waker();
            }
            for waker in wakers.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                waker.wake();
            }
        });
        let pty = Pty::spawn(command, Size::cells(80, 24), Some(wake))?;
        handle.0.borrow_mut().pty = Some(pty);
        Ok(handle)
    }

    /// Program output, when there is no pty: text and escape sequences,
    /// split anywhere.
    pub fn write(&self, bytes: &[u8]) {
        let mut inner = self.0.borrow_mut();
        inner.bytes_in += bytes.len() as u64;
        inner.term.write(bytes);
        inner.flush();
    }

    /// Send bytes to the program as if typed.
    pub fn send(&self, bytes: &[u8]) {
        self.0.borrow_mut().send(bytes.to_vec());
    }

    /// Bytes for the program when there is no pty: typed keys, mouse
    /// reports, pastes and query replies.
    pub fn take_input(&self) -> Vec<u8> {
        std::mem::take(&mut self.0.borrow_mut().input)
    }

    /// Move the pty's output into the terminal. Returns whether anything
    /// arrived. The view does this every frame; hosts with a waker call
    /// [`notify`](Self::notify) instead.
    pub fn pump(&self) -> bool {
        self.0.borrow_mut().pump()
    }

    /// Rebuild this terminal's views on the next frame (after
    /// [`write`](Self::write) from outside a handler, or a waker). Other
    /// views do not rebuild.
    pub fn notify(&self, ui: &mut Ui) {
        for revision in self.revisions() {
            revision.touch(ui);
        }
    }

    pub fn notify_act(&self, act: &mut Act) {
        for revision in self.revisions() {
            revision.touch(act);
        }
    }

    fn revisions(&self) -> Vec<State<()>> {
        self.0.borrow().revisions.clone()
    }

    /// Called with a link's URI on ⌘-click.
    pub fn on_link(&self, f: impl Fn(&str) + 'static) {
        self.0.borrow_mut().on_link = Some(Rc::new(f));
    }

    /// The program's exit status, once it exited (`Some(None)`: a signal).
    pub fn exit_status(&self) -> Option<Option<i32>> {
        self.0.borrow().exit
    }

    pub fn title(&self) -> String {
        self.0.borrow().term.title()
    }

    pub fn size(&self) -> (u16, u16) {
        let inner = self.0.borrow();
        (inner.term.cols(), inner.term.rows())
    }

    /// Read the terminal or the drawn grid.
    pub fn with<R>(&self, f: impl FnOnce(&Terminal, &Grid) -> R) -> R {
        let inner = self.0.borrow();
        f(&inner.term, &inner.grid)
    }

    /// The selected text, as Ghostty copies it.
    pub fn selection_text(&self) -> Option<String> {
        let inner = self.0.borrow();
        let selection = inner.term.selection()?;
        Some(inner.term.text(Some(&selection))).filter(|t| !t.is_empty())
    }

    pub fn select_all(&self) {
        let mut inner = self.0.borrow_mut();
        let all = inner.term.select_all();
        inner.term.set_selection(all);
    }

    /// Paste as the program's modes ask. Text that could run commands
    /// (a newline outside bracketed paste) is refused unless
    /// `allow_unsafe`; the answer says which happened.
    pub fn paste(&self, text: &str, allow_unsafe: bool) -> Paste {
        let mut inner = self.0.borrow_mut();
        let result = inner.term.paste(text, allow_unsafe).unwrap_or(Paste::Nothing);
        inner.term.scroll(Scroll::Bottom);
        inner.flush();
        result
    }

    pub fn scroll(&self, scroll: Scroll) {
        self.0.borrow_mut().term.scroll(scroll);
    }

    pub fn at_bottom(&self) -> bool {
        self.0.borrow().term.at_bottom()
    }

    /// Rows built since creation; rows that did not change are reused.
    pub fn rows_built(&self) -> u64 {
        self.0.borrow().rows_built
    }

    /// Times a view of this terminal was built.
    pub fn builds(&self) -> u64 {
        self.0.borrow().builds
    }

    /// A key press, as the view sends it: through libghostty's encoder.
    pub fn key(&self, key: secant_term::Key, mods: Mods) {
        let mut inner = self.0.borrow_mut();
        inner.key(key, mods, None);
    }

    /// Typed text, as the view sends it.
    pub fn type_text(&self, text: &str) {
        self.0.borrow_mut().text(text);
    }

    /// The terminal, to change; replies it produces go to the program.
    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(&mut Terminal, &Grid) -> R) -> R {
        let mut inner = self.0.borrow_mut();
        let inner = &mut *inner;
        let r = f(&mut inner.term, &inner.grid);
        inner.flush();
        r
    }

    /// Everything a frame needs before drawing, for views other than the
    /// raw grid: style, theme colors, size (`(cols, rows)` fitted to the
    /// pixel size), new output, and the viewport re-read into the grid.
    /// Returns whether a program runs (to look for output next frame).
    pub(crate) fn prepare(&self, theme: &Theme, style: &TerminalStyle, size: Option<(f32, f32)>) -> bool {
        let mut inner = self.0.borrow_mut();
        let inner = &mut *inner;
        inner.set_style(style);
        inner.set_colors(theme);
        if let Some((w, h)) = size
            && w > 0.0
            && h > 0.0
        {
            inner.fit(w, h);
        }
        inner.pump();
        let _ = inner.render.update(&inner.term, &mut inner.grid);
        inner.pty.is_some() && inner.exit.is_none()
    }

    /// Draws rows in this terminal's metrics and colors (after
    /// [`prepare`](Self::prepare)).
    pub(crate) fn painter(&self) -> Option<Painter> {
        let inner = self.0.borrow();
        Some(Painter { m: inner.metrics, colors: inner.colors?, defaults: Defaults::of(&inner.grid) })
    }

    /// Bytes for the program, as typed (no key encoding).
    pub(crate) fn send_raw(&self, bytes: &[u8]) {
        self.0.borrow_mut().send(bytes.to_vec());
    }

    /// Typed or composing text for the program, as the raw view handles it.
    pub(crate) fn program_text(&self, act: &mut Act, input: TextInput) -> Handled {
        let mut inner = self.0.borrow_mut();
        match input {
            TextInput::Commit(s) => {
                inner.compose.clear();
                inner.text(&s);
            }
            TextInput::Compose { text, .. } => inner.compose = text,
        }
        drop(inner);
        self.notify_act(act);
        Handled::Yes
    }

    /// A key press for the program, as the raw view handles it (⌘ keys
    /// copy, paste and scroll; printable keys come as text instead).
    pub(crate) fn program_key(&self, act: &mut Act, press: KeyPress) -> Handled {
        let handled = {
            let mut inner = self.0.borrow_mut();
            on_key(&mut inner, act, press)
        };
        if handled.yes() {
            self.notify_act(act);
        }
        handled
    }

    /// A key's release, for programs that asked for event types (Kitty
    /// protocol flag 2); for everyone else releases are not keys.
    pub(crate) fn program_key_up(&self, press: KeyPress) -> Handled {
        let mut inner = self.0.borrow_mut();
        if inner.term.kitty_keyboard_flags() & 2 == 0 {
            return Handled::No;
        }
        match program_key(&inner, press) {
            Some((k, mods)) => {
                inner.encode(k, mods, Action::Release);
                Handled::Yes
            }
            None => Handled::No,
        }
    }

    /// Focus reports, for programs that asked (DEC mode 1004).
    pub(crate) fn program_focus(&self, focused: bool) {
        let mut inner = self.0.borrow_mut();
        if inner.term.mode(Mode::FOCUS_EVENT) {
            inner.send(if focused { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() });
        }
    }

    /// The window got or lost the keyboard: a program with focus in it is
    /// told as if focus had moved.
    fn window_active(&self, active: bool, focused: bool) {
        let was = std::mem::replace(&mut self.0.borrow_mut().window_active, active);
        if was != active && focused {
            self.program_focus(active);
        }
    }

    pub(crate) fn revisions_for_session(&self) -> Vec<State<()>> {
        self.revisions()
    }
}

/// Draws terminal rows outside the raw view (the block list), in a
/// terminal's metrics and colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Painter {
    m: Metrics,
    colors: Colors,
    defaults: Defaults,
}

impl Painter {
    pub(crate) fn cell_w(&self) -> f32 {
        self.m.cell_w
    }

    pub(crate) fn cell_h(&self) -> f32 {
        self.m.cell_h
    }

    pub(crate) fn pad(&self) -> f32 {
        self.m.pad
    }

    pub(crate) fn font_size(&self) -> f32 {
        self.m.font_size
    }

    /// From a row's top to its text's top.
    pub(crate) fn text_dy(&self) -> f32 {
        self.m.text_dy
    }

    /// The row's elements with its first cell's top-left at `(left, top)`.
    pub(crate) fn row(&self, row: &Row, left: f32, top: f32) -> Vec<El> {
        row_els(row, left, top, &self.m, &self.colors, self.defaults)
    }

    /// The selection wash.
    pub(crate) fn selection(&self) -> Paint {
        self.colors.selection
    }

    /// Whether the program painted its own background (not the theme's).
    pub(crate) fn background(&self) -> Option<Rgb> {
        (self.defaults.bg != self.colors.surface).then_some(self.defaults.bg)
    }
}

impl Inner {
    fn send(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        match &self.pty {
            Some(pty) if self.exit.is_none() => pty.write(bytes),
            Some(_) => {}
            None => self.input.extend_from_slice(&bytes),
        }
    }

    /// Whatever the terminal produced (replies, encoded input) to the program.
    fn flush(&mut self) {
        let out = self.term.take_output();
        self.send(out);
    }

    /// Wake `waker`'s UI after the pty's output.
    fn listen(&self, waker: secant::Waker) {
        let mut wakers = self.wakers.lock().unwrap_or_else(|e| e.into_inner());
        if !wakers.contains(&waker) {
            wakers.push(waker);
        }
    }

    fn pump(&mut self) -> bool {
        let Some(pty) = &self.pty else { return false };
        let events = pty.events();
        if events.is_empty() {
            return false;
        }
        for event in events {
            match event {
                PtyEvent::Output(bytes) => {
                    self.bytes_in += bytes.len() as u64;
                    self.term.write(&bytes);
                }
                PtyEvent::Exited(status) => self.exit = Some(status),
            }
        }
        self.flush();
        true
    }

    fn after_input(&mut self) {
        self.flush();
        if !self.term.at_bottom() {
            self.term.scroll(Scroll::Bottom);
        }
        if self.term.selection().is_some() {
            self.term.set_selection(None);
        }
    }

    fn key(&mut self, key: secant_term::Key, mods: Mods, text: Option<&str>) {
        self.keys.sync(&self.term);
        self.keys.set_option_as_alt(self.style.option_as_alt);
        if let Ok(bytes) = self.keys.encode(key, mods, Action::Press, text) {
            self.send(bytes);
        }
        self.after_input();
    }

    /// Send the program `key` going down, repeating or up, as its keyboard
    /// mode encodes it.
    fn encode(&mut self, key: secant_term::Key, mods: Mods, action: Action) {
        self.keys.sync(&self.term);
        self.keys.set_option_as_alt(self.style.option_as_alt);
        if let Ok(bytes) = self.keys.encode(key, mods, action, None) {
            self.send(bytes);
        }
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.term.kitty_keyboard_flags() != 0 {
            // The Kitty protocol reports keys, not text: one press each.
            for c in text.chars() {
                let mut buf = [0u8; 4];
                self.key(secant_term::Key::Char(c), Mods::NONE, Some(c.encode_utf8(&mut buf)));
            }
        } else {
            self.send(text.as_bytes().to_vec());
            self.after_input();
        }
    }

    fn set_style(&mut self, style: &TerminalStyle) {
        if *style != self.style {
            if style.scrollback != self.style.scrollback {
                let _ = self.term.set_scrollback_lines(Some(style.scrollback));
            }
            self.style = style.clone();
            self.metrics = Metrics::of(style);
            self.colors = None;
        }
    }

    /// Fit the grid to the element; tell libghostty and the program.
    fn fit(&mut self, w: f32, h: f32) {
        let m = self.metrics;
        let cols = (((w - 2.0 * m.pad) / m.cell_w).floor().max(1.0)).min(u16::MAX as f32) as u16;
        let rows = (((h - 2.0 * m.pad) / m.cell_h).floor().max(1.0)).min(u16::MAX as f32) as u16;
        if (cols, rows) != (self.term.cols(), self.term.rows()) {
            let (cw, ch) = (m.cell_w.round() as u32, m.cell_h.round() as u32);
            if self.term.resize(cols, rows, cw, ch).is_ok()
                && let Some(pty) = &self.pty
            {
                let _ = pty.resize(Size { cols, rows, width_px: (cols as u32 * cw).min(u16::MAX as u32) as u16, height_px: (rows as u32 * ch).min(u16::MAX as u32) as u16 });
            }
        }
        self.mouse.set_geometry(m.geometry(cols, rows));
    }

    fn set_colors(&mut self, theme: &Theme) {
        let surface = theme.tok(self.style.surface).color;
        let bg_l = surface.l;
        let ink = theme.ink(Ink::Primary, bg_l).color;
        let colors = Colors {
            surface: rgb(surface),
            ink: rgb(ink),
            selection: Wash::Selection.paint(theme, bg_l),
            link: Paint::Ink(Ink::Accent),
        };
        if self.colors != Some(colors) {
            let _ = self.term.set_default_colors(colors.ink, colors.surface);
            if self.style.themed_palette {
                let mut palette = self.term.palette();
                palette[..16].copy_from_slice(&ansi_palette(bg_l));
                let _ = self.term.set_palette(Some(&palette));
            } else {
                let _ = self.term.set_palette(None);
            }
            self.colors = Some(colors);
            // Everything is drawn again in the new colors.
            self.row_els.clear();
        }
    }
}

fn rgb(c: Oklch) -> Rgb {
    let (r, g, b) = c.to_srgb();
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb::new(q(r), q(g), q(b))
}

/// The 16 ANSI colors for a surface of lightness `bg_l`: the usual hues,
/// lightness solved so normal colors reach text contrast and bright
/// ones more; black, white and their bright forms keep their meaning (dark
/// and light) and the greys are solved like quiet text.
pub fn ansi_palette(bg_l: f32) -> [Rgb; 16] {
    // red, green, yellow, blue, magenta, cyan
    const HUES: [f32; 6] = [27.0, 145.0, 95.0, 262.0, 328.0, 200.0];
    let solve = |hue: f32, lc: f32| {
        let (l, _) = color::ink_l_for(bg_l, lc);
        let c = color::gamut_max_chroma(l, hue).min(0.16);
        rgb(Oklch::new(l, c * 0.92, hue))
    };
    let mut out = [Rgb::default(); 16];
    out[0] = rgb(Oklch::new(0.24, 0.0, 0.0));
    out[7] = rgb(Oklch::new(0.86, 0.0, 0.0));
    out[8] = rgb(Oklch::new(color::ink_l_for(bg_l, color::LC_QUIET + 5.0).0, 0.0, 0.0));
    out[15] = rgb(Oklch::new(0.985, 0.0, 0.0));
    for (i, hue) in HUES.iter().enumerate() {
        out[1 + i] = solve(*hue, color::LC_TEXT + 5.0);
        out[9 + i] = solve(*hue, color::LC_TEXT + 20.0);
    }
    out
}

thread_local! {
    static NEXT_ID: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

/// The colors a cell is drawn in: `(ink, background)` after inverse video;
/// `None` is the default (themed) one.
fn cell_paints(cell: &Cell, colors: &Colors, defaults: Defaults) -> (Paint, Option<Paint>) {
    let default_ink = |c: Option<Rgb>| match c {
        Some(c) => Paint::rgb8(c.r, c.g, c.b),
        None if defaults.fg == colors.ink => Paint::Ink(Ink::Primary),
        None => Paint::rgb8(defaults.fg.r, defaults.fg.g, defaults.fg.b),
    };
    let (mut ink, bg) = if cell.has(flags::INVERSE) {
        let fg = cell.fg.unwrap_or(defaults.fg);
        let bg = cell.bg.unwrap_or(defaults.bg);
        (Paint::rgb8(bg.r, bg.g, bg.b), Some(Paint::rgb8(fg.r, fg.g, fg.b)))
    } else if let (None, Some(bg)) = (cell.fg, cell.bg) {
        // The default ink on a background a program chose: that ink was
        // picked for the theme's surface, not this one, so solve it again.
        (legible_on(bg), Some(Paint::rgb8(bg.r, bg.g, bg.b)))
    } else {
        (default_ink(cell.fg), cell.bg.map(|c| Paint::rgb8(c.r, c.g, c.b)))
    };
    if cell.has(flags::FAINT) {
        ink = match ink {
            Paint::Ink(Ink::Primary) => Paint::Ink(Ink::Quiet),
            Paint::Rgba([r, g, b, a]) => Paint::Rgba([r, g, b, a * 0.6]),
            other => other,
        };
    }
    (ink, bg)
}

/// A neutral ink at text contrast on `bg`.
fn legible_on(bg: Rgb) -> Paint {
    let bg_l = Oklch::from_srgb(bg.r as f32 / 255.0, bg.g as f32 / 255.0, bg.b as f32 / 255.0).l;
    let c = rgb(Oklch::new(color::ink_l_for(bg_l, color::LC_TEXT).0, 0.0, 0.0));
    Paint::rgb8(c.r, c.g, c.b)
}

fn quad(x: f32, y: f32, w: f32, h: f32, paint: impl Into<Fill>) -> El {
    el().size(w.max(0.0), h.max(0.0)).fill(paint).offset(x, y)
}

fn weight_of(cell: &Cell) -> f32 {
    if cell.has(flags::BOLD) { 700.0 } else { 400.0 }
}

/// The default colors cells without their own are drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Defaults {
    fg: Rgb,
    bg: Rgb,
}

impl Defaults {
    fn of(grid: &Grid) -> Defaults {
        Defaults { fg: grid.foreground, bg: grid.background }
    }
}

/// The glyph of the cell at `x` of `row`, drawn at `(left, top)`: a
/// built-in drawing for the characters that fill their cell ([`sprite`]),
/// else text in the grid's font or the first fallback that has it. A
/// symbol (an icon, an arrow, a dingbat) is scaled down to fit the cells
/// it may take and centred there; anything else is centred in its cells
/// and may overhang them.
fn cell_glyph(row: &Row, x: usize, left: f32, top: f32, m: &Metrics, ink: Paint, out: &mut Vec<El>) {
    let cell = &row.cells[x];
    let cells = if cell.wide == Wide::Wide { 2.0 } else { 1.0 };
    let first = match &cell.glyph {
        Glyph::Char(c) => Some(*c),
        Glyph::Cluster(s) if s.chars().count() == 1 => s.chars().next(),
        _ => None,
    };
    if let Some(c) = first
        && let Some(pieces) = sprite::pieces(c, cells * m.cell_w, m.cell_h, m.line)
    {
        sprite_els(&pieces, left, top, cells * m.cell_w, m.cell_h, ink, out);
        return;
    }
    let mut s = String::new();
    cell.glyph.push_to(&mut s);
    let weight = weight_of(cell);
    let (font, w) = fonts::resolve(&s, m.font, m.fallback, m.font_size, weight);
    let (size, room) = match first {
        Some(c) if fonts::is_symbol(c) => {
            let room = constraint_width(row, x) as f32 * m.cell_w;
            let fit = (room / w.max(f32::EPSILON)).min(m.cell_h / m.font_size).min(1.0);
            (m.font_size * fit, room)
        }
        _ => (m.font_size, cells * m.cell_w),
    };
    let w = w * size / m.font_size;
    let dy = (m.cell_h - size * LINE_HEIGHT) / 2.0;
    let mut t = text(s).font(font).font_size(size).ink(ink).offset(left + (room - w) / 2.0, top + dy);
    if weight != 400.0 {
        t = t.weight(weight);
    }
    if cell.has(flags::ITALIC) {
        t = t.italic();
    }
    out.push(t);
}

/// How many cells the glyph at `x` may take, as Ghostty decides it: a
/// wide character its two; a symbol two when the next cell is blank and
/// the one before is not another symbol (so runs of icons stay aligned),
/// else one.
fn constraint_width(row: &Row, x: usize) -> u8 {
    let cell = &row.cells[x];
    if cell.wide == Wide::Wide {
        return 2;
    }
    let char_of = |c: &Cell| match &c.glyph {
        Glyph::Char(ch) => Some(*ch),
        Glyph::Cluster(s) => s.chars().next(),
        Glyph::Empty => None,
    };
    if !char_of(cell).is_some_and(fonts::is_symbol) || x + 1 >= row.cells.len() {
        return 1;
    }
    if x > 0 && char_of(&row.cells[x - 1]).is_some_and(|p| fonts::is_symbol(p) && !sprite::is_sprite(p) && !is_graphic(p)) {
        return 1;
    }
    match char_of(&row.cells[x + 1]) {
        None | Some(' ') => 2,
        Some(_) => 1,
    }
}

/// Drawing characters that never shrink a neighbour (box drawing, blocks,
/// legacy computing, Powerline), whether or not they are drawn here.
fn is_graphic(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x1FB00..=0x1FBFF | 0xE0B0..=0xE0D7)
}

/// A built-in drawing at `(left, top)` in `ink`.
fn sprite_els(pieces: &[sprite::Piece], left: f32, top: f32, w: f32, h: f32, ink: Paint, out: &mut Vec<El>) {
    for piece in pieces {
        match piece {
            sprite::Piece::Rect([x, y, pw, ph], alpha) => {
                let q = quad(left + x, top + y, *pw, *ph, ink);
                out.push(if *alpha < 1.0 { q.opacity(*alpha) } else { q });
            }
            sprite::Piece::Shape(shape) => {
                let b = sprite::BLEED;
                out.push(stack().size(w, h).offset(left, top).clip().child(icon(shape).size(w + 2.0 * b, h + 2.0 * b).offset(-b, -b).ink(ink)));
            }
        }
    }
}

/// The elements of one row of the grid.
fn build_row(grid: &Grid, y: u16, m: &Metrics, colors: &Colors) -> Vec<El> {
    row_els(&grid.rows[y as usize], m.pad, m.pad + y as f32 * m.cell_h, m, colors, Defaults::of(grid))
}

/// The elements of one row with its top-left cell at `(left, top)`:
/// backgrounds, then text runs, then lines.
fn row_els(row: &Row, left: f32, top: f32, m: &Metrics, colors: &Colors, defaults: Defaults) -> Vec<El> {
    let x_of = |col: usize| left + col as f32 * m.cell_w;
    let mut backs: Vec<El> = Vec::new();
    let mut texts: Vec<El> = Vec::new();
    let mut lines: Vec<El> = Vec::new();

    // Backgrounds, merged across equal neighbors.
    let mut run: Option<(usize, usize, Paint)> = None;
    for (x, cell) in row.cells.iter().enumerate() {
        let (_, bg) = cell_paints(cell, colors, defaults);
        match (&mut run, bg) {
            (Some((_, end, paint)), Some(bg)) if *end == x && *paint == bg => *end = x + 1,
            (current, bg) => {
                if let Some((s, e, paint)) = current.take() {
                    backs.push(quad(x_of(s), top, (e - s) as f32 * m.cell_w, m.cell_h, paint));
                }
                *current = bg.map(|bg| (x, x + 1, bg));
            }
        }
    }
    if let Some((s, e, paint)) = run {
        backs.push(quad(x_of(s), top, (e - s) as f32 * m.cell_w, m.cell_h, paint));
    }

    // Text: ASCII cells in one rich text per stretch (the mono face sets
    // printable ASCII on an exact grid); anything else one glyph per cell,
    // centered in the cells it covers.
    let mut stretch = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut start = 0usize;
    let flush = |stretch: &mut String, spans: &mut Vec<Span>, start: usize, texts: &mut Vec<El>| {
        if !stretch.trim().is_empty() {
            texts.push(
                rich_text(std::mem::take(stretch), std::mem::take(spans))
                    .font(m.font)
                    .font_size(m.font_size)
                    .offset(x_of(start), top + m.text_dy),
            );
        }
        stretch.clear();
        spans.clear();
    };
    for (x, cell) in row.cells.iter().enumerate() {
        let (ink, _) = cell_paints(cell, colors, defaults);
        let visible = !cell.has(flags::INVISIBLE);
        let ascii = match &cell.glyph {
            Glyph::Empty => Some(' '),
            Glyph::Char(c) if (' '..='~').contains(c) => Some(*c),
            _ => None,
        };
        match (cell.wide, ascii) {
            // Covered by the wide glyph before it (or the end of a row a
            // wide glyph did not fit): nothing to draw.
            (Wide::SpacerTail | Wide::SpacerHead, _) => flush(&mut stretch, &mut spans, start, &mut texts),
            (_, Some(c)) => {
                if stretch.is_empty() {
                    start = x;
                }
                let at = stretch.len();
                stretch.push(if visible { c } else { ' ' });
                let mut span = Span::new(at..at + 1).ink(ink);
                if cell.has(flags::BOLD) {
                    span = span.weight(700.0);
                }
                if cell.has(flags::ITALIC) {
                    span = span.italic();
                }
                // Merge with the previous span when it looks the same.
                match spans.last_mut() {
                    Some(prev) if prev.range.end == at && prev.ink == span.ink && prev.weight == span.weight && prev.italic == span.italic => {
                        prev.range.end = at + 1
                    }
                    _ => spans.push(span),
                }
            }
            (_, None) => {
                flush(&mut stretch, &mut spans, start, &mut texts);
                if visible {
                    cell_glyph(row, x, x_of(x), top, m, ink, &mut texts);
                }
            }
        }
    }
    flush(&mut stretch, &mut spans, start, &mut texts);

    // Underlines, strikethrough, overline, links.
    let thick = (m.font_size / 13.0).clamp(1.0, 2.0);
    for (x, cell) in row.cells.iter().enumerate() {
        if matches!(cell.wide, Wide::SpacerTail | Wide::SpacerHead) {
            continue;
        }
        let w = if cell.wide == Wide::Wide { 2.0 * m.cell_w } else { m.cell_w };
        let (ink, _) = cell_paints(cell, colors, defaults);
        let x0 = x_of(x);
        let base = top + m.cell_h - (m.cell_h - m.font_size) / 2.0 + 1.0;
        match cell.underline {
            Underline::None => {}
            Underline::Double => lines.push(quad(x0, base - thick, w, thick, ink).line_style(LineStyle::Double)),
            Underline::Dotted => lines.push(quad(x0, base, w, thick, ink).line_style(LineStyle::Dotted)),
            Underline::Dashed => lines.push(quad(x0, base, w, thick, ink).line_style(LineStyle::Dashed)),
            Underline::Curly => lines.push(quad(x0, base, w, thick, ink).line_style(LineStyle::Curly)),
            Underline::Single => lines.push(quad(x0, base, w, thick, ink)),
        }
        if cell.hyperlink && cell.underline == Underline::None {
            lines.push(quad(x0, base, w, thick, colors.link).opacity(0.7));
        }
        if cell.has(flags::STRIKETHROUGH) {
            lines.push(quad(x0, top + m.cell_h / 2.0, w, thick, ink));
        }
        if cell.has(flags::OVERLINE) {
            lines.push(quad(x0, top + 1.0, w, thick, ink));
        }
    }
    backs.extend(texts);
    backs.extend(lines);
    backs
}

/// A terminal view of `handle` that fills its space.
pub fn terminal(cx: &mut Cx, handle: &TerminalHandle) -> El {
    terminal_with(cx, handle, &TerminalStyle::default())
}

/// [`terminal`] with a style.
///
/// The view is memoized: it builds again when this terminal is notified,
/// when `handle` or `style` change, when its focus, size or the theme do,
/// and after its program's output wakes the UI; not when the rest of the
/// tree rebuilds.
pub fn terminal_with(cx: &mut Cx, handle: &TerminalHandle, style: &TerminalStyle) -> El {
    let id = handle.0.borrow().id;
    let props = (Rc::as_ptr(&handle.0) as usize, style.clone());
    cx.memo(format!("terminal-{id}"), props, |cx, (_, style)| view(cx, handle, style, None))
}

/// The raw grid inside a host element that keeps the keyboard focus (a
/// terminal pane): pointer, wheel and selection as usual, but not
/// focusable; the host passes keys and text with
/// [`program_key`](TerminalHandle::program_key) and
/// [`program_text`](TerminalHandle::program_text). `focused` draws the
/// cursor solid.
pub(crate) fn terminal_embedded(cx: &mut Cx, handle: &TerminalHandle, style: &TerminalStyle, focused: bool) -> El {
    let id = handle.0.borrow().id;
    let props = (Rc::as_ptr(&handle.0) as usize, style.clone(), focused);
    cx.memo(format!("terminal-embedded-{id}"), props, |cx, (_, style, focused)| view(cx, handle, style, Some(*focused)))
}

fn view(cx: &mut Cx, handle: &TerminalHandle, style: &TerminalStyle, embedded: Option<bool>) -> El {
    let _ = cx.read::<TerminalRevision>();
    let revision = cx.state("revision", || ());
    revision.get(cx);
    {
        let mut inner = handle.0.borrow_mut();
        if !inner.revisions.contains(&revision) {
            inner.revisions.push(revision);
        }
    }
    let size = cx.size();
    let focused = embedded.unwrap_or_else(|| cx.focused());
    let active = cx.window_active();
    handle.window_active(active, focused);
    handle.0.borrow_mut().focused = focused && active;
    let theme = cx.theme().clone();
    // Before the pump: output after it wakes this UI.
    handle.0.borrow().listen(cx.waker());
    let (el, running) = build(&theme, handle, style, size);
    if running {
        cx.rebuild_on_wake();
    }
    wire(el, handle, embedded.is_none())
}

fn build(theme: &Theme, handle: &TerminalHandle, style: &TerminalStyle, size: Option<(f32, f32)>) -> (El, bool) {
    let mut inner = handle.0.borrow_mut();
    let inner = &mut *inner;
    inner.builds += 1;
    inner.set_style(style);
    inner.set_colors(theme);
    if let Some((w, h)) = size
        && w > 0.0
        && h > 0.0
    {
        inner.fit(w, h);
    }
    inner.pump();
    let _ = inner.render.update(&inner.term, &mut inner.grid);
    let m = inner.metrics;
    let colors = inner.colors.expect("colors were just set");
    let rows = inner.grid.rows.len();
    if inner.row_els.len() != rows {
        inner.row_els = vec![Vec::new(); rows];
        for y in 0..rows {
            inner.row_els[y] = build_row(&inner.grid, y as u16, &m, &colors);
        }
        inner.rows_built += rows as u64;
    } else {
        for &y in &inner.grid.changed {
            inner.row_els[y as usize] = build_row(&inner.grid, y, &m, &colors);
        }
        inner.rows_built += inner.grid.changed.len() as u64;
    }

    let mut children: Vec<El> = Vec::new();
    // Selection washes under the text.
    for (y, row) in inner.grid.rows.iter().enumerate() {
        if let Some((s, e)) = row.selection {
            let (s, e) = (s.min(e) as f32, s.max(e) as f32 + 1.0);
            children.push(quad(m.pad + s * m.cell_w, m.pad + y as f32 * m.cell_h, (e - s) * m.cell_w, m.cell_h, colors.selection));
        }
    }
    for row in &inner.row_els {
        children.extend(row.iter().cloned());
    }
    // The cursor.
    let cursor = inner.grid.cursor;
    if let Some((cx_, cy)) = cursor.at
        && inner.term.at_bottom()
    {
        let x = m.pad + cx_ as f32 * m.cell_w;
        let y = m.pad + cy as f32 * m.cell_h;
        let wide = inner.grid.rows.get(cy as usize).and_then(|r| r.cells.get(cx_ as usize)).is_some_and(|c| c.wide == Wide::Wide);
        let w = if wide { 2.0 * m.cell_w } else { m.cell_w };
        let paint = cursor.color.map_or(Paint::Ink(Ink::Primary), |c| Paint::rgb8(c.r, c.g, c.b));
        let style = if inner.focused { cursor.style } else { CursorStyle::BlockHollow };
        match style {
            CursorStyle::Block => {
                children.push(quad(x, y, w, m.cell_h, paint));
                // The glyph under a block cursor, in the background color.
                if let Some(row) = inner.grid.rows.get(cy as usize)
                    && let Some(cell) = row.cells.get(cx_ as usize)
                    && !cell.glyph.is_empty()
                {
                    let bg = cell.bg.unwrap_or(inner.grid.background);
                    cell_glyph(row, cx_ as usize, x, y, &m, Paint::rgb8(bg.r, bg.g, bg.b), &mut children);
                }
            }
            CursorStyle::Bar => children.push(quad(x, y, 2.0, m.cell_h, paint)),
            CursorStyle::Underline => children.push(quad(x, y + m.cell_h - 2.0, w, 2.0, paint)),
            CursorStyle::BlockHollow => children.push(el().size(w, m.cell_h).border(1.0, paint).offset(x, y)),
        }
        if !inner.compose.is_empty() {
            let (font, w) = fonts::resolve(&inner.compose, m.font, m.fallback, m.font_size, 400.0);
            children.push(quad(x, y, w, m.cell_h, Tok::Raised));
            children.push(text(inner.compose.clone()).font(font).font_size(m.font_size).offset(x, y + m.text_dy));
            children.push(quad(x, y + m.cell_h - 2.0, w, 1.0, Paint::Ink(Ink::Primary)));
        }
    }
    // The scrollbar, while scrolled into history.
    let bar = inner.term.scrollbar();
    if !inner.term.at_bottom() && bar.total > bar.len && bar.total > 0 {
        let height = rows as f32 * m.cell_h;
        let h = (height * bar.len as f32 / bar.total as f32).max(16.0);
        let y = m.pad + (height - h) * bar.offset as f32 / (bar.total - bar.len).max(1) as f32;
        let x = m.pad + inner.term.cols() as f32 * m.cell_w + (m.pad - 4.0).max(0.0) / 2.0;
        children.push(quad(x, y, 4.0, h, Paint::Ink(Ink::Faint)).radius(2.0));
    }
    if let Some(status) = inner.exit {
        let note = match status {
            Some(code) => format!("exited {code}"),
            None => "ended by a signal".to_string(),
        };
        children.push(text(note).font_size(11.0).ink(Ink::Quiet).offset(m.pad, m.pad + rows as f32 * m.cell_h + 2.0));
    }

    let background: Fill = if inner.grid.background == colors.surface {
        style.surface.into()
    } else {
        let b = inner.grid.background;
        Paint::rgb8(b.r, b.g, b.b).into()
    };
    let title = inner.term.title();
    let alt = inner.term.screen() == Screen::Alternate;
    let label = if title.is_empty() { "Terminal".to_string() } else { format!("Terminal: {title}") };
    let (screen, caret, widths) = screen_text(&inner.grid, m.cell_w);
    let mut el = stack()
        .fill(background)
        .clip()
        .children(children)
        .role(Role::Terminal)
        .label(label)
        .value(screen)
        .a11y_cells(TextCells { origin: [m.pad, m.pad], line: m.cell_h, widths });
    if let Some(caret) = caret {
        el = el.a11y_caret(caret);
    }
    let el = el
        .description(if alt { "full-screen program" } else { "shell" })
        .cursor(if inner.hover_link.is_some() { Cursor::Pointer } else { Cursor::Text });
    let running = inner.pty.is_some() && inner.exit.is_none();
    (el, running)
}

/// The viewport as assistive technology reads it: one line per row,
/// trailing blanks trimmed (up to the cursor), the cursor as a byte offset
/// into it (`None` when it is hidden or scrolled away), and how wide each
/// character is.
fn screen_text(grid: &Grid, cell: f32) -> (String, Option<usize>, Vec<f32>) {
    let cursor = grid.cursor.at;
    let mut out = String::new();
    let mut caret = None;
    // Where the wide characters are, and the ones that share a cell with
    // the one before.
    let (mut wide, mut marks): (Vec<usize>, Vec<usize>) = Default::default();
    let mut lines: Vec<(usize, usize)> = Vec::with_capacity(grid.rows.len()); // start, end of each line's kept text
    for (y, row) in grid.rows.iter().enumerate() {
        if y > 0 {
            out.push('\n');
        }
        let start = out.len();
        let mut kept = start;
        for (x, cell) in row.cells.iter().enumerate() {
            if cursor == Some((x as u16, y as u16)) {
                // Blanks before the cursor are kept, so it lands on its column.
                kept = out.len();
                caret = Some(kept);
            }
            let before = out.len();
            match (&cell.glyph, cell.wide) {
                (_, Wide::SpacerTail | Wide::SpacerHead) => {}
                (Glyph::Empty, _) => out.push(' '),
                (glyph, _) => glyph.push_to(&mut out),
            }
            if cell.wide == Wide::Wide {
                wide.push(before);
            }
            // A cell's further characters are marks on its first.
            marks.extend(out[before..].char_indices().skip(1).map(|(at, _)| before + at));
            // Trailing whitespace is trimmed, as `Row::text` does.
            if !out[before..].trim().is_empty() {
                kept = kept.max(out.len());
            }
        }
        if caret.is_none() && cursor.is_some_and(|(_, cy)| cy as usize == y) {
            // Past the last cell: the end of the row.
            kept = out.len();
            caret = Some(kept);
        }
        out.truncate(kept.max(start));
        for places in [&mut wide, &mut marks] {
            while places.pop_if(|at| *at >= out.len()).is_some() {}
        }
        lines.push((start, out.len()));
    }
    // Empty rows after the last text (and the cursor) are not lines.
    let end = lines.iter().rev().find(|&&(s, e)| e > s).map_or(0, |&(_, e)| e).max(caret.unwrap_or(0));
    out.truncate(end);
    let (mut wide, mut marks) = (wide.into_iter().peekable(), marks.into_iter().peekable());
    let widths = out.char_indices().map(|(at, c)| {
        if c == '\n' || marks.next_if_eq(&at).is_some() {
            0.0
        } else if wide.next_if_eq(&at).is_some() {
            2.0 * cell
        } else {
            cell
        }
    });
    let widths = widths.collect();
    (out, caret, widths)
}

fn mods_of(m: Modifiers) -> Mods {
    Mods { shift: m.shift, ctrl: m.ctrl, alt: m.alt, super_: m.cmd }
}

fn button_of(b: Button) -> Option<MouseButton> {
    match b {
        Button::Primary => Some(MouseButton::Left),
        Button::Secondary => Some(MouseButton::Right),
        Button::Middle => Some(MouseButton::Middle),
        Button::Other(_) => None,
    }
}

impl Inner {
    /// Whether pointer input goes to the program (it asked, and shift is
    /// not held to select instead).
    fn reports_mouse(&self, m: Modifiers) -> bool {
        self.term.mouse_tracking() && !m.shift
    }

    fn report(&mut self, action: MouseAction, button: Option<MouseButton>, p: &Pointer) {
        self.mouse.sync(&self.term);
        if let Ok(bytes) = self.mouse.encode(action, button, mods_of(p.modifiers), p.local.0, p.local.1) {
            self.send(bytes);
        }
    }

    fn pointer_down(&mut self, p: &Pointer) {
        let (cols, rows) = (self.term.cols(), self.term.rows());
        let cell = self.metrics.cell_at(p.local.0, p.local.1, cols, rows);
        if self.reports_mouse(p.modifiers) {
            if let Some(button) = button_of(p.button) {
                self.mouse.set_any_button_pressed(true);
                self.report(MouseAction::Press, Some(button), p);
                self.drag = Some(Drag::Report(button));
            }
            return;
        }
        if p.button != Button::Primary {
            return;
        }
        let selection: Option<Selection> = match p.clicks {
            2 => self.term.select_word(cell.0, cell.1),
            n if n >= 3 => self.term.select_line(cell.0, cell.1),
            _ => None,
        };
        self.term.set_selection(selection);
        self.drag = Some(Drag::Select { anchor: cell, moved: p.clicks >= 2 });
    }

    fn pointer_move(&mut self, p: &Pointer) {
        let (cols, rows) = (self.term.cols(), self.term.rows());
        let cell = self.metrics.cell_at(p.local.0, p.local.1, cols, rows);
        match self.drag {
            Some(Drag::Report(button)) => self.report(MouseAction::Motion, Some(button), p),
            Some(Drag::Select { anchor, moved }) => {
                if cell != anchor || moved {
                    let selection = self.term.select_range(anchor, cell);
                    self.term.set_selection(selection);
                    self.drag = Some(Drag::Select { anchor, moved: true });
                }
            }
            None => {
                if self.reports_mouse(p.modifiers) {
                    self.report(MouseAction::Motion, None, p);
                }
                let linked = self.grid.rows.get(cell.1 as usize).and_then(|r| r.cells.get(cell.0 as usize)).is_some_and(|c| c.hyperlink);
                self.hover_link = if linked { self.term.hyperlink_at(cell.0, cell.1).map(|uri| (cell, uri)) } else { None };
            }
        }
    }

    /// Returns a link to open, for a ⌘-click that did not drag.
    fn pointer_up(&mut self, p: &Pointer) -> Option<String> {
        let drag = self.drag.take();
        match drag {
            Some(Drag::Report(button)) => {
                self.mouse.set_any_button_pressed(false);
                self.report(MouseAction::Release, Some(button), p);
                None
            }
            Some(Drag::Select { moved: false, anchor }) => {
                self.term.set_selection(None);
                if p.modifiers.cmd { self.term.hyperlink_at(anchor.0, anchor.1) } else { None }
            }
            _ => None,
        }
    }

    fn wheel(&mut self, d: &ScrollDelta) {
        let rows = d.pixels_y(self.metrics.cell_h) / self.metrics.cell_h + self.scroll_rest;
        let whole = rows.trunc();
        self.scroll_rest = rows - whole;
        let n = whole as isize;
        if n == 0 {
            return;
        }
        let up = n > 0;
        if self.term.mouse_tracking() {
            let p = Pointer { x: 0.0, y: 0.0, local: d.local, button: Button::Primary, clicks: 1, modifiers: Modifiers::NONE };
            let button = if up { MouseButton::WheelUp } else { MouseButton::WheelDown };
            for _ in 0..n.unsigned_abs().min(20) {
                self.report(MouseAction::Press, Some(button), &p);
            }
        } else if self.term.screen() == Screen::Alternate && self.term.mode(Mode::MOUSE_ALTERNATE_SCROLL) {
            let key = if up { secant_term::Key::Up } else { secant_term::Key::Down };
            for _ in 0..n.unsigned_abs().min(20) {
                self.keys.sync(&self.term);
                if let Ok(bytes) = self.keys.encode(key, Mods::NONE, Action::Press, None) {
                    self.send(bytes);
                }
            }
        } else {
            // Positive dy moves the content down: back into history.
            self.term.scroll(Scroll::Delta(-n));
        }
    }
}

fn wire(el: El, handle: &TerminalHandle, focusable: bool) -> El {
    let (down, moved, up, wheel, keys, texts) = (handle.clone(), handle.clone(), handle.clone(), handle.clone(), handle.clone(), handle.clone());
    let el = el.fill_width().fill_height();
    let el = if focusable { el.focusable().focus_ring(false) } else { el };
    let el = el
        .capture()
        .on_pointer_down(move |act, p| {
            down.0.borrow_mut().pointer_down(&p);
            down.notify_act(act);
        })
        .on_pointer_move(move |act, p| {
            let before = moved.0.borrow().hover_link.is_some();
            let dragging = moved.0.borrow().drag.is_some();
            moved.0.borrow_mut().pointer_move(&p);
            if dragging || before != moved.0.borrow().hover_link.is_some() {
                moved.notify_act(act);
            }
        })
        .on_release(move |act, p| {
            let link = up.0.borrow_mut().pointer_up(&p);
            if let Some(uri) = link {
                let open = up.0.borrow().on_link.clone();
                if let Some(open) = open {
                    open(&uri);
                }
            }
            up.notify_act(act);
        })
        .on_scroll(move |act, d| {
            wheel.0.borrow_mut().wheel(&d);
            wheel.notify_act(act);
            Handled::Yes
        });
    if !focusable {
        return el;
    }
    let (focus, released) = (handle.clone(), handle.clone());
    el.on_text(move |act, input| texts.program_text(act, input))
        .on_key(move |act, press| keys.program_key(act, press))
        .on_key_up(move |_, press| released.program_key_up(press))
        .on_focus_change(move |_, focused| focus.program_focus(focused))
}

fn on_key(inner: &mut Inner, act: &mut Act, press: KeyPress) -> Handled {
    let (key, m) = (press.key, press.modifiers);
    // ⌘ shortcuts are the view's (or the host's), never the program's.
    if m.cmd {
        match key {
            Key::Char(c) if c.eq_ignore_ascii_case(&'c') => {
                if let Some(selection) = inner.term.selection() {
                    let text = inner.term.text(Some(&selection));
                    if !text.is_empty() {
                        act.clipboard().write(text);
                    }
                    return Handled::Yes;
                }
                return Handled::No;
            }
            Key::Char(c) if c.eq_ignore_ascii_case(&'v') => {
                if let Some(text) = act.clipboard().read() {
                    // A paste that could run a command is refused here; the
                    // host can confirm and call `TerminalHandle::paste`.
                    let _ = inner.term.paste(&text, false);
                    inner.after_input();
                }
                return Handled::Yes;
            }
            Key::Char(c) if c.eq_ignore_ascii_case(&'a') => {
                let all = inner.term.select_all();
                inner.term.set_selection(all);
                return Handled::Yes;
            }
            Key::Up => {
                inner.term.scroll(Scroll::Top);
                return Handled::Yes;
            }
            Key::Down => {
                inner.term.scroll(Scroll::Bottom);
                return Handled::Yes;
            }
            _ => return Handled::No,
        }
    }
    // Shift with paging keys scrolls the view, as terminals do.
    if m.shift && !m.ctrl && !m.alt {
        let page = inner.term.rows() as isize;
        match key {
            Key::PageUp => {
                inner.term.scroll(Scroll::Delta(-page));
                return Handled::Yes;
            }
            Key::PageDown => {
                inner.term.scroll(Scroll::Delta(page));
                return Handled::Yes;
            }
            _ => {}
        }
    }
    match program_key(inner, press) {
        Some((k, mods)) => {
            inner.encode(k, mods, if press.repeat { Action::Repeat } else { Action::Press });
            inner.after_input();
            Handled::Yes
        }
        None => Handled::No,
    }
}

/// The key a press sends the program, or `None` for printable keys that
/// arrive as text instead.
fn program_key(inner: &Inner, press: KeyPress) -> Option<(secant_term::Key, Mods)> {
    use secant_term::Key as K;
    let m = press.modifiers;
    let k = match press.key {
        Key::Enter => K::Enter,
        Key::Tab => K::Tab,
        Key::Escape => K::Escape,
        Key::Backspace => K::Backspace,
        Key::Delete => K::Delete,
        Key::Left => K::Left,
        Key::Right => K::Right,
        Key::Up => K::Up,
        Key::Down => K::Down,
        Key::Home => K::Home,
        Key::End => K::End,
        Key::PageUp => K::PageUp,
        Key::PageDown => K::PageDown,
        Key::Insert => K::Insert,
        Key::F(n) => K::F(n),
        // Printable keys reach a focused element as text, unless ctrl is
        // held, or ⌥ with option-as-Alt: those are key presses, named by
        // the key's own character (⌥X is Alt-x, not "≈").
        Key::Char(c) | Key::Keypad(c) if m.ctrl || (m.alt && inner.style.option_as_alt) => {
            K::Char(if m.alt { press.unmodified.unwrap_or(c) } else { c })
        }
        Key::Char(_) | Key::Keypad(_) => return None,
    };
    Some((k, mods_of(m)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_palette_is_legible_on_light_and_dark_surfaces() {
        for bg_l in [0.12, 0.2, 0.3, 0.75, 0.9, 0.98] {
            let palette = ansi_palette(bg_l);
            for (i, c) in palette.iter().enumerate().filter(|(i, _)| (1..=6).contains(i) || (9..=14).contains(i) || *i == 8) {
                let l = Oklch::from_srgb(c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0).l;
                let floor = if i == 8 { color::LC_QUIET } else { color::LC_TEXT };
                assert!(color::lc(l, bg_l).abs() >= floor - 1.0, "color {i} on L {bg_l}: Lc {}", color::lc(l, bg_l));
            }
        }
    }

    #[test]
    fn default_ink_stays_legible_on_a_program_background() {
        let colors = Colors {
            surface: Rgb::new(245, 245, 245),
            ink: Rgb::new(20, 20, 20),
            selection: Paint::Ink(Ink::Accent),
            link: Paint::Ink(Ink::Accent),
        };
        let grid = Grid { foreground: colors.ink, background: colors.surface, ..Grid::default() };
        let srgb_l = |p: Paint| match p {
            Paint::Rgba([r, g, b, _]) => Oklch::from_srgb(r, g, b).l,
            other => panic!("{other:?}"),
        };
        for bg in [Rgb::new(0, 0x5f, 0x87), Rgb::new(250, 230, 120), Rgb::new(30, 30, 30)] {
            let cell = Cell { bg: Some(bg), ..Cell::default() };
            let (ink, _) = cell_paints(&cell, &colors, Defaults::of(&grid));
            let bg_l = Oklch::from_srgb(bg.r as f32 / 255.0, bg.g as f32 / 255.0, bg.b as f32 / 255.0).l;
            let lc = color::lc(srgb_l(ink), bg_l).abs();
            assert!(lc >= color::LC_TEXT - 1.0, "{bg:?}: Lc {lc}");
        }
        // A color the program chose is kept.
        let cell = Cell { fg: Some(Rgb::new(1, 2, 3)), bg: Some(Rgb::new(4, 5, 6)), ..Cell::default() };
        assert_eq!(cell_paints(&cell, &colors, Defaults::of(&grid)).0, Paint::rgb8(1, 2, 3));
    }
}
