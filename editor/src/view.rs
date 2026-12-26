//! The editor as Secant elements: [`editor`] for an editable view of an
//! [`EditorHandle`], [`code_block`] for read-only highlighted code.
//!
//! Only the visible rows (plus a few rows of overscan) become elements, so
//! the cost of a frame depends on the viewport, not on the document. Code
//! is set in the system monospaced face on its exact grid, one rich text
//! element per line chunk (highlights are spans, not elements).
//!
//! The editor owns its scroll position. Its viewport (rows and columns)
//! is set by the host with [`EditorHandle::fit`], or, with
//! [`EditorStyle::fill`], from the space layout gives it. Pointer presses,
//! drags, wheel and trackpad scrolls, typed text and input-method
//! compositions reach it through its element; [`EditorHandle::pointer_down`]
//! and friends remain for hosts that forward input themselves.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use secant::a11y::TextCells;
use secant::prelude::*;
use secant::text::{Font, Span, mono_advance, shape_line_in};
use secant::theme::Theme;

use crate::buffer::Bias;
use crate::diff::{Diff, GutterMark};
use crate::display::{BlockStyle, CellKind, DisplayPoint, DisplayRow, RowKind, tab};
use crate::edge::EdgeDrag;
use crate::editor::{ClickModifiers, Editor, Viewport};
use crate::keymap;
use crate::selection::Sel;
use crate::syntax::{Highlight, Language};
use crate::theme::{SyntaxInk, Wash, ink_for};

/// A shared model every editor view reads: bumping it rebuilds all of them.
/// One editor changing does not need it; [`EditorHandle::notify`] rebuilds
/// only the views of that editor.
#[derive(Clone, Default)]
pub struct EditorRevision(pub u64);

/// How an editor view looks.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorStyle {
    pub font_size: f32,
    pub line_height: f32,
    /// Line numbers, fold toggles and diff marks.
    pub gutter: bool,
    /// Rows built above and below the visible ones.
    pub overscan: u32,
    pub surface: Tok,
    pub padding: f32,
    pub current_line: bool,
    pub indent_guides: bool,
    /// Draw carets even when the editor does not have focus.
    pub carets_unfocused: bool,
    /// Fill the space layout gives the editor and fit the viewport to it
    /// (instead of sizing the element from the viewport the host set).
    pub fill: bool,
}

impl Default for EditorStyle {
    fn default() -> Self {
        EditorStyle {
            font_size: 13.0,
            line_height: 20.0,
            gutter: true,
            overscan: 4,
            surface: Tok::Surface,
            padding: 8.0,
            current_line: true,
            indent_guides: true,
            carets_unfocused: false,
            fill: false,
        }
    }
}

/// Where things landed in the last build, for pointer hit testing.
#[derive(Clone, Debug, Default)]
struct Placed {
    text_x: f32,
    pad_y: f32,
    line_height: f32,
    height: f32,
    scroll_top: f32,
    char_w: f32,
    /// Column edges (`xs[c]` is the left of column `c`) per built row.
    rows: Vec<(u32, Vec<f32>)>,
}

