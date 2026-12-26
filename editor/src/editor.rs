//! The editor model: a buffer, its display map and highlighter, many
//! selections, scrolling, search, and every editing command. Headless: the
//! view in [`crate::view`] draws it and feeds it keys and pointer events,
//! and tests drive it directly.

use std::ops::Range;
use std::sync::Arc;

use regex::{Regex, RegexBuilder};
use secant::Clipboard;
use unicode_segmentation::GraphemeCursor;

use crate::buffer::{Anchor, Bias, Buffer, EditKind, Point, Snapshot};
use crate::display::{BlockId, BlockStyle, DisplayMap, DisplayPoint, FoldId, InlayId, Placement};
use crate::selection::{Sel, Selection, merge};
use crate::syntax::{Highlighter, Language};

/// Where the caret goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    /// The row's first non-blank, then its start.
    LineStart,
    LineEnd,
    ParagraphUp,
    ParagraphDown,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
}

/// Every editing command. [`crate::keymap`] maps keys to these.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Move(Motion),
    Select(Motion),
    Insert(String),
    Newline,
    NewlineBelow,
    NewlineAbove,
    Tab,
    Indent,
    Outdent,
    Backspace,
    Delete,
    DeleteWordLeft,
    DeleteWordRight,
    DeleteToLineStart,
    /// ctrl-k: to the line's end, or the line break when already there.
    KillToLineEnd,
    /// ctrl-y: insert what the last kill took.
    Yank,
    /// ctrl-t: swap the characters around the caret.
    Transpose,
    Undo,
    Redo,
    SelectAll,
    SelectLine,
    SelectWord,
    Copy,
    Cut,
    Paste,
    MoveLineUp,
    MoveLineDown,
    DuplicateLineUp,
    DuplicateLineDown,
    DeleteLine,
    AddCursorAbove,
    AddCursorBelow,
    AddNextOccurrence,
    SelectAllOccurrences,
    SplitSelectionIntoLines,
    ToggleComment,
    Fold,
    Unfold,
    UnfoldAll,
    JumpToBracket,
    FindNext,
    FindPrevious,
    /// Collapse to one caret, then clear the search.
    Escape,
}

/// What the view shows: rows and columns of the text area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub rows: u32,
    pub cols: u32,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { rows: 40, cols: 100 }
    }
}

/// Search options.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SearchQuery {
    pub text: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl SearchQuery {
    pub fn plain(text: &str) -> SearchQuery {
        SearchQuery { text: text.to_string(), case_sensitive: true, ..SearchQuery::default() }
    }
}

#[derive(Debug)]
struct Search {
    query: SearchQuery,
    regex: Option<Regex>,
    error: Option<String>,
    matches: Vec<Range<usize>>,
    version: u64,
}

/// Modifier keys on a click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickModifiers {
    pub shift: bool,
    /// alt-drag selects a box.
    pub alt: bool,
    /// cmd-click adds a caret.
    pub cmd: bool,
}

#[derive(Clone, Copy, Debug)]
enum DragMode {
    Char,
    Word,
    Line,
    Box(DisplayPoint),
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    mode: DragMode,
    /// The original selection the drag extends from (for word and line
    /// drags, the whole first word or line).
    origin: (usize, usize),
    id: u64,
}

#[derive(Clone, Debug, Default)]
struct ClipMeta {
    joined: String,
    pieces: Vec<String>,
    linewise: bool,
}

/// One planned edit for one selection: replace `range` with `text`, then
/// select `select` (relative to where `text` lands).
struct Change {
    range: Range<usize>,
    text: String,
    select: Range<usize>,
    goal: Option<u32>,
}

impl Change {
    fn keep(sel: &Sel) -> Change {
        Change { range: sel.head..sel.head, text: String::new(), select: 0..0, goal: sel.goal }
    }
}

/// The editor. See the module docs.
pub struct Editor {
    buffer: Buffer,
    display: DisplayMap,
    highlighter: Highlighter,
    selections: Vec<Selection>,
    next_id: u64,
    language: Language,
    hard_tabs: bool,
    read_only: bool,
    viewport: Viewport,
    /// The top of the view: the row holding this anchor, plus `scroll_delta`
    /// rows. Anchored, so edits above the view do not move what is shown.
    scroll_anchor: Anchor,
    scroll_delta: f32,
    follow_tail: bool,
    search: Option<Search>,
    search_text: Option<(u64, Arc<String>)>,
    clipboard: Option<Box<dyn Clipboard>>,
    memory_clipboard: String,
    clip_meta: Option<ClipMeta>,
    composing: Option<Composing>,
    kill: String,
    drag: Option<Drag>,
    pub auto_pair: bool,
    pub auto_indent: bool,
    /// Rows kept between the caret and the edge when scrolling to it.
    pub scroll_margin: u32,
}

/// Text an input method is composing ([`Editor::compose`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composing {
    pub(crate) id: InlayId,
    /// The caret in it, a byte.
    pub caret: usize,
    pub text: String,
}

impl Default for Editor {
    fn default() -> Self {
        Editor::new("")
    }
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor")
            .field("len", &self.buffer.len())
            .field("version", &self.buffer.version())
            .field("selections", &self.selections())
            .finish()
    }
}

fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

impl Editor {
    pub fn new(text: &str) -> Editor {
        let buffer = Buffer::new(text);
        let display = DisplayMap::new(&buffer);
        let highlighter = Highlighter::new(&buffer, Language::Plain);
        let caret = Selection::from_sel(&buffer, Sel::caret(0, 0));
        let scroll_anchor = buffer.anchor(0, Bias::Left);
        Editor {
            buffer,
            display,
            highlighter,
            selections: vec![caret],
            next_id: 1,
            language: Language::Plain,
            hard_tabs: false,
            read_only: false,
            viewport: Viewport::default(),
            scroll_anchor,
            scroll_delta: 0.0,
            follow_tail: false,
            search: None,
            search_text: None,
            clipboard: None,
            memory_clipboard: String::new(),
            clip_meta: None,
            composing: None,
            kill: String::new(),
            drag: None,
            auto_pair: true,
            auto_indent: true,
            scroll_margin: 3,
        }
    }

    /// Builder: highlight and edit as this language.
    pub fn with_language(mut self, language: Language) -> Editor {
        self.set_language(language);
        self
    }

