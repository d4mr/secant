//! The markdown view: [`markdown`] draws a [`MarkdownHandle`]'s document.
//!
//! Only blocks in the viewport are built, and inside a long code block or
//! table only its visible lines or rows. The view owns its scroll position
//! as an anchor (a block and how far the viewport's top is into it), so
//! content above changing height never moves what is on screen, and it
//! follows the end of the document while streaming until the user scrolls
//! up (scrolling back to the end follows again).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use secant::prelude::*;
use secant::text::{Font, ShapedText, Span, TextAlign, byte_at, mono_advance, shape_line_in, shape_rich_line};
use secant::theme::Theme;
use secant::vector::Icon;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

use crate::edge::EdgeDrag;
use crate::markdown::layout::{
    BlockCaches, BlockLayout, CELL_PAD, Caches, CodeItem, Item, MarkdownStyle, TableItem, TextItem, chips, layout, nth_code, nth_table,
    spans,
};
use crate::markdown::model::{Align, Markdown};
use crate::syntax::Highlight;
use crate::theme::{SyntaxInk, Wash, ink_for};

/// A shared model every markdown view reads; bumping it rebuilds them.
#[derive(Clone, Default)]
pub struct MarkdownRevision(pub u64);

/// A position in the document: a block and a byte offset in its plain text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub block: usize,
    pub offset: usize,
}

/// Something drawn that pointer selection can land on.
#[derive(Clone, Debug)]
struct Placed {
    block: usize,
    rect: [f32; 4],
    plain: usize,
    carets: Carets,
}

/// Where the carets of something placed are, from its top-left.
#[derive(Clone, Debug)]
enum Carets {
    /// Of one line, by byte.
    Line(Vec<f32>),
    /// Of wrapped text, `line_h` from one line to the next.
    Text { shaped: Rc<ShapedText>, line_h: f32 },
}

impl Carets {
    /// The byte of the caret nearest a point.
    fn nearest(&self, x: f32, y: f32) -> usize {
        match self {
            Carets::Line(xs) => {
                let away = |i: &usize| (xs[*i] - x).abs();
                (0..xs.len()).min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(0)
            }
            Carets::Text { shaped, line_h } => {
                let line = ((y / line_h).max(0.0) as usize).min(shaped.lines.len().saturating_sub(1));
                shaped.lines.get(line).map_or(0, |[top, height]| byte_at(shaped, x, top + height / 2.0))
            }
        }
    }

    fn end(&self) -> usize {
        match self {
            Carets::Line(xs) => xs.len().saturating_sub(1),
            Carets::Text { shaped, .. } => shaped.shown.len(),
        }
    }
}

struct Inner {
    doc: Markdown,
    width: f32,
    style: Option<MarkdownStyle>,
    layouts: Vec<Option<Rc<BlockLayout>>>,
    laid_final: usize,
    laid_version: u64,
    caches: Caches,
    anchor: (usize, f32),
    follow: bool,
    view_h: f32,
    sel: Option<(Pos, Pos)>,
    pressed: bool,
    edge: EdgeDrag,
    placed: Vec<Placed>,
    hscroll: HashMap<(usize, usize), f32>,
    copied: Option<(usize, usize)>,
    built_blocks: Vec<usize>,
    layouts_made: u64,
}

/// A [`Markdown`] document shared between views, their handlers and the
/// host. Clones share it.
#[derive(Clone)]
pub struct MarkdownHandle(Rc<RefCell<Inner>>);

impl Default for MarkdownHandle {
    fn default() -> Self {
        MarkdownHandle::new(Markdown::new())
    }
}

thread_local! {
    static CHECK: Icon = Icon::from_svg(
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"#,
    ).expect("check icon");
}

impl MarkdownHandle {
    pub fn new(doc: Markdown) -> MarkdownHandle {
        MarkdownHandle(Rc::new(RefCell::new(Inner {
            doc,
            width: 0.0,
            style: None,
            layouts: Vec::new(),
            laid_final: 0,
            laid_version: u64::MAX,
            caches: HashMap::new(),
            anchor: (0, f32::NEG_INFINITY),
            follow: true,
            view_h: 0.0,
            sel: None,
            pressed: false,
            edge: EdgeDrag::default(),
            placed: Vec::new(),
            hscroll: HashMap::new(),
            copied: None,
            built_blocks: Vec::new(),
            layouts_made: 0,
        })))
    }

    /// Read the document.
    pub fn with<R>(&self, f: impl FnOnce(&Markdown) -> R) -> R {
        f(&self.0.borrow().doc)
    }

    /// Append streamed text. Views rebuild after [`MarkdownHandle::notify`].
    pub fn push_str(&self, chunk: &str) {
        self.0.borrow_mut().doc.push_str(chunk);
    }