thread_local! {
    static NEXT_EDITOR: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

struct Inner {
    /// Names this editor's view scope, so editors side by side keep their
    /// own state.
    id: u64,
    /// The primary button went down on the view and has not come up.
    pressed: bool,
    edge: EdgeDrag,
    editor: Editor,
    diff_base: Option<String>,
    diff: Option<(u64, Diff)>,
    placed: Placed,
    /// The state each view of this editor reads, touched to rebuild them.
    revisions: Vec<State<()>>,
    key_hook: Option<KeyHook>,
    text_hook: Option<TextHook>,
}

type KeyHook = Rc<dyn Fn(&mut Act, KeyPress) -> Handled>;
type TextHook = Rc<dyn Fn(&mut Act, &str) -> Handled>;

/// An [`Editor`] shared between a view, its handlers and the host. Clones
/// share the same editor.
#[derive(Clone)]
pub struct EditorHandle(Rc<RefCell<Inner>>);

impl Default for EditorHandle {
    fn default() -> Self {
        EditorHandle::new(Editor::new(""))
    }
}

impl EditorHandle {
    pub fn new(editor: Editor) -> EditorHandle {
        EditorHandle(Rc::new(RefCell::new(Inner {
            id: NEXT_EDITOR.with(|n| {
                let id = n.get();
                n.set(id + 1);
                id
            }),
            pressed: false,
            edge: EdgeDrag::default(),
            editor,
            diff_base: None,
            diff: None,
            placed: Placed::default(),
            revisions: Vec::new(),
            key_hook: None,
            text_hook: None,
        })))
    }

    /// Give the host the first look at key presses in this editor's
    /// views: presses `hook` answers `Handled::Yes` for never reach the
    /// editor's own bindings. The hook may update this editor.
    pub fn set_key_hook(&self, hook: Option<impl Fn(&mut Act, KeyPress) -> Handled + 'static>) {
        self.0.borrow_mut().key_hook = hook.map(|h| Rc::new(h) as KeyHook);
    }

    /// [`set_key_hook`](Self::set_key_hook) for committed text.
    pub fn set_text_hook(&self, hook: Option<impl Fn(&mut Act, &str) -> Handled + 'static>) {
        self.0.borrow_mut().text_hook = hook.map(|h| Rc::new(h) as TextHook);
    }

    /// Read the editor.
    pub fn with<R>(&self, f: impl FnOnce(&Editor) -> R) -> R {
        f(&self.0.borrow().editor)
    }

    /// Change the editor. Views showing it rebuild after [`EditorHandle::notify`]
    /// (handlers built by [`editor`] notify on their own).
    pub fn update<R>(&self, f: impl FnOnce(&mut Editor) -> R) -> R {
        f(&mut self.0.borrow_mut().editor)
    }

    /// Rebuild this editor's views after changing it from the host. Other
    /// editors' views are not rebuilt.
    pub fn notify(&self, ui: &mut Ui) {
        for revision in self.revisions() {
            revision.touch(ui);
        }
    }

    /// Rebuild this editor's views after changing it from a handler.
    pub fn notify_act(&self, act: &mut Act) {
        for revision in self.revisions() {
            revision.touch(act);
        }
    }

    fn revisions(&self) -> Vec<State<()>> {
        self.0.borrow().revisions.clone()
    }

    /// A view of this editor reads `revision`: notifying touches it.
    fn watch(&self, revision: State<()>) {
        let mut inner = self.0.borrow_mut();
        if !inner.revisions.contains(&revision) {
            inner.revisions.push(revision);
        }
    }

    /// Compare against `base` and show added, changed and deleted lines in
    /// the gutter. `None` turns the marks off.
    pub fn set_diff_base(&self, base: Option<String>) {
        let mut inner = self.0.borrow_mut();
        inner.diff_base = base;
        inner.diff = None;
    }

    /// The display point under element-local pixel `(x, y)`, from the last
    /// build. Points left of the text land in column 0.
    pub fn hit(&self, x: f32, y: f32) -> DisplayPoint {
        let inner = self.0.borrow();
        let p = &inner.placed;
        let lh = p.line_height.max(1.0);
        let row_f = ((y - p.pad_y) / lh + p.scroll_top).max(0.0);
        let row = row_f.floor() as u32;
        let x = x - p.text_x;
        let col = match p.rows.iter().find(|(r, _)| *r == row) {
            Some((_, xs)) => nearest_edge(xs, x),
            None => (x / p.char_w.max(1.0)).round().max(0.0) as u32,
        };
        DisplayPoint::new(row, col)
    }

    /// A pointer press at element-local pixels; `clicks` counts a double or
    /// triple click.
    pub fn pointer_down(&self, x: f32, y: f32, clicks: u32, mods: ClickModifiers) {
        let at = self.hit(x, y);
        self.update(|e| e.click(at, clicks, mods));
    }

    /// The pointer moved with the button held.
    pub fn pointer_drag(&self, x: f32, y: f32) {
        let inside = {
            let mut inner = self.0.borrow_mut();
            let height = inner.placed.height;
            inner.edge.moved(x, y, height)
        };
        let at = self.hit(inside.0, inside.1);
        self.update(|e| e.drag_to(at));
    }

    pub fn pointer_up(&self) {
        self.0.borrow_mut().edge = EdgeDrag::default();
        self.update(|e| e.release());
    }

    /// While a drag is held past the view's edge: scroll on, and take the
    /// selection with it.
    fn edge_scroll(&self, now: f64) {
        let step = {
            let mut inner = self.0.borrow_mut();
            let height = inner.placed.height;
            inner.edge.step(now, height)
        };
        let Some((dy, (x, y))) = step else { return };
        self.scroll_pixels(-dy);
        self.pointer_drag(x, y);
    }

    /// Scroll by pixels (positive moves the content down, toward the
    /// start, as macOS reports it).
    pub fn scroll_pixels(&self, dy: f32) {
        let lh = self.0.borrow().placed.line_height.max(1.0);
        self.update(|e| e.scroll_by(-dy / lh));
    }

    /// The viewport that fits `width` by `height` pixels with this style.
    pub fn fit(&self, style: &EditorStyle, width: f32, height: f32) {
        let gutter = if style.gutter { self.with(|e| gutter_width(style, e.buffer().line_count())) } else { 0.0 };
        let char_w = advance('0', style.font_size);
        let rows = ((height - 2.0 * style.padding) / style.line_height).floor().max(1.0) as u32;
        let cols = ((width - gutter - 2.0 * style.padding) / char_w).floor().max(1.0) as u32;
        self.update(|e| e.set_viewport(Viewport { rows, cols }));
    }
}

fn nearest_edge(xs: &[f32], x: f32) -> u32 {
    let i = xs.partition_point(|&e| e < x);
    if i == 0 {
        return 0;
    }
    if i >= xs.len() {
        return xs.len().saturating_sub(1) as u32;
    }
    if x - xs[i - 1] <= xs[i] - x { (i - 1) as u32 } else { i as u32 }
}

thread_local! {
    static ADVANCES: RefCell<HashMap<(char, u32), f32>> = RefCell::new(HashMap::new());
}

/// The advance of one character in the monospaced face at `size`, cached:
/// the grid's cell for printable ASCII.
fn advance(c: char, size: f32) -> f32 {
    if (' '..='~').contains(&c)
        && let Some(cell) = mono_advance(size, 400.0)
    {
        return cell;
    }
    let key = (c, size.to_bits());
    if let Some(w) = ADVANCES.with(|a| a.borrow().get(&key).copied()) {
        return w;
    }
    let mut buf = [0u8; 4];
    let w = shape_line_in(c.encode_utf8(&mut buf), Font::Mono, size, 400.0).width;
    ADVANCES.with(|a| a.borrow_mut().insert(key, w));
    w
}

fn gutter_width(style: &EditorStyle, lines: usize) -> f32 {
    let digits = lines.max(1).ilog10() + 1;
    let digit = advance('0', style.font_size);
    // number, a gap, the fold toggle, the diff mark.
    (digits.max(2) as f32) * digit + 2.0 * digit + style.font_size + 6.0
}

/// The x of every column edge of a row (relative to the text origin).
fn column_edges(row: &DisplayRow, size: f32, tab_size: u32) -> Vec<f32> {
    let space = advance(' ', size);
    let mut xs = Vec::with_capacity(row.width as usize + 1);
    xs.push(0.0);
    let mut x = 0.0;
    for chunk in &row.chunks {
        let start = xs.len();
        match chunk.kind {
            CellKind::Tab => {
                for _ in 0..chunk.cols {
                    x += space;
                    xs.push(x);
                }
            }
            _ => {
                let mut col = chunk.col;
                for c in chunk.text.chars() {
                    let w = if chunk.kind == CellKind::Text { tab::width(c, col, tab_size) } else { c_width(c) };
                    let adv = advance(c, size);
                    if w == 0 {
                        // Combining marks draw over the previous column.
                        continue;
                    }
                    for k in 1..=w {
                        xs.push(x + adv * k as f32 / w as f32);
                    }
                    x += adv;
                    col += w;
                }
            }
        }
        // Keep the edges consistent with the chunk's column count.
        let want = start + chunk.cols as usize;
        while xs.len() < want {
            x += space;
            xs.push(x);
        }
        xs.truncate(want.max(1));
    }
    xs
}

fn c_width(c: char) -> u32 {
    use unicode_width::UnicodeWidthChar;
    c.width().unwrap_or(1) as u32
}

fn edge(xs: &[f32], col: u32, char_w: f32) -> f32 {
    match xs.get(col as usize) {
        Some(&x) => x,
        None => xs.last().copied().unwrap_or(0.0) + (col as usize + 1 - xs.len().max(1)) as f32 * char_w,
    }
}

fn quad(x: f32, y: f32, w: f32, h: f32, paint: Paint) -> El {
    el().size(w.max(0.0), h.max(0.0)).fill(paint).offset(x, y)
}

fn leading_indent(text: &str, tab_size: u32) -> Option<u32> {
    let mut cols = 0;
    for c in text.chars() {
        match c {
            ' ' => cols += 1,
            '\t' => cols += tab_size - cols % tab_size,
            '\n' | '\r' => return None,
            _ => return Some(cols),
        }
    }
    None
}

struct Frame<'a> {
    style: &'a EditorStyle,
    char_w: f32,
    text_dy: f32,
    washes: [Paint; 10],
}

