//! Streaming markdown: text arrives in chunks at the end, and only the
//! trailing blocks that can still change are parsed again.
//!
//! # How it stays incremental
//!
//! CommonMark's block structure is decided line by line, and a block that
//! has been closed by a later line never reopens. So once a second
//! top-level block has *started* (on a complete line), everything before
//! it is final. [`Markdown`] keeps:
//!
//! * **done** segments: one top-level block each, parsed once, never again;
//! * a **tail** (from the start of the last top-level block to the end),
//!   re-parsed per chunk with `pulldown-cmark`, split at its own top-level
//!   block starts into **live** segments.
//!
//! Two blocks can grow without bound and get a per-line fast path instead
//! of a re-parse: an open fenced code block (each new line is checked for
//! the closing fence and appended) and a table (each new line is checked,
//! by parsing the header, the delimiter row and that one line, for whether
//! it is another row). Everything else (a paragraph, a list, a quote still
//! growing) is re-parsed whole while it is the tail; those are small in
//! practice.
//!
//! Every segment is parsed on its own (`pulldown-cmark` over its source
//! alone), so what a block looks like depends only on its own text, not on
//! how the stream was chunked: feeding a document in any chunking gives the
//! same blocks as feeding it at once (`tests/markdown.rs` checks this for
//! random chunkings, and checks both against parsing the whole document).
//! The one thing that is not global as a result: a reference-style link
//! resolves only against definitions in its own top-level block.
//!
//! # Mid-stream rendering
//!
//! While the stream is open, the last live segment is parsed with its
//! unfinished inline markup closed optimistically (`**bol` is shown as
//! bold `bol`, an open backtick as code, a half-typed delimiter at the
//! very end is hidden), so text does not flip between literal and styled
//! as its closing delimiter arrives. [`Markdown::finish`] turns that off.

use std::borrow::Cow;
use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Inline styles, as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style(pub u8);

impl Style {
    pub const EM: u8 = 1;
    pub const STRONG: u8 = 2;
    pub const CODE: u8 = 4;
    pub const STRIKE: u8 = 8;
    pub const LINK: u8 = 16;
    pub const IMAGE: u8 = 32;
    pub const HTML: u8 = 64;

    pub fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// A styled byte range of an [`Inline`]'s text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    pub style: Style,
    /// Index into [`Inline::links`].
    pub link: Option<u16>,
}

/// Inline content flattened to text plus styled runs: what a rich text
/// element draws. Soft breaks are spaces; hard breaks are `\n`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    /// Sorted, non-overlapping; unstyled text has no run.
    pub runs: Vec<Run>,
    pub links: Vec<String>,
    /// Where this text starts in its segment's plain text.
    pub base: usize,
}

/// Column alignment of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// A fenced or indented code block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Code {
    /// The info string of a fence (`rust`, `diff`, `ts title="x"`), empty
    /// for an indented block.
    pub info: String,
    /// The code, each line ending in `\n` (the last one may not, mid-stream).
    pub text: String,
    pub base: usize,
}

impl Code {
    /// The first word of the info string.
    pub fn lang(&self) -> &str {
        self.info.split(|c: char| c.is_whitespace() || c == ',' || c == '{').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// The first number of an ordered list.
    pub start: Option<u64>,
    /// No blank lines between items (no paragraph spacing).
    pub tight: bool,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// `Some(checked)` for a task item.
    pub task: Option<bool>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub aligns: Vec<Align>,
    pub head: Vec<Inline>,
    pub rows: Vec<Vec<Inline>>,
}

/// A block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Heading { level: u8, text: Inline },
    Paragraph(Inline),
    Code(Code),
    Quote(Vec<Node>),
    List(List),
    Table(Table),
    Rule,
    /// A raw HTML block, shown as quiet text.
    Html(Inline),
}

/// One top-level block (rarely more, see [`Markdown`]) and the source it
/// came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// Byte range in [`Markdown::source`]: from the block's first line to
    /// the next block's first line (blank lines between belong to the
    /// earlier block).
    pub range: Range<usize>,
    pub nodes: Vec<Node>,
    /// The text of every node in order, for copying: inline text, code,
    /// table cells (tab-separated). Units are separated by `\n`. `None`
    /// for a live code block or table, whose plain text is derived on
    /// demand (it grows per line).
    plain: Option<String>,
}

impl Segment {
    fn parsed(range: Range<usize>, src: &str) -> Segment {
        let mut nodes = parse_nodes(src);
        let plain = assign_bases(&mut nodes);
        Segment { range, nodes, plain: Some(plain) }
    }

    /// The segment's plain text (see the field docs).
    pub fn plain(&self) -> Cow<'_, str> {
        match &self.plain {
            Some(p) => Cow::Borrowed(p.as_str()),
            None => {
                let mut nodes = self.nodes.clone();
                Cow::Owned(assign_bases(&mut nodes))
            }
        }
    }
}

