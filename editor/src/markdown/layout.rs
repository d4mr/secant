//! Block layout: a segment's nodes to positioned items at a width.
//!
//! A paragraph is one text element, wrapped by core. The same call that the
//! element makes ([`shape_rich_wrapped`]) says here where it breaks, so a
//! block's height is exact without a layout pass (what virtualization and
//! scroll anchoring need), and pointer selection reads its caret positions.
//! Code blocks and tables are laid out by count (lines, rows) and build only
//! their visible lines and rows in the view.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use secant::text::{Font, ShapedText, Span, shape_line_in, shape_rich_line, shape_rich_wrapped};
use secant::theme::{Ink, Paint, Tok};
use unicode_width::UnicodeWidthChar;

use crate::buffer::Buffer;
use crate::markdown::model::{Align, Code, Inline, List, Node, Style, Table};
use crate::syntax::{Highlighter, Language};

/// How a markdown view looks.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownStyle {
    /// Body text size and line height.
    pub font_size: f32,
    pub line_height: f32,
    pub code_size: f32,
    pub code_line_height: f32,
    /// Space around the content.
    pub padding: f32,
    /// The longest a line of prose gets; the content is left-aligned.
    pub max_width: f32,
    /// Space after each top-level block.
    pub block_gap: f32,
    pub surface: Tok,
    /// Wrap long code lines instead of scrolling them sideways.
    pub wrap_code: bool,
}

impl Default for MarkdownStyle {
    fn default() -> Self {
        MarkdownStyle {
            font_size: 14.0,
            line_height: 22.0,
            code_size: 12.5,
            code_line_height: 19.0,
            padding: 20.0,
            max_width: 760.0,
            block_gap: 14.0,
            surface: Tok::Surface,
            wrap_code: false,
        }
    }
}

impl MarkdownStyle {
    pub(crate) fn code_header(&self) -> f32 {
        30.0
    }
    pub(crate) fn code_pad(&self) -> f32 {
        12.0
    }
    pub(crate) fn row_height(&self) -> f32 {
        (self.line_height + 8.0).round()
    }
}

/// One line of the source's text, wrapped at `w`.
#[derive(Clone, Debug)]
pub(crate) struct TextItem {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// From one line to the next.
    pub line_h: f32,
    pub text: String,
    pub spans: Vec<Span>,
    pub size: f32,
    pub weight: f32,
    pub ink: Paint,
    /// Plain-text offset of `text[0]` in the segment; `usize::MAX` for a
    /// list's marker, which is not part of the text.
    pub plain: usize,
    pub shaped: Rc<ShapedText>,
    /// Inline code: `[x, line, width]`.
    pub chips: Vec<(f32, usize, f32)>,
    /// A heading, and its level.
    pub heading: Option<u8>,
    /// Another item's text goes on from this one's.
    pub continues: bool,
}

