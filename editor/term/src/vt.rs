//! The terminal: libghostty-vt's parser, screens, scrollback, modes and
//! selection behind a safe handle, and a renderer-agnostic snapshot of the
//! viewport ([`Grid`]) that [`RenderState`] keeps up to date row by row.
//!
//! A [`Terminal`] is not `Send`: libghostty's handle is not thread-safe, so
//! it lives on the thread that draws it. Bytes from a pty arrive there
//! (see [`crate::pty`]), go in with [`Terminal::write`], and whatever the
//! terminal must send back (query replies, encoded keys, pastes) collects
//! in an output buffer the owner drains with [`Terminal::take_output`].

use std::cell::{Cell as StdCell, RefCell};
use std::ffi::c_void;
use std::fmt;
use std::ptr;

use crate::sys::*;

/// A libghostty call that did not succeed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub i32);

impl Error {
    pub const OUT_OF_MEMORY: Error = Error(GHOSTTY_OUT_OF_MEMORY);
    pub const INVALID_VALUE: Error = Error(GHOSTTY_INVALID_VALUE);
    pub const OUT_OF_SPACE: Error = Error(GHOSTTY_OUT_OF_SPACE);
    pub const NO_VALUE: Error = Error(GHOSTTY_NO_VALUE);
    pub const REJECTED: Error = Error(GHOSTTY_REJECTED);
    pub const UNSUPPORTED: Error = Error(GHOSTTY_UNSUPPORTED);
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.0 {
            GHOSTTY_OUT_OF_MEMORY => "out of memory",
            GHOSTTY_INVALID_VALUE => "invalid value",
            GHOSTTY_OUT_OF_SPACE => "out of space",
            GHOSTTY_NO_VALUE => "no value",
            GHOSTTY_IO_ERROR => "i/o error",
            GHOSTTY_LIMIT_EXCEEDED => "limit exceeded",
            GHOSTTY_REJECTED => "rejected",
            GHOSTTY_UNSUPPORTED => "unsupported",
            _ => "unknown error",
        };
        write!(f, "libghostty-vt: {name} ({})", self.0)
    }
}

impl std::error::Error for Error {}

pub(crate) fn check(result: GhosttyResult) -> Result<(), Error> {
    if result == GHOSTTY_SUCCESS { Ok(()) } else { Err(Error(result)) }
}

/// An sRGB color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }
}

impl From<GhosttyColorRgb> for Rgb {
    fn from(c: GhosttyColorRgb) -> Rgb {
        Rgb { r: c.r, g: c.g, b: c.b }
    }
}

impl From<Rgb> for GhosttyColorRgb {
    fn from(c: Rgb) -> GhosttyColorRgb {
        GhosttyColorRgb { r: c.r, g: c.g, b: c.b }
    }
}

/// Which screen is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Primary,
    /// The alternate screen full-screen programs switch to (no scrollback).
    Alternate,
}

/// A terminal mode, as `ghostty_mode_new` packs it: the number, and whether
/// it is an ANSI mode (`CSI n h`) rather than a DEC private one (`CSI ? n h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mode(pub u16);

impl Mode {
    pub const fn dec(value: u16) -> Mode {
        Mode(value & 0x7fff)
    }
    pub const fn ansi(value: u16) -> Mode {
        Mode((value & 0x7fff) | 0x8000)
    }
    pub const CURSOR_KEYS: Mode = Mode::dec(1);
    pub const CURSOR_VISIBLE: Mode = Mode::dec(25);
    pub const MOUSE_ALTERNATE_SCROLL: Mode = Mode::dec(1007);
    pub const ALT_SCREEN: Mode = Mode::dec(1049);
    pub const BRACKETED_PASTE: Mode = Mode::dec(2004);
    pub const SYNCHRONIZED_OUTPUT: Mode = Mode::dec(2026);
    pub const FOCUS_EVENT: Mode = Mode::dec(1004);
}

/// Where the viewport goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// The oldest line of scrollback.
    Top,
    /// The active area: follow output again.
    Bottom,
    /// By rows; negative is up, into history.
    Delta(isize),
}

/// The scrollbar: `total` rows, of which `len` are visible starting at
/// `offset` from the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrollbar {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

/// A selection as libghostty describes it: two grid references, valid only
/// until the terminal next changes. Make one with the `select_*` methods
/// and install it with [`Terminal::set_selection`] right away.
#[derive(Clone, Copy)]
pub struct Selection(pub(crate) GhosttySelection);

/// How a paste went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paste {
    /// Written to the output.
    Pasted,
    /// There was no text.
    Nothing,
    /// The text could run commands (a newline without bracketed paste, or
    /// control bytes): nothing was written. Ask the person, then paste again
    /// with `allow_unsafe`.
    Unsafe,
}

/// What callbacks collect while libghostty runs. Callbacks run
/// synchronously inside libghostty calls on the owning thread; they only
/// append here and never call back into libghostty.
#[derive(Default)]
struct Sink {
    out: RefCell<Vec<u8>>,
    title_changed: StdCell<bool>,
    bells: StdCell<u32>,
    prompts: RefCell<Vec<PromptEvent>>,
}

unsafe extern "C" fn on_write_pty(_: GhosttyTerminal, userdata: *mut c_void, data: *const u8, len: usize) {
    if userdata.is_null() || data.is_null() || len == 0 {
        return;
    }
    // SAFETY: userdata is the Sink boxed in the Terminal that owns this
    // handle; it outlives the handle. data/len are valid for this call.
    let sink = unsafe { &*(userdata as *const Sink) };
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    if let Ok(mut out) = sink.out.try_borrow_mut() {
        out.extend_from_slice(bytes);
    }
}

unsafe extern "C" fn on_title_changed(_: GhosttyTerminal, userdata: *mut c_void) {
    if !userdata.is_null() {
        // SAFETY: as in on_write_pty.
        unsafe { &*(userdata as *const Sink) }.title_changed.set(true);
    }
}

unsafe extern "C" fn on_bell(_: GhosttyTerminal, userdata: *mut c_void) {
    if !userdata.is_null() {
        // SAFETY: as in on_write_pty.
        let sink = unsafe { &*(userdata as *const Sink) };
        sink.bells.set(sink.bells.get().saturating_add(1));
    }
}