/// Parse markdown into blocks, the way every segment is parsed.
pub fn parse_nodes(src: &str) -> Vec<Node> {
    let mut b = TreeBuilder::default();
    for event in Parser::new_ext(src, options()) {
        b.event(event);
    }
    b.finish()
}

/// Give every text unit its offset in the plain text, and return it.
pub(crate) fn assign_bases(nodes: &mut [Node]) -> String {
    let mut plain = String::new();
    assign(nodes, &mut plain);
    plain
}

fn unit(plain: &mut String) -> usize {
    if !plain.is_empty() {
        plain.push('\n');
    }
    plain.len()
}

fn assign(nodes: &mut [Node], plain: &mut String) {
    for node in nodes {
        match node {
            Node::Heading { text, .. } | Node::Paragraph(text) | Node::Html(text) => {
                text.base = unit(plain);
                plain.push_str(&text.text);
            }
            Node::Code(code) => {
                code.base = unit(plain);
                plain.push_str(code.text.strip_suffix('\n').unwrap_or(&code.text));
            }
            Node::Quote(children) => assign(children, plain),
            Node::List(list) => {
                for item in &mut list.items {
                    assign(&mut item.children, plain);
                }
            }
            Node::Table(table) => {
                assign_row(&mut table.head, plain);
                for row in &mut table.rows {
                    assign_row(row, plain);
                }
            }
            Node::Rule => {}
        }
    }
}

fn assign_row(row: &mut [Inline], plain: &mut String) {
    for (i, cell) in row.iter_mut().enumerate() {
        if i == 0 {
            unit(plain);
        } else {
            plain.push('\t');
        }
        cell.base = plain.len();
        plain.push_str(&cell.text);
    }
}

// ---------------------------------------------------------------------------
// Events to blocks.

#[derive(Default)]
struct InlineB {
    inline: Inline,
    em: u32,
    strong: u32,
    strike: u32,
    links: Vec<u16>,
    image: u32,
}

impl InlineB {
    fn style(&self) -> Style {
        let mut s = 0;
        if self.em > 0 {
            s |= Style::EM;
        }
        if self.strong > 0 {
            s |= Style::STRONG;
        }
        if self.strike > 0 {
            s |= Style::STRIKE;
        }
        if !self.links.is_empty() {
            s |= Style::LINK;
        }
        if self.image > 0 {
            s |= Style::IMAGE;
        }
        Style(s)
    }

    fn push(&mut self, text: &str, extra: u8) {
        if text.is_empty() {
            return;
        }
        let style = Style(self.style().0 | extra);
        let link = self.links.last().copied();
        let start = self.inline.text.len();
        self.inline.text.push_str(text);
        let end = self.inline.text.len();
        if style.0 == 0 && link.is_none() {
            return;
        }
        if let Some(last) = self.inline.runs.last_mut()
            && last.range.end == start
            && last.style == style
            && last.link == link
        {
            last.range.end = end;
            return;
        }
        self.inline.runs.push(Run { range: start..end, style, link });
    }

    fn event(&mut self, event: &Event) {
        match event {
            Event::Text(t) => self.push(t, 0),
            Event::Code(t) => self.push(t, Style::CODE),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.push(t, Style::CODE),
            Event::Html(t) | Event::InlineHtml(t) => self.push(t, Style::HTML),
            Event::FootnoteReference(t) => self.push(&format!("[^{t}]"), 0),
            Event::SoftBreak => self.push(" ", 0),
            Event::HardBreak => self.push("\n", 0),
            Event::TaskListMarker(_) | Event::Rule => {}
            Event::Start(tag) => match tag {
                Tag::Emphasis => self.em += 1,
                Tag::Strong => self.strong += 1,
                Tag::Strikethrough => self.strike += 1,
                Tag::Link { dest_url, .. } => {
                    let i = self.inline.links.len().min(u16::MAX as usize) as u16;
                    if self.inline.links.len() < u16::MAX as usize {
                        self.inline.links.push(dest_url.to_string());
                    }
                    self.links.push(i);
                }
                Tag::Image { .. } => {
                    self.push("[image: ", Style::IMAGE);
                    self.image += 1;
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Emphasis => self.em = self.em.saturating_sub(1),
                TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
                TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
                TagEnd::Link => {
                    self.links.pop();
                }
                TagEnd::Image => {
                    self.image = self.image.saturating_sub(1);
                    if self.inline.text.ends_with("[image: ") {
                        let n = self.inline.text.len();
                        self.inline.text.truncate(n - 2);
                        if let Some(run) = self.inline.runs.last_mut() {
                            run.range.end = run.range.end.min(n - 2);
                        }
                        self.push("]", Style::IMAGE);
                    } else {
                        self.push("]", Style::IMAGE);
                    }
                }
                _ => {}
            },
        }
    }
}

enum Frame {
    Root(Vec<Node>),
    Quote(Vec<Node>),
    List { start: Option<u64>, tight: bool, items: Vec<Item> },
    Item { task: Option<bool>, children: Vec<Node>, inline: Option<InlineB> },
    Para(InlineB),
    Heading(u8, InlineB),
    Code(Code),
    Html(InlineB),
    Table { aligns: Vec<Align>, head: Vec<Inline>, rows: Vec<Vec<Inline>>, row: Vec<Inline> },
    Cell(InlineB),
    /// A construct this crate does not render on its own: its blocks go to
    /// the parent.
    Other(Vec<Node>),
}

/// Containers nested deeper than this are flattened (hostile input would
/// otherwise recurse without bound when laid out or dropped).
const MAX_DEPTH: usize = 40;

struct TreeBuilder {
    stack: Vec<Frame>,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        TreeBuilder { stack: vec![Frame::Root(Vec::new())] }
    }
}