const WASHES: [Wash; 10] = [
    Wash::Selection,
    Wash::InactiveSelection,
    Wash::CurrentLine,
    Wash::Match,
    Wash::CurrentMatch,
    Wash::BracketMatch,
    Wash::Inserted,
    Wash::Deleted,
    Wash::IndentGuide,
    Wash::ActiveIndentGuide,
];

impl Frame<'_> {
    fn wash(&self, wash: Wash) -> Paint {
        self.washes[wash as usize]
    }

    fn run(&self, text: &str, x: f32, y: f32, ink: SyntaxInk, weight: f32) -> El {
        let mut t = secant::text(text)
            .font(Font::Mono)
            .font_size(self.style.font_size)
            .ink(ink)
            .offset(x, y + self.text_dy);
        if weight != 400.0 {
            t = t.weight(weight);
        }
        t
    }
}

/// The text runs of one row: chunks split at highlight changes.
fn row_runs(f: &Frame, editor: &Editor, row: &DisplayRow, xs: &[f32], ox: f32, y: f32, out: &mut Vec<El>) {
    let snapshot = editor.buffer().snapshot();
    for chunk in &row.chunks {
        let x0 = ox + edge(xs, chunk.col, f.char_w);
        match chunk.kind {
            CellKind::Tab => {}
            CellKind::Control => out.push(f.run(&chunk.text, x0, y, SyntaxInk::Ghost, 400.0)),
            CellKind::Inlay(id) if editor.composing().is_some_and(|c| c.id == id) => {
                let line = Span::new(0..chunk.text.len()).underline(Ink::Primary);
                out.push(rich_text(chunk.text.as_str(), vec![line]).font(Font::Mono).font_size(f.style.font_size).ink(SyntaxInk::Plain).offset(x0, y + f.text_dy));
            }
            CellKind::Inlay(_) => out.push(f.run(&chunk.text, x0, y, SyntaxInk::Ghost, 400.0)),
            CellKind::Fold(_) => {
                let x1 = ox + edge(xs, chunk.col + chunk.cols, f.char_w);
                let h = f.style.line_height - 6.0;
                out.push(quad(x0 - 1.0, y + 3.0, x1 - x0 + 2.0, h, f.wash(Wash::InactiveSelection)).radius(3.0));
                out.push(f.run(&chunk.text, x0, y, SyntaxInk::Ghost, 400.0));
            }
            CellKind::Text => {
                // Spans are in bytes from the line start; the chunk may be
                // on a later line inside a fold. One rich text per chunk:
                // highlights are its spans.
                let chunk_line = snapshot.line_of(chunk.range.start);
                let base = snapshot.line_start(chunk_line);
                let highlights = editor.highlighter().spans(chunk_line);
                let start = chunk.range.start - base;
                let end = start + chunk.text.len();
                let mut spans = Vec::new();
                for h in highlights.iter() {
                    let (s, e) = ((h.start as usize).max(start), (h.end as usize).min(end));
                    if s < e && h.highlight != Highlight::Plain {
                        let ink = ink_for(h.highlight);
                        spans.push(Span::new(s - start..e - start).ink(ink));
                    }
                }
                if !chunk.text.trim().is_empty() {
                    out.push(
                        rich_text(chunk.text.as_str(), spans)
                            .font(Font::Mono)
                            .font_size(f.style.font_size)
                            .ink(SyntaxInk::Plain)
                            .offset(x0, y + f.text_dy),
                    );
                }
            }
        }
    }
}