unsafe extern "C" fn on_semantic_prompt(terminal: GhosttyTerminal, userdata: *mut c_void, event: *const GhosttyTerminalSemanticPrompt) {
    if userdata.is_null() || event.is_null() {
        return;
    }
    // SAFETY: as in on_write_pty; event is valid for this call.
    let (sink, event) = unsafe { (&*(userdata as *const Sink), &*event) };
    let kind = match event.kind {
        GHOSTTY_SEMANTIC_PROMPT_PROMPT_START => PromptKind::PromptStart {
            continuation: matches!(
                event.prompt_kind,
                GHOSTTY_SEMANTIC_PROMPT_PROMPT_CONTINUATION | GHOSTTY_SEMANTIC_PROMPT_PROMPT_SECONDARY
            ),
            right: event.prompt_kind == GHOSTTY_SEMANTIC_PROMPT_PROMPT_RIGHT,
        },
        GHOSTTY_SEMANTIC_PROMPT_INPUT_START => PromptKind::InputStart,
        GHOSTTY_SEMANTIC_PROMPT_OUTPUT_START => PromptKind::OutputStart,
        GHOSTTY_SEMANTIC_PROMPT_COMMAND_END => PromptKind::CommandEnd,
        _ => return,
    };
    // SAFETY: the string is valid for this call; copied out.
    let command = unsafe { string_of(event.command) };
    let mark = Mark::at_cursor(terminal);
    if let Ok(mut prompts) = sink.prompts.try_borrow_mut() {
        prompts.push(PromptEvent { kind, command, exit_code: event.has_exit_code.then_some(event.exit_code), mark });
    }
}

/// Copy a borrowed libghostty string.
///
/// # Safety
/// `s` must point at `len` readable bytes (or be NULL/empty).
unsafe fn string_of(s: GhosttyString) -> String {
    if s.ptr.is_null() || s.len == 0 {
        return String::new();
    }
    // SAFETY: per the caller.
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(s.ptr, s.len) }).into_owned()
}

unsafe extern "C" fn write_to_vec(userdata: *mut c_void, data: *const u8, len: usize) -> bool {
    if userdata.is_null() {
        return false;
    }
    if len > 0 && !data.is_null() {
        // SAFETY: userdata is the &mut Vec<u8> the caller passed for the
        // duration of the call; data/len are valid for this call.
        let out = unsafe { &mut *(userdata as *mut Vec<u8>) };
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len) });
    }
    true
}

/// A terminal emulator: screens, scrollback, cursor, modes, selection.
pub struct Terminal {
    raw: GhosttyTerminal,
    // Boxed so its address stays put while libghostty holds it as userdata.
    sink: Box<Sink>,
    cols: u16,
    rows: u16,
}

impl Terminal {
    /// A terminal `cols` by `rows` (each at least 1), with 10,000 lines of
    /// scrollback and replies to queries collected for the pty.
    pub fn new(cols: u16, rows: u16) -> Result<Terminal, Error> {
        let (cols, rows) = (cols.max(1), rows.max(1));
        let mut raw: GhosttyTerminal = ptr::null_mut();
        // SAFETY: out-pointer to a local; a NULL allocator is the default.
        check(unsafe { ghostty_terminal_new(ptr::null(), &mut raw, cols, rows) })?;
        let term = Terminal { raw, sink: Box::default(), cols, rows };
        let userdata = &*term.sink as *const Sink as *const c_void;
        // SAFETY: each option takes the value documented in terminal.h:
        // userdata is a pointer, the callbacks are function pointers.
        unsafe {
            check(ghostty_terminal_set(raw, GHOSTTY_TERMINAL_OPT_USERDATA, userdata))?;
            let write: GhosttyTerminalWritePtyFn = Some(on_write_pty);
            check(ghostty_terminal_set(raw, GHOSTTY_TERMINAL_OPT_WRITE_PTY, fn_ptr(write)))?;
            let title: GhosttyTerminalTitleChangedFn = Some(on_title_changed);
            check(ghostty_terminal_set(raw, GHOSTTY_TERMINAL_OPT_TITLE_CHANGED, fn_ptr(title)))?;
            let bell: GhosttyTerminalBellFn = Some(on_bell);
            check(ghostty_terminal_set(raw, GHOSTTY_TERMINAL_OPT_BELL, fn_ptr(bell)))?;
            let prompt: GhosttyTerminalSemanticPromptFn = Some(on_semantic_prompt);
            check(ghostty_terminal_set(raw, GHOSTTY_TERMINAL_OPT_SEMANTIC_PROMPT, fn_ptr(prompt)))?;
        }
        let mut term = term;
        term.set_scrollback_lines(Some(10_000))?;
        Ok(term)
    }

    /// The raw handle, for libghostty calls this wrapper does not cover.
    /// It stays valid while `self` lives; do not free it.
    pub fn as_raw(&self) -> GhosttyTerminal {
        self.raw
    }