impl TextItem {
    pub fn height(&self) -> f32 {
        self.shaped.lines.len() as f32 * self.line_h
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CodeItem {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Which code block of the segment (pre-order).
    pub ordinal: usize,
    pub rows: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct TableItem {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub ordinal: usize,
    /// Column left edges and widths, relative to `x`.
    pub cols: Vec<(f32, f32)>,
    pub aligns: Vec<Align>,
    /// Body rows (the head is one more row on top).
    pub rows: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum Item {
    Text(TextItem),
    Quad { x: f32, y: f32, w: f32, h: f32, paint: Paint, radius: f32 },
    Check { x: f32, y: f32, size: f32, checked: bool },
    Code(CodeItem),
    Table(TableItem),
}

impl Item {
    /// Vertical extent, for culling.
    pub fn span(&self) -> (f32, f32) {
        match self {
            Item::Text(t) => (t.y, t.y + t.height()),
            Item::Quad { y, h, .. } => (*y, *y + *h),
            Item::Check { y, size, .. } => (*y, *y + *size),
            Item::Code(c) => (c.y, c.y + c.h),
            Item::Table(t) => (t.y, t.y + t.h),
        }
    }
}

/// A segment laid out at a width: items relative to its top-left.
#[derive(Clone, Debug, Default)]
pub(crate) struct BlockLayout {
    pub height: f32,
    pub items: Vec<Item>,
}

// ---------------------------------------------------------------------------
// Per-block caches that outlive a layout: highlighted code (appended to as
// a fence streams) and table column widths (fixed once measured).

pub(crate) struct CodeCache {
    pub info: String,
    pub diff: bool,
    /// Bytes of the code text absorbed into `buffer`.
    absorbed: usize,
    /// The last bytes absorbed, to notice a text that did not just grow.
    sample: String,
    pub buffer: Buffer,
    pub highlighter: Highlighter,
    /// Characters (columns) per line.
    pub line_cols: Vec<u32>,
}

impl CodeCache {
    fn new(code: &Code) -> CodeCache {
        let lang = code.lang().to_ascii_lowercase();
        let diff = matches!(lang.as_str(), "diff" | "patch" | "udiff");
        let language = Language::from_name(&lang);
        let buffer = Buffer::new("");
        let highlighter = Highlighter::new(&buffer, language);
        let mut cache = CodeCache {
            info: code.info.clone(),
            diff,
            absorbed: 0,
            sample: String::new(),
            buffer,
            highlighter,
            line_cols: vec![0],
        };
        cache.absorb(&code.text);
        cache
    }

    fn absorb(&mut self, text: &str) {
        let new = &text[self.absorbed..];
        if new.is_empty() {
            return;
        }
        self.buffer.append(new);
        self.highlighter.sync(&self.buffer);
        for c in new.chars() {
            if c == '\n' {
                self.line_cols.push(0);
            } else if let Some(last) = self.line_cols.last_mut() {
                *last += c.width().unwrap_or(0) as u32;
            }
        }
        self.absorbed = text.len();
        let mut s = text.len().saturating_sub(48);
        while !text.is_char_boundary(s) {
            s += 1;
        }
        self.sample = text[s..].to_string();
    }

    /// Bring the cache up to `code`; false if it has to be rebuilt.
    fn sync(&mut self, code: &Code) -> bool {
        if code.info != self.info || code.text.len() < self.absorbed {
            return false;
        }
        let start = self.absorbed - self.sample.len();
        if code.text.get(start..self.absorbed) != Some(self.sample.as_str()) {
            return false;
        }
        self.absorb(&code.text);
        true
    }

    /// Lines shown: a final newline does not start a shown line.
    pub fn lines(&self) -> usize {
        let n = self.line_cols.len();
        if n > 1 && self.line_cols[n - 1] == 0 && !self.buffer.is_empty() { n - 1 } else { n }
    }

    pub fn max_cols(&self) -> u32 {
        self.line_cols.iter().copied().max().unwrap_or(0)
    }

    /// Rows each line takes when wrapped at `cols`.
    pub fn rows_at(&self, line: usize, cols: Option<u32>) -> u32 {
        match cols {
            Some(c) if c > 0 => self.line_cols.get(line).map(|&w| w.div_ceil(c).max(1)).unwrap_or(1),
            _ => 1,
        }
    }
}

#[derive(Default)]
pub(crate) struct BlockCaches {
    pub codes: Vec<CodeCache>,
    /// Column widths and how many body rows they were measured over.
    pub widths: Vec<(usize, Vec<f32>)>,
}

impl BlockCaches {
    pub fn code(&mut self, ordinal: usize, code: &Code) -> &mut CodeCache {
        if ordinal < self.codes.len() {
            if !self.codes[ordinal].sync(code) {
                self.codes[ordinal] = CodeCache::new(code);
            }
        } else {
            while self.codes.len() < ordinal {
                self.codes.push(CodeCache::new(&Code::default()));
            }
            self.codes.push(CodeCache::new(code));
        }
        &mut self.codes[ordinal]
    }
}

pub(crate) type Caches = HashMap<usize, BlockCaches>;

// ---------------------------------------------------------------------------
// Text.

const STRONG: f32 = 600.0;

/// The spans an inline's runs draw with over `range` (relative to it).
/// Inline code has no background here: its chip is drawn under the text,
/// rounded and no higher than the letters need.
pub(crate) fn spans(inline: &Inline, range: Range<usize>) -> Vec<Span> {
    let mut out = Vec::new();
    for run in &inline.runs {
        let s = run.range.start.max(range.start);
        let e = run.range.end.min(range.end);
        if s >= e {
            continue;
        }
        let mut span = Span::new(s - range.start..e - range.start);
        let st = run.style;
        if st.has(Style::STRONG) {
            span = span.weight(STRONG);
        }
        if st.has(Style::EM) {
            span = span.italic();
        }
        if st.has(Style::LINK) {
            span = span.ink(Ink::Accent).underline(Ink::Accent);
        } else if st.has(Style::IMAGE) || st.has(Style::HTML) {
            span = span.ink(Ink::Faint);
        }
        if st.has(Style::STRIKE) {
            span = span.strikethrough();
        }
        if st.has(Style::CODE) {
            // Code is primary ink on its chip wherever it sits, links
            // included (their underline marks them): quiet and accent inks
            // lose too much contrast on the chip.
            span = span.ink(Ink::Primary).font(Font::Mono);
        }
        out.push(span);
    }
    out
}

/// Where the inline code of `range` stands in `shaped`.
pub(crate) fn chips(inline: &Inline, range: Range<usize>, shaped: &ShapedText) -> Vec<(f32, usize, f32)> {
    let mut out = Vec::new();
    for run in inline.runs.iter().filter(|run| run.style.has(Style::CODE)) {
        let (s, e) = (run.range.start.max(range.start), run.range.end.min(range.end));
        if s < e {
            shaped.range_rects(s - range.start..e - range.start, |line, r| out.push((r[0], line, r[2])));
        }
    }
    out
}

/// Lines in one item. A longer text (a pasted log, a minified file) is cut
/// where a line ends, so only what is in view is drawn.
const ITEM_LINES: usize = 120;

// ---------------------------------------------------------------------------
// Blocks.

struct Ctx<'a> {
    style: &'a MarkdownStyle,
    caches: &'a mut BlockCaches,
    items: Vec<Item>,
    code_ordinal: usize,
    table_ordinal: usize,
}

#[derive(Clone, Copy)]
struct Text {
    size: f32,
    line_h: f32,
    weight: f32,
    ink: Paint,
    heading: Option<u8>,
}

impl Ctx<'_> {
    fn body(&self, ink: Paint) -> Text {
        Text { size: self.style.font_size, line_h: self.style.line_height, weight: 400.0, ink, heading: None }
    }

    /// Wrap an inline at `x`, `width` from `y`; returns the y below it.
    fn inline(&mut self, inline: &Inline, t: Text, x: f32, width: f32, mut y: f32) -> f32 {
        let text = &inline.text;
        let mut start = 0;
        loop {
            let end = text[start..].find('\n').map(|i| start + i).unwrap_or(text.len());
            y = self.line(inline, start..end, t, x, width, y);
            if end >= text.len() {
                break;
            }
            start = end + 1;
        }
        y
    }

    /// Wrap one line of the source's text.
    fn line(&mut self, inline: &Inline, range: Range<usize>, t: Text, x: f32, width: f32, mut y: f32) -> f32 {
        let shape = |range: Range<usize>| {
            let spans = spans(inline, range.clone());
            (shape_rich_wrapped(&inline.text[range], &spans, Font::System, t.size, t.weight, width), spans)
        };
        let mut whole = Some(shape(range.clone()));
        let shaped = &whole.as_ref().expect("just made").0;
        // Where its pieces end: a piece wraps as it does in the whole.
        let mut ends: Vec<usize> = (1..shaped.lines.len().div_ceil(ITEM_LINES))
            .filter_map(|k| {
                let line = (k * ITEM_LINES) as u32;
                let from = shaped.edges.partition_point(|e| e.line < line);
                shaped.edges[from..].iter().take_while(|e| e.line == line).map(|e| range.start + e.byte as usize).min()
            })
            .collect();
        ends.push(range.end);
        let one = ends.len() == 1;
        let mut start = range.start;
        for end in ends {
            let (shaped, spans) = whole.take().filter(|_| one).unwrap_or_else(|| shape(start..end));
            let item = TextItem {
                x,
                y,
                w: width,
                line_h: t.line_h,
                text: inline.text[start..end].to_string(),
                chips: chips(inline, start..end, &shaped),
                spans,
                size: t.size,
                weight: t.weight,
                ink: t.ink,
                plain: inline.base + start,
                shaped: Rc::new(shaped),
                heading: t.heading,
                continues: end < range.end,
            };
            y += item.height();
            self.items.push(Item::Text(item));
            start = end;
        }
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn nodes(&mut self, nodes: &[Node], x: f32, width: f32, mut y: f32, ink: Paint, gap: f32, top: bool) -> f32 {
        for (i, node) in nodes.iter().enumerate() {
            if i > 0 {
                y += gap;
            }
            y = self.node(node, x, width, y, ink, top && i == 0);
        }
        y
    }

    fn node(&mut self, node: &Node, x: f32, width: f32, y: f32, ink: Paint, first: bool) -> f32 {
        let s = self.style;
        match node {
            Node::Paragraph(inline) => self.inline(inline, self.body(ink), x, width, y),
            Node::Html(inline) => {
                let t = Text { ink: Paint::Ink(Ink::Faint), ..self.body(ink) };
                self.inline(inline, t, x, width, y)
            }
            Node::Heading { level, text } => {
                let (size, line_h, weight, top) = match level {
                    1 => (s.font_size * 1.6, s.line_height * 1.45, 650.0, 10.0),
                    2 => (s.font_size * 1.3, s.line_height * 1.25, 650.0, 8.0),
                    3 => (s.font_size * 1.12, s.line_height * 1.1, 620.0, 4.0),
                    4 => (s.font_size, s.line_height, 620.0, 2.0),
                    _ => (s.font_size * 0.93, s.line_height, 600.0, 0.0),
                };
                let ink = if *level >= 5 { Paint::Ink(Ink::Quiet) } else { ink };
                let y = if first { y } else { y + top };
                let t = Text { size: size.round(), line_h: line_h.round(), weight, ink, heading: Some(*level) };
                self.inline(text, t, x, width, y)
            }
            Node::Code(code) => {
                let ordinal = self.code_ordinal;
                self.code_ordinal += 1;
                let cache = self.caches.code(ordinal, code);
                let wrap_cols = s.wrap_code.then(|| {
                    let cell = secant::text::mono_advance(s.code_size, 400.0).unwrap_or(s.code_size * 0.6);
                    ((width - 2.0 * s.code_pad()) / cell).floor().max(1.0) as u32
                });
                let rows: usize = match wrap_cols {
                    Some(_) => (0..cache.lines()).map(|l| cache.rows_at(l, wrap_cols) as usize).sum(),
                    None => cache.lines(),
                };
                let h = s.code_header() + rows as f32 * s.code_line_height + s.code_pad();
                self.items.push(Item::Code(CodeItem { x, y, w: width, h, ordinal, rows }));
                y + h
            }
            Node::Quote(children) => {
                let inner = 16.0;
                let start = y;
                let quiet = Paint::Ink(Ink::Quiet);
                let end = self.nodes(children, x + inner, (width - inner).max(40.0), y, quiet, 8.0, false);
                self.items.push(Item::Quad { x: x + 1.0, y: start + 2.0, w: 3.0, h: (end - start - 4.0).max(0.0), paint: Paint::Tok(Tok::Border), radius: 1.5 });
                end
            }
            Node::List(list) => self.list(list, x, width, y, ink, 0),
            Node::Table(table) => {
                let ordinal = self.table_ordinal;
                self.table_ordinal += 1;
                self.table(table, ordinal, x, width, y)
            }
            Node::Rule => {
                let h = 20.0;
                self.items.push(Item::Quad { x, y: y + h / 2.0, w: width, h: 1.0, paint: Paint::Tok(Tok::Border), radius: 0.0 });
                y + h
            }
        }
    }

    fn list(&mut self, list: &List, x: f32, width: f32, mut y: f32, ink: Paint, depth: usize) -> f32 {
        let s = self.style;
        let indent = match list.start {
            Some(start) => {
                let last = start.saturating_add(list.items.len() as u64);
                let digits = last.max(1).ilog10() as f32 + 1.0;
                (digits * s.font_size * 0.62 + 12.0).max(24.0)
            }
            None => 22.0,
        };
        let gap = if list.tight { 3.0 } else { 8.0 };
        for (i, item) in list.items.iter().enumerate() {
            if i > 0 {
                y += gap;
            }
            let top = y;
            let cx = x + indent;
            let cw = (width - indent).max(40.0);
            let first_h = match item.children.first() {
                Some(Node::Heading { .. }) | None => s.line_height,
                _ => s.line_height,
            };
            // The marker, on the first line.
            match item.task {
                Some(checked) => {
                    let size = 14.0;
                    self.items.push(Item::Check { x: cx - indent + (indent - size) - 8.0, y: top + (first_h - size) / 2.0, size, checked });
                }
                None => {
                    let marker = match list.start {
                        Some(start) => format!("{}.", start.saturating_add(i as u64)),
                        None => ["•", "◦", "▪"][depth.min(2)].to_string(),
                    };
                    let shaped = shape_line_in(&marker, Font::System, s.font_size, 400.0);
                    let w = shaped.width;
                    self.items.push(Item::Text(TextItem {
                        x: cx - 8.0 - w,
                        y: top,
                        w: w + 1.0,
                        line_h: first_h,
                        text: marker,
                        spans: Vec::new(),
                        size: s.font_size,
                        weight: 400.0,
                        ink: Paint::Ink(Ink::Quiet),
                        plain: usize::MAX,
                        shaped: Rc::new(shaped),
                        chips: Vec::new(),
                        heading: None,
                        continues: false,
                    }));
                }
            }
            let mut cy = top;
            for (k, child) in item.children.iter().enumerate() {
                if k > 0 {
                    cy += gap.max(6.0);
                }
                cy = match child {
                    Node::List(inner) => self.list(inner, cx, cw, cy, ink, depth + 1),
                    _ => self.node(child, cx, cw, cy, ink, k == 0),
                };
            }
            y = if item.children.is_empty() { top + s.line_height } else { cy };
        }
        y
    }

    fn table(&mut self, table: &Table, ordinal: usize, x: f32, width: f32, y: f32) -> f32 {
        let s = self.style;
        let ncols = table.head.len().clamp(1, MAX_COLUMNS);
        while self.caches.widths.len() <= ordinal {
            self.caches.widths.push((0, Vec::new()));
        }
        let sample = table.rows.len().min(SAMPLE_ROWS);
        let (measured, natural) = &self.caches.widths[ordinal];
        let natural = if *measured >= sample && natural.len() == ncols {
            natural.clone()
        } else {
            let mut w = vec![0.0f32; ncols];
            for row in std::iter::once(&table.head).chain(table.rows.iter().take(SAMPLE_ROWS)) {
                for (c, cell) in row.iter().take(ncols).enumerate() {
                    let line = shape_rich_line(&cell.text, &spans(cell, 0..cell.text.len()), Font::System, s.font_size, 400.0);
                    w[c] = w[c].max(line.width);
                }
            }
            let natural: Vec<f32> = w.iter().map(|w| (w + 2.0 * CELL_PAD + 2.0).min(420.0)).collect();
            self.caches.widths[ordinal] = (sample, natural.clone());
            natural
        };
        let total: f32 = natural.iter().sum();
        let widths: Vec<f32> = if total <= width {
            natural
        } else {
            let min = 56.0;
            let scale = (width - min * ncols as f32).max(0.0) / (total - min * ncols as f32).max(1.0);
            natural.iter().map(|w| min + (w - min).max(0.0) * scale.min(1.0)).collect()
        };
        let mut cols = Vec::with_capacity(ncols);
        let mut cx = 0.0;
        for w in &widths {
            cols.push((cx, *w));
            cx += w;
        }
        let w = cx.min(width).max(1.0);
        let h = (table.rows.len() + 1) as f32 * s.row_height() + 1.0;
        let aligns = (0..ncols).map(|c| table.aligns.get(c).copied().unwrap_or(Align::None)).collect();
        self.items.push(Item::Table(TableItem { x, y, w, h, ordinal, cols, aligns, rows: table.rows.len() }));
        y + h
    }
}

/// Columns drawn; more are cut (hostile tables).
pub(crate) const MAX_COLUMNS: usize = 32;
/// Body rows measured for column widths: widths are fixed after these, so a
/// streaming table's columns do not shift as rows arrive.
pub(crate) const SAMPLE_ROWS: usize = 32;
pub(crate) const CELL_PAD: f32 = 10.0;

/// Lay out a segment's nodes at `width`.
pub(crate) fn layout(nodes: &[Node], width: f32, style: &MarkdownStyle, caches: &mut BlockCaches, first: bool) -> BlockLayout {
    let mut cx = Ctx { style, caches, items: Vec::new(), code_ordinal: 0, table_ordinal: 0 };
    let end = cx.nodes(nodes, 0.0, width, 0.0, Paint::Ink(Ink::Primary), style.block_gap, first);
    let height = if nodes.is_empty() { 0.0 } else { end + style.block_gap };
    BlockLayout { height, items: cx.items }
}

/// The `k`th code block of `nodes`, in the order layout numbers them.
pub(crate) fn nth_code(nodes: &[Node], k: usize) -> Option<&Code> {
    fn walk<'a>(nodes: &'a [Node], k: &mut usize) -> Option<&'a Code> {
        for n in nodes {
            match n {
                Node::Code(c) => {
                    if *k == 0 {
                        return Some(c);
                    }
                    *k -= 1;
                }
                Node::Quote(children) => {
                    if let Some(c) = walk(children, k) {
                        return Some(c);
                    }
                }
                Node::List(l) => {
                    for item in &l.items {
                        if let Some(c) = walk(&item.children, k) {
                            return Some(c);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    let mut k = k;
    walk(nodes, &mut k)
}

/// The `k`th table of `nodes`, in the order layout numbers them.
pub(crate) fn nth_table(nodes: &[Node], k: usize) -> Option<&Table> {
    fn walk<'a>(nodes: &'a [Node], k: &mut usize) -> Option<&'a Table> {
        for n in nodes {
            match n {
                Node::Table(t) => {
                    if *k == 0 {
                        return Some(t);
                    }
                    *k -= 1;
                }
                Node::Quote(children) => {
                    if let Some(t) = walk(children, k) {
                        return Some(t);
                    }
                }
                Node::List(l) => {
                    for item in &l.items {
                        if let Some(t) = walk(&item.children, k) {
                            return Some(t);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    let mut k = k;
    walk(nodes, &mut k)
}