    /// Append streamed bytes (UTF-8 may split anywhere).
    pub fn push_bytes(&self, bytes: &[u8]) {
        self.0.borrow_mut().doc.push_bytes(bytes);
    }

    /// The stream ended.
    pub fn finish(&self) {
        self.0.borrow_mut().doc.finish();
    }

    pub fn notify(&self, ui: &mut Ui) {
        ui.update::<MarkdownRevision>(|r| r.0 += 1);
    }

    pub fn notify_act(&self, act: &mut Act) {
        act.update::<MarkdownRevision>(|r| r.0 += 1);
    }

    /// Whether the view follows the end of the document.
    pub fn following(&self) -> bool {
        self.0.borrow().follow
    }

    /// Follow the end again (or stop).
    pub fn set_following(&self, follow: bool) {
        self.0.borrow_mut().follow = follow;
    }

    /// Scroll by pixels; positive moves toward the end.
    /// Scroll by `dy` points. Cost is one block height per block passed (each
    /// block is laid out once, then cached), so a wheel delta is cheap; to
    /// jump to an end, use [`scroll_to_top`](Self::scroll_to_top) or
    /// [`set_following`](Self::set_following), which do not walk.
    pub fn scroll_by(&self, dy: f32) {
        self.0.borrow_mut().scroll_by(dy);
    }

    /// Jump to the top without laying out the blocks in between; stops
    /// following.
    pub fn scroll_to_top(&self) {
        let mut inner = self.0.borrow_mut();
        inner.follow = false;
        inner.anchor = (0, f32::NEG_INFINITY);
    }

    /// The block at the top of the viewport and how far into it the
    /// viewport's top is (negative within the top padding).
    pub fn anchor(&self) -> (usize, f32) {
        self.0.borrow().anchor
    }

    /// The blocks the last build drew, in order.
    pub fn built_blocks(&self) -> Vec<usize> {
        self.0.borrow().built_blocks.clone()
    }

    /// Block layouts computed since creation (each block is laid out once
    /// per width, plus once per change while it is live).
    pub fn layouts_made(&self) -> u64 {
        self.0.borrow().layouts_made
    }

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        self.0.borrow().sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
    }

    pub fn set_selection(&self, sel: Option<(Pos, Pos)>) {
        self.0.borrow_mut().sel = sel;
    }

    /// Select every block.
    pub fn select_all(&self) {
        let mut inner = self.0.borrow_mut();
        let n = inner.doc.len();
        if n == 0 {
            return;
        }
        let end = inner.doc.segment(n - 1).map(|s| s.plain().len()).unwrap_or(0);
        inner.sel = Some((Pos::default(), Pos { block: n - 1, offset: end }));
    }

    /// The selection as plain text: blocks separated by a blank line.
    pub fn copy_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        let inner = self.0.borrow();
        let mut out = String::new();
        for block in a.block..=b.block.min(inner.doc.len().saturating_sub(1)) {
            let Some(seg) = inner.doc.segment(block) else { break };
            let plain = seg.plain();
            let s = if block == a.block { a.offset.min(plain.len()) } else { 0 };
            let e = if block == b.block { b.offset.min(plain.len()) } else { plain.len() };
            let (s, e) = (floor(&plain, s), floor(&plain, e.max(s)));
            if block > a.block {
                out.push_str("\n\n");
            }
            out.push_str(&plain[s..e]);
        }
        (!out.is_empty()).then_some(out)
    }

    /// The markdown source of every block the selection touches.
    pub fn copy_markdown(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        let inner = self.0.borrow();
        let start = inner.doc.segment(a.block)?.range.start;
        let end = inner.doc.segment(b.block.min(inner.doc.len().saturating_sub(1)))?.range.end;
        let text = inner.doc.source()[start..end].trim_end();
        (!text.is_empty()).then(|| format!("{text}\n"))
    }

    /// The position under view-local pixel `(x, y)`, from the last build.
    pub fn hit(&self, x: f32, y: f32) -> Option<Pos> {
        self.0.borrow().hit(x, y)
    }

    pub fn pointer_down(&self, x: f32, y: f32, clicks: u32, shift: bool) {
        let mut inner = self.0.borrow_mut();
        let Some(p) = inner.hit(x, y) else {
            inner.sel = None;
            return;
        };
        inner.pressed = true;
        let sel = match clicks {
            0 | 1 => match (shift, inner.sel) {
                (true, Some((anchor, _))) => (anchor, p),
                _ => (p, p),
            },
            2 => inner.word_at(p),
            _ => inner.unit_at(p),
        };
        inner.sel = Some(sel);
    }

    pub fn pointer_drag(&self, x: f32, y: f32) {
        let mut inner = self.0.borrow_mut();
        if !inner.pressed {
            return;
        }
        let height = inner.view_h;
        let (x, y) = inner.edge.moved(x, y, height);
        if let (Some(p), Some((anchor, _))) = (inner.hit(x, y), inner.sel) {
            inner.sel = Some((anchor, p));
        }
    }

    pub fn pointer_up(&self) {
        let mut inner = self.0.borrow_mut();
        inner.pressed = false;
        inner.edge = EdgeDrag::default();
        if inner.sel.is_some_and(|(a, b)| a == b) {
            inner.sel = None;
        }
    }

    /// While a selection is held past the view's edge: scroll on, and take
    /// the selection to what the last build drew there.
    fn edge_scroll(&self, now: f64) {
        let mut inner = self.0.borrow_mut();
        let height = inner.view_h;
        let Some((dy, (x, y))) = inner.edge.step(now, height) else { return };
        inner.scroll_by(dy);
        drop(inner);
        self.pointer_drag(x, y);
    }
}