    /// Feed bytes from the program: text and escape sequences, split
    /// anywhere (a sequence or UTF-8 cut between calls continues).
    pub fn write(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            // SAFETY: raw is live; bytes is valid for the call.
            unsafe { ghostty_terminal_vt_write(self.raw, bytes.as_ptr(), bytes.len()) }
        }
    }

    /// Bytes for the pty: replies to queries, and keys, mouse reports and
    /// pastes encoded through this terminal.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut *self.sink.out.borrow_mut())
    }

    /// Whether the title changed since the last call.
    pub fn take_title_changed(&mut self) -> bool {
        self.sink.title_changed.replace(false)
    }

    /// The shell's reports of each command's steps (OSC 133) since the last
    /// call, in order, each with a mark where the cursor was.
    pub fn take_prompt_events(&mut self) -> Vec<PromptEvent> {
        std::mem::take(&mut *self.sink.prompts.borrow_mut())
    }

    /// A mark at the cursor, which follows that cell as output scrolls,
    /// history is pruned or lines reflow.
    pub fn mark_at_cursor(&self) -> Option<Mark> {
        Mark::at_cursor(self.raw)
    }

    /// The cursor as `(column, row)` on the screen, history included
    /// (the same coordinates as [`Mark::screen_point`]).
    pub fn cursor_screen_point(&self) -> (u16, usize) {
        let x = self.get::<u16>(GHOSTTY_TERMINAL_DATA_CURSOR_X).unwrap_or(0);
        let y = self.get::<u16>(GHOSTTY_TERMINAL_DATA_CURSOR_Y).unwrap_or(0) as usize;
        (x, self.total_rows().saturating_sub(self.rows as usize) + y)
    }

    /// Rows on the current screen, history included.
    pub fn total_rows(&self) -> usize {
        self.get::<usize>(GHOSTTY_TERMINAL_DATA_TOTAL_ROWS).unwrap_or(0)
    }

    /// Whether the shell says the cursor is at its prompt (OSC 133); false
    /// without shell integration and on the alternate screen.
    pub fn cursor_at_prompt(&self) -> bool {
        self.get::<bool>(GHOSTTY_TERMINAL_DATA_CURSOR_AT_PROMPT).unwrap_or(false)
    }

    /// Row `y` of the screen, history included (0 is the oldest row kept),
    /// read cell by cell. For rows outside the viewport, which a
    /// [`RenderState`] does not cover. Returns false past the end.
    pub fn read_screen_row(&self, y: usize, row: &mut Row) -> bool {
        let cols = self.cols as usize;
        let palette = self.palette();
        row.selection = None;
        row.cells.resize_with(cols, Cell::default);
        let mut scratch = [0u32; 16];
        for x in 0..cols {
            let mut point = GhosttyPoint { tag: GHOSTTY_POINT_TAG_SCREEN, ..Default::default() };
            point.value.coordinate = GhosttyPointCoordinate { x: x as u16, y: y as u32 };
            let mut r = GhosttyGridRef::default();
            // SAFETY: raw is live; r is a local.
            if unsafe { ghostty_terminal_grid_ref(self.raw, point, &mut r) } != GHOSTTY_SUCCESS {
                return false;
            }
            if x == 0 {
                let mut raw: GhosttyRow = 0;
                // SAFETY: r is a fresh grid ref; raw is a local.
                row.wrapped = unsafe { ghostty_grid_ref_row(&r, &mut raw) } == GHOSTTY_SUCCESS && row_wraps(raw);
            }
            read_ref_cell(&r, &palette, &mut scratch, &mut row.cells[x]);
        }
        true
    }

    /// Bells rung since the last call.
    pub fn take_bells(&mut self) -> u32 {
        self.sink.bells.replace(0)
    }

    /// Resize, reflowing the primary screen's soft-wrapped lines. The cell
    /// size in pixels is reported to programs that ask (and used for pixel
    /// mouse reports).
    pub fn resize(&mut self, cols: u16, rows: u16, cell_width_px: u32, cell_height_px: u32) -> Result<(), Error> {
        let (cols, rows) = (cols.max(1), rows.max(1));
        // SAFETY: raw is live.
        check(unsafe { ghostty_terminal_resize(self.raw, cols, rows, cell_width_px.max(1), cell_height_px.max(1)) })?;
        self.cols = cols;
        self.rows = rows;
        Ok(())
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Full reset (RIS).
    pub fn reset(&mut self) {
        // SAFETY: raw is live.
        unsafe { ghostty_terminal_reset(self.raw) }
    }

    /// Keep about this many lines of scrollback (libghostty prunes whole
    /// pages, so a little more survives); `None` for no line limit.
    pub fn set_scrollback_lines(&mut self, lines: Option<usize>) -> Result<(), Error> {
        let lines = lines.unwrap_or(usize::MAX);
        // The byte limit (10 kB by default) would otherwise win first.
        let bytes = usize::MAX;
        // SAFETY: both options take a size_t*.
        unsafe {
            check(ghostty_terminal_set(self.raw, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES, &bytes as *const usize as *const c_void))?;
            check(ghostty_terminal_set(self.raw, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES, &lines as *const usize as *const c_void))
        }
    }

    /// The default foreground and background (what text uses with no color
    /// of its own, and what `OSC 10/11` report).
    pub fn set_default_colors(&mut self, foreground: Rgb, background: Rgb) -> Result<(), Error> {
        let (fg, bg): (GhosttyColorRgb, GhosttyColorRgb) = (foreground.into(), background.into());
        // SAFETY: both options take a GhosttyColorRgb*.
        unsafe {
            check(ghostty_terminal_set(self.raw, GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, &fg as *const _ as *const c_void))?;
            check(ghostty_terminal_set(self.raw, GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, &bg as *const _ as *const c_void))
        }
    }

    /// The 256-color palette; `None` restores libghostty's.
    pub fn set_palette(&mut self, palette: Option<&[Rgb; 256]>) -> Result<(), Error> {
        let raw: Option<[GhosttyColorRgb; 256]> = palette.map(|p| p.map(Into::into));
        let value = raw.as_ref().map_or(ptr::null(), |p| p as *const _ as *const c_void);
        // SAFETY: takes a GhosttyColorRgb[256]* or NULL.
        check(unsafe { ghostty_terminal_set(self.raw, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, value) })
    }

    /// The palette in effect.
    pub fn palette(&self) -> [Rgb; 256] {
        let mut raw = [GhosttyColorRgb::default(); 256];
        // SAFETY: output is a GhosttyColorRgb[256].
        let _ = unsafe { ghostty_terminal_get(self.raw, GHOSTTY_TERMINAL_DATA_COLOR_PALETTE, raw.as_mut_ptr() as *mut c_void) };
        raw.map(Into::into)
    }

    fn get<T: Default>(&self, data: GhosttyTerminalData) -> Result<T, Error> {
        let mut out = T::default();
        // SAFETY: callers pass the output type terminal.h documents for
        // `data`.
        check(unsafe { ghostty_terminal_get(self.raw, data, &mut out as *mut T as *mut c_void) })?;
        Ok(out)
    }

    fn string(&self, data: GhosttyTerminalData) -> String {
        let Ok(s) = self.get::<GhosttyString>(data) else { return String::new() };
        if s.ptr.is_null() || s.len == 0 {
            return String::new();
        }
        // SAFETY: a borrowed string valid until the next mutating call; we
        // copy it now.
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(s.ptr, s.len) }).into_owned()
    }

    /// The title a program set (`OSC 0`/`OSC 2`), empty if none.
    pub fn title(&self) -> String {
        self.string(GHOSTTY_TERMINAL_DATA_TITLE)
    }

    /// The working directory a shell reported (`OSC 7`: usually a
    /// `file://` URI), empty if none.
    pub fn pwd(&self) -> String {
        self.string(GHOSTTY_TERMINAL_DATA_PWD)
    }

    pub fn screen(&self) -> Screen {
        match self.get::<GhosttyTerminalScreen>(GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN) {
            Ok(GHOSTTY_TERMINAL_SCREEN_ALTERNATE) => Screen::Alternate,
            _ => Screen::Primary,
        }
    }

    /// The cursor in the active area: `(column, row)`.
    pub fn cursor(&self) -> (u16, u16) {
        (self.get::<u16>(GHOSTTY_TERMINAL_DATA_CURSOR_X).unwrap_or(0), self.get::<u16>(GHOSTTY_TERMINAL_DATA_CURSOR_Y).unwrap_or(0))
    }

    /// Whether a program asked for mouse reports.
    pub fn mouse_tracking(&self) -> bool {
        self.get::<bool>(GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING).unwrap_or(false)
    }

    /// The Kitty keyboard protocol flags a program pushed (0: legacy keys).
    pub fn kitty_keyboard_flags(&self) -> u8 {
        self.get::<u8>(GHOSTTY_TERMINAL_DATA_KITTY_KEYBOARD_FLAGS).unwrap_or(0)
    }

    pub fn mode(&self, mode: Mode) -> bool {
        let mut config = GhosttyTerminalModeConfig { mode: mode.0, value: false };
        // SAFETY: output is a GhosttyTerminalModeConfig with `mode` set.
        let ok = unsafe { ghostty_terminal_get(self.raw, GHOSTTY_TERMINAL_DATA_MODE, &mut config as *mut _ as *mut c_void) };
        ok == GHOSTTY_SUCCESS && config.value
    }

    /// Rows above the viewport's active area that scrollback holds.
    pub fn scrollback_rows(&self) -> usize {
        self.get::<usize>(GHOSTTY_TERMINAL_DATA_SCROLLBACK_ROWS).unwrap_or(0)
    }

    pub fn scrollbar(&self) -> Scrollbar {
        let s = self.get::<GhosttyTerminalScrollbar>(GHOSTTY_TERMINAL_DATA_SCROLLBAR).unwrap_or_default();
        Scrollbar { total: s.total, offset: s.offset, len: s.len }
    }

    /// Whether the viewport shows the active area (follows output).
    pub fn at_bottom(&self) -> bool {
        self.get::<bool>(GHOSTTY_TERMINAL_DATA_VIEWPORT_ACTIVE).unwrap_or(true)
    }

    pub fn scroll(&mut self, scroll: Scroll) {
        let mut how = GhosttyTerminalScrollViewport::default();
        match scroll {
            Scroll::Top => how.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_TOP,
            Scroll::Bottom => how.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM,
            Scroll::Delta(rows) => {
                how.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
                how.value.delta = rows;
            }
        }
        // SAFETY: raw is live; how is a valid tagged value.
        let _ = unsafe { ghostty_terminal_scroll_viewport(self.raw, how) };
    }

    fn grid_ref(&self, col: u16, row: u16) -> Option<GhosttyGridRef> {
        let mut point = GhosttyPoint { tag: GHOSTTY_POINT_TAG_VIEWPORT, ..Default::default() };
        point.value.coordinate = GhosttyPointCoordinate { x: col, y: row as u32 };
        let mut out = GhosttyGridRef::default();
        // SAFETY: raw is live; out is a local.
        (unsafe { ghostty_terminal_grid_ref(self.raw, point, &mut out) } == GHOSTTY_SUCCESS).then_some(out)
    }

    /// The `OSC 8` hyperlink of the cell at a viewport position.
    pub fn hyperlink_at(&self, col: u16, row: u16) -> Option<String> {
        let r = self.grid_ref(col, row)?;
        let mut len = 0usize;
        // SAFETY: size query with a NULL buffer, as grid_ref.h documents.
        let first = unsafe { ghostty_grid_ref_hyperlink_uri(&r, ptr::null_mut(), 0, &mut len) };
        if first == GHOSTTY_SUCCESS || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        // SAFETY: buf has len bytes.
        check(unsafe { ghostty_grid_ref_hyperlink_uri(&r, buf.as_mut_ptr(), buf.len(), &mut len) }).ok()?;
        buf.truncate(len);
        String::from_utf8(buf).ok()
    }

    /// The selection installed in the terminal, if any.
    pub fn selection(&self) -> Option<Selection> {
        self.get::<GhosttySelection>(GHOSTTY_TERMINAL_DATA_SELECTION).ok().map(Selection)
    }

    /// Install a selection (drawn by the render state), or clear it.
    pub fn set_selection(&mut self, selection: Option<Selection>) {
        let value = selection.as_ref().map_or(ptr::null(), |s| &s.0 as *const GhosttySelection as *const c_void);
        // SAFETY: takes a GhosttySelection* or NULL; the terminal copies it.
        let _ = unsafe { ghostty_terminal_set(self.raw, GHOSTTY_TERMINAL_OPT_SELECTION, value) };
    }

    /// From one viewport cell to another, inclusive.
    pub fn select_range(&self, from: (u16, u16), to: (u16, u16)) -> Option<Selection> {
        let start = self.grid_ref(from.0, from.1)?;
        let end = self.grid_ref(to.0, to.1)?;
        Some(Selection(GhosttySelection { start, end, rectangle: false }))
    }

    /// The word under a viewport cell.
    pub fn select_word(&self, col: u16, row: u16) -> Option<Selection> {
        let r = self.grid_ref(col, row)?;
        let mut options = sized::<GhosttyTerminalSelectWordOptions>();
        options.ref_ = r;
        let mut out = GhosttySelection::default();
        // SAFETY: options is a sized struct; out is a local.
        check(unsafe { ghostty_terminal_select_word(self.raw, &options, &mut out) }).ok()?;
        Some(Selection(out))
    }

    /// The line (soft wraps joined) under a viewport cell.
    pub fn select_line(&self, col: u16, row: u16) -> Option<Selection> {
        let r = self.grid_ref(col, row)?;
        let mut options = sized::<GhosttyTerminalSelectLineOptions>();
        options.ref_ = r;
        let mut out = GhosttySelection::default();
        // SAFETY: as in select_word.
        check(unsafe { ghostty_terminal_select_line(self.raw, &options, &mut out) }).ok()?;
        Some(Selection(out))
    }

    /// Everything on the active screen, scrollback included.
    pub fn select_all(&self) -> Option<Selection> {
        let mut out = GhosttySelection::default();
        // SAFETY: out is a local.
        check(unsafe { ghostty_terminal_select_all(self.raw, &mut out) }).ok()?;
        Some(Selection(out))
    }

    /// Plain text of a selection, as Ghostty copies it: soft wraps joined,
    /// trailing spaces trimmed. `None` formats the whole active screen.
    pub fn text(&self, selection: Option<&Selection>) -> String {
        let mut formatter: GhosttyFormatter = ptr::null_mut();
        // SAFETY: out-pointer to a local; raw is live.
        if unsafe { ghostty_formatter_terminal_new(ptr::null(), &mut formatter, self.raw) } != GHOSTTY_SUCCESS {
            return String::new();
        }
        let unwrap = true;
        let mut out = Vec::new();
        // SAFETY: option values are the documented types; the writer's
        // userdata is &mut out for the duration of the format call.
        unsafe {
            ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_UNWRAP, &unwrap as *const bool as *const c_void);
            if let Some(s) = selection {
                ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_SELECTION, &s.0 as *const GhosttySelection as *const c_void);
            }
            let writer = GhosttyWriter { write: Some(write_to_vec), userdata: &mut out as *mut Vec<u8> as *mut c_void };
            ghostty_formatter_format(formatter, writer);
            ghostty_formatter_free(formatter);
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Paste text the way the terminal's modes ask (bracketed when the
    /// program enabled it), into the output. Text that could run commands
    /// is refused unless `allow_unsafe`.
    pub fn paste(&mut self, text: &str, allow_unsafe: bool) -> Result<Paste, Error> {
        if text.is_empty() {
            return Ok(Paste::Nothing);
        }
        unsafe extern "C" fn read(userdata: *mut c_void, _mime: GhosttyString, writer: GhosttyWriter) -> bool {
            // SAFETY: userdata is the &str passed below, live for the call.
            let text = unsafe { &*(userdata as *const &str) };
            match writer.write {
                // SAFETY: the writer is valid for this call.
                Some(write) => unsafe { write(writer.userdata, text.as_ptr(), text.len()) },
                None => false,
            }
        }
        let mime = b"text/plain";
        let mimes = [GhosttyString { ptr: mime.as_ptr(), len: mime.len() }];
        let mut paste = sized::<GhosttyPaste>();
        paste.location = GHOSTTY_CLIPBOARD_LOCATION_STANDARD;
        paste.source = GHOSTTY_PASTE_SOURCE_CLIPBOARD;
        paste.mimes = mimes.as_ptr();
        paste.mimes_len = 1;
        paste.reader = GhosttyMimeReader { read: Some(read), userdata: &text as *const &str as *mut c_void };
        paste.allow_unsafe = allow_unsafe;
        let mut pasted = false;
        // SAFETY: paste and everything it points to live for the call.
        match unsafe { ghostty_terminal_paste(self.raw, &paste, &mut pasted) } {
            GHOSTTY_SUCCESS if pasted => Ok(Paste::Pasted),
            GHOSTTY_SUCCESS => Ok(Paste::Nothing),
            GHOSTTY_REJECTED => Ok(Paste::Unsafe),
            other => Err(Error(other)),
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: raw came from ghostty_terminal_new and is freed once.
        unsafe { ghostty_terminal_free(self.raw) }
    }
}

