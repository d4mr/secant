//! Block layout: a segment's nodes to positioned items at a width.
//!
//! Text is wrapped here, not by the text element: each logical line is
//! shaped once as one line (`text::shape_rich_line`), and broken greedily
//! at word boundaries using the shaped caret positions. Each wrapped line
//! becomes its own single-line rich text item. That makes a block's height
//! exact without a layout pass (what virtualization and scroll anchoring
//! need) and gives every line the caret positions that pointer selection
//! needs. Code blocks and tables are laid out by count (lines, rows) and
//! build only their visible lines and rows in the view.

use std::collections::HashMap;
use std::ops::Range;

use secant::text::{Font, Span, shape_rich_line};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deco {
    Underline,
    Strike,
}

/// One wrapped line of text.
#[derive(Clone, Debug)]
pub(crate) struct TextItem {
    pub x: f32,
    pub y: f32,
    pub h: f32,
    pub text: String,
    pub spans: Vec<Span>,
    pub size: f32,
    pub weight: f32,
    pub ink: Paint,
    /// Plain-text offset of `text[0]` in the segment.
    pub plain: usize,
    /// The x of every byte boundary of `text` (continuation bytes repeat
    /// the previous boundary), relative to `x`; `text.len() + 1` entries.
    pub xs: Vec<f32>,
    pub deco: Vec<(f32, f32, Deco)>,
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
            Item::Text(t) => (t.y, t.y + t.h),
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

/// The caret x of every byte boundary of a line of text, shaped as one line.
pub(crate) fn measure(text: &str, spans: &[Span], size: f32, weight: f32) -> Vec<f32> {
    let len = text.len();
    let mut xs = vec![f32::NAN; len + 1];
    if len == 0 {
        xs[0] = 0.0;
        return xs;
    }
    let shaped = shape_rich_line(text, spans, Font::System, size, weight);
    for e in &shaped.edges {
        let b = e.byte as usize;
        if e.line == 0 && b <= len && text.is_char_boundary(b) && e.x.is_finite() {
            xs[b] = e.x;
        }
    }
    if xs[0].is_nan() {
        xs[0] = 0.0;
    }
    if xs[len].is_nan() {
        xs[len] = shaped.width.max(0.0);
    }
    // Fill gaps: continuation bytes repeat the boundary before them; a
    // boundary the shaper skipped (inside a cluster) does too.
    let mut last = 0.0;
    for x in xs.iter_mut() {
        if x.is_nan() {
            *x = last;
        } else {
            last = *x;
        }
    }
    xs
}

fn is_wide(c: char) -> bool {
    c.width().unwrap_or(1) >= 2
}

/// Where a line may break: byte offsets in ascending order, ending with
/// `text.len()`.
fn break_points(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    for (i, c) in text.char_indices() {
        if let Some(p) = prev {
            let after_space = p.is_whitespace() && !c.is_whitespace();
            let cjk = (is_wide(p) || is_wide(c)) && !c.is_whitespace() && !p.is_whitespace();
            let after_dash = (p == '-' || p == '/') && c.is_alphanumeric();
            if after_space || cjk || after_dash {
                out.push(i);
            }
        }
        prev = Some(c);
    }
    out.push(text.len());
    out
}

/// Greedy line breaking of one logical line at `width`, given the caret x
/// of every byte boundary. Trailing spaces hang past the edge; a word
/// longer than the width breaks between characters.
pub(crate) fn wrap(text: &str, xs: &[f32], width: f32) -> Vec<Range<usize>> {
    let len = text.len();
    if len == 0 {
        return vec![0..0];
    }
    let width = width.max(1.0);
    let points = break_points(text);
    let trimmed = |a: usize, b: usize| a + text[a..b].trim_end().len();
    let mut out = Vec::new();
    let mut a = 0;
    let mut k = 0;
    while a < len {
        while k < points.len() && points[k] <= a {
            k += 1;
        }
        let mut best = None;
        let mut j = k;
        while j < points.len() {
            let b = points[j];
            if xs[trimmed(a, b)] - xs[a] <= width + 0.5 {
                best = Some(b);
                j += 1;
            } else {
                break;
            }
        }
        let b = match best {
            Some(b) => b,
            None => {
                // No break fits: break between characters, at least one.
                let mut b = a;
                for (i, c) in text[a..].char_indices() {
                    let end = a + i + c.len_utf8();
                    if xs[end] - xs[a] > width && b > a {
                        break;
                    }
                    b = end;
                }
                b
            }
        };
        out.push(a..b);
        a = b;
    }
    out
}

const STRONG: f32 = 600.0;

/// Spans that change shaping (weight, slant) for a range of an inline.
fn shape_spans(inline: &Inline, range: Range<usize>) -> Vec<Span> {
    let mut out = Vec::new();
    for run in &inline.runs {
        let s = run.range.start.max(range.start);
        let e = run.range.end.min(range.end);
        if s >= e {
            continue;
        }
        let mut span = Span::new(s - range.start..e - range.start);
        if run.style.has(Style::STRONG) {
            span = span.weight(STRONG);
        }
        if run.style.has(Style::EM) {
            span = span.italic();
        }
        if span.weight.is_some() || span.italic {
            out.push(span);
        }
    }
    out
}

/// The spans an inline's runs draw with over `range` (relative to it).
pub(crate) fn draw_spans(inline: &Inline, range: Range<usize>) -> Vec<Span> {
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
            span = span.ink(Ink::Accent);
        } else if st.has(Style::IMAGE) || st.has(Style::HTML) {
            span = span.ink(Ink::Faint);
        }
        if st.has(Style::CODE) {
            // Code is primary ink on its chip wherever it sits, links
            // included (their underline marks them): quiet and accent inks
            // lose too much contrast on the chip.
            span = span.ink(Ink::Primary);
            span = span.background(Tok::Hover);
        }
        out.push(span);
    }
    out
}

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
}