fn floor(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

impl Inner {
    fn style(&self) -> MarkdownStyle {
        self.style.clone().unwrap_or_default()
    }

    fn sync(&mut self, width: f32, style: &MarkdownStyle) {
        if (width - self.width).abs() > 0.01 || self.style.as_ref() != Some(style) {
            self.layouts.clear();
            self.width = width;
            self.style = Some(style.clone());
        }
        if self.doc.version() != self.laid_version {
            let keep = self.laid_final.min(self.doc.final_len());
            self.layouts.truncate(keep);
            self.laid_final = self.doc.final_len();
            self.laid_version = self.doc.version();
        }
    }

    fn layout(&mut self, i: usize) -> Rc<BlockLayout> {
        if let Some(Some(l)) = self.layouts.get(i) {
            return l.clone();
        }
        let style = self.style();
        let Some(seg) = self.doc.segment(i) else { return Rc::new(BlockLayout::default()) };
        let caches = self.caches.entry(i).or_default();
        let l = Rc::new(layout(&seg.nodes, self.width.max(40.0), &style, caches, i == 0));
        self.layouts_made += 1;
        if self.layouts.len() <= i {
            self.layouts.resize(i + 1, None);
        }
        self.layouts[i] = Some(l.clone());
        l
    }

    fn height(&mut self, i: usize) -> f32 {
        self.layout(i).height
    }

    fn pad(&self) -> f32 {
        self.style().padding
    }

    /// Keep the anchor inside its block and the view inside the content.
    fn normalize(&mut self) {
        let n = self.doc.len();
        let pad = self.pad();
        if n == 0 {
            self.anchor = (0, -pad);
            return;
        }
        if self.follow {
            // Bottom of the last block at the bottom of the view.
            let avail = (self.view_h - pad).max(0.0);
            let mut sum = 0.0;
            let mut k = n;
            while k > 0 {
                k -= 1;
                sum += self.height(k);
                if sum >= avail {
                    self.anchor = (k, sum - avail);
                    return;
                }
            }
            self.anchor = (0, -pad);
            return;
        }
        let (mut k, mut off) = self.anchor;
        k = k.min(n - 1);
        if !off.is_finite() {
            off = -pad;
        }
        while off < 0.0 && k > 0 {
            k -= 1;
            off += self.height(k);
        }
        if k == 0 && off < -pad {
            off = -pad;
        }
        while k + 1 < n && off >= self.height(k) {
            off -= self.height(k);
            k += 1;
        }
        self.anchor = (k, off);
        // Past the end: pin to the bottom (and follow again).
        let mut remaining = self.height(k) - off + pad;
        let mut j = k + 1;
        while remaining < self.view_h && j < n {
            remaining += self.height(j);
            j += 1;
        }
        if remaining <= self.view_h + 0.5 {
            self.follow = true;
            self.normalize();
        }
    }

    fn scroll_by(&mut self, dy: f32) {
        if !dy.is_finite() || dy == 0.0 {
            return;
        }
        if self.follow {
            self.normalize();
        }
        if dy < 0.0 {
            self.follow = false;
        }
        self.anchor.1 += dy;
        if dy > 0.0 {
            self.follow = false;
        }
        self.normalize();
    }

    fn hit(&self, x: f32, y: f32) -> Option<Pos> {
        if self.placed.is_empty() {
            return None;
        }
        let row = |p: &Placed| y >= p.rect[1] && y < p.rect[1] + p.rect[3];
        let dx = |p: &Placed| {
            if x < p.rect[0] {
                p.rect[0] - x
            } else if x > p.rect[0] + p.rect[2] {
                x - p.rect[0] - p.rect[2]
            } else {
                0.0
            }
        };
        let dy = |p: &Placed| {
            if y < p.rect[1] {
                p.rect[1] - y
            } else if y >= p.rect[1] + p.rect[3] {
                y - p.rect[1] - p.rect[3]
            } else {
                0.0
            }
        };
        let best = self
            .placed
            .iter()
            .filter(|p| row(p))
            .min_by(|a, b| dx(a).total_cmp(&dx(b)))
            .or_else(|| self.placed.iter().min_by(|a, b| (dy(a), dx(a)).partial_cmp(&(dy(b), dx(b))).unwrap_or(std::cmp::Ordering::Equal)))?;
        // Past the end of what is above the pointer: its end.
        let k = if y >= best.rect[1] + best.rect[3] {
            best.carets.end()
        } else if y < best.rect[1] {
            0
        } else {
            best.carets.nearest(x - best.rect[0], y - best.rect[1])
        };
        Some(Pos { block: best.block, offset: best.plain + k })
    }

    fn word_at(&self, p: Pos) -> (Pos, Pos) {
        let Some(seg) = self.doc.segment(p.block) else { return (p, p) };
        let plain = seg.plain();
        for (i, w) in plain.split_word_bound_indices() {
            if p.offset >= i && p.offset < i + w.len() {
                return (Pos { block: p.block, offset: i }, Pos { block: p.block, offset: i + w.len() });
            }
        }
        (p, p)
    }

    fn unit_at(&self, p: Pos) -> (Pos, Pos) {
        let Some(seg) = self.doc.segment(p.block) else { return (p, p) };
        let plain = seg.plain();
        let o = floor(&plain, p.offset);
        let s = plain[..o].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let e = plain[o..].find('\n').map(|i| o + i).unwrap_or(plain.len());
        (Pos { block: p.block, offset: s }, Pos { block: p.block, offset: e })
    }
}

/// A streaming markdown view of `handle` that fills its space.
pub fn markdown(cx: &mut Cx, handle: &MarkdownHandle) -> El {
    markdown_with(cx, handle, &MarkdownStyle::default())
}

/// [`markdown`] with a style.
pub fn markdown_with(cx: &mut Cx, handle: &MarkdownHandle, style: &MarkdownStyle) -> El {
    cx.scope("markdown", |cx| view(cx, handle, style))
}

fn view(cx: &mut Cx, handle: &MarkdownHandle, style: &MarkdownStyle) -> El {
    let _ = cx.read::<MarkdownRevision>();
    let theme = cx.theme().clone();
    if handle.0.borrow().edge.held() {
        handle.edge_scroll(cx.now());
        cx.request_frame();
    }
    // Without a size there is nothing to wrap to: the view builds again
    // with one in the same frame.
    let el = match cx.size() {
        Some((w, h)) => build(&theme, handle, style, w, h),
        None => stack().fill(style.surface),
    };
    let (down, moved, up, wheel, keys) = (handle.clone(), handle.clone(), handle.clone(), handle.clone(), handle.clone());
    let line = style.line_height;
    el.fill_width()
        .fill_height()
        .label("Transcript")
        .focusable()
        .focus_ring(false)
        .cursor(Cursor::Text)
        .capture()
        .on_pointer_down(move |act, p| {
            if p.button == Button::Primary {
                down.pointer_down(p.local.0, p.local.1, p.clicks as u32, p.modifiers.shift);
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
            if up.0.borrow().pressed {
                up.pointer_up();
                up.notify_act(act);
            }
        })
        .on_scroll(move |act, d| {
            wheel.scroll_by(-d.pixels_y(line));
            wheel.notify_act(act);
            Handled::Yes
        })
        .on_key(move |act, press| {
            let m = press.modifiers;
            let page = keys.0.borrow().view_h * 0.85;
            match press.key {
                Key::Char(c) if m.cmd && c.eq_ignore_ascii_case(&'c') => {
                    let text = if m.shift { keys.copy_markdown() } else { keys.copy_text() };
                    if let Some(text) = text {
                        act.clipboard().write(text);
                    }
                }
                Key::Char(c) if m.cmd && c.eq_ignore_ascii_case(&'a') => keys.select_all(),
                Key::Home => keys.scroll_to_top(),
                Key::Up if m.cmd => keys.scroll_to_top(),
                Key::End => keys.set_following(true),
                Key::Down if m.cmd => keys.set_following(true),
                Key::Up => keys.scroll_by(-40.0),
                Key::Down => keys.scroll_by(40.0),
                Key::PageUp => keys.scroll_by(-page),
                Key::PageDown | Key::Char(' ') if !m.cmd => keys.scroll_by(page),
                _ => return Handled::No,
            }
            keys.notify_act(act);
            Handled::Yes
        })
}

struct Paints {
    sunken_l: f32,
    selection: Paint,
    selection_code: Paint,
    /// Behind inline code: a wash solved so primary ink keeps its contrast.
    chip: Paint,
    /// Under a link: its ink, faded.
    link: Paint,
}

/// Spans with the layout's underlines in the solved paint.
fn painted(spans: &[Span], link: Paint) -> Vec<Span> {
    spans.iter().map(|s| if s.underline.is_some() { s.clone().underline(link) } else { s.clone() }).collect()
}

/// The chips under a text's inline code: as high as its letters, `line_h`
/// from one line to the next.
fn chip_quads<'a>(chips: &'a [(f32, usize, f32)], x: f32, y: f32, size: f32, line_h: f32, p: &Paints) -> impl Iterator<Item = El> + 'a {
    let (paint, h) = (p.chip, (size * secant::text::LINE_HEIGHT).round());
    let top = ((line_h - h) / 2.0).round();
    chips.iter().map(move |&(cx, line, w)| quad(x + cx - 2.0, y + line as f32 * line_h + top, w + 4.0, h, paint).radius(4.0))
}