/// A zeroed sized struct with its `size` set (`GHOSTTY_INIT_SIZED`).
pub(crate) fn sized<T: Default + Sized>() -> T {
    let mut value = T::default();
    // SAFETY: every sized struct starts with a size_t `size` field
    // (types.h); T is one of them.
    unsafe { *(&mut value as *mut T as *mut usize) = std::mem::size_of::<T>() };
    value
}

fn fn_ptr<F>(f: Option<F>) -> *const c_void {
    debug_assert_eq!(std::mem::size_of::<Option<F>>(), std::mem::size_of::<*const c_void>());
    match f {
        // SAFETY: F is an `unsafe extern "C" fn`, pointer-sized.
        Some(f) => unsafe { std::mem::transmute_copy::<F, *const c_void>(&f) },
        None => ptr::null(),
    }
}

/// Style bits a cell can carry.
pub mod flags {
    pub const BOLD: u16 = crate::sys::GHOSTTY_STYLE_FLAG_BOLD as u16;
    pub const ITALIC: u16 = crate::sys::GHOSTTY_STYLE_FLAG_ITALIC as u16;
    pub const FAINT: u16 = crate::sys::GHOSTTY_STYLE_FLAG_FAINT as u16;
    pub const BLINK: u16 = crate::sys::GHOSTTY_STYLE_FLAG_BLINK as u16;
    pub const INVERSE: u16 = crate::sys::GHOSTTY_STYLE_FLAG_INVERSE as u16;
    pub const INVISIBLE: u16 = crate::sys::GHOSTTY_STYLE_FLAG_INVISIBLE as u16;
    pub const STRIKETHROUGH: u16 = crate::sys::GHOSTTY_STYLE_FLAG_STRIKETHROUGH as u16;
    pub const OVERLINE: u16 = crate::sys::GHOSTTY_STYLE_FLAG_OVERLINE as u16;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// How wide a cell is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wide {
    #[default]
    Narrow,
    /// The first of two cells a wide character covers.
    Wide,
    /// The second cell of a wide character: draw nothing.
    SpacerTail,
    /// End of a soft-wrapped row where a wide character did not fit.
    SpacerHead,
}