    pub fn set_language(&mut self, language: Language) {
        self.language = language;
        self.highlighter.set_language(&self.buffer, language);
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn display(&self) -> &DisplayMap {
        &self.display
    }

    pub fn highlighter(&self) -> &Highlighter {
        &self.highlighter
    }

    pub fn text(&self) -> String {
        self.buffer.text()
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// A read-only editor still moves, selects, copies and searches.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub fn tab_size(&self) -> u32 {
        self.display.tab_size()
    }

    pub fn set_tab_size(&mut self, size: u32) {
        self.display.set_tab_size(size);
    }

    /// Indent with tab characters instead of spaces.
    pub fn set_hard_tabs(&mut self, hard: bool) {
        self.hard_tabs = hard;
    }

    pub fn set_soft_wrap(&mut self, columns: Option<u32>) {
        self.display.set_wrap_width(columns);
    }

    /// A clipboard of this editor's own. Without one its view uses the
    /// `Ui`'s ([`Editor::run_with`]).
    pub fn set_clipboard(&mut self, clipboard: impl Clipboard + 'static) {
        self.clipboard = Some(Box::new(clipboard));
    }

    /// [`Editor::run`], copying to and pasting from `clipboard` unless the
    /// editor has its own.
    pub fn run_with(&mut self, command: Command, clipboard: &mut dyn Clipboard) -> bool {
        let writes = matches!(command, Command::Copy | Command::Cut) && self.clipboard.is_none();
        if command == Command::Paste && self.clipboard.is_none() {
            self.memory_clipboard = clipboard.read().unwrap_or_default();
        }
        let ran = self.run(command);
        if ran && writes {
            clipboard.write(self.memory_clipboard.clone());
        }
        ran
    }

    fn indent_unit(&self) -> String {
        if self.hard_tabs { "\t".to_string() } else { " ".repeat(self.tab_size() as usize) }
    }

    // ----- syncing

    /// Catch the display map, highlighter and selections up with the
    /// buffer. Every command calls this; call it after changing the buffer
    /// some other way.
    pub fn sync(&mut self) {
        self.display.sync(&self.buffer);
        self.highlighter.sync(&self.buffer);
        for s in &mut self.selections {
            s.tail = self.buffer.refresh(s.tail);
            s.head = self.buffer.refresh(s.head);
        }
        self.scroll_anchor = self.buffer.refresh(self.scroll_anchor);
        if self.follow_tail {
            self.scroll_to_bottom();
        }
    }

    /// Replace ranges from outside (a formatter, a collaborator, an agent).
    /// Selections and the scroll position follow the text.
    pub fn edit<S: AsRef<str>>(&mut self, edits: impl IntoIterator<Item = (Range<usize>, S)>) {
        self.buffer.edit(edits);
        self.sync();
    }

    /// Append streamed text at the end: O(chunk). With `follow_tail` on the
    /// view stays pinned to the bottom; nothing above the last line is
    /// re-wrapped or re-highlighted.
    pub fn append(&mut self, chunk: &str) {
        self.buffer.append(chunk);
        self.sync();
    }

    /// Replace the whole text, as one undo step.
    pub fn set_text(&mut self, text: &str) {
        self.buffer.set_text(text);
        self.sync();
    }

    // ----- selections

    pub fn selections(&self) -> Vec<Sel> {
        self.selections.iter().map(|s| s.resolve(&self.buffer)).collect()
    }

    /// The most recently added selection.
    pub fn newest(&self) -> Sel {
        let s = self.selections.iter().max_by_key(|s| s.id).expect("there is always a selection");
        s.resolve(&self.buffer)
    }

    /// Replace every selection; each range is `tail..head`.
    pub fn set_selections(&mut self, ranges: impl IntoIterator<Item = Range<usize>>) {
        let sels: Vec<Sel> = ranges
            .into_iter()
            .map(|r| {
                let id = self.next_id;
                self.next_id += 1;
                Sel {
                    id,
                    tail: self.buffer.clip(r.start, Bias::Left),
                    head: self.buffer.clip(r.end, Bias::Left),
                    goal: None,
                }
            })
            .collect();
        self.store(sels);
    }

    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn store(&mut self, sels: Vec<Sel>) {
        let mut sels = merge(sels);
        if sels.is_empty() {
            let id = self.fresh_id();
            sels.push(Sel::caret(id, 0));
        }
        self.selections = sels.into_iter().map(|s| Selection::from_sel(&self.buffer, s)).collect();
    }

    fn snapshot(&self) -> &Snapshot {
        &self.buffer
    }

    // ----- viewport and scrolling

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.viewport = Viewport { rows: viewport.rows.max(1), cols: viewport.cols.max(1) };
        if self.follow_tail {
            self.scroll_to_bottom();
        }
    }

    /// The first visible row, fractional while scrolling smoothly.
    pub fn scroll_top(&self) -> f32 {
        let row = self.display.to_display(self.buffer.resolve(self.scroll_anchor), Bias::Left).row as f32;
        (row + self.scroll_delta).clamp(0.0, self.max_scroll())
    }

    fn max_scroll(&self) -> f32 {
        self.display.row_count().saturating_sub(self.viewport.rows) as f32
    }

    /// Scroll so that row `top` is first (clamped).
    pub fn set_scroll_top(&mut self, top: f32) {
        let top = if top.is_finite() { top.clamp(0.0, self.max_scroll()) } else { 0.0 };
        let row = top.floor() as u32;
        let offset = self.display.to_buffer(DisplayPoint::new(row, 0), Bias::Left);
        self.scroll_anchor = self.buffer.anchor(offset, Bias::Left);
        let anchored = self.display.to_display(offset, Bias::Left).row as f32;
        self.scroll_delta = top - anchored;
    }

    /// Scroll by rows (negative is up). Scrolling up from the bottom stops
    /// following the tail; reaching the bottom again resumes it, when
    /// following was turned on.
    pub fn scroll_by(&mut self, rows: f32) {
        let top = self.scroll_top() + rows;
        self.set_scroll_top(top);
        if rows < 0.0 {
            self.follow_tail = false;
        }
    }

    /// Keep the bottom in view as text is appended (for logs and agents).
    pub fn set_follow_tail(&mut self, follow: bool) {
        self.follow_tail = follow;
        if follow {
            self.scroll_to_bottom();
        }
    }

    pub fn follow_tail(&self) -> bool {
        self.follow_tail
    }

    /// Whether the last row is visible.
    pub fn at_bottom(&self) -> bool {
        self.scroll_top() + 0.5 >= self.max_scroll()
    }

    pub fn scroll_to_bottom(&mut self) {
        let max = self.max_scroll();
        self.set_scroll_top(max);
    }

    /// The visible rows: from the top row, `viewport.rows + 1` of them
    /// (the extra one is partly visible while scrolling).
    pub fn visible_rows(&self) -> Range<u32> {
        let top = self.scroll_top().floor() as u32;
        top..(top + self.viewport.rows + 1).min(self.display.row_count())
    }

    /// Scroll just enough that the newest caret is inside the view with
    /// the margin around it.
    pub fn autoscroll(&mut self) {
        let head = self.newest().head;
        let row = self.display.to_display(head, Bias::Right).row as f32;
        let margin = (self.scroll_margin as f32).min((self.viewport.rows as f32 - 1.0) / 2.0).max(0.0);
        let top = self.scroll_top();
        let bottom = top + self.viewport.rows as f32 - 1.0;
        if row < top + margin {
            self.set_scroll_top(row - margin);
        } else if row > bottom - margin {
            self.set_scroll_top(row - self.viewport.rows as f32 + 1.0 + margin);
        }
        if self.follow_tail && !self.at_bottom() {
            self.follow_tail = false;
        }
    }

    // ----- motions

    fn grapheme_right(&self, o: usize) -> usize {
        let s = self.snapshot();
        if o >= s.len() {
            return s.len();
        }
        if s.char_at(o) == Some('\n') {
            return o + 1;
        }
        let (start, text) = window(s, o);
        let mut cursor = GraphemeCursor::new(o - start, text.len(), true);
        match cursor.next_boundary(&text, 0) {
            Ok(Some(b)) => start + b,
            _ => s.clip(o + 1, Bias::Right),
        }
    }

    fn grapheme_left(&self, o: usize) -> usize {
        let s = self.snapshot();
        if o == 0 {
            return 0;
        }
        if s.char_before(o) == Some('\n') {
            return o - 1;
        }
        let (start, text) = window(s, o);
        let mut cursor = GraphemeCursor::new(o - start, text.len(), true);
        match cursor.prev_boundary(&text, 0) {
            Ok(Some(b)) => start + b,
            _ => s.clip(o - 1, Bias::Left),
        }
    }

    fn word_right(&self, o: usize) -> usize {
        let mut pos = o;
        let mut chars = self.snapshot().chars_from(o).peekable();
        while let Some(&c) = chars.peek() {
            if char_class(c) != 0 {
                break;
            }
            pos += c.len_utf8();
            chars.next();
        }
        let Some(&first) = chars.peek() else { return pos };
        let class = char_class(first);
        while let Some(&c) = chars.peek() {
            if char_class(c) != class {
                break;
            }
            pos += c.len_utf8();
            chars.next();
        }
        pos
    }

    fn word_left(&self, o: usize) -> usize {
        let mut pos = o;
        let mut chars = self.snapshot().chars_before(o).peekable();
        while let Some(&c) = chars.peek() {
            if char_class(c) != 0 {
                break;
            }
            pos -= c.len_utf8();
            chars.next();
        }
        let Some(&first) = chars.peek() else { return pos };
        let class = char_class(first);
        while let Some(&c) = chars.peek() {
            if char_class(c) != class {
                break;
            }
            pos -= c.len_utf8();
            chars.next();
        }
        pos
    }

    /// The word (or run of punctuation, or whitespace) around `o`.
    pub fn word_at(&self, o: usize) -> Range<usize> {
        let s = self.snapshot();
        let after = s.char_at(o);
        let before = s.char_before(o);
        let class = match (before, after) {
            (_, Some(c)) if char_class(c) == 1 => 1,
            (Some(c), _) if char_class(c) == 1 => 1,
            (_, Some(c)) if c != '\n' => char_class(c),
            (Some(c), _) if c != '\n' => char_class(c),
            _ => return o..o,
        };
        let mut start = o;
        for c in s.chars_before(o) {
            if c == '\n' || char_class(c) != class {
                break;
            }
            start -= c.len_utf8();
        }
        let mut end = o;
        for c in s.chars_from(o) {
            if c == '\n' || char_class(c) != class {
                break;
            }
            end += c.len_utf8();
        }
        start..end
    }