fn block_ink(style: BlockStyle) -> (SyntaxInk, Option<Wash>) {
    match style {
        BlockStyle::Note => (SyntaxInk::Comment, None),
        BlockStyle::Error => (SyntaxInk::Error, Some(Wash::Deleted)),
        BlockStyle::Warning => (SyntaxInk::Warning, Some(Wash::Match)),
        BlockStyle::Deleted => (SyntaxInk::Deleted, Some(Wash::Deleted)),
    }
}

/// Whether `line` opens an indented block, and the last line of it.
fn foldable(editor: &Editor, line: usize) -> Option<usize> {
    let s = editor.buffer().snapshot();
    let tab = editor.tab_size();
    let own = leading_indent(&s.line(line), tab)?;
    let mut last = None;
    let mut l = line + 1;
    let limit = (line + 4000).min(s.line_count());
    while l < limit {
        match leading_indent(&s.line(l), tab) {
            None => {}
            Some(i) if i > own => last = Some(l),
            Some(_) => break,
        }
        l += 1;
    }
    last
}

/// An editable code editor. The host sizes it with [`EditorHandle::fit`]
/// (or `Editor::set_viewport`), or sets [`EditorStyle::fill`] to have it
/// fill its space. Keys, typed text, compositions, pointer presses and
/// drags, and scrolls arrive through its element.
pub fn editor(cx: &mut Cx, handle: &EditorHandle) -> El {
    editor_with(cx, handle, &EditorStyle::default())
}

/// [`editor`] with a style.
///
/// The view is memoized: it builds again when this editor is notified, when
/// `handle` or `style` change, or when its focus, size or the theme do, and
/// not when the rest of the tree rebuilds.
pub fn editor_with(cx: &mut Cx, handle: &EditorHandle, style: &EditorStyle) -> El {
    let id = handle.0.borrow().id;
    let props = (Rc::as_ptr(&handle.0) as usize, style.clone());
    cx.memo(format!("editor-{id}"), props, |cx, (_, style)| editor_view(cx, handle, style))
}

fn click_mods(m: Modifiers) -> ClickModifiers {
    ClickModifiers { shift: m.shift, alt: m.alt, cmd: m.cmd }
}

/// A key press for the editor, as its view handles one: the host's key
/// hook first, then the editor's bindings.
fn editor_key(handle: &EditorHandle, act: &mut Act, press: KeyPress) -> Handled {
    let hook = handle.0.borrow().key_hook.clone();
    if let Some(hook) = hook
        && hook(act, press).yes()
    {
        return Handled::Yes;
    }
    let Some(command) = keymap::command_for(press) else { return Handled::No };
    handle.update(|e| {
        e.run_with(command, act.clipboard());
        e.autoscroll();
    });
    handle.notify_act(act);
    Handled::Yes
}