/// What a cell shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Glyph {
    #[default]
    Empty,
    Char(char),
    /// A grapheme cluster of more than one codepoint (a base and combining
    /// marks, an emoji sequence).
    Cluster(Box<str>),
}

impl Glyph {
    pub fn push_to(&self, out: &mut String) {
        match self {
            Glyph::Empty => {}
            Glyph::Char(c) => out.push(*c),
            Glyph::Cluster(s) => out.push_str(s),
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Glyph::Empty)
    }
}

/// One cell of the viewport.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cell {
    pub glyph: Glyph,
    pub wide: Wide,
    /// `None`: the default foreground.
    pub fg: Option<Rgb>,
    /// `None`: the default background.
    pub bg: Option<Rgb>,
    /// [`flags`] bits.
    pub flags: u16,
    pub underline: Underline,
    pub hyperlink: bool,
}

impl Cell {
    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
}

/// One row of the viewport.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Selected columns, inclusive.
    pub selection: Option<(u16, u16)>,
    /// The row's text goes on in the next row (it was soft-wrapped).
    pub wrapped: bool,
}

impl Row {
    /// The row's text, wide-character spacers skipped and trailing blanks
    /// trimmed.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for cell in &self.cells {
            match (&cell.glyph, cell.wide) {
                (_, Wide::SpacerTail | Wide::SpacerHead) => {}
                (Glyph::Empty, _) => out.push(' '),
                (glyph, _) => glyph.push_to(&mut out),
            }
        }
        out.truncate(out.trim_end().len());
        out
    }
}

/// How the cursor is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
    BlockHollow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    /// Viewport `(column, row)`, or `None` when it is off screen (scrolled
    /// away) or hidden by the program.
    pub at: Option<(u16, u16)>,
    pub style: CursorStyle,
    pub blinking: bool,
    /// On the right half of a wide character.
    pub wide_tail: bool,
    /// The color a program set (`OSC 12`), if any.
    pub color: Option<Rgb>,
}

/// The viewport as of the last [`RenderState::update`]: owned, plain data.
#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub cols: u16,
    pub rows: Vec<Row>,
    pub cursor: Cursor,
    pub foreground: Rgb,
    pub background: Rgb,
    /// Rows the last update rewrote (all of them after a full redraw).
    pub changed: Vec<u16>,
    /// Updates that found something to redraw.
    pub updates: u64,
}