    fn first_nonblank(&self, line: usize) -> usize {
        let s = self.snapshot();
        let start = s.line_start(line);
        let end = s.line_end(line);
        let mut o = start;
        for c in s.chars_from(start) {
            if o >= end || !(c == ' ' || c == '\t') {
                break;
            }
            o += c.len_utf8();
        }
        o
    }

    fn row_start(&self, o: usize) -> usize {
        let p = self.display.to_display(o, Bias::Right);
        self.display.to_buffer(DisplayPoint::new(p.row, 0), Bias::Left)
    }

    fn row_end(&self, o: usize) -> usize {
        let p = self.display.to_display(o, Bias::Right);
        let end = self.display.to_buffer(DisplayPoint::new(p.row, u32::MAX), Bias::Left);
        // On a wrapped row the end is the next row's start: stop before it.
        if self.display.to_display(end, Bias::Right).row != p.row && end > o { self.grapheme_left(end).max(o) } else { end }
    }

    fn vertical(&self, sel: &Sel, rows: i64) -> (usize, Option<u32>) {
        let p = self.display.to_display(sel.head, Bias::Right);
        let goal = sel.goal.unwrap_or(p.col);
        let last = self.display.row_count().saturating_sub(1) as i64;
        let mut row = p.row as i64 + rows;
        let step = rows.signum();
        while (0..=last).contains(&row) && self.display.is_block_row(row as u32) {
            row += step;
        }
        if row < 0 {
            return (0, Some(goal));
        }
        if row > last {
            return (self.buffer.len(), Some(goal));
        }
        let row = row as u32;
        let mut o = self.display.to_buffer(DisplayPoint::new(row, goal), Bias::Left);
        if self.display.to_display(o, Bias::Right).row != row && o > 0 {
            o = self.grapheme_left(o);
        }
        (o, Some(goal))
    }

    fn paragraph(&self, o: usize, down: bool) -> usize {
        let s = self.snapshot();
        let mut line = s.line_of(o) as i64;
        let blank = |l: i64| s.line_slice(l as usize).chars().all(char::is_whitespace);
        let last = s.line_count() as i64 - 1;
        let step = if down { 1 } else { -1 };
        // The next blank line in that direction (or the document's edge).
        loop {
            line += step;
            if line <= 0 {
                return 0;
            }
            if line >= last {
                return s.len();
            }
            if blank(line) {
                return s.line_start(line as usize);
            }
        }
    }

    fn motion(&self, sel: &Sel, motion: Motion, extend: bool) -> (usize, Option<u32>) {
        let o = sel.head;
        let collapse = !extend && !sel.is_empty();
        match motion {
            Motion::Left if collapse => (sel.start(), None),
            Motion::Right if collapse => (sel.end(), None),
            Motion::Left => (self.grapheme_left(o), None),
            Motion::Right => (self.grapheme_right(o), None),
            Motion::Up => self.vertical(sel, -1),
            Motion::Down => self.vertical(sel, 1),
            Motion::PageUp => self.vertical(sel, -(self.viewport.rows.max(2) as i64 - 1)),
            Motion::PageDown => self.vertical(sel, self.viewport.rows.max(2) as i64 - 1),
            Motion::WordLeft => (self.word_left(o), None),
            Motion::WordRight => (self.word_right(o), None),
            Motion::LineStart => {
                let row_start = self.row_start(o);
                let line = self.buffer.line_of(o);
                let nonblank = self.first_nonblank(line);
                let first_row = self.buffer.line_start(line) == row_start;
                (if first_row && o != nonblank && nonblank > row_start { nonblank } else { row_start }, None)
            }
            Motion::LineEnd => (self.row_end(o), None),
            Motion::ParagraphUp => (self.paragraph(o, false), None),
            Motion::ParagraphDown => (self.paragraph(o, true), None),
            Motion::DocStart => (0, None),
            Motion::DocEnd => (self.buffer.len(), None),
        }
    }

    fn move_all(&mut self, motion: Motion, extend: bool) {
        let sels = self
            .selections()
            .into_iter()
            .map(|sel| {
                let (head, goal) = self.motion(&sel, motion, extend);
                let tail = if extend { sel.tail } else { head };
                Sel { id: sel.id, tail, head, goal }
            })
            .collect();
        self.store(sels);
        self.buffer.break_undo_group();
        if matches!(motion, Motion::PageUp | Motion::PageDown) {
            let rows = self.viewport.rows.max(2) as f32 - 1.0;
            self.scroll_by(if motion == Motion::PageUp { -rows } else { rows });
        }
        self.autoscroll();
    }

    // ----- editing

    fn apply(&mut self, changes: Vec<Change>, kind: EditKind) {
        if self.read_only {
            return;
        }
        let before: Vec<Range<usize>> = self.selections().iter().map(|s| s.tail..s.head).collect();
        self.buffer.start_transaction(before);
        let ids: Vec<u64> = (0..changes.len()).map(|_| self.fresh_id()).collect();
        let landed = self.buffer.edit(changes.iter().map(|c| (c.range.clone(), c.text.as_str())));
        let sels: Vec<Sel> = changes
            .iter()
            .zip(landed)
            .zip(ids)
            .map(|((c, at), id)| {
                let len = at.end - at.start;
                let tail = at.start + c.select.start.min(len);
                let head = at.start + c.select.end.min(len);
                Sel { id, tail, head, goal: c.goal }
            })
            .collect();
        let after: Vec<Range<usize>> = merge(sels.clone()).iter().map(|s| s.tail..s.head).collect();
        self.buffer.end_transaction(after, kind);
        self.sync();
        self.store(sels);
        self.autoscroll();
    }

    /// Apply changes and let selections follow the text by their anchors.
    fn apply_keeping(&mut self, edits: Vec<(Range<usize>, String)>, kind: EditKind) {
        if self.read_only || edits.is_empty() {
            return;
        }
        let before: Vec<Range<usize>> = self.selections().iter().map(|s| s.tail..s.head).collect();
        self.buffer.start_transaction(before);
        self.buffer.edit(edits.iter().map(|(r, t)| (r.clone(), t.as_str())));
        self.sync();
        let sels = self.selections();
        self.buffer.end_transaction(sels.iter().map(|s| s.tail..s.head).collect(), kind);
        self.store(sels);
        self.autoscroll();
    }