fn quad(x: f32, y: f32, w: f32, h: f32, paint: impl Into<Fill>) -> El {
    el().size(w.max(0.0), h.max(0.0)).fill(paint).offset(x, y)
}

fn build(theme: &Theme, handle: &MarkdownHandle, style: &MarkdownStyle, w: f32, h: f32) -> El {
    let mut inner = handle.0.borrow_mut();
    let inner = &mut *inner;
    let pad = style.padding;
    let width = (w - 2.0 * pad).min(style.max_width).max(40.0);
    inner.view_h = h;
    inner.sync(width, style);
    inner.normalize();
    let bg_l = theme.tok(style.surface).color.l;
    let sunken_l = theme.sunken.l;
    let p = Paints {
        sunken_l,
        selection: Wash::Selection.paint(theme, bg_l),
        selection_code: Wash::Selection.paint(theme, sunken_l),
        chip: Wash::InactiveSelection.paint(theme, bg_l),
        link: Paint::Raw(theme.ink(Ink::Accent, bg_l).color, 0.45),
    };
    let sel = inner.sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
    let mut back: Vec<El> = Vec::new();
    let mut front: Vec<El> = Vec::new();
    let mut placed = Vec::new();
    let mut built = Vec::new();
    let n = inner.doc.len();
    let (k, off) = inner.anchor;
    let mut y = -off;
    let mut i = k;
    while i < n && y < h {
        let l = inner.layout(i);
        built.push(i);
        let range = sel.and_then(|(a, b)| {
            if i < a.block || i > b.block {
                return None;
            }
            let s = if i == a.block { a.offset } else { 0 };
            let e = if i == b.block { b.offset } else { usize::MAX };
            Some((s, e))
        });
        for item in &l.items {
            let (t, b) = item.span();
            if y + b < 0.0 || y + t > h {
                continue;
            }
            match item {
                Item::Text(t) => text_item(t, pad, y, i, range, &p, &mut back, &mut front, &mut placed),
                Item::Quad { x, y: qy, w, h, paint, radius } => front.push(quad(pad + x, y + qy, *w, *h, *paint).radius(*radius)),
                Item::Check { x, y: cy, size, checked } => {
                    let b = el().size(*size, *size).radius(4.0).offset(pad + x, y + cy);
                    front.push(if *checked {
                        let mark = CHECK.with(|c| icon(c).size(size - 4.0, size - 4.0).ink(Ink::Primary));
                        b.fill(Tok::Accent).align(secant::Align::Center).justify(Justify::Center).child(mark)
                    } else {
                        b.border(1.5, Paint::Ink(Ink::Faint))
                    });
                }
                Item::Code(c) => {
                    let base = inner.doc.segment(i).and_then(|s| nth_code(&s.nodes, c.ordinal)).map(|c| c.base);
                    if let Some(base) = base {
                        front.push(code_item(theme, style, inner, handle, c, i, pad, y, h, range, base, &p, &mut placed));
                    }
                }
                Item::Table(t) => {
                    if let Some(seg) = inner.doc.segment(i)
                        && let Some(table) = nth_table(&seg.nodes, t.ordinal)
                    {
                        front.push(table_item(style, t, table, i, pad, y, h, range, &p, &mut placed));
                    }
                }
            }
        }
        y += l.height;
        i += 1;
    }
    inner.placed = placed;
    inner.built_blocks = built;
    stack().fill(style.surface).clip().children(back).children(front)
}