impl Grid {
    /// The viewport's text, one line per row, trailing blanks trimmed.
    pub fn text(&self) -> String {
        let mut lines: Vec<String> = self.rows.iter().map(Row::text).collect();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
}

/// libghostty's render state: the bridge from a terminal to a [`Grid`],
/// re-reading only the rows that changed.
pub struct RenderState {
    raw: GhosttyRenderState,
    rows: GhosttyRenderStateRowIterator,
    cells: GhosttyRenderStateRowCells,
    scratch: Vec<u32>,
}

impl RenderState {
    pub fn new() -> Result<RenderState, Error> {
        let mut state = RenderState { raw: ptr::null_mut(), rows: ptr::null_mut(), cells: ptr::null_mut(), scratch: vec![0; 16] };
        // SAFETY: out-pointers into `state`, whose Drop frees whatever was
        // made if a later step fails (the free functions accept NULL).
        unsafe {
            check(ghostty_render_state_new(ptr::null(), &mut state.raw))?;
            check(ghostty_render_state_row_iterator_new(ptr::null(), &mut state.rows))?;
            check(ghostty_render_state_row_cells_new(ptr::null(), &mut state.cells))?;
        }
        Ok(state)
    }

    /// Bring `grid` up to date with `terminal`, re-reading only dirty rows
    /// (all rows when the size, screen or colors changed). Returns whether
    /// anything changed.
    pub fn update(&mut self, terminal: &Terminal, grid: &mut Grid) -> Result<bool, Error> {
        // SAFETY: both handles are live.
        check(unsafe { ghostty_render_state_update(self.raw, terminal.raw) })?;
        let dirty = self.get::<GhosttyRenderStateDirty>(GHOSTTY_RENDER_STATE_DATA_DIRTY)?;
        let cols = self.get::<u16>(GHOSTTY_RENDER_STATE_DATA_COLS)?;
        let rows = self.get::<u16>(GHOSTTY_RENDER_STATE_DATA_ROWS)?;
        let mut colors = sized::<GhosttyRenderStateColors>();
        // SAFETY: output is the sized colors struct.
        check(unsafe { ghostty_render_state_get(self.raw, GHOSTTY_RENDER_STATE_DATA_COLORS, &mut colors as *mut _ as *mut c_void) })?;
        let mut cursor = sized::<GhosttyRenderStateCursor>();
        // SAFETY: output is the sized cursor struct.
        check(unsafe { ghostty_render_state_get(self.raw, GHOSTTY_RENDER_STATE_DATA_CURSOR, &mut cursor as *mut _ as *mut c_void) })?;

        let resized = grid.cols != cols || grid.rows.len() != rows as usize;
        let full = resized || dirty == GHOSTTY_RENDER_STATE_DIRTY_FULL;
        grid.changed.clear();
        if resized {
            grid.cols = cols;
            grid.rows.resize_with(rows as usize, Row::default);
        }
        grid.foreground = colors.foreground.into();
        grid.background = colors.background.into();
        let new_cursor = Cursor {
            at: (cursor.visible && cursor.viewport_has_value).then_some((cursor.viewport_x, cursor.viewport_y)),
            style: match cursor.visual_style {
                GHOSTTY_CURSOR_STYLE_BAR => CursorStyle::Bar,
                GHOSTTY_CURSOR_STYLE_UNDERLINE => CursorStyle::Underline,
                GHOSTTY_CURSOR_STYLE_BLOCK_HOLLOW => CursorStyle::BlockHollow,
                _ => CursorStyle::Block,
            },
            blinking: cursor.blinking,
            wide_tail: cursor.wide_tail,
            color: colors.cursor_has_value.then(|| colors.cursor.into()),
        };
        let cursor_moved = new_cursor != grid.cursor;
        grid.cursor = new_cursor;

        if dirty != GHOSTTY_RENDER_STATE_DIRTY_FALSE || full {
            // SAFETY: fills our preallocated iterator from the state.
            check(unsafe {
                ghostty_render_state_get(self.raw, GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR, &mut self.rows as *mut _ as *mut c_void)
            })?;
            // Without overscan the iterator visits exactly the viewport,
            // top to bottom; next_dirty reports each dirty row's y.
            let mut next_y: u16 = 0;
            loop {
                let mut y = next_y;
                // SAFETY: the iterator was just filled from a live state.
                let more = unsafe {
                    if full { ghostty_render_state_row_iterator_next(self.rows) } else { ghostty_render_state_row_iterator_next_dirty(self.rows, &mut y) }
                };
                if !more {
                    break;
                }
                next_y = next_y.saturating_add(1);
                if (y as usize) < grid.rows.len() {
                    self.read_row(cols, &mut grid.rows[y as usize])?;
                    grid.changed.push(y);
                }
            }
            // SAFETY: the frame has been read.
            check(unsafe { ghostty_render_state_clean(self.raw) })?;
        }
        let changed = !grid.changed.is_empty() || cursor_moved;
        if changed {
            grid.updates += 1;
        }
        Ok(changed)
    }

    fn get<T: Default>(&self, data: GhosttyRenderStateData) -> Result<T, Error> {
        let mut out = T::default();
        // SAFETY: callers pass the documented output type for `data`.
        check(unsafe { ghostty_render_state_get(self.raw, data, &mut out as *mut T as *mut c_void) })?;
        Ok(out)
    }

    fn read_row(&mut self, cols: u16, row: &mut Row) -> Result<(), Error> {
        let mut selection = sized::<GhosttyRenderStateRowSelection>();
        // SAFETY: the row iterator is positioned on a row; outputs match.
        let sel = unsafe {
            ghostty_render_state_row_get(self.rows, GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION, &mut selection as *mut _ as *mut c_void)
        };
        row.selection = (sel == GHOSTTY_SUCCESS).then_some((selection.start_x, selection.end_x));
        let mut raw: GhosttyRow = 0;
        // SAFETY: the row iterator is positioned on a row; raw is a local.
        let ok = unsafe { ghostty_render_state_row_get(self.rows, GHOSTTY_RENDER_STATE_ROW_DATA_RAW, &mut raw as *mut _ as *mut c_void) };
        row.wrapped = ok == GHOSTTY_SUCCESS && row_wraps(raw);
        // SAFETY: fills our preallocated cells handle from the row.
        check(unsafe { ghostty_render_state_row_get(self.rows, GHOSTTY_RENDER_STATE_ROW_DATA_CELLS, &mut self.cells as *mut _ as *mut c_void) })?;
        row.cells.resize_with(cols as usize, Cell::default);
        let mut x = 0usize;
        // SAFETY: the cells handle was just filled.
        while x < cols as usize && unsafe { ghostty_render_state_row_cells_next(self.cells) } {
            let cell = &mut row.cells[x];
            self.read_cell(cell);
            x += 1;
        }
        for cell in &mut row.cells[x..] {
            *cell = Cell::default();
        }
        Ok(())
    }