/// Typed text for the editor, as its view handles it: the host's text hook
/// first, then inserted. A composition is shown at the caret until the
/// input method commits it.
fn editor_text(handle: &EditorHandle, act: &mut Act, input: TextInput) -> Handled {
    let text = match input {
        TextInput::Commit(text) => text,
        TextInput::Compose { text, selection } => {
            handle.update(|e| {
                e.compose(&text, selection.map(|(_, caret)| caret));
                e.autoscroll();
            });
            handle.notify_act(act);
            return Handled::Yes;
        }
    };
    if handle.with(|e| e.composing().is_some()) {
        handle.update(|e| e.compose("", None));
        handle.notify_act(act);
    }
    if !text.is_empty() {
        let hook = handle.0.borrow().text_hook.clone();
        if let Some(hook) = hook
            && hook(act, &text).yes()
        {
            return Handled::Yes;
        }
        handle.update(|e| {
            e.run(crate::editor::Command::Insert(text));
            e.autoscroll();
        });
        handle.notify_act(act);
    }
    Handled::Yes
}

fn editor_view(cx: &mut Cx, handle: &EditorHandle, style: &EditorStyle) -> El {
    let _ = cx.read::<EditorRevision>();
    let revision = cx.state("revision", || ());
    revision.get(cx);
    handle.watch(revision);
    if style.fill
        && let Some((w, h)) = cx.size()
    {
        handle.fit(style, w, h);
    }
    if handle.0.borrow().edge.held() {
        handle.edge_scroll(cx.now());
        cx.request_frame();
    }
    let focused = cx.focused() && cx.window_active();
    let theme = cx.theme().clone();
    let mut el = build(&theme, handle, style, focused || style.carets_unfocused, true);
    if style.fill {
        el = el.fill_width().fill_height();
    }
    let (down, moved, up, wheel) = (handle.clone(), handle.clone(), handle.clone(), handle.clone());
    let line = style.line_height;
    let el = el
        .capture()
        .on_pointer_down(move |act, p| {
            if p.button == Button::Primary {
                down.0.borrow_mut().pressed = true;
                down.pointer_down(p.local.0, p.local.1, p.clicks as u32, click_mods(p.modifiers));
                down.notify_act(act);
            }
        })
        .on_pointer_move(move |act, p| {
            if moved.0.borrow().pressed {
                moved.pointer_drag(p.local.0, p.local.1);
                moved.notify_act(act);
            }
        })
        .on_release(move |act, _| {
            let was = std::mem::take(&mut up.0.borrow_mut().pressed);
            if was {
                up.pointer_up();
                up.notify_act(act);
            }
        })
        .on_scroll(move |act, delta| {
            wheel.scroll_pixels(delta.pixels_y(line));
            wheel.notify_act(act);
            Handled::Yes
        });
    let el = el.label("Editor").role(Role::TextField).cursor(Cursor::Text);
    let (keys, typed) = (handle.clone(), handle.clone());
    el.focusable().on_text(move |act, input| editor_text(&typed, act, input)).on_key(move |act, press| editor_key(&keys, act, press))
}

/// Read-only highlighted code: every line, no gutter, on a sunken well.
/// Text that grows by appending (a streamed reply) is appended, not
/// re-highlighted. Its cache lives in the caller's scope: give each of
/// several code blocks under one parent its own `cx.scope(..)`.
pub fn code_block(cx: &mut Cx, text: &str, language: Language) -> El {
    let cache = cx.state("code_block", CodeCache::default);
    let cached = cache.get(cx);
    let handle = {
        let mut slot = cached.0.borrow_mut();
        match slot.as_mut() {
            Some((old, lang, handle)) if *lang == language && text.starts_with(old.as_str()) => {
                if text.len() > old.len() {
                    handle.update(|e| e.append(&text[old.len()..]));
                    *old = text.to_string();
                }
                handle.clone()
            }
            _ => {
                let mut editor = Editor::new(text).with_language(language);
                editor.set_read_only(true);
                let handle = EditorHandle::new(editor);
                *slot = Some((text.to_string(), language, handle.clone()));
                handle
            }
        }
    };
    let rows = handle.with(|e| e.display().row_count());
    let cols = handle.with(|e| (0..e.buffer().line_count()).map(|l| e.buffer().line_len(l)).max().unwrap_or(0));
    handle.update(|e| e.set_viewport(Viewport { rows: rows.max(1), cols: (cols as u32).max(1) }));
    let style = EditorStyle {
        gutter: false,
        current_line: false,
        indent_guides: false,
        surface: Tok::Sunken,
        padding: 12.0,
        overscan: 0,
        ..EditorStyle::default()
    };
    let theme = cx.theme().clone();
    build(&theme, &handle, &style, false, false).radius(8.0)
}

#[derive(Clone, Default)]
struct CodeCache(Rc<RefCell<Option<(String, Language, EditorHandle)>>>);