fn level(l: HeadingLevel) -> u8 {
    l as u8
}

impl TreeBuilder {
    fn add(&mut self, node: Node) {
        for frame in self.stack.iter_mut().rev() {
            match frame {
                Frame::Root(v) | Frame::Quote(v) | Frame::Other(v) => {
                    v.push(node);
                    return;
                }
                Frame::Item { children, .. } => {
                    children.push(node);
                    return;
                }
                _ => {}
            }
        }
    }

    /// A tight item's text so far becomes a paragraph before a block starts.
    fn flush_item_inline(&mut self) {
        if let Some(Frame::Item { inline, children, .. }) = self.stack.last_mut()
            && let Some(b) = inline.take()
        {
            children.push(Node::Paragraph(b.inline));
        }
    }

    fn inline(&mut self) -> Option<&mut InlineB> {
        match self.stack.last_mut()? {
            Frame::Para(b) | Frame::Heading(_, b) | Frame::Cell(b) | Frame::Html(b) => Some(b),
            Frame::Item { inline, .. } => Some(inline.get_or_insert_with(InlineB::default)),
            _ => None,
        }
    }

    fn event(&mut self, event: Event) {
        match &event {
            Event::Start(tag) => {
                match tag {
                    Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::BlockQuote(_)
                    | Tag::CodeBlock(_)
                    | Tag::HtmlBlock
                    | Tag::List(_)
                    | Tag::Table(_)
                    | Tag::FootnoteDefinition(_)
                    | Tag::DefinitionList
                    | Tag::MetadataBlock(_) => self.flush_item_inline(),
                    _ => {}
                }
                match tag {
                    Tag::Paragraph => {
                        if let Some(Frame::Item { .. }) = self.stack.last() {
                            self.mark_loose();
                        }
                        self.stack.push(Frame::Para(InlineB::default()));
                    }
                    Tag::Heading { level: l, .. } => self.stack.push(Frame::Heading(level(*l), InlineB::default())),
                    Tag::BlockQuote(_) | Tag::List(_) | Tag::Item if self.stack.len() > MAX_DEPTH => {
                        // Deeper nesting is flattened into its parent.
                        self.stack.push(Frame::Other(Vec::new()));
                    }
                    Tag::BlockQuote(_) => self.stack.push(Frame::Quote(Vec::new())),
                    Tag::CodeBlock(kind) => {
                        let info = match kind {
                            CodeBlockKind::Fenced(info) => info.to_string(),
                            CodeBlockKind::Indented => String::new(),
                        };
                        self.stack.push(Frame::Code(Code { info, text: String::new(), base: 0 }));
                    }
                    Tag::HtmlBlock => self.stack.push(Frame::Html(InlineB::default())),
                    Tag::List(start) => self.stack.push(Frame::List { start: *start, tight: true, items: Vec::new() }),
                    Tag::Item => self.stack.push(Frame::Item { task: None, children: Vec::new(), inline: None }),
                    Tag::Table(aligns) => self.stack.push(Frame::Table {
                        aligns: aligns
                            .iter()
                            .map(|a| match a {
                                Alignment::None => Align::None,
                                Alignment::Left => Align::Left,
                                Alignment::Center => Align::Center,
                                Alignment::Right => Align::Right,
                            })
                            .collect(),
                        head: Vec::new(),
                        rows: Vec::new(),
                        row: Vec::new(),
                    }),
                    Tag::TableHead | Tag::TableRow => {
                        if let Some(Frame::Table { row, .. }) = self.stack.last_mut() {
                            row.clear();
                        }
                    }
                    Tag::TableCell => self.stack.push(Frame::Cell(InlineB::default())),
                    Tag::FootnoteDefinition(_)
                    | Tag::DefinitionList
                    | Tag::DefinitionListTitle
                    | Tag::DefinitionListDefinition
                    | Tag::MetadataBlock(_) => self.stack.push(Frame::Other(Vec::new())),
                    _ => {
                        if let Some(b) = self.inline() {
                            b.event(&event);
                        }
                    }
                }
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item) if matches!(self.stack.last(), Some(Frame::Other(_))) => {
                self.flush_item_inline();
                if let Some(Frame::Other(v)) = self.pop_if(|f| matches!(f, Frame::Other(_))) {
                    for n in v {
                        self.add(n);
                    }
                }
            }
            Event::End(tag) => match tag {
                TagEnd::Paragraph => {
                    if let Some(Frame::Para(b)) = self.pop_if(|f| matches!(f, Frame::Para(_))) {
                        self.add(Node::Paragraph(b.inline));
                    }
                }
                TagEnd::Heading(_) => {
                    if let Some(Frame::Heading(l, b)) = self.pop_if(|f| matches!(f, Frame::Heading(..))) {
                        self.add(Node::Heading { level: l, text: b.inline });
                    }
                }
                TagEnd::BlockQuote(_) => {
                    if let Some(Frame::Quote(v)) = self.pop_if(|f| matches!(f, Frame::Quote(_))) {
                        self.add(Node::Quote(v));
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some(Frame::Code(c)) = self.pop_if(|f| matches!(f, Frame::Code(_))) {
                        self.add(Node::Code(c));
                    }
                }
                TagEnd::HtmlBlock => {
                    if let Some(Frame::Html(mut b)) = self.pop_if(|f| matches!(f, Frame::Html(_))) {
                        let t = b.inline.text.trim_end().len();
                        b.inline.text.truncate(t);
                        for run in &mut b.inline.runs {
                            run.range.end = run.range.end.min(t);
                            run.range.start = run.range.start.min(t);
                        }
                        b.inline.runs.retain(|r| !r.range.is_empty());
                        self.add(Node::Html(b.inline));
                    }
                }
                TagEnd::List(_) => {
                    if let Some(Frame::List { start, tight, items }) = self.pop_if(|f| matches!(f, Frame::List { .. })) {
                        self.add(Node::List(List { start, tight, items }));
                    }
                }
                TagEnd::Item => {
                    self.flush_item_inline();
                    if let Some(Frame::Item { task, children, .. }) = self.pop_if(|f| matches!(f, Frame::Item { .. }))
                        && let Some(Frame::List { items, .. }) = self.stack.last_mut()
                    {
                        items.push(Item { task, children });
                    }
                }
                TagEnd::Table => {
                    if let Some(Frame::Table { aligns, head, rows, .. }) = self.pop_if(|f| matches!(f, Frame::Table { .. })) {
                        self.add(Node::Table(Table { aligns, head, rows }));
                    }
                }
                TagEnd::TableHead => {
                    if let Some(Frame::Table { head, row, .. }) = self.stack.last_mut() {
                        *head = std::mem::take(row);
                    }
                }
                TagEnd::TableRow => {
                    if let Some(Frame::Table { rows, row, .. }) = self.stack.last_mut() {
                        rows.push(std::mem::take(row));
                    }
                }
                TagEnd::TableCell => {
                    if let Some(Frame::Cell(b)) = self.pop_if(|f| matches!(f, Frame::Cell(_)))
                        && let Some(Frame::Table { row, .. }) = self.stack.last_mut()
                    {
                        row.push(b.inline);
                    }
                }
                TagEnd::FootnoteDefinition
                | TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition
                | TagEnd::MetadataBlock(_) => {
                    if let Some(Frame::Other(v)) = self.pop_if(|f| matches!(f, Frame::Other(_))) {
                        for n in v {
                            self.add(n);
                        }
                    }
                }
                _ => {
                    if let Some(b) = self.inline() {
                        b.event(&event);
                    }
                }
            },
            Event::Text(t) => match self.stack.last_mut() {
                Some(Frame::Code(c)) => c.text.push_str(t),
                _ => {
                    if let Some(b) = self.inline() {
                        b.event(&event);
                    }
                }
            },
            Event::Html(t) => match self.stack.last_mut() {
                Some(Frame::Html(b)) => b.push(t, Style::HTML),
                _ => {
                    if let Some(b) = self.inline() {
                        b.event(&event);
                    }
                }
            },
            Event::TaskListMarker(checked) => {
                for frame in self.stack.iter_mut().rev() {
                    if let Frame::Item { task, .. } = frame {
                        *task = Some(*checked);
                        break;
                    }
                }
            }
            Event::Rule => {
                self.flush_item_inline();
                self.add(Node::Rule);
            }
            _ => {
                if let Some(b) = self.inline() {
                    b.event(&event);
                }
            }
        }
    }

    fn mark_loose(&mut self) {
        for frame in self.stack.iter_mut().rev() {
            if let Frame::List { tight, .. } = frame {
                *tight = false;
                break;
            }
        }
    }

    fn pop_if(&mut self, is: impl Fn(&Frame) -> bool) -> Option<Frame> {
        if self.stack.len() > 1 && self.stack.last().is_some_and(is) { self.stack.pop() } else { None }
    }

    fn finish(mut self) -> Vec<Node> {
        while self.stack.len() > 1 {
            // pulldown-cmark balances its events; this only guards against
            // a frame left open by a construct handled above.
            let frame = self.stack.pop();
            if let Some(Frame::Root(v) | Frame::Quote(v) | Frame::Other(v)) = frame {
                for n in v {
                    self.add(n);
                }
            }
        }
        match self.stack.pop() {
            Some(Frame::Root(v)) => v,
            _ => Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Block boundaries.

fn line_start(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

/// The line starts of every top-level block of `text`, ascending.
pub(crate) fn top_level_starts(text: &str) -> Vec<usize> {
    let mut depth = 0usize;
    let mut out: Vec<usize> = Vec::new();
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        let start = match event {
            Event::Start(_) => {
                depth += 1;
                (depth == 1).then_some(range.start)
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                None
            }
            Event::Rule if depth == 0 => Some(range.start),
            _ => None,
        };
        if let Some(s) = start {
            let s = line_start(text, s);
            if out.last().is_none_or(|&l| s > l) {
                out.push(s);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Fenced code fast path.

/// An open top-level fence at the start of the tail.
#[derive(Clone, Debug)]
struct Fence {
    ch: u8,
    count: usize,
    indent: usize,
    /// Complete content lines up to here (absolute) are in `done_text`.
    scanned: usize,
    /// Byte length of the code text made of complete lines.
    done_text: usize,
}

/// `(fence char, count, indent)` if `line` (without its newline) opens a
/// fenced code block.
fn fence_opener(line: &str) -> Option<(u8, usize, usize)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line.as_bytes()[indent..];
    let ch = *rest.first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = rest.iter().take_while(|&&b| b == ch).count();
    if count < 3 {
        return None;
    }
    if ch == b'`' && rest[count..].contains(&b'`') {
        return None;
    }
    Some((ch, count, indent))
}

fn closes_fence(line: &str, ch: u8, count: usize) -> bool {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return false;
    }
    let rest = &line.as_bytes()[indent..];
    let n = rest.iter().take_while(|&&b| b == ch).count();
    n >= count && rest[n..].iter().all(|&b| b == b' ' || b == b'\t')
}

/// A content line with up to `indent` columns of leading whitespace
/// removed, as CommonMark does inside an indented fence.
fn strip_indent(line: &str, indent: usize, out: &mut String) {
    if indent == 0 {
        out.push_str(line);
        return;
    }
    let mut col = 0;
    for (i, b) in line.bytes().enumerate() {
        if col >= indent {
            out.push_str(&line[i..]);
            return;
        }
        match b {
            b' ' => col += 1,
            b'\t' => {
                let next = (col / 4 + 1) * 4;
                if next > indent {
                    for _ in 0..next - indent {
                        out.push(' ');
                    }
                    out.push_str(&line[i + 1..]);
                    return;
                }
                col = next;
            }
            _ => {
                out.push_str(&line[i..]);
                return;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Table fast path.

#[derive(Clone, Debug)]
struct TableTail {
    /// The header and delimiter rows, with their newlines.
    head_src: String,
    /// Complete row lines up to here (absolute) are rows of the live table.
    scanned: usize,
    /// The live table's last row is the partial last line.
    partial_row: bool,
}

/// The row a single line makes under a table head, if it continues the
/// table.
fn table_row(head_src: &str, line: &str) -> Option<Vec<Inline>> {
    let mut src = String::with_capacity(head_src.len() + line.len() + 1);
    src.push_str(head_src);
    src.push_str(line);
    src.push('\n');
    let mut nodes = parse_nodes(&src);
    if nodes.len() != 1 {
        return None;
    }
    match nodes.pop() {
        Some(Node::Table(mut t)) if t.rows.len() == 1 => t.rows.pop(),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Optimistic closing.

/// `src` with unfinished inline markup at its end closed (see the module
/// docs). Only the last paragraph (after the last blank line) is touched.
pub(crate) fn close_open_inline(src: &str) -> Cow<'_, str> {
    let para = src.rfind("\n\n").map(|i| i + 2).unwrap_or(0);
    let tail = &src[para..];
    if tail.lines().any(|l| fence_opener(l).is_some()) {
        return Cow::Borrowed(src);
    }
    let b = tail.as_bytes();
    // Open delimiters: (byte, run length, position in tail).
    let mut open: Vec<(u8, usize, usize)> = Vec::new();
    let mut strip_from: Option<usize> = None;
    let mut code_close: Option<usize> = None;
    let mut url_open = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'\\' => {
                i += 2;
                continue;
            }
            b'`' => {
                let n = b[i..].iter().take_while(|&&x| x == b'`').count();
                // Find a closing run of exactly n.
                let mut j = i + n;
                let mut found = None;
                while j < b.len() {
                    if b[j] == b'`' {
                        let m = b[j..].iter().take_while(|&&x| x == b'`').count();
                        if m == n {
                            found = Some(j + m);
                            break;
                        }
                        j += m;
                    } else {
                        j += 1;
                    }
                }
                match found {
                    Some(end) => i = end,
                    None => {
                        if i + n == b.len() {
                            strip_from = Some(i);
                        } else {
                            code_close = Some(n);
                        }
                        break;
                    }
                }
                continue;
            }
            b'*' | b'_' | b'~' => {
                let n = b[i..].iter().take_while(|&&x| x == c).count();
                let prev = if i == 0 { None } else { tail[..i].chars().next_back() };
                let next = tail[i + n..].chars().next();
                let prev_space = prev.is_none_or(|p| p.is_whitespace());
                let can_close = !prev_space;
                let can_open = next.is_none_or(|x| !x.is_whitespace()) && !(c == b'_' && prev.is_some_and(|p| p.is_alphanumeric()));
                let kind_len = if c == b'~' { 2 } else { n.min(3) };
                if c == b'~' && n < 2 {
                    i += n;
                    continue;
                }
                if can_close && let Some(pos) = open.iter().rposition(|&(oc, on, _)| oc == c && on == kind_len) {
                    open.truncate(pos);
                } else if can_open {
                    if next.is_none() {
                        strip_from = Some(i);
                        break;
                    }
                    open.push((c, kind_len, i));
                }
                i += n;
                continue;
            }
            b']' if b.get(i + 1) == Some(&b'(') => {
                url_open = true;
                i += 2;
                continue;
            }
            b')' if url_open => url_open = false,
            b'\n' => {
                // Emphasis does not cross a blank line; a single newline
                // keeps the paragraph going.
            }
            _ => {}
        }
        i += 1;
    }
    if strip_from.is_none() && b.last() == Some(&b'[') {
        strip_from = Some(b.len() - 1);
    }
    if open.is_empty() && strip_from.is_none() && code_close.is_none() && !url_open {
        return Cow::Borrowed(src);
    }
    let mut out = String::with_capacity(src.len() + 8);
    match strip_from {
        Some(s) => out.push_str(&src[..para + s]),
        None => out.push_str(src),
    }
    if let Some(n) = code_close {
        for _ in 0..n {
            out.push('`');
        }
    }
    if url_open && strip_from.is_none() {
        out.push(')');
    }
    // Drop openers that end the text after stripping, close the rest.
    for &(c, n, pos) in open.iter().rev() {
        if strip_from.is_some_and(|s| pos >= s) {
            continue;
        }
        for _ in 0..n {
            out.push(c as char);
        }
    }
    Cow::Owned(out)
}

// ---------------------------------------------------------------------------
// The stream.

/// Counters for checking that work stays proportional to the chunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkdownStats {
    /// Bytes handed to `pulldown-cmark` since creation.
    pub parsed_bytes: u64,
    /// Chunks pushed.
    pub chunks: u64,
}

/// A markdown document that grows at the end. See the module docs.
#[derive(Clone, Debug, Default)]
pub struct Markdown {
    src: String,
    done: Vec<Segment>,
    live: Vec<Segment>,
    tail: usize,
    /// The tail's complete lines up to here have been checked for a new
    /// top-level block (absolute).
    checked: usize,
    fence: Option<Fence>,
    table: Option<TableTail>,
    cr: bool,
    utf8: Vec<u8>,
    finished: bool,
    version: u64,
    stats: MarkdownStats,
}

impl Markdown {
    pub fn new() -> Markdown {
        Markdown::default()
    }

    /// A whole document, finished.
    pub fn parse(text: &str) -> Markdown {
        let mut md = Markdown::new();
        md.push_str(text);
        md.finish();
        md
    }

    /// The source so far (line endings normalized to `\n`).
    pub fn source(&self) -> &str {
        &self.src
    }

    /// Bumped by every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn stats(&self) -> MarkdownStats {
        self.stats
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Every block: the final ones, then the live ones.
    pub fn len(&self) -> usize {
        self.done.len() + self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many leading blocks are final (will never change).
    pub fn final_len(&self) -> usize {
        self.done.len()
    }

    pub fn segment(&self, i: usize) -> Option<&Segment> {
        if i < self.done.len() { self.done.get(i) } else { self.live.get(i - self.done.len()) }
    }

    pub fn segments(&self) -> impl Iterator<Item = &Segment> {
        self.done.iter().chain(self.live.iter())
    }

    /// Every block's nodes in order, flattened across segments.
    pub fn nodes(&self) -> Vec<Node> {
        self.segments().flat_map(|s| s.nodes.iter().cloned()).collect()
    }

    /// Append text. `\r\n` and lone `\r` become `\n`, however they are
    /// split across chunks.
    pub fn push_str(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        self.stats.chunks += 1;
        self.finished = false;
        if !self.cr && !chunk.contains('\r') {
            self.src.push_str(chunk);
        } else {
            for c in chunk.chars() {
                if std::mem::take(&mut self.cr) && c == '\n' {
                    continue;
                }
                if c == '\r' {
                    self.src.push('\n');
                    self.cr = true;
                } else {
                    self.src.push(c);
                }
            }
        }
        self.update();
    }

    /// Append raw bytes: UTF-8 split across calls is joined, invalid bytes
    /// become U+FFFD.
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        let mut buf = std::mem::take(&mut self.utf8);
        buf.extend_from_slice(bytes);
        let mut text = String::new();
        let mut rest: &[u8] = &buf;
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    text.push_str(s);
                    rest = &[];
                    break;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    text.push_str(std::str::from_utf8(good).unwrap_or(""));
                    match e.error_len() {
                        Some(n) => {
                            text.push('\u{FFFD}');
                            rest = &bad[n..];
                        }
                        None => {
                            rest = bad;
                            break;
                        }
                    }
                }
            }
        }
        self.utf8 = rest.to_vec();
        self.push_str(&text);
    }

    /// The stream ended: show unfinished markup as written.
    pub fn finish(&mut self) {
        if !self.utf8.is_empty() {
            self.utf8.clear();
            self.src.push('\u{FFFD}');
        }
        self.finished = true;
        self.version += 1;
        self.refresh_live();
    }

    fn parse_counted(&mut self, range: Range<usize>) -> Segment {
        self.stats.parsed_bytes += range.len() as u64;
        Segment::parsed(range.clone(), &self.src[range])
    }

    fn finalize(&mut self, end: usize) {
        let seg = match (&self.fence, &self.table) {
            (None, Some(_)) => {
                // The live table segment, rows already parsed.
                let mut seg = self.live.remove(0);
                if self.table.as_ref().is_some_and(|t| t.partial_row)
                    && let Some(Node::Table(t)) = seg.nodes.first_mut()
                {
                    t.rows.pop();
                }
                seg.range = self.tail..end;
                let plain = assign_bases(&mut seg.nodes);
                seg.plain = Some(plain);
                seg
            }
            _ => self.parse_counted(self.tail..end),
        };
        self.done.push(seg);
        self.tail = end;
        self.checked = end;
        self.fence = None;
        self.table = None;
        self.live.clear();
    }

    /// The first line of the tail that is not blank, if it is complete:
    /// `(start, end)` without its newline.
    fn first_line(&self) -> Option<(usize, usize)> {
        let mut at = self.tail;
        loop {
            let nl = at + self.src[at..].find('\n')?;
            if !self.src[at..nl].trim().is_empty() {
                return Some((at, nl));
            }
            at = nl + 1;
        }
    }

    fn complete_end(&self) -> usize {
        match self.src[self.tail..].rfind('\n') {
            Some(i) => self.tail + i + 1,
            None => self.tail,
        }
    }

    fn update(&mut self) {
        self.version += 1;
        loop {
            if self.fence.is_some() {
                if self.advance_fence() {
                    continue;
                }
                return;
            }
            if self.table.is_some() {
                if self.advance_table() {
                    continue;
                }
                return;
            }
            // A fence opening the tail (after blank lines) on a complete line?
            if let Some((start, end)) = self.first_line() {
                let line = &self.src[start..end];
                if let Some((ch, count, indent)) = fence_opener(line) {
                    let content = end + 1;
                    self.fence = Some(Fence { ch, count, indent, scanned: content, done_text: 0 });
                    let mut seg = self.parse_counted(self.tail..content);
                    seg.plain = None;
                    self.live = vec![seg];
                    continue;
                }
            }
            let end = self.complete_end();
            if end > self.checked {
                self.stats.parsed_bytes += (end - self.tail) as u64;
                let starts = top_level_starts(&self.src[self.tail..end]);
                self.checked = end;
                if starts.len() >= 2 {
                    let base = self.tail;
                    for &s in &starts[1..] {
                        self.finalize(base + s);
                    }
                    continue;
                }
            }
            self.refresh_live();
            if self.enter_table() {
                continue;
            }
            return;
        }
    }

    /// Re-derive the live segments from the tail (general path).
    fn refresh_live(&mut self) {
        if self.fence.is_some() {
            self.refresh_fence_text();
            return;
        }
        if self.table.is_some() {
            self.refresh_table_partial();
            return;
        }
        self.live.clear();
        let tail = self.tail;
        if tail >= self.src.len() {
            return;
        }
        self.stats.parsed_bytes += (self.src.len() - tail) as u64;
        let mut starts = top_level_starts(&self.src[tail..]);
        if starts.first() != Some(&0) {
            starts.insert(0, 0);
        }
        // Leading blank lines belong to the first segment.
        if starts.len() > 1 && self.src[tail..tail + starts[1]].trim().is_empty() {
            starts.remove(1);
        }
        for (k, &s) in starts.iter().enumerate() {
            let a = tail + s;
            let b = starts.get(k + 1).map(|&e| tail + e).unwrap_or(self.src.len());
            let last = k + 1 == starts.len();
            let seg = if last && !self.finished {
                let closed = close_open_inline(&self.src[a..b]).into_owned();
                self.stats.parsed_bytes += closed.len() as u64;
                let mut nodes = parse_nodes(&closed);
                let plain = assign_bases(&mut nodes);
                Segment { range: a..b, nodes, plain: Some(plain) }
            } else {
                self.parse_counted(a..b)
            };
            self.live.push(seg);
        }
    }

    /// Scan new complete lines of an open fence; true if it closed.
    fn advance_fence(&mut self) -> bool {
        let Some(f) = self.fence.clone() else { return false };
        let mut at = f.scanned;
        let mut f = f;
        while let Some(nl) = self.src[at..].find('\n') {
            let line_end = at + nl;
            let line = &self.src[at..line_end];
            if closes_fence(line, f.ch, f.count) {
                self.fence = None;
                self.finalize(line_end + 1);
                return true;
            }
            // Append the complete line to the code text.
            if let Some(Node::Code(code)) = self.live.first_mut().and_then(|s| s.nodes.first_mut()) {
                code.text.truncate(f.done_text);
                strip_indent(line, f.indent, &mut code.text);
                code.text.push('\n');
                f.done_text = code.text.len();
            }
            at = line_end + 1;
        }
        f.scanned = at;
        self.fence = Some(f);
        self.refresh_fence_text();
        false
    }

    /// The live code text: complete lines plus the partial last line.
    fn refresh_fence_text(&mut self) {
        let Some(f) = &self.fence else { return };
        let partial = &self.src[f.scanned..];
        let end = self.src.len();
        if let Some(seg) = self.live.first_mut() {
            seg.range = self.tail..end;
            if let Some(Node::Code(code)) = seg.nodes.first_mut() {
                code.text.truncate(f.done_text);
                strip_indent(partial, f.indent, &mut code.text);
            }
        }
    }

    /// Start the table fast path if the tail is a table whose head is
    /// complete.
    fn enter_table(&mut self) -> bool {
        if self.live.len() != 1 || !matches!(self.live[0].nodes.as_slice(), [Node::Table(_)]) {
            return false;
        }
        let Some((start, first)) = self.first_line() else { return false };
        let Some(second) = self.src[first + 1..].find('\n') else { return false };
        let head_end = first + 1 + second + 1;
        let head_src = self.src[start..head_end].to_string();
        let mut nodes = parse_nodes(&head_src);
        self.stats.parsed_bytes += head_src.len() as u64;
        if !matches!(nodes.as_slice(), [Node::Table(t)] if t.rows.is_empty()) {
            return false;
        }
        assign_bases(&mut nodes);
        let scanned = head_end;
        self.live = vec![Segment { range: self.tail..scanned, nodes, plain: None }];
        self.table = Some(TableTail { head_src, scanned, partial_row: false });
        true
    }

    fn table_mut(&mut self) -> Option<&mut Table> {
        match self.live.first_mut()?.nodes.first_mut()? {
            Node::Table(t) => Some(t),
            _ => None,
        }
    }

    /// Scan new complete lines of a table; true if it ended.
    fn advance_table(&mut self) -> bool {
        let Some(mut t) = self.table.take() else { return false };
        if t.partial_row {
            if let Some(table) = self.table_mut() {
                table.rows.pop();
            }
            t.partial_row = false;
        }
        self.live.truncate(1);
        let mut at = t.scanned;
        while let Some(nl) = self.src[at..].find('\n') {
            let line = &self.src[at..at + nl];
            let row = if line.trim().is_empty() { None } else { table_row(&t.head_src, line) };
            self.stats.parsed_bytes += (t.head_src.len() + line.len()) as u64;
            match row {
                Some(row) => {
                    if let Some(table) = self.table_mut() {
                        table.rows.push(row);
                    }
                    at += nl + 1;
                }
                None => {
                    self.table = Some(TableTail { scanned: at, ..t });
                    self.finalize(at);
                    return true;
                }
            }
        }
        t.scanned = at;
        self.table = Some(t);
        self.refresh_table_partial();
        false
    }

    /// The partial last line: another row if it is one, else a live block
    /// after the table.
    fn refresh_table_partial(&mut self) {
        let Some(t) = self.table.as_mut() else { return };
        let scanned = t.scanned;
        let head_src = t.head_src.clone();
        let was_partial = std::mem::take(&mut t.partial_row);
        if was_partial && let Some(table) = self.table_mut() {
            table.rows.pop();
        }
        self.live.truncate(1);
        let end = self.src.len();
        if let Some(seg) = self.live.first_mut() {
            seg.range = self.tail..end;
        }
        let partial = &self.src[scanned..];
        if partial.is_empty() {
            return;
        }
        self.stats.parsed_bytes += (head_src.len() + partial.len()) as u64;
        let row = if partial.trim().is_empty() { None } else { table_row(&head_src, partial) };
        match row {
            Some(row) => {
                if let Some(table) = self.table_mut() {
                    table.rows.push(row);
                }
                if let Some(t) = self.table.as_mut() {
                    t.partial_row = true;
                }
            }
            None => {
                if let Some(seg) = self.live.first_mut() {
                    seg.range = self.tail..scanned;
                }
                let seg = self.parse_counted(scanned..end);
                self.live.push(seg);
            }
        }
    }
}