    fn cell_get<T: Default>(&self, data: GhosttyRenderStateRowCellsData) -> Option<T> {
        let mut out = T::default();
        // SAFETY: callers pass the documented output type for `data`.
        (unsafe { ghostty_render_state_row_cells_get(self.cells, data, &mut out as *mut T as *mut c_void) } == GHOSTTY_SUCCESS).then_some(out)
    }

    fn read_cell(&mut self, cell: &mut Cell) {
        let raw: GhosttyCell = self.cell_get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW).unwrap_or(0);
        let raw_get = |data: GhosttyCellData, out: *mut c_void| {
            // SAFETY: out points at the documented output type for `data`.
            unsafe { ghostty_cell_get(raw, data, out) == GHOSTTY_SUCCESS }
        };
        let mut wide: GhosttyCellWide = GHOSTTY_CELL_WIDE_NARROW;
        raw_get(GHOSTTY_CELL_DATA_WIDE, &mut wide as *mut _ as *mut c_void);
        cell.wide = match wide {
            GHOSTTY_CELL_WIDE_WIDE => Wide::Wide,
            GHOSTTY_CELL_WIDE_SPACER_TAIL => Wide::SpacerTail,
            GHOSTTY_CELL_WIDE_SPACER_HEAD => Wide::SpacerHead,
            _ => Wide::Narrow,
        };
        let mut link = false;
        raw_get(GHOSTTY_CELL_DATA_HAS_HYPERLINK, &mut link as *mut bool as *mut c_void);
        cell.hyperlink = link;

        let len: u32 = self.cell_get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_LEN).unwrap_or(0);
        cell.glyph = match len {
            0 => Glyph::Empty,
            _ => {
                if self.scratch.len() < len as usize {
                    self.scratch.resize(len as usize, 0);
                }
                let mut buf = GhosttyCodepointBuffer { ptr: self.scratch.as_mut_ptr(), cap: self.scratch.len(), len: 0 };
                // SAFETY: buf points at scratch with cap entries.
                let ok = unsafe {
                    ghostty_render_state_row_cells_get(self.cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_BUF, &mut buf as *mut _ as *mut c_void)
                };
                let n = if ok == GHOSTTY_SUCCESS { buf.len.min(self.scratch.len()) } else { 0 };
                let mut chars = self.scratch[..n].iter().map(|&c| char::from_u32(c).unwrap_or('\u{fffd}'));
                match (n, chars.next()) {
                    (1, Some(c)) => Glyph::Char(c),
                    (_, Some(c)) => {
                        let mut s = String::new();
                        s.push(c);
                        s.extend(chars);
                        Glyph::Cluster(s.into())
                    }
                    _ => Glyph::Empty,
                }
            }
        };

        let styled: bool = self.cell_get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING).unwrap_or(false);
        let mut tag: GhosttyCellContentTag = GHOSTTY_CELL_CONTENT_CODEPOINT;
        raw_get(GHOSTTY_CELL_DATA_CONTENT_TAG, &mut tag as *mut _ as *mut c_void);
        let bg_only = tag == GHOSTTY_CELL_CONTENT_BG_COLOR_PALETTE || tag == GHOSTTY_CELL_CONTENT_BG_COLOR_RGB;
        if styled {
            let style: GhosttyStyle = self.cell_get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE).unwrap_or_default();
            cell.flags = style.flags & 0xff;
            cell.underline = match (style.flags as u32 & GHOSTTY_STYLE_UNDERLINE_MASK) >> GHOSTTY_STYLE_UNDERLINE_SHIFT {
                GHOSTTY_SGR_UNDERLINE_NONE => Underline::None,
                GHOSTTY_SGR_UNDERLINE_DOUBLE => Underline::Double,
                GHOSTTY_SGR_UNDERLINE_CURLY => Underline::Curly,
                GHOSTTY_SGR_UNDERLINE_DOTTED => Underline::Dotted,
                GHOSTTY_SGR_UNDERLINE_DASHED => Underline::Dashed,
                _ => Underline::Single,
            };
        } else {
            cell.flags = 0;
            cell.underline = Underline::None;
        }
        cell.fg = if styled { self.cell_get::<GhosttyColorRgb>(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR).map(Into::into) } else { None };
        cell.bg = if styled || bg_only {
            self.cell_get::<GhosttyColorRgb>(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR).map(Into::into)
        } else {
            None
        };
    }
}

impl Drop for RenderState {
    fn drop(&mut self) {
        // SAFETY: each handle came from its _new and is freed once
        // (the free functions accept NULL).
        unsafe {
            ghostty_render_state_row_cells_free(self.cells);
            ghostty_render_state_row_iterator_free(self.rows);
            ghostty_render_state_free(self.raw);
        }
    }
}

/// A step of a command, as the shell reports it through OSC 133.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// The shell starts drawing a prompt (`133;A`). `continuation`: an
    /// extra line of a multi-line command; `right`: a right-side prompt.
    PromptStart { continuation: bool, right: bool },
    /// The prompt is drawn; what follows is typed input (`133;B`).
    InputStart,
    /// The command runs; what follows is its output (`133;C`).
    OutputStart,
    /// The command finished (`133;D`).
    CommandEnd,
}

/// One OSC 133 report.
#[derive(Debug)]
pub struct PromptEvent {
    pub kind: PromptKind,
    /// The command line, for [`PromptKind::OutputStart`], when the shell
    /// sent it (`133;C;cmdline=..` or `cmdline_url=..`).
    pub command: String,
    /// The exit status, for [`PromptKind::CommandEnd`], when sent.
    pub exit_code: Option<i32>,
    /// Where the cursor was when the shell reported it.
    pub mark: Option<Mark>,
}

/// A cell position that moves with the terminal's contents: it follows its
/// cell through scrolling, history pruning and reflow, and has no value
/// once its cell is gone.
pub struct Mark(GhosttyTrackedGridRef);

impl Mark {
    fn at_cursor(terminal: GhosttyTerminal) -> Option<Mark> {
        let get = |data: GhosttyTerminalData| {
            let mut v: u16 = 0;
            // SAFETY: the cursor data are uint16_t.
            (unsafe { ghostty_terminal_get(terminal, data, &mut v as *mut u16 as *mut c_void) } == GHOSTTY_SUCCESS).then_some(v)
        };
        let (x, y) = (get(GHOSTTY_TERMINAL_DATA_CURSOR_X)?, get(GHOSTTY_TERMINAL_DATA_CURSOR_Y)?);
        let mut point = GhosttyPoint { tag: GHOSTTY_POINT_TAG_ACTIVE, ..Default::default() };
        point.value.coordinate = GhosttyPointCoordinate { x, y: y as u32 };
        let mut out: GhosttyTrackedGridRef = ptr::null_mut();
        // SAFETY: terminal is live; out is a local.
        let ok = unsafe { ghostty_terminal_grid_ref_track(terminal, point, &mut out) } == GHOSTTY_SUCCESS;
        (ok && !out.is_null()).then_some(Mark(out))
    }