#[allow(clippy::too_many_arguments)]
fn text_item(
    t: &TextItem,
    pad: f32,
    y0: f32,
    block: usize,
    sel: Option<(usize, usize)>,
    p: &Paints,
    back: &mut Vec<El>,
    front: &mut Vec<El>,
    placed: &mut Vec<Placed>,
) {
    let x = pad + t.x;
    let y = y0 + t.y;
    back.extend(chip_quads(&t.chips, x, y, t.size, t.line_h, p));
    if t.plain != usize::MAX {
        if let Some((s, e)) = sel {
            let len = t.text.len();
            let (a, b) = (s.saturating_sub(t.plain).min(len), e.saturating_sub(t.plain).min(len));
            // It goes on past the end of the text.
            let on = s <= t.plain + len && e > t.plain + len && !t.continues;
            let last = t.shaped.lines.len().saturating_sub(1);
            let tail = t.size * 0.35;
            let mut tailed = false;
            t.shaped.range_rects(a..b, |line, r| {
                let more = if on && line == last { tail } else { 0.0 };
                tailed |= more > 0.0;
                back.push(quad(x + r[0], y + line as f32 * t.line_h, r[2] + more, t.line_h, p.selection).radius(2.0));
            });
            if on && !tailed {
                let end = secant::text::caret_x(&t.shaped, len);
                back.push(quad(x + end, y + last as f32 * t.line_h, tail, t.line_h, p.selection).radius(2.0));
            }
        }
        let carets = Carets::Text { shaped: t.shaped.clone(), line_h: t.line_h };
        placed.push(Placed { block, rect: [x, y, t.shaped.width, t.height()], plain: t.plain, carets });
    }
    if t.text.trim().is_empty() {
        return;
    }
    let mut e = rich_text(t.text.as_str(), painted(&t.spans, p.link)).font_size(t.size).line_height(t.line_h / t.size).ink(t.ink).offset(x, y);
    if t.weight != 400.0 {
        e = e.weight(t.weight);
    }
    if t.plain != usize::MAX {
        e = e.wrap().width(t.w);
    }
    if let Some(level) = t.heading {
        e = e.heading(level);
    }
    front.push(e);
}