impl Ctx<'_> {
    fn body(&self, ink: Paint) -> Text {
        Text { size: self.style.font_size, line_h: self.style.line_height, weight: 400.0, ink }
    }

    /// Wrap an inline at `x`, `width` from `y`; returns the y below it.
    fn inline(&mut self, inline: &Inline, t: Text, x: f32, width: f32, mut y: f32) -> f32 {
        let text = &inline.text;
        let mut start = 0;
        loop {
            let end = text[start..].find('\n').map(|i| start + i).unwrap_or(text.len());
            let line = &text[start..end];
            let xs = measure(line, &shape_spans(inline, start..end), t.size, t.weight);
            for r in wrap(line, &xs, width) {
                let x0 = xs[r.start];
                let local: Vec<f32> = xs[r.start..=r.end].iter().map(|v| v - x0).collect();
                let abs = start + r.start..start + r.end;
                let mut deco = Vec::new();
                for run in &inline.runs {
                    let s = run.range.start.max(abs.start);
                    let e = run.range.end.min(abs.end);
                    if s >= e {
                        continue;
                    }
                    let (a, b) = (local[s - abs.start], local[e - abs.start]);
                    if run.style.has(Style::LINK) {
                        deco.push((a, b, Deco::Underline));
                    }
                    if run.style.has(Style::STRIKE) {
                        deco.push((a, b, Deco::Strike));
                    }
                }
                self.items.push(Item::Text(TextItem {
                    x,
                    y,
                    h: t.line_h,
                    text: text[abs.clone()].to_string(),
                    spans: draw_spans(inline, abs.clone()),
                    size: t.size,
                    weight: t.weight,
                    ink: t.ink,
                    plain: inline.base + abs.start,
                    xs: local,
                    deco,
                }));
                y += t.line_h;
            }
            if end >= text.len() {
                break;
            }
            start = end + 1;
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
                let t = Text { size: size.round(), line_h: line_h.round(), weight, ink };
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
                    let xs = measure(&marker, &[], s.font_size, 400.0);
                    let w = xs.last().copied().unwrap_or(0.0);
                    let mx = cx - 8.0 - w;
                    self.items.push(Item::Text(TextItem {
                        x: mx,
                        y: top,
                        h: first_h,
                        text: marker,
                        spans: Vec::new(),
                        size: s.font_size,
                        weight: 400.0,
                        ink: Paint::Ink(Ink::Quiet),
                        plain: usize::MAX,
                        xs,
                        deco: Vec::new(),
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
                    let xs = measure(&cell.text, &shape_spans(cell, 0..cell.text.len()), s.font_size, 400.0);
                    w[c] = w[c].max(xs.last().copied().unwrap_or(0.0));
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