    /// `(column, row)` on the screen, history included; `None` once the
    /// cell is gone (pruned from history, cleared).
    pub fn screen_point(&self) -> Option<(u16, usize)> {
        let mut p = GhosttyPointCoordinate::default();
        // SAFETY: self.0 is a live tracked ref (it may report no value).
        (unsafe { ghostty_tracked_grid_ref_point(self.0, GHOSTTY_POINT_TAG_SCREEN, &mut p) } == GHOSTTY_SUCCESS).then_some((p.x, p.y as usize))
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        // SAFETY: created by ghostty_terminal_grid_ref_track, freed once;
        // valid even after its terminal is freed.
        unsafe { ghostty_tracked_grid_ref_free(self.0) };
    }
}

impl std::fmt::Debug for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mark({:?})", self.screen_point())
    }
}

fn row_wraps(raw: GhosttyRow) -> bool {
    let mut wrap = false;
    // SAFETY: WRAP's output is a bool.
    unsafe { ghostty_row_get(raw, GHOSTTY_ROW_DATA_WRAP, &mut wrap as *mut bool as *mut c_void) == GHOSTTY_SUCCESS && wrap }
}

fn style_color(c: &GhosttyStyleColor, palette: &[Rgb; 256]) -> Option<Rgb> {
    // SAFETY: the tag says which union field is valid.
    match c.tag as u32 {
        GHOSTTY_STYLE_COLOR_PALETTE => Some(palette[unsafe { c.value.palette } as usize]),
        GHOSTTY_STYLE_COLOR_RGB => Some(unsafe { c.value.rgb }.into()),
        _ => None,
    }
}

/// One cell through a grid ref: the same fields a [`RenderState`] gives,
/// colors resolved against `palette` (`None`: the default color).
fn read_ref_cell(r: &GhosttyGridRef, palette: &[Rgb; 256], scratch: &mut [u32; 16], cell: &mut Cell) {
    let mut raw: GhosttyCell = 0;
    // SAFETY: r is a fresh grid ref; raw is a local.
    unsafe { ghostty_grid_ref_cell(r, &mut raw) };
    let raw_get = |data: GhosttyCellData, out: *mut c_void| {
        // SAFETY: out points at the documented output type for `data`.
        unsafe { ghostty_cell_get(raw, data, out) == GHOSTTY_SUCCESS }
    };
    let mut wide: GhosttyCellWide = GHOSTTY_CELL_WIDE_NARROW;
    raw_get(GHOSTTY_CELL_DATA_WIDE, &mut wide as *mut _ as *mut c_void);
    cell.wide = match wide {
        GHOSTTY_CELL_WIDE_WIDE => Wide::Wide,
        GHOSTTY_CELL_WIDE_SPACER_TAIL => Wide::SpacerTail,
        GHOSTTY_CELL_WIDE_SPACER_HEAD => Wide::SpacerHead,
        _ => Wide::Narrow,
    };
    let mut link = false;
    raw_get(GHOSTTY_CELL_DATA_HAS_HYPERLINK, &mut link as *mut bool as *mut c_void);
    cell.hyperlink = link;
    let mut written = 0usize;
    // SAFETY: scratch has 16 entries; written receives the count.
    let ok = unsafe { ghostty_grid_ref_graphemes(r, scratch.as_mut_ptr(), scratch.len(), &mut written) } == GHOSTTY_SUCCESS;
    let n = if ok { written.min(scratch.len()) } else { 0 };
    let mut chars = scratch[..n].iter().filter(|&&c| c != 0).map(|&c| char::from_u32(c).unwrap_or('\u{fffd}'));
    cell.glyph = match (n, chars.next()) {
        (1, Some(c)) => Glyph::Char(c),
        (_, Some(c)) => {
            let mut s = String::new();
            s.push(c);
            s.extend(chars);
            if s.chars().count() == 1 { Glyph::Char(c) } else { Glyph::Cluster(s.into()) }
        }
        _ => Glyph::Empty,
    };
    let mut tag: GhosttyCellContentTag = GHOSTTY_CELL_CONTENT_CODEPOINT;
    raw_get(GHOSTTY_CELL_DATA_CONTENT_TAG, &mut tag as *mut _ as *mut c_void);
    let mut styled = false;
    raw_get(GHOSTTY_CELL_DATA_HAS_STYLING, &mut styled as *mut bool as *mut c_void);
    let mut style = GhosttyStyle::default();
    // SAFETY: style is a sized struct the call fills.
    if styled {
        style = sized::<GhosttyStyle>();
        styled = unsafe { ghostty_grid_ref_style(r, &mut style) } == GHOSTTY_SUCCESS;
    }
    if styled {
        cell.flags = style.flags & 0xff;
        cell.underline = match (style.flags as u32 & GHOSTTY_STYLE_UNDERLINE_MASK) >> GHOSTTY_STYLE_UNDERLINE_SHIFT {
            GHOSTTY_SGR_UNDERLINE_NONE => Underline::None,
            GHOSTTY_SGR_UNDERLINE_DOUBLE => Underline::Double,
            GHOSTTY_SGR_UNDERLINE_CURLY => Underline::Curly,
            GHOSTTY_SGR_UNDERLINE_DOTTED => Underline::Dotted,
            GHOSTTY_SGR_UNDERLINE_DASHED => Underline::Dashed,
            _ => Underline::Single,
        };
        cell.fg = style_color(&style.fg_color, palette);
        cell.bg = style_color(&style.bg_color, palette);
    } else {
        cell.flags = 0;
        cell.underline = Underline::None;
        cell.fg = None;
        cell.bg = None;
    }
    match tag {
        GHOSTTY_CELL_CONTENT_BG_COLOR_PALETTE => {
            let mut i: GhosttyColorPaletteIndex = 0;
            if raw_get(GHOSTTY_CELL_DATA_COLOR_PALETTE, &mut i as *mut _ as *mut c_void) {
                cell.bg = Some(palette[i as usize]);
            }
        }
        GHOSTTY_CELL_CONTENT_BG_COLOR_RGB => {
            let mut c = GhosttyColorRgb::default();
            if raw_get(GHOSTTY_CELL_DATA_COLOR_RGB, &mut c as *mut _ as *mut c_void) {
                cell.bg = Some(c.into());
            }
        }
        _ => {}
    }
}