#[allow(clippy::too_many_arguments)]
fn code_item(
    theme: &Theme,
    style: &MarkdownStyle,
    inner: &mut Inner,
    handle: &MarkdownHandle,
    c: &CodeItem,
    block: usize,
    pad: f32,
    y0: f32,
    view_h: f32,
    sel: Option<(usize, usize)>,
    base: usize,
    p: &Paints,
    placed: &mut Vec<Placed>,
) -> El {
    let x = pad + c.x;
    let y = y0 + c.y;
    let key = (block, c.ordinal);
    let hs = inner.hscroll.get(&key).copied().unwrap_or(0.0);
    let copied = inner.copied == Some(key);
    let caches = inner.caches.entry(block).or_default();
    let code = nth_code_cache(caches, c.ordinal);
    let Some(cache) = code else { return el() };
    let cell = mono_advance(style.code_size, 400.0).unwrap_or(style.code_size * 0.6);
    let cpad = style.code_pad();
    let head = style.code_header();
    let lh = style.code_line_height;
    let mut kids: Vec<El> = Vec::new();
    // Header: language and the copy affordance.
    let lang = if cache.info.trim().is_empty() { "text".to_string() } else { cache.info.split_whitespace().next().unwrap_or("").to_string() };
    kids.push(text(lang).font_size(11.5).ink(Ink::Faint).offset(cpad, 8.0));
    let label = if copied { "Copied" } else { "Copy" };
    let lw = shape_line_in(label, Font::System, 11.5, 500.0).width;
    let h2 = handle.clone();
    let ordinal = c.ordinal;
    kids.push(
        el().padding_xy(7.0, 3.0)
            .radius(5.0)
            .offset(c.w - lw - 14.0 - 8.0, 5.0)
            .label("Copy code")
            .role(Role::Button)
            .cursor(Cursor::Pointer)
            .hover(|e| e.fill(Tok::Hover))
            .on_press(move |act| {
                let code = h2.with(|d| d.segment(block).and_then(|s| nth_code(&s.nodes, ordinal)).map(|c| c.text.clone()));
                if let Some(all) = code {
                    act.clipboard().write(all.strip_suffix('\n').unwrap_or(&all).to_string());
                }
                h2.0.borrow_mut().copied = Some(key);
                h2.notify_act(act);
            })
            .child(text(label).font_size(11.5).weight(500.0).ink(Ink::Quiet)),
    );
    let wrap_cols = style.wrap_code.then(|| ((c.w - 2.0 * cpad) / cell).floor().max(1.0) as u32);
    let snapshot = cache.buffer.snapshot();
    let bg_l = p.sunken_l;
    // Visible rows only.
    let first_row = (((-y - head) / lh).floor().max(0.0)) as usize;
    let last_row = ((((view_h - y - head) / lh).ceil()).max(0.0) as usize).min(c.rows);
    let mut row = 0usize;
    let mut line = 0usize;
    // Find the first line at or after first_row (wrapped rows add up).
    if wrap_cols.is_some() {
        while line < cache.lines() && row + cache.rows_at(line, wrap_cols) as usize <= first_row {
            row += cache.rows_at(line, wrap_cols) as usize;
            line += 1;
        }
    } else {
        line = first_row.min(cache.lines());
        row = line;
    }
    while line < cache.lines() && row < last_row {
        let start = snapshot.line_start(line);
        let full = snapshot.line(line);
        let content = full.trim_end_matches(['\n', '\r']);
        let spans = cache.highlighter.spans(line);
        let diff_ink = if cache.diff { diff_line(content) } else { None };
        let rows = cache.rows_at(line, wrap_cols) as usize;
        let ly = head + row as f32 * lh;
        if let Some((ink, wash)) = diff_ink {
            if let Some(wash) = wash {
                kids.push(quad(0.0, ly, c.w, lh * rows as f32, wash.paint(theme, bg_l)).opacity(0.6));
            }
            let _ = ink;
        }
        // Columns to bytes.
        let mut col_bytes = vec![0usize];
        let mut xs = vec![0.0f32];
        let mut col = 0u32;
        for (i, ch) in content.char_indices() {
            let w = ch.width().unwrap_or(0) as u32;
            col += w;
            col_bytes.push(i + ch.len_utf8());
            let _ = col;
            xs.push(*xs.last().unwrap_or(&0.0) + w as f32 * cell);
        }
        let per = wrap_cols.unwrap_or(u32::MAX);
        let mut seg_start = 0usize;
        for r in 0..rows {
            // Bytes of this wrapped row.
            let target = (r as u64 + 1) * per as u64;
            let mut end = seg_start;
            let mut cols = 0u64;
            for (i, ch) in content[seg_start..].char_indices() {
                let w = ch.width().unwrap_or(0) as u64;
                if wrap_cols.is_some() && cols + w > per as u64 && i > 0 {
                    break;
                }
                cols += w;
                end = seg_start + i + ch.len_utf8();
            }
            if wrap_cols.is_none() {
                end = content.len();
            }
            let _ = target;
            let ry = ly + r as f32 * lh;
            let piece = &content[seg_start..end];
            let tx = cpad - hs;
            let x_of = |b: usize| xs[col_bytes.partition_point(|&cb| cb < b).min(xs.len() - 1)] - xs[col_bytes.partition_point(|&cb| cb < seg_start).min(xs.len() - 1)];
            // Selection.
            let plain_at = base + start + seg_start;
            if let Some((s, e)) = sel {
                let a = s.max(plain_at).min(plain_at + piece.len());
                let b = e.min(plain_at + piece.len()).max(a);
                let reaches = e > plain_at + piece.len();
                if b > a || (reaches && s <= plain_at + piece.len()) {
                    let x0 = x_of(seg_start + (a - plain_at));
                    let x1 = x_of(seg_start + (b - plain_at)) + if reaches { cell * 0.6 } else { 0.0 };
                    kids.push(quad(tx + x0, ry, x1 - x0, lh, p.selection_code).radius(2.0));
                }
            }
            let pxs: Vec<f32> = (0..=piece.len()).map(|b| x_of(seg_start + b)).collect();
            placed.push(Placed { block, rect: [x + tx, y + ry, pxs.last().copied().unwrap_or(0.0).max(1.0), lh], plain: plain_at, carets: Carets::Line(pxs) });
            if !piece.trim().is_empty() {
                let mut sp = Vec::new();
                if let Some((ink, _)) = diff_ink {
                    sp.push(Span::new(0..piece.len()).ink(ink));
                } else {
                    for s in spans.iter() {
                        let (a, b) = ((s.start as usize).max(seg_start), (s.end as usize).min(end));
                        if a < b && s.highlight != Highlight::Plain {
                            sp.push(Span::new(a - seg_start..b - seg_start).ink(ink_for(s.highlight)));
                        }
                    }
                }
                let dy = ((lh - style.code_size * secant::text::LINE_HEIGHT) / 2.0).round();
                kids.push(rich_text(piece, sp).font(Font::Mono).font_size(style.code_size).ink(SyntaxInk::Plain).offset(tx, ry + dy));
            }
            seg_start = end;
        }
        row += rows;
        line += 1;
    }
    let max_w = cache.max_cols() as f32 * cell + 2.0 * cpad;
    let wheel = handle.clone();
    let view_w = c.w;
    stack()
        .size(c.w, c.h)
        .offset(x, y)
        .fill(Tok::Sunken)
        .radius(8.0)
        .clip()
        .children(kids)
        .on_scroll(move |act, d| {
            let dx = if d.precise { d.dx } else { d.dx * 20.0 };
            if dx.abs() <= d.dy.abs() || max_w <= view_w {
                return Handled::No;
            }
            let mut inner = wheel.0.borrow_mut();
            let v = inner.hscroll.entry(key).or_insert(0.0);
            *v = (*v - dx).clamp(0.0, (max_w - view_w).max(0.0));
            drop(inner);
            wheel.notify_act(act);
            Handled::Yes
        })
}