    fn pairs(&self) -> &'static [(char, char)] {
        self.language.brackets()
    }

    /// Typed text at every selection, with bracket and quote pairing and
    /// outdenting a closing bracket.
    pub fn insert(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut chars = text.chars();
        let single = match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        };
        let sels = self.selections();
        let unit = self.indent_unit();
        let changes = sels
            .iter()
            .map(|sel| match single {
                Some(c) if self.auto_pair => self.typed_char(sel, c, &unit),
                _ => Change { range: sel.range(), text: text.to_string(), select: text.len()..text.len(), goal: None },
            })
            .collect();
        self.apply(changes, EditKind::Typing);
    }

    fn typed_char(&self, sel: &Sel, c: char, unit: &str) -> Change {
        let s = self.snapshot();
        let plain = |t: String| {
            let n = t.len();
            Change { range: sel.range(), text: t, select: n..n, goal: None }
        };
        let next = s.char_at(sel.end());
        let prev = s.char_before(sel.start());
        let closes_ok = |n: Option<char>| {
            n.is_none_or(|n| n.is_whitespace() || self.pairs().iter().any(|p| p.1 == n) || ",;:".contains(n) || self.language.quotes().contains(&n))
        };
        let quotes = self.language.quotes();
        if let Some(&(open, close)) = self.pairs().iter().find(|p| p.0 == c) {
            if !sel.is_empty() {
                let inner = s.slice(sel.range());
                let n = inner.len();
                return Change {
                    range: sel.range(),
                    text: format!("{open}{inner}{close}"),
                    select: 1..1 + n,
                    goal: None,
                };
            }
            if closes_ok(next) {
                return Change { range: sel.range(), text: format!("{open}{close}"), select: 1..1, goal: None };
            }
            return plain(c.to_string());
        }
        if self.pairs().iter().any(|p| p.1 == c) {
            if sel.is_empty() && next == Some(c) {
                // Type over the closer that pairing inserted.
                return Change { range: sel.head..sel.head + c.len_utf8(), text: c.to_string(), select: 1..1, goal: None };
            }
            // A closer on a line of only indentation outdents one level.
            let line = s.line_of(sel.start());
            let line_start = s.line_start(line);
            let before = s.slice(line_start..sel.start());
            if sel.is_empty() && !before.is_empty() && before.chars().all(|c| c == ' ' || c == '\t') {
                let keep = before.len().saturating_sub(unit.len().min(before.len()));
                let text = format!("{}{c}", &before[..keep]);
                let n = text.len();
                return Change { range: line_start..sel.end(), text, select: n..n, goal: None };
            }
            return plain(c.to_string());
        }
        if quotes.contains(&c) {
            if sel.is_empty() && next == Some(c) {
                return Change { range: sel.head..sel.head + c.len_utf8(), text: c.to_string(), select: 1..1, goal: None };
            }
            if !sel.is_empty() {
                let inner = s.slice(sel.range());
                let n = inner.len();
                return Change { range: sel.range(), text: format!("{c}{inner}{c}"), select: 1..1 + n, goal: None };
            }
            let after_word = prev.is_some_and(|p| char_class(p) == 1 || p == c);
            if !after_word && closes_ok(next) {
                return Change { range: sel.range(), text: format!("{c}{c}"), select: 1..1, goal: None };
            }
        }
        plain(c.to_string())
    }

    fn newline(&mut self) {
        let unit = self.indent_unit();
        let sels = self.selections();
        let changes = sels
            .iter()
            .map(|sel| {
                let s = self.snapshot();
                if !self.auto_indent {
                    return Change { range: sel.range(), text: "\n".into(), select: 1..1, goal: None };
                }
                let line = s.line_of(sel.start());
                let line_start = s.line_start(line);
                let head = s.slice(line_start..sel.start());
                let indent: String = head.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                let before = head.trim_end();
                let last = before.chars().last();
                let next = s.char_at(sel.end());
                let opens = last.and_then(|l| self.pairs().iter().find(|p| p.0 == l));
                let colon = self.language.colon_indents() && last == Some(':');
                if let Some(&(_, close)) = opens
                    && next == Some(close)
                {
                    let inner = format!("\n{indent}{unit}");
                    let n = inner.len();
                    return Change { range: sel.range(), text: format!("{inner}\n{indent}"), select: n..n, goal: None };
                }
                let extra = if opens.is_some() || colon { unit.as_str() } else { "" };
                let text = format!("\n{indent}{extra}");
                let n = text.len();
                Change { range: sel.range(), text, select: n..n, goal: None }
            })
            .collect();
        self.apply(changes, EditKind::Other);
    }

    fn newline_at_line(&mut self, below: bool) {
        let sels = self.selections();
        let s = self.snapshot();
        let changes = sels
            .iter()
            .map(|sel| {
                let line = s.line_of(sel.head);
                let indent: String = s.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                if below {
                    let end = s.line_end(line);
                    let text = format!("\n{indent}");
                    let n = text.len();
                    Change { range: end..end, text, select: n..n, goal: None }
                } else {
                    let start = s.line_start(line);
                    let n = indent.len();
                    Change { range: start..start, text: format!("{indent}\n"), select: n..n, goal: None }
                }
            })
            .collect();
        self.apply(changes, EditKind::Other);
    }

    fn delete_with(&mut self, kind: EditKind, target: impl Fn(&Editor, &Sel) -> Range<usize>) {
        let sels = self.selections();
        let changes = sels
            .iter()
            .map(|sel| {
                let range = if sel.is_empty() { target(self, sel) } else { sel.range() };
                Change { range, text: String::new(), select: 0..0, goal: None }
            })
            .collect();
        self.apply(changes, kind);
    }

    fn backspace(&mut self) {
        let unit = self.tab_size() as usize;
        let hard = self.hard_tabs;
        self.delete_with(EditKind::Deleting, |ed, sel| {
            let s = ed.snapshot();
            let o = sel.head;
            if o == 0 {
                return 0..0;
            }
            // Between an auto-paired bracket or quote: delete both.
            if ed.auto_pair
                && let (Some(p), Some(n)) = (s.char_before(o), s.char_at(o))
                && (ed.pairs().contains(&(p, n)) || (p == n && ed.language.quotes().contains(&p)))
            {
                return o - p.len_utf8()..o + n.len_utf8();
            }
            // In leading spaces: back to the previous tab stop.
            let line_start = s.line_start(s.line_of(o));
            let head = s.slice(line_start..o);
            if !hard && !head.is_empty() && head.chars().all(|c| c == ' ') {
                let col = head.len();
                let back = (col - 1) % unit + 1;
                return o - back..o;
            }
            ed.grapheme_left(o)..o
        });
    }

    fn kill_to_line_end(&mut self) {
        let sels = self.selections();
        let s = self.snapshot();
        let mut killed = Vec::new();
        let changes = sels
            .iter()
            .map(|sel| {
                let range = if !sel.is_empty() {
                    sel.range()
                } else {
                    let end = s.line_end(s.line_of(sel.head));
                    if end == sel.head { sel.head..(sel.head + 1).min(s.len()) } else { sel.head..end }
                };
                killed.push(s.slice(range.clone()));
                Change { range, text: String::new(), select: 0..0, goal: None }
            })
            .collect();
        self.kill = killed.join("\n");
        self.apply(changes, EditKind::Deleting);
    }

    fn transpose(&mut self) {
        let sels = self.selections();
        let changes = sels
            .iter()
            .map(|sel| {
                let s = self.snapshot();
                let mut o = sel.head;
                if !sel.is_empty() || o == 0 {
                    return Change::keep(sel);
                }
                if s.char_at(o).is_none_or(|c| c == '\n') {
                    o = self.grapheme_left(o);
                }
                let a = self.grapheme_left(o);
                let b = self.grapheme_right(o);
                if a == o || b == o {
                    return Change::keep(sel);
                }
                let text = format!("{}{}", s.slice(o..b), s.slice(a..o));
                let n = text.len();
                Change { range: a..b, text, select: n..n, goal: None }
            })
            .collect();
        self.apply(changes, EditKind::Other);
    }

    /// Lines touched by the selections, merged: `(first, last)` inclusive.
    fn line_blocks(&self) -> Vec<(usize, usize)> {
        let s = self.snapshot();
        let mut blocks: Vec<(usize, usize)> = Vec::new();
        for sel in self.selections() {
            let first = s.line_of(sel.start());
            let mut last = s.line_of(sel.end());
            if last > first && s.line_start(last) == sel.end() {
                last -= 1;
            }
            match blocks.last_mut() {
                Some(b) if first <= b.1 + 1 => b.1 = b.1.max(last),
                _ => blocks.push((first, last)),
            }
        }
        blocks
    }

    fn indent_lines(&mut self, outdent: bool) {
        let s = self.snapshot();
        let unit = self.indent_unit();
        let tab = self.tab_size() as usize;
        let mut edits = Vec::new();
        for (first, last) in self.line_blocks() {
            for line in first..=last {
                let start = s.line_start(line);
                if outdent {
                    let text = s.line(line);
                    let n = if text.starts_with('\t') {
                        1
                    } else {
                        text.chars().take(tab).take_while(|c| *c == ' ').count()
                    };
                    if n > 0 {
                        edits.push((start..start + n, String::new()));
                    }
                } else if s.line_len(line) > 0 || first == last {
                    edits.push((start..start, unit.clone()));
                }
            }
        }
        self.apply_keeping(edits, EditKind::Other);
    }

    fn tab(&mut self) {
        let multi_line = self.selections().iter().any(|s| {
            let b = self.snapshot();
            b.line_of(s.start()) != b.line_of(s.end())
        });
        if multi_line {
            return self.indent_lines(false);
        }
        let sels = self.selections();
        let tab = self.tab_size();
        let changes = sels
            .iter()
            .map(|sel| {
                let text = if self.hard_tabs {
                    "\t".to_string()
                } else {
                    let col = self.display.to_display(sel.start(), Bias::Left).col;
                    " ".repeat((tab - col % tab) as usize)
                };
                let n = text.len();
                Change { range: sel.range(), text, select: n..n, goal: None }
            })
            .collect();
        self.apply(changes, EditKind::Typing);
    }

    fn move_lines(&mut self, down: bool) {
        let blocks = self.line_blocks();
        let s = self.snapshot().clone();
        let last_line = s.line_count() - 1;
        if blocks.iter().any(|&(a, b)| if down { b >= last_line } else { a == 0 }) {
            return;
        }
        let mut changes = Vec::new();
        let mut shifts: Vec<(Range<usize>, isize)> = Vec::new();
        for &(a, b) in &blocks {
            let block = s.slice(s.line_start(a)..s.line_end(b));
            if down {
                let next = s.line(b + 1);
                changes.push((s.line_start(a)..s.line_end(b + 1), format!("{next}\n{block}")));
                shifts.push((s.line_start(a)..s.line_end(b) + 1, next.len() as isize + 1));
            } else {
                let prev = s.line(a - 1);
                changes.push((s.line_start(a - 1)..s.line_end(b), format!("{block}\n{prev}")));
                shifts.push((s.line_start(a)..s.line_end(b) + 1, -(prev.len() as isize + 1)));
            }
        }
        let sels: Vec<Sel> = self.selections();
        let moved: Vec<Sel> = sels
            .iter()
            .map(|sel| {
                let shift = shifts.iter().find(|(r, _)| r.contains(&sel.start()) || r.end == sel.start()).map(|x| x.1).unwrap_or(0);
                let f = |o: usize| (o as isize + shift).max(0) as usize;
                Sel { id: sel.id, tail: f(sel.tail), head: f(sel.head), goal: sel.goal }
            })
            .collect();
        if self.read_only {
            return;
        }
        let before: Vec<Range<usize>> = sels.iter().map(|s| s.tail..s.head).collect();
        self.buffer.start_transaction(before);
        self.buffer.edit(changes.iter().map(|(r, t)| (r.clone(), t.as_str())));
        self.buffer.end_transaction(moved.iter().map(|s| s.tail..s.head).collect(), EditKind::Other);
        self.sync();
        self.store(moved);
        self.autoscroll();
    }

    fn duplicate_lines(&mut self, down: bool) {
        let blocks = self.line_blocks();
        let s = self.snapshot().clone();
        let mut edits = Vec::new();
        let mut shifts = Vec::new();
        for &(a, b) in &blocks {
            let block = s.slice(s.line_start(a)..s.line_end(b));
            if down {
                let at = s.line_end(b);
                shifts.push((s.line_start(a)..at + 1, block.len() as isize + 1));
                edits.push((at..at, format!("\n{block}")));
            } else {
                let at = s.line_start(a);
                shifts.push((at..s.line_end(b) + 1, 0));
                edits.push((at..at, format!("{block}\n")));
            }
        }
        let sels = self.selections();
        // Each selection moves by the copies inserted before it in other
        // blocks, and (going down) into its own block's copy.
        let mut moved = Vec::new();
        for sel in &sels {
            let own = shifts.iter().position(|(r, _)| r.contains(&sel.start()) || r.end == sel.start());
            let mut delta: isize = 0;
            for (k, (at, text)) in edits.iter().enumerate() {
                if Some(k) != own && at.start < sel.start() {
                    delta += text.len() as isize;
                }
            }
            if let Some(k) = own {
                delta += shifts[k].1;
            }
            let f = |o: usize| (o as isize + delta) as usize;
            moved.push(Sel { id: sel.id, tail: f(sel.tail), head: f(sel.head), goal: sel.goal });
        }
        if self.read_only {
            return;
        }
        let before: Vec<Range<usize>> = sels.iter().map(|s| s.tail..s.head).collect();
        self.buffer.start_transaction(before);
        self.buffer.edit(edits.iter().map(|(r, t)| (r.clone(), t.as_str())));
        self.buffer.end_transaction(moved.iter().map(|s| s.tail..s.head).collect(), EditKind::Other);
        self.sync();
        self.store(moved);
        self.autoscroll();
    }

    fn delete_lines(&mut self) {
        let s = self.snapshot();
        let edits = self
            .line_blocks()
            .into_iter()
            .map(|(a, b)| {
                let start = s.line_start(a);
                let end = if b + 1 < s.line_count() { s.line_start(b + 1) } else { s.len() };
                let start = if b + 1 >= s.line_count() && a > 0 { start - 1 } else { start };
                (start..end, String::new())
            })
            .collect();
        self.apply_keeping(edits, EditKind::Other);
    }

    fn toggle_comment(&mut self) {
        let s = self.snapshot();
        let Some(prefix) = self.language.line_comment() else {
            return self.toggle_block_comment();
        };
        let mut edits = Vec::new();
        for (a, b) in self.line_blocks() {
            let lines: Vec<(usize, String)> = (a..=b).map(|l| (l, s.line(l))).collect();
            let nonblank: Vec<&(usize, String)> = lines.iter().filter(|(_, t)| !t.trim().is_empty()).collect();
            if nonblank.is_empty() {
                continue;
            }
            let all = nonblank.iter().all(|(_, t)| t.trim_start().starts_with(prefix));
            let indent = nonblank.iter().map(|(_, t)| t.len() - t.trim_start().len()).min().unwrap_or(0);
            for (l, t) in nonblank {
                let start = s.line_start(*l);
                if all {
                    let at = t.len() - t.trim_start().len();
                    let mut n = prefix.len();
                    if t[at + n..].starts_with(' ') {
                        n += 1;
                    }
                    edits.push((start + at..start + at + n, String::new()));
                } else {
                    edits.push((start + indent..start + indent, format!("{prefix} ")));
                }
            }
        }
        self.apply_keeping(edits, EditKind::Other);
    }

    fn toggle_block_comment(&mut self) {
        let Some((open, close)) = self.language.block_comment() else { return };
        let s = self.snapshot();
        let sels = self.selections();
        let changes = sels
            .iter()
            .map(|sel| {
                let range = if sel.is_empty() {
                    let l = s.line_of(sel.head);
                    s.line_start(l)..s.line_end(l)
                } else {
                    sel.range()
                };
                let text = s.slice(range.clone());
                let trimmed = text.trim();
                let new = if trimmed.starts_with(open) && trimmed.ends_with(close) && trimmed.len() >= open.len() + close.len() {
                    let inner = &trimmed[open.len()..trimmed.len() - close.len()];
                    inner.strip_prefix(' ').unwrap_or(inner).strip_suffix(' ').unwrap_or(inner).to_string()
                } else {
                    format!("{open} {text} {close}")
                };
                let n = new.len();
                Change { range, text: new, select: 0..n, goal: None }
            })
            .collect();
        self.apply(changes, EditKind::Other);
    }

    // ----- clipboard

    fn clipboard_write(&mut self, text: String) {
        match &mut self.clipboard {
            Some(c) => c.write(text.clone()),
            None => self.memory_clipboard = text.clone(),
        }
    }

    fn clipboard_read(&mut self) -> String {
        match &mut self.clipboard {
            Some(c) => c.read().unwrap_or_default(),
            None => self.memory_clipboard.clone(),
        }
    }

    /// Copy the selections (whole lines when every selection is empty).
    /// Returns what was copied.
    pub fn copy(&mut self) -> String {
        let s = self.snapshot();
        let sels = self.selections();
        let linewise = sels.iter().all(Sel::is_empty);
        let pieces: Vec<String> = sels
            .iter()
            .map(|sel| {
                if linewise {
                    let l = s.line_of(sel.head);
                    format!("{}\n", s.line(l))
                } else {
                    s.slice(sel.range())
                }
            })
            .collect();
        let joined = if linewise { pieces.concat() } else { pieces.join("\n") };
        self.clip_meta = Some(ClipMeta { joined: joined.clone(), pieces, linewise });
        self.clipboard_write(joined.clone());
        joined
    }

    pub fn cut(&mut self) -> String {
        let text = self.copy();
        if self.selections().iter().all(Sel::is_empty) {
            self.delete_lines();
        } else {
            self.delete_with(EditKind::Other, |_, s| s.range());
        }
        text
    }

    /// Paste `text`. Text this editor copied from several selections is
    /// split back across the same number of carets; whole lines copied
    /// from carets go above the caret's line.
    pub fn paste_text(&mut self, text: &str) {
        let sels = self.selections();
        let meta = self.clip_meta.clone().filter(|m| m.joined == text);
        let s = self.snapshot();
        let changes: Vec<Change> = sels
            .iter()
            .enumerate()
            .map(|(i, sel)| {
                let piece = match &meta {
                    Some(m) if m.pieces.len() == sels.len() && sels.len() > 1 => m.pieces[i].clone(),
                    _ => text.to_string(),
                };
                if meta.as_ref().is_some_and(|m| m.linewise) && sel.is_empty() {
                    let start = s.line_start(s.line_of(sel.head));
                    let col = sel.head - start;
                    let n = piece.len();
                    return Change { range: start..start, text: piece, select: n + col..n + col, goal: None };
                }
                let n = piece.len();
                Change { range: sel.range(), text: piece, select: n..n, goal: None }
            })
            .collect();
        self.apply(changes, EditKind::Other);
    }

    pub fn paste(&mut self) {
        let text = self.clipboard_read();
        self.paste_text(&text);
    }

    // ----- multiple cursors

    fn add_cursor_vertical(&mut self, down: bool) {
        let mut sels = self.selections();
        let newest = self.newest();
        let p = self.display.to_display(newest.head, Bias::Right);
        let goal = newest.goal.unwrap_or(p.col);
        let mut row = p.row as i64;
        loop {
            row += if down { 1 } else { -1 };
            if row < 0 || row >= self.display.row_count() as i64 {
                return;
            }
            if !self.display.is_block_row(row as u32) {
                break;
            }
        }
        let o = self.display.to_buffer(DisplayPoint::new(row as u32, goal), Bias::Left);
        let id = self.fresh_id();
        sels.push(Sel { id, tail: o, head: o, goal: Some(goal) });
        self.store(sels);
        self.autoscroll();
    }

    fn select_word_or_occurrence(&mut self, all: bool) {
        let newest = self.newest();
        let mut sels = self.selections();
        if newest.is_empty() {
            let w = self.word_at(newest.head);
            if w.is_empty() {
                return;
            }
            sels.retain(|s| s.id != newest.id);
            let id = self.fresh_id();
            sels.push(Sel { id, tail: w.start, head: w.end, goal: None });
            self.store(sels);
            if !all {
                return;
            }
        }
        let needle = self.buffer.slice(self.newest().range());
        if needle.is_empty() {
            return;
        }
        let text = self.search_text();
        let starts: Vec<usize> = text.match_indices(needle.as_str()).map(|(i, _)| i).collect();
        let mut sels = self.selections();
        if all {
            for start in starts {
                let id = self.fresh_id();
                sels.push(Sel { id, tail: start, head: start + needle.len(), goal: None });
            }
        } else {
            let after = sels.iter().map(Sel::end).max().unwrap_or(0);
            let taken = |o: usize| sels.iter().any(|s| s.start() == o);
            let next = starts.iter().copied().find(|&o| o >= after && !taken(o)).or_else(|| starts.iter().copied().find(|&o| !taken(o)));
            let Some(start) = next else { return };
            let id = self.fresh_id();
            sels.push(Sel { id, tail: start, head: start + needle.len(), goal: None });
        }
        self.store(sels);
        self.autoscroll();
    }

    fn split_into_lines(&mut self) {
        let s = self.snapshot();
        let mut out = Vec::new();
        for sel in self.selections() {
            let (a, b) = (s.line_of(sel.start()), s.line_of(sel.end()));
            if a == b {
                out.push(sel);
                continue;
            }
            for l in a..=b {
                let start = if l == a { sel.start() } else { s.line_start(l) };
                let end = if l == b { sel.end() } else { s.line_end(l) };
                out.push(Sel { id: 0, tail: start, head: end, goal: None });
            }
        }
        let out = out
            .into_iter()
            .map(|mut s| {
                s.id = self.next_id;
                self.next_id += 1;
                s
            })
            .collect();
        self.store(out);
    }

    /// A box (column) selection between two display points: one selection
    /// per row, each between the two columns. Rows too short to reach the
    /// left column are skipped.
    pub fn select_box(&mut self, from: DisplayPoint, to: DisplayPoint) {
        let (top, bottom) = (from.row.min(to.row), from.row.max(to.row));
        let (left, right) = (from.col.min(to.col), from.col.max(to.col));
        let mut sels = Vec::new();
        for row in top..=bottom.min(self.display.row_count().saturating_sub(1)) {
            if self.display.is_block_row(row) || (self.display.row_width(row) < left && row != to.row) {
                continue;
            }
            let a = self.display.to_buffer(DisplayPoint::new(row, from.col.min(right).max(left)), Bias::Left);
            let b = self.display.to_buffer(DisplayPoint::new(row, to.col.min(right).max(left)), Bias::Left);
            let id = self.fresh_id();
            sels.push(Sel { id, tail: a, head: b, goal: Some(to.col) });
        }
        if !sels.is_empty() {
            self.store(sels);
        }
    }

    // ----- folds and brackets

    /// Fold the selections, or the bracket block around a caret.
    pub fn fold(&mut self) {
        for sel in self.selections() {
            let range = if sel.is_empty() {
                match self.enclosing_block(sel.head) {
                    Some(r) => r,
                    None => continue,
                }
            } else {
                sel.range()
            };
            self.display.fold(&self.buffer, range);
        }
        // Carets inside a fold move to its start.
        let sels = self
            .selections()
            .into_iter()
            .map(|mut s| {
                for (r, _) in self.display.folds() {
                    if r.start < s.head && s.head < r.end {
                        s.head = r.start;
                        s.tail = r.start;
                    }
                }
                s
            })
            .collect();
        self.store(sels);
    }

    pub fn fold_range(&mut self, range: Range<usize>) -> FoldId {
        self.display.fold(&self.buffer, range)
    }

    /// Show what an input method is composing at the newest caret, over what
    /// was selected, without putting it in the buffer. `caret` is a byte of
    /// `text`. Empty text ends it.
    pub fn compose(&mut self, text: &str, caret: Option<usize>) {
        if let Some(old) = self.composing.take() {
            self.display.remove_inlay(&self.buffer, old.id);
        }
        if text.is_empty() || self.read_only {
            return;
        }
        if self.selections().iter().any(|sel| !sel.is_empty()) {
            // As typing does, so one undo takes back both.
            self.delete_with(EditKind::Typing, |_, sel| sel.range());
        }
        // One row, whatever it is sent.
        let text = text.replace(['\n', '\r', '\t'], " ");
        let mut caret = caret.unwrap_or(text.len()).min(text.len());
        while !text.is_char_boundary(caret) {
            caret -= 1;
        }
        let id = self.display.insert_inlay(&self.buffer, self.newest().head, &text);
        self.composing = Some(Composing { id, caret, text });
    }

    /// What is being composed.
    pub fn composing(&self) -> Option<&Composing> {
        self.composing.as_ref()
    }

    /// Show `text` at `offset` without putting it in the buffer (type
    /// hints, ghost completions). It moves with edits around it.
    pub fn insert_inlay(&mut self, offset: usize, text: &str) -> InlayId {
        self.display.insert_inlay(&self.buffer, offset, text)
    }

    pub fn remove_inlay(&mut self, id: InlayId) {
        self.display.remove_inlay(&self.buffer, id);
    }

    /// Rows of `lines` above or below the line holding `offset`
    /// (diagnostics, review notes, deleted lines of a diff).
    pub fn insert_block(&mut self, offset: usize, placement: Placement, lines: Vec<String>, style: BlockStyle) -> BlockId {
        self.display.insert_block(&self.buffer, offset, placement, lines, style)
    }

    pub fn remove_block(&mut self, id: BlockId) {
        self.display.remove_block(&self.buffer, id);
    }

    /// Remove the fold covering `offset`. Returns whether there was one.
    pub fn unfold_at(&mut self, offset: usize) -> bool {
        self.display.unfold_at(&self.buffer, offset)
    }

    pub fn unfold(&mut self) {
        for sel in self.selections() {
            self.display.unfold_at(&self.buffer, sel.head);
        }
    }

    /// The inside of the innermost bracket pair around `o`, when it spans
    /// more than one line (what folding a block hides).
    fn enclosing_block(&self, o: usize) -> Option<Range<usize>> {
        let s = self.snapshot();
        let mut depth = 0i32;
        let mut pos = o;
        for c in s.chars_before(o).take(1 << 20) {
            pos -= c.len_utf8();
            if self.pairs().iter().any(|p| p.1 == c) {
                depth += 1;
            } else if let Some(&(open, close)) = self.pairs().iter().find(|p| p.0 == c) {
                if depth == 0 {
                    let end = self.matching_forward(pos, open, close)?;
                    if s.line_of(pos) != s.line_of(end) {
                        return Some(pos + 1..end);
                    }
                    return None;
                }
                depth -= 1;
            }
        }
        None
    }

    fn matching_forward(&self, at: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0i32;
        let mut pos = at;
        for c in self.snapshot().chars_from(at).take(1 << 20) {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(pos);
                }
            }
            pos += c.len_utf8();
        }
        None
    }

    fn matching_backward(&self, at: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0i32;
        let mut pos = at + close.len_utf8();
        for c in self.snapshot().chars_before(pos).take(1 << 20) {
            pos -= c.len_utf8();
            if c == close {
                depth += 1;
            } else if c == open {
                depth -= 1;
                if depth == 0 {
                    return Some(pos);
                }
            }
        }
        None
    }

    /// The bracket next to the caret and its partner, as two offsets of
    /// bracket characters.
    pub fn bracket_match(&self, o: usize) -> Option<(usize, usize)> {
        let s = self.snapshot();
        let check = |at: usize| -> Option<(usize, usize)> {
            let c = s.char_at(at)?;
            if let Some(&(open, close)) = self.pairs().iter().find(|p| p.0 == c) {
                return self.matching_forward(at, open, close).map(|m| (at, m));
            }
            if let Some(&(open, close)) = self.pairs().iter().find(|p| p.1 == c) {
                return self.matching_backward(at, open, close).map(|m| (at, m));
            }
            None
        };
        check(o).or_else(|| {
            let prev = s.char_before(o)?;
            check(o - prev.len_utf8())
        })
    }

    fn jump_to_bracket(&mut self) {
        let sels = self
            .selections()
            .into_iter()
            .map(|s| match self.bracket_match(s.head) {
                Some((_, m)) => Sel { tail: m, head: m, goal: None, ..s },
                None => s,
            })
            .collect();
        self.store(sels);
        self.autoscroll();
    }

    // ----- search

    fn search_text(&mut self) -> Arc<String> {
        let v = self.buffer.version();
        match &self.search_text {
            Some((version, text)) if *version == v => text.clone(),
            _ => {
                let text = Arc::new(self.buffer.text());
                self.search_text = Some((v, text.clone()));
                text
            }
        }
    }

    /// Start (or change) a search. Matches are found across the whole
    /// buffer and kept up to date as it changes. Returns the number of
    /// matches, or the regex error.
    pub fn set_search(&mut self, query: SearchQuery) -> Result<usize, String> {
        let pattern = if query.regex { query.text.clone() } else { regex::escape(&query.text) };
        let pattern = if query.whole_word { format!(r"\b(?:{pattern})\b") } else { pattern };
        let built = RegexBuilder::new(&pattern).case_insensitive(!query.case_sensitive).multi_line(true).size_limit(1 << 24).build();
        let (regex, error) = match built {
            Ok(r) if !query.text.is_empty() => (Some(r), None),
            Ok(_) => (None, None),
            Err(e) => (None, Some(format!("The search pattern does not parse: {e}. Turn regex off to search for it literally."))),
        };
        self.search = Some(Search { query, regex, error: error.clone(), matches: Vec::new(), version: u64::MAX });
        self.refresh_search();
        match error {
            Some(e) => Err(e),
            None => Ok(self.search.as_ref().map(|s| s.matches.len()).unwrap_or(0)),
        }
    }

    pub fn clear_search(&mut self) {
        self.search = None;
    }

    pub fn search_query(&self) -> Option<&SearchQuery> {
        self.search.as_ref().map(|s| &s.query)
    }

    pub fn search_error(&self) -> Option<&str> {
        self.search.as_ref().and_then(|s| s.error.as_deref())
    }

    fn refresh_search(&mut self) {
        let v = self.buffer.version();
        if self.search.as_ref().is_none_or(|s| s.version == v) {
            return;
        }
        let text = self.search_text();
        let Some(search) = &mut self.search else { return };
        search.matches = match &search.regex {
            Some(r) => r.find_iter(&text).filter(|m| !m.is_empty()).map(|m| m.range()).take(1 << 20).collect(),
            None => Vec::new(),
        };
        search.version = v;
    }

    /// Every match, in order.
    pub fn matches(&mut self) -> &[Range<usize>] {
        self.refresh_search();
        self.search.as_ref().map(|s| s.matches.as_slice()).unwrap_or(&[])
    }

    /// Matches overlapping a byte range (what the view highlights).
    pub fn matches_in(&mut self, range: Range<usize>) -> Vec<Range<usize>> {
        let all = self.matches();
        let a = all.partition_point(|m| m.end <= range.start);
        all[a..].iter().take_while(|m| m.start < range.end).cloned().collect()
    }

    /// Select the next (or previous) match after the newest selection.
    pub fn find_next(&mut self, forward: bool) -> bool {
        let newest = self.newest();
        let matches = self.matches().to_vec();
        if matches.is_empty() {
            return false;
        }
        let m = if forward {
            matches.iter().find(|m| m.start >= newest.end() && **m != newest.range()).or(matches.first())
        } else {
            matches.iter().rev().find(|m| m.end <= newest.start() && **m != newest.range()).or(matches.last())
        };
        let Some(m) = m.cloned() else { return false };
        let id = self.fresh_id();
        self.store(vec![Sel { id, tail: m.start, head: m.end, goal: None }]);
        self.autoscroll();
        true
    }

    fn replacement_for(&mut self, m: &Range<usize>, with: &str) -> String {
        let text = self.search_text();
        let Some(search) = &self.search else { return with.to_string() };
        match (&search.regex, search.query.regex) {
            (Some(r), true) => match r.captures_at(&text, m.start) {
                Some(caps) if caps.get(0).map(|c| c.range()) == Some(m.clone()) => {
                    let mut out = String::new();
                    caps.expand(with, &mut out);
                    out
                }
                _ => with.to_string(),
            },
            _ => with.to_string(),
        }
    }

    /// Replace the selected match (if the newest selection is one) and go
    /// to the next. `$1` refers to capture groups in regex mode.
    pub fn replace_next(&mut self, with: &str) -> bool {
        let newest = self.newest();
        let is_match = self.matches().contains(&newest.range());
        if is_match {
            let text = self.replacement_for(&newest.range(), with);
            let n = text.len();
            self.store(vec![newest]);
            self.apply(vec![Change { range: newest.range(), text, select: n..n, goal: None }], EditKind::Other);
        }
        self.find_next(true) || is_match
    }

    /// Replace every match as one undo step. Returns how many.
    pub fn replace_all(&mut self, with: &str) -> usize {
        let matches = self.matches().to_vec();
        if matches.is_empty() {
            return 0;
        }
        let edits: Vec<(Range<usize>, String)> = matches.iter().map(|m| (m.clone(), self.replacement_for(m, with))).collect();
        self.apply_keeping(edits, EditKind::Other);
        matches.len()
    }

    // ----- go to line

    /// Put a caret at a 0-based line and character column (clamped), and
    /// scroll it to the middle of the view.
    pub fn go_to_line(&mut self, line: usize, column: usize) {
        let s = self.snapshot();
        let line = line.min(s.line_count() - 1);
        let start = s.line_start(line);
        let chars = s.offset_to_char(start) + column;
        let o = s.char_to_offset(chars).min(s.line_end(line));
        let id = self.fresh_id();
        self.store(vec![Sel::caret(id, o)]);
        let row = self.display.to_display(o, Bias::Right).row as f32;
        self.set_scroll_top(row - self.viewport.rows as f32 / 2.0);
    }

    // ----- pointer

    /// A pointer press at a display point. `clicks` is 1, 2 (word) or 3
    /// (line). Shift extends the newest selection, cmd adds a caret, alt
    /// starts a box selection.
    pub fn click(&mut self, at: DisplayPoint, clicks: u32, mods: ClickModifiers) {
        let at = self.display.clip(at, Bias::Left);
        let o = self.display.to_buffer(at, Bias::Left);
        self.buffer.break_undo_group();
        let newest = self.newest();
        if mods.alt {
            self.drag = Some(Drag { mode: DragMode::Box(at), origin: (o, o), id: newest.id });
            self.select_box(at, at);
            return;
        }
        let (start, end, mode) = match clicks {
            0 | 1 => (o, o, DragMode::Char),
            2 => {
                let w = self.word_at(o);
                (w.start, w.end, DragMode::Word)
            }
            _ => {
                let s = self.snapshot();
                let l = s.line_of(o);
                let end = if l + 1 < s.line_count() { s.line_start(l + 1) } else { s.len() };
                (s.line_start(l), end, DragMode::Line)
            }
        };
        let mut sels = if mods.cmd { self.selections() } else { Vec::new() };
        let id = self.fresh_id();
        if mods.shift {
            let tail = newest.tail;
            sels = self.selections().into_iter().filter(|s| s.id != newest.id).collect();
            sels.push(Sel { id, tail, head: if o < tail { start } else { end }, goal: None });
            self.drag = Some(Drag { mode, origin: (tail, tail), id });
        } else {
            sels.push(Sel { id, tail: start, head: end, goal: None });
            self.drag = Some(Drag { mode, origin: (start, end), id });
        }
        self.store(sels);
    }

    /// The pointer moved with the button held.
    pub fn drag_to(&mut self, at: DisplayPoint) {
        let Some(drag) = self.drag else { return };
        let at = self.display.clip(at, Bias::Left);
        if let DragMode::Box(from) = drag.mode {
            self.select_box(from, at);
            return;
        }
        let o = self.display.to_buffer(at, Bias::Left);
        let (a, b) = drag.origin;
        let (start, end) = match drag.mode {
            DragMode::Word => {
                let w = self.word_at(o);
                (w.start, w.end)
            }
            DragMode::Line => {
                let s = self.snapshot();
                let l = s.line_of(o);
                (s.line_start(l), if l + 1 < s.line_count() { s.line_start(l + 1) } else { s.len() })
            }
            _ => (o, o),
        };
        let (tail, head) = if o < a { (b, start) } else { (a, end.max(b)) };
        let mut sels: Vec<Sel> = self.selections().into_iter().filter(|s| s.id != drag.id).collect();
        sels.push(Sel { id: drag.id, tail, head, goal: None });
        self.store(sels);
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    // ----- commands

    /// Run a command. Returns false for a command that did nothing because
    /// the editor is read-only.
    pub fn run(&mut self, command: Command) -> bool {
        let edits = !matches!(
            command,
            Command::Move(_)
                | Command::Select(_)
                | Command::SelectAll
                | Command::SelectLine
                | Command::SelectWord
                | Command::Copy
                | Command::AddCursorAbove
                | Command::AddCursorBelow
                | Command::AddNextOccurrence
                | Command::SelectAllOccurrences
                | Command::SplitSelectionIntoLines
                | Command::Fold
                | Command::Unfold
                | Command::UnfoldAll
                | Command::JumpToBracket
                | Command::FindNext
                | Command::FindPrevious
                | Command::Escape
        );
        if edits && self.read_only {
            return false;
        }
        match command {
            Command::Move(m) => self.move_all(m, false),
            Command::Select(m) => self.move_all(m, true),
            Command::Insert(text) => self.insert(&text),
            Command::Newline => self.newline(),
            Command::NewlineBelow => self.newline_at_line(true),
            Command::NewlineAbove => self.newline_at_line(false),
            Command::Tab => self.tab(),
            Command::Indent => self.indent_lines(false),
            Command::Outdent => self.indent_lines(true),
            Command::Backspace => self.backspace(),
            Command::Delete => self.delete_with(EditKind::Deleting, |ed, s| s.head..ed.grapheme_right(s.head)),
            Command::DeleteWordLeft => self.delete_with(EditKind::Deleting, |ed, s| ed.word_left(s.head)..s.head),
            Command::DeleteWordRight => self.delete_with(EditKind::Deleting, |ed, s| s.head..ed.word_right(s.head)),
            Command::DeleteToLineStart => self.delete_with(EditKind::Deleting, |ed, s| {
                let start = ed.row_start(s.head);
                if start == s.head { ed.grapheme_left(s.head)..s.head } else { start..s.head }
            }),
            Command::KillToLineEnd => self.kill_to_line_end(),
            Command::Yank => {
                let text = self.kill.clone();
                self.insert_plain(&text);
            }
            Command::Transpose => self.transpose(),
            Command::Undo => {
                if let Some(ranges) = self.buffer.undo() {
                    self.sync();
                    self.restore(ranges);
                }
            }
            Command::Redo => {
                if let Some(ranges) = self.buffer.redo() {
                    self.sync();
                    self.restore(ranges);
                }
            }
            Command::SelectAll => {
                let len = self.buffer.len();
                self.set_selections([0..len]);
            }
            Command::SelectLine => {
                let s = self.snapshot();
                let sels: Vec<Sel> = self
                    .selections()
                    .into_iter()
                    .map(|sel| {
                        let a = s.line_of(sel.start());
                        let b = s.line_of(sel.end());
                        let end = if b + 1 < s.line_count() { s.line_start(b + 1) } else { s.len() };
                        Sel { tail: s.line_start(a), head: end, goal: None, ..sel }
                    })
                    .collect();
                self.store(sels);
            }
            Command::SelectWord => {
                let sels: Vec<Sel> = self
                    .selections()
                    .into_iter()
                    .map(|sel| {
                        let w = self.word_at(sel.head);
                        Sel { tail: w.start, head: w.end, goal: None, ..sel }
                    })
                    .collect();
                self.store(sels);
            }
            Command::Copy => {
                self.copy();
            }
            Command::Cut => {
                self.cut();
            }
            Command::Paste => self.paste(),
            Command::MoveLineUp => self.move_lines(false),
            Command::MoveLineDown => self.move_lines(true),
            Command::DuplicateLineUp => self.duplicate_lines(false),
            Command::DuplicateLineDown => self.duplicate_lines(true),
            Command::DeleteLine => self.delete_lines(),
            Command::AddCursorAbove => self.add_cursor_vertical(false),
            Command::AddCursorBelow => self.add_cursor_vertical(true),
            Command::AddNextOccurrence => self.select_word_or_occurrence(false),
            Command::SelectAllOccurrences => self.select_word_or_occurrence(true),
            Command::SplitSelectionIntoLines => self.split_into_lines(),
            Command::ToggleComment => self.toggle_comment(),
            Command::Fold => self.fold(),
            Command::Unfold => self.unfold(),
            Command::UnfoldAll => self.display.unfold_all(&self.buffer),
            Command::JumpToBracket => self.jump_to_bracket(),
            Command::FindNext => {
                self.find_next(true);
            }
            Command::FindPrevious => {
                self.find_next(false);
            }
            Command::Escape => {
                // Several carets or a selection collapse to the newest
                // caret; a lone caret clears the search.
                if self.selections.len() > 1 || !self.newest().is_empty() {
                    let newest = self.newest();
                    self.store(vec![Sel { tail: newest.head, ..newest }]);
                } else {
                    self.search = None;
                }
            }
        }
        true
    }

    fn insert_plain(&mut self, text: &str) {
        let sels = self.selections();
        let n = text.len();
        let changes = sels.iter().map(|s| Change { range: s.range(), text: text.to_string(), select: n..n, goal: None }).collect();
        self.apply(changes, EditKind::Other);
    }

    fn restore(&mut self, ranges: Vec<Range<usize>>) {
        if ranges.is_empty() {
            // No recorded selections: keep carets where the anchors went.
            let sels = self.selections();
            self.store(sels);
        } else {
            self.set_selections(ranges);
        }
        self.autoscroll();
    }

    /// Line and character column of the newest caret (0-based), for a
    /// status bar.
    pub fn cursor_position(&self) -> (usize, usize) {
        self.buffer.offset_to_line_char(self.newest().head)
    }

    /// The point of the newest caret.
    pub fn cursor_point(&self) -> Point {
        self.buffer.offset_to_point(self.newest().head)
    }
}

/// Up to 256 bytes around `o` on its line, cut at char boundaries, for
/// grapheme segmentation without copying a long line.
fn window(s: &Snapshot, o: usize) -> (usize, String) {
    let line = s.line_of(o);
    let ls = s.line_start(line);
    let le = s.line_end(line);
    let a = s.clip(o.saturating_sub(128).max(ls), Bias::Left);
    let b = s.clip((o + 128).min(le), Bias::Right);
    (a, s.slice(a..b))
}