fn build(theme: &Theme, handle: &EditorHandle, style: &EditorStyle, carets: bool, interactive: bool) -> El {
    let mut inner = handle.0.borrow_mut();
    let inner = &mut *inner;
    // Gutter diff, recomputed only when the text changed.
    if let Some(base) = &inner.diff_base {
        let version = inner.editor.buffer().version();
        if inner.diff.as_ref().is_none_or(|(v, _)| *v != version) {
            inner.diff = Some((version, Diff::new(base, &inner.editor.text())));
        }
    }
    let editor = &mut inner.editor;
    let bg = match style.surface {
        Tok::Raised => theme.raised,
        Tok::Sunken => theme.sunken,
        _ => theme.surface,
    };
    let lh = style.line_height;
    let size = style.font_size;
    let char_w = advance('0', size);
    let text_h = size * 1.3;
    let washes = WASHES.map(|w| w.paint(theme, bg.l));
    let f = Frame { style, char_w, text_dy: ((lh - text_h) / 2.0).round(), washes };
    let viewport = editor.viewport();
    let lines = editor.buffer().line_count();
    let gutter_w = if style.gutter { gutter_width(style, lines) } else { 0.0 };
    let pad = style.padding;
    let text_x = pad + gutter_w;
    let width = text_x + viewport.cols as f32 * char_w + pad;
    let height = viewport.rows as f32 * lh + 2.0 * pad;

    let top = editor.scroll_top();
    let total = editor.display().row_count();
    let first = (top.floor() as u32).saturating_sub(style.overscan);
    let last = (top.floor() as u32 + viewport.rows + 1 + style.overscan).min(total);
    let cols = 0..u32::MAX;
    let rows = editor.display().rows(first..last, cols);
    let tab_size = editor.tab_size();
    let y_of = |row: u32| pad + (row as f32 - top) * lh;

    let edges: Vec<Vec<f32>> = rows.iter().map(|r| column_edges(r, size, tab_size)).collect();
    let row_index = |row: u32| row.checked_sub(first).map(|i| i as usize).filter(|&i| i < rows.len());

    let sels = editor.selections();
    let newest = editor.newest();
    let snapshot = editor.buffer().snapshot();
    let visible_bytes = match (rows.first(), rows.last()) {
        (Some(a), Some(b)) => a.range.start..b.range.end,
        _ => 0..0,
    };

    let mut washes: Vec<El> = Vec::new();
    let mut texts: Vec<El> = Vec::new();
    let mut marks: Vec<El> = Vec::new();
    let mut gutter: Vec<El> = Vec::new();

    let caret_line = snapshot.line_of(newest.head);
    // Current line.
    if style.current_line && newest.is_empty() {
        for r in &rows {
            if r.line == caret_line && matches!(r.kind, RowKind::Text { .. }) {
                washes.push(quad(0.0, y_of(r.row), width, lh, f.wash(Wash::CurrentLine)));
            }
        }
    }

    // Spans of a byte range across the built rows: (row index, x0, x1).
    let matches = if editor.search_query().is_some() { editor.matches_in(visible_bytes.clone()) } else { Vec::new() };
    let editor = &*editor;
    let span_rects = |range: Range<usize>, past_end: bool| -> Vec<(usize, f32, f32)> {
        let mut out = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            if !matches!(r.kind, RowKind::Text { .. }) {
                continue;
            }
            if range.end < r.range.start || range.start > r.range.end || (range.is_empty() && !past_end) {
                continue;
            }
            let xs = &edges[i];
            let c0 = if range.start <= r.range.start { 0 } else { editor.display().to_display(range.start, Bias::Right).col };
            let continues = range.end > r.range.end;
            let x1 = if continues {
                edge(xs, r.width, char_w) + if past_end { char_w * 0.5 } else { 0.0 }
            } else {
                let p = editor.display().to_display(range.end, Bias::Left);
                if p.row != r.row {
                    continue;
                }
                edge(xs, p.col, char_w)
            };
            let x0 = edge(xs, c0, char_w);
            if x1 > x0 {
                out.push((i, x0, x1));
            }
        }
        out
    };

    // Search matches.
    {
        for m in matches {
            let current = m == newest.range();
            let wash = if current { Wash::CurrentMatch } else { Wash::Match };
            for (i, x0, x1) in span_rects(m.clone(), false) {
                washes.push(quad(text_x + x0, y_of(rows[i].row) + 1.0, x1 - x0, lh - 2.0, f.wash(wash)).radius(2.0));
            }
        }
    }

    // Selections.
    for sel in &sels {
        if sel.is_empty() {
            continue;
        }
        let range = sel.range();
        if range.end < visible_bytes.start || range.start > visible_bytes.end {
            continue;
        }
        let wash = if carets || !interactive { Wash::Selection } else { Wash::InactiveSelection };
        for (i, x0, x1) in span_rects(range.clone(), true) {
            washes.push(quad(text_x + x0, y_of(rows[i].row), x1 - x0, lh, f.wash(wash)).radius(2.0));
        }
    }

    // Bracket match around the newest caret.
    if interactive
        && newest.is_empty()
        && let Some((a, b)) = editor.bracket_match(newest.head)
    {
        for o in [a, b] {
            let p = editor.display().to_display(o, Bias::Right);
            if let Some(i) = row_index(p.row) {
                let xs = &edges[i];
                let (x0, x1) = (edge(xs, p.col, char_w), edge(xs, p.col + 1, char_w));
                washes.push(
                    el().size(x1 - x0 + 2.0, lh - 4.0).border(1.0, f.wash(Wash::BracketMatch)).radius(3.0).offset(text_x + x0 - 1.0, y_of(p.row) + 2.0),
                );
            }
        }
    }

    // Indent guides: one hairline per indent level, carried through blank
    // lines from the next line that has text.
    if style.indent_guides {
        let tab = tab_size.max(1);
        let indent_unit = if tab > 4 { 4 } else { tab };
        let mut next_indent = 0;
        let mut levels = vec![0u32; rows.len()];
        for (i, r) in rows.iter().enumerate().rev() {
            if !matches!(r.kind, RowKind::Text { .. }) {
                continue;
            }
            let indent = match leading_indent(&snapshot.line(r.line), tab) {
                Some(n) => {
                    next_indent = n;
                    n
                }
                None => next_indent,
            };
            levels[i] = indent / indent_unit;
        }
        let active_level = leading_indent(&snapshot.line(caret_line), tab).map(|n| n / indent_unit).unwrap_or(0);
        let space = advance(' ', size);
        for (i, r) in rows.iter().enumerate() {
            for level in 0..levels[i] {
                if let RowKind::Text { wrap } = r.kind
                    && wrap > 0
                {
                    continue;
                }
                let x = text_x + (level * indent_unit) as f32 * space;
                let active = level + 1 == active_level && r.line != caret_line;
                let wash = if active { Wash::ActiveIndentGuide } else { Wash::IndentGuide };
                washes.push(quad(x.round(), y_of(r.row), 1.0, lh, f.wash(wash)));
            }
        }
    }

    // Text.
    for (i, r) in rows.iter().enumerate() {
        let y = y_of(r.row);
        match &r.kind {
            RowKind::Text { .. } => row_runs(&f, editor, r, &edges[i], text_x, y, &mut texts),
            RowKind::Block { text, style: block, .. } => {
                let (ink, wash) = block_ink(*block);
                if let Some(w) = wash {
                    washes.push(quad(text_x - 4.0, y, width - text_x + 4.0, lh, f.wash(w)));
                }
                texts.push(f.run(text, text_x, y, ink, 400.0));
            }
        }
    }

    // Carets. The newest one is inside what is being composed, if anything
    // is: where the input method has it.
    let caret_at = |sel: &Sel| {
        let composing = editor.composing().filter(|_| sel.id == newest.id);
        let mut p = editor.display().to_display(sel.head, if composing.is_some() { Bias::Left } else { Bias::Right });
        if let Some(composing) = composing {
            p.col += composing.text[..composing.caret].chars().map(|c| crate::display::tab::width(c, 0, tab_size)).sum::<u32>();
        }
        p
    };
    if carets {
        let caret_paint = Paint::Tok(Tok::Accent);
        for sel in &sels {
            let p = caret_at(sel);
            if let Some(i) = row_index(p.row) {
                let x = text_x + edge(&edges[i], p.col, char_w);
                marks.push(quad(x - 0.75, y_of(p.row) + 2.0, 1.5, lh - 4.0, caret_paint).radius(0.75));
            }
        }
    }

    // Gutter.
    if style.gutter {
        let diff = inner.diff.as_ref().map(|(_, d)| d);
        let digit = char_w;
        let num_right = gutter_w - style.font_size - 6.0 - digit;
        let folds = editor.display().folds().to_vec();
        for r in &rows {
            let RowKind::Text { wrap: 0 } = r.kind else { continue };
            let y = y_of(r.row);
            let number = (r.line + 1).to_string();
            let w: f32 = number.chars().map(|c| advance(c, size)).sum();
            let ink = if r.line == caret_line { SyntaxInk::Plain } else { SyntaxInk::Gutter };
            gutter.push(f.run(&number, pad + num_right - w, y, ink, 400.0));
            // Fold toggles.
            let line_end = snapshot.line_end(r.line);
            let folded = folds.iter().find(|(range, _)| range.start == line_end).map(|(range, _)| range.start);
            let toggle_x = pad + num_right + digit * 0.6;
            if interactive {
                if let Some(at) = folded {
                    let h = handle.clone();
                    gutter.push(
                        f.run("›", toggle_x, y, SyntaxInk::Gutter, 400.0)
                            .label(format!("Unfold line {}", r.line + 1))
                            .cursor(Cursor::Pointer)
                            .on_press(move |act| {
                                h.update(|e| e.unfold_at(at));
                                h.notify_act(act);
                            }),
                    );
                } else if let Some(end_line) = foldable(editor, r.line) {
                    let h = handle.clone();
                    let range = line_end..snapshot.line_end(end_line);
                    gutter.push(
                        f.run("›", toggle_x, y, SyntaxInk::Ghost, 400.0)
                            .rotate(90.0)
                            .opacity(0.55)
                            .label(format!("Fold line {}", r.line + 1))
                            .cursor(Cursor::Pointer)
                            .on_press(move |act| {
                                h.update(|e| {
                                    e.fold_range(range.clone());
                                });
                                h.notify_act(act);
                            }),
                    );
                }
            }
            // Diff marks.
            if let Some(mark) = diff.and_then(|d| d.gutter(r.line)) {
                let x = pad + gutter_w - 8.0;
                let (ink, h, dy) = match mark {
                    GutterMark::Added => (SyntaxInk::Inserted, lh, 0.0),
                    GutterMark::Modified => (SyntaxInk::Warning, lh, 0.0),
                    GutterMark::DeletedAbove => (SyntaxInk::Deleted, 3.0, -1.5),
                };
                gutter.push(quad(x, y + dy, 2.5, h, ink.into()).radius(1.0));
            }
        }
    }

    let mut el = stack().size(width, height).fill(style.surface).clip().children(washes).children(texts).children(marks).children(gutter);
    if interactive {
        // Where an input method puts its window.
        let p = caret_at(&newest);
        if let Some(i) = row_index(p.row) {
            el = el.text_input_rect([text_x + edge(&edges[i], p.col, char_w), y_of(p.row), 1.5, lh]);
        }
        let (text, widths, starts) = rows_text(&rows, &edges, size, tab_size);
        // Off the top is the start of what shows, off the bottom its end.
        let byte = |at: usize| {
            let p = editor.display().to_display(at, Bias::Right);
            match row_index(p.row) {
                Some(i) => byte_at(&text, &widths, starts[i], edge(&edges[i], p.col, char_w)),
                None if rows.first().is_some_and(|row| p.row >= row.row) => text.len(),
                None => 0,
            }
        };
        let selection = (byte(newest.tail), byte(newest.head));
        let cells = TextCells { origin: [text_x, rows.first().map_or(pad, |r| y_of(r.row))], line: lh, widths };
        el = el.value(text).a11y_cells(cells).a11y_selection(selection.0, selection.1);
        if editor.read_only() {
            el = el.description("Read-only");
        }
    }

    inner.placed = Placed {
        text_x,
        pad_y: pad,
        line_height: lh,
        height,
        scroll_top: top,
        char_w,
        rows: rows.iter().zip(edges).map(|(r, xs)| (r.row, xs)).collect(),
    };

    el
}