fn nth_code_cache(caches: &mut BlockCaches, k: usize) -> Option<&mut crate::markdown::layout::CodeCache> {
    caches.codes.get_mut(k)
}

/// A diff line's ink and wash.
fn diff_line(line: &str) -> Option<(SyntaxInk, Option<Wash>)> {
    Some(if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") || line.starts_with("index ") {
        (SyntaxInk::Heading, None)
    } else if line.starts_with("@@") {
        (SyntaxInk::Function, None)
    } else if line.starts_with('+') {
        (SyntaxInk::Inserted, Some(Wash::Inserted))
    } else if line.starts_with('-') {
        (SyntaxInk::Deleted, Some(Wash::Deleted))
    } else {
        (SyntaxInk::Plain, None)
    })
}

#[allow(clippy::too_many_arguments)]
fn table_item(
    style: &MarkdownStyle,
    t: &TableItem,
    table: &crate::markdown::model::Table,
    block: usize,
    pad: f32,
    y0: f32,
    view_h: f32,
    sel: Option<(usize, usize)>,
    p: &Paints,
    placed: &mut Vec<Placed>,
) -> El {
    let x = pad + t.x;
    let y = y0 + t.y;
    let rh = style.row_height();
    let mut kids: Vec<El> = Vec::new();
    let first = ((-y / rh).floor().max(0.0)) as usize;
    let last = (((view_h - y) / rh).ceil().max(0.0) as usize).min(t.rows + 1);
    // The head row's wash.
    if first == 0 {
        kids.push(quad(0.0, 0.0, t.w, rh, Tok::Hover));
    }
    for r in first..last {
        let row = if r == 0 { &table.head } else { &table.rows[r - 1] };
        let ry = r as f32 * rh;
        if r > 0 {
            kids.push(quad(0.0, ry, t.w, 1.0, Tok::Border));
        }
        for (c, &(cx, cw)) in t.cols.iter().enumerate() {
            let Some(cell) = row.get(c) else { continue };
            let inner_w = (cw - 2.0 * CELL_PAD).max(1.0);
            if let Some((s, e)) = sel {
                let a = cell.base;
                let b = cell.base + cell.text.len();
                if s < b.max(a + 1) && e > a {
                    kids.push(quad(cx + 2.0, ry + 2.0, cw - 4.0, rh - 4.0, p.selection).radius(3.0));
                }
            }
            let align = match t.aligns.get(c) {
                Some(Align::Right) => TextAlign::End,
                Some(Align::Center) => TextAlign::Center,
                _ => TextAlign::Start,
            };
            let weight = if r == 0 { 600.0 } else { 400.0 };
            let look = spans(cell, 0..cell.text.len());
            let line = Rc::new(shape_rich_line(&cell.text, &look, Font::System, style.font_size, weight));
            let room = (inner_w - line.width).max(0.0);
            let indent = match align {
                TextAlign::Start | TextAlign::Left | TextAlign::Justify => 0.0,
                TextAlign::Center => room / 2.0,
                TextAlign::End | TextAlign::Right => room,
            };
            let at = cx + CELL_PAD + indent;
            let carets = Carets::Text { shaped: line.clone(), line_h: rh };
            placed.push(Placed { block, rect: [x + at, y + ry, line.width.min(inner_w), rh], plain: cell.base, carets });
            if cell.text.trim().is_empty() {
                continue;
            }
            let in_code = chips(cell, 0..cell.text.len(), &line);
            // Only what the cell has room for.
            let shown: Vec<_> = in_code.into_iter().filter(|c| c.0 < inner_w).map(|c| (c.0, 0, c.2.min(inner_w - c.0))).collect();
            kids.extend(chip_quads(&shown, at, ry, style.font_size, rh, p));
            let dy = ((rh - style.font_size * secant::text::LINE_HEIGHT) / 2.0).round();
            let mut e = rich_text(cell.text.as_str(), painted(&look, p.link))
                .font_size(style.font_size)
                .width(inner_w)
                .truncate()
                .text_align(align)
                .ink(Ink::Primary)
                .offset(cx + CELL_PAD, ry + dy);
            if r == 0 {
                e = e.weight(600.0);
            }
            kids.push(e);
        }
    }
    stack().size(t.w, t.h).offset(x, y).radius(6.0).hairline(Tok::Border).clip().children(kids)
}