/// The built rows as assistive technology reads them, a line each; how wide
/// each character is; and where each row starts, in bytes and in characters.
fn rows_text(rows: &[DisplayRow], edges: &[Vec<f32>], size: f32, tab_size: u32) -> (String, Vec<f32>, Vec<(usize, usize)>) {
    let length = rows.iter().map(|row| row.width as usize + 1).sum();
    let (mut text, mut widths, mut starts) = (String::with_capacity(length), Vec::with_capacity(length), Vec::with_capacity(rows.len()));
    let space = advance(' ', size);
    for (i, (row, edges)) in rows.iter().zip(edges).enumerate() {
        if i > 0 {
            text.push('\n');
            widths.push(0.0);
        }
        starts.push((text.len(), widths.len()));
        if let RowKind::Block { text: block, .. } = &row.kind {
            text.push_str(block);
            widths.extend(block.chars().map(|c| advance(c, size)));
        }
        for chunk in &row.chunks {
            let mut col = chunk.col;
            let mut left = edge(edges, col, space);
            text.push_str(&chunk.text);
            widths.extend(chunk.text.chars().map(|c| {
                col += match chunk.kind {
                    CellKind::Tab => 1,
                    _ if c.is_ascii_graphic() || c == ' ' => 1,
                    CellKind::Text => tab::width(c, col, tab_size),
                    _ => c_width(c),
                };
                let from = std::mem::replace(&mut left, edge(edges, col, space));
                left - from
            }));
        }
    }
    (text, widths, starts)
}

/// The byte of `text` for the character at `x` in the row that starts at
/// `start` ([`rows_text`]).
fn byte_at(text: &str, widths: &[f32], start: (usize, usize), x: f32) -> usize {
    let mut left = 0.0;
    for ((at, c), &width) in text[start.0..].char_indices().zip(&widths[start.1..]) {
        if c == '\n' || width > 0.0 && left > x - 0.5 {
            return start.0 + at;
        }
        left += width;
    }
    text.len()
}

/// [`editor_with`] on a kit card (lifted, with the kit's elevation), the
/// editor surface raised to match. Only with the `kit` feature.
#[cfg(feature = "kit")]
pub fn editor_card(cx: &mut Cx, handle: &EditorHandle, style: &EditorStyle) -> El {
    let style = EditorStyle { surface: Tok::Raised, ..style.clone() };
    let inner = editor_with(cx, handle, &style).radius(14.0);
    secant_kit::card(cx).padding(0.0).clip().child(inner)
}
