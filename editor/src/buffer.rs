//! The text buffer: a rope, a version, an edit log, anchors and undo.
//!
//! * Offsets are **bytes** into the text, always on a char boundary. Every
//!   public function clamps what it is given (past the end, inside a
//!   character) instead of panicking: [`Snapshot::clip`] says how.
//! * Line endings are normalized to `\n` on the way in; the buffer remembers
//!   which ending the text had and [`Snapshot::text_with_line_endings`] puts
//!   it back.
//! * Every edit bumps the version by one and appends to the edit log, so an
//!   observer (highlighter, display map, a view) that last looked at version
//!   `N` asks [`Buffer::edits_since`] and touches only what changed.
//! * An [`Anchor`] is a position that follows the text: it is resolved by
//!   replaying the log since it was made, so it is `Copy`, needs no
//!   registration and costs nothing until it is read.
//! * A [`Snapshot`] is the text at one version; cloning it is O(1), and it
//!   is `Send`, for background work.

use std::ops::Range;

use ropey::Rope;

/// Which side a position sticks to when text is inserted exactly at it, or
/// which way a position inside a character (or inside a fold, an inlay, a
/// tab) is rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Bias {
    /// Stay before inserted text; round toward the start.
    #[default]
    Left,
    /// Move after inserted text; round toward the end.
    Right,
}

/// A line and a byte column within it. Both start at 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

impl Point {
    pub fn new(line: usize, column: usize) -> Point {
        Point { line, column }
    }
}

/// The line ending a text arrived with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }
}

/// A position that follows edits. See [`Buffer::resolve`] for the rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Anchor {
    pub(crate) offset: usize,
    pub(crate) version: u64,
    pub bias: Bias,
}

impl Anchor {
    /// The offset this anchor had at the version it was made.
    pub fn offset_at_creation(&self) -> usize {
        self.offset
    }

    pub fn version(&self) -> u64 {
        self.version
    }
}

/// One replacement: `old` (in the text before it) became `new` (in the text
/// after it). `new.start == old.start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The same edit in lines: the lines `start .. start + old_lines` of the
/// text before were replaced by `start .. start + new_lines` after. The
/// first and last line are counted as changed even when only part of them
/// was, so a per-line cache splices exactly this range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineEdit {
    pub start: usize,
    pub old_lines: usize,
    pub new_lines: usize,
}

/// One entry of the edit log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The version this edit produced.
    pub version: u64,
    pub edit: Edit,
    pub lines: LineEdit,
}

/// Coalescing class for undo: consecutive transactions of the same kind
/// (typing, deleting) merge into one undo step until the group is broken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Deleting,
    /// Never merged: paste, indent, line moves, replace-all.
    Other,
}

#[derive(Clone, Debug)]
struct Undoable {
    /// Where the edit happened, in the text just before it.
    start: usize,
    old_text: String,
    new_text: String,
}

/// One undo step: the edits and the selections before and after.
#[derive(Clone, Debug)]
struct Transaction {
    edits: Vec<Undoable>,
    before: Vec<Range<usize>>,
    after: Vec<Range<usize>>,
    kind: EditKind,
}

/// The text at one version. Cheap to clone and `Send`.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    rope: Rope,
    version: u64,
    line_ending: LineEnding,
}

/// Normalize line endings to `\n` and report which one the text used (the
/// first one seen).
pub fn normalize(text: &str) -> (std::borrow::Cow<'_, str>, Option<LineEnding>) {
    let Some(first) = text.find(['\r', '\n']) else {
        return (text.into(), None);
    };
    let ending =
        if text[first..].starts_with("\r\n") { LineEnding::CrLf } else { LineEnding::Lf };
    if !text.contains('\r') {
        return (text.into(), Some(ending));
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    (out.into(), Some(ending))
}

impl Snapshot {
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// The rope, for read-only access to chunks and iterators.
    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    /// Number of lines: one more than the number of `\n`.
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// The whole text, with `\n` endings.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// The whole text with the line ending it was loaded with.
    pub fn text_with_line_endings(&self) -> String {
        match self.line_ending {
            LineEnding::Lf => self.text(),
            LineEnding::CrLf => self.text().replace('\n', "\r\n"),
        }
    }

    /// Clamp `offset` to the text and move it to a char boundary: back to
    /// the start of the character it is inside with `Left`, forward past it
    /// with `Right`.
    pub fn clip(&self, offset: usize, bias: Bias) -> usize {
        let len = self.len();
        if offset >= len {
            return len;
        }
        let ch = self.rope.byte_to_char(offset);
        let start = self.rope.char_to_byte(ch);
        if start == offset || bias == Bias::Left { start } else { self.rope.char_to_byte(ch + 1) }
    }

    /// Clip both ends of a range and order them.
    pub fn clip_range(&self, range: Range<usize>) -> Range<usize> {
        let a = self.clip(range.start, Bias::Left);
        let b = self.clip(range.end, Bias::Right);
        a.min(b)..a.max(b)
    }

    /// The text in a byte range (clipped).
    pub fn slice(&self, range: Range<usize>) -> String {
        let r = self.clip_range(range);
        self.rope.byte_slice(r).to_string()
    }

    /// The character starting at `offset`, if any.
    pub fn char_at(&self, offset: usize) -> Option<char> {
        let o = self.clip(offset, Bias::Left);
        if o >= self.len() {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(o)))
    }

    /// The character ending at `offset`, if any.
    pub fn char_before(&self, offset: usize) -> Option<char> {
        let o = self.clip(offset, Bias::Left);
        if o == 0 {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(o) - 1))
    }

    /// Byte offset where line `line` starts (clamped to the last line).
    pub fn line_start(&self, line: usize) -> usize {
        let line = line.min(self.line_count() - 1);
        self.rope.line_to_byte(line)
    }

    /// Byte offset where line `line` ends, before its `\n`.
    pub fn line_end(&self, line: usize) -> usize {
        let line = line.min(self.line_count() - 1);
        if line + 1 < self.line_count() { self.rope.line_to_byte(line + 1) - 1 } else { self.len() }
    }

    /// Length of a line in bytes, without its `\n`.
    pub fn line_len(&self, line: usize) -> usize {
        self.line_end(line) - self.line_start(line)
    }

    /// A line's text, without its `\n`.
    pub fn line(&self, line: usize) -> String {
        self.rope.byte_slice(self.line_start(line)..self.line_end(line)).to_string()
    }

    /// A line's text as a rope slice (no copy), without its `\n`.
    pub fn line_slice(&self, line: usize) -> ropey::RopeSlice<'_> {
        self.rope.byte_slice(self.line_start(line)..self.line_end(line))
    }

    /// Which line holds `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset.min(self.len()))
    }

    pub fn offset_to_point(&self, offset: usize) -> Point {
        let o = self.clip(offset, Bias::Left);
        let line = self.rope.byte_to_line(o);
        Point { line, column: o - self.rope.line_to_byte(line) }
    }

    /// The offset of a point. A line past the end is the end of the text; a
    /// column past the end of its line is the end of the line; a column
    /// inside a character rounds by `Left`.
    pub fn point_to_offset(&self, point: Point) -> usize {
        if point.line >= self.line_count() {
            return self.len();
        }
        let start = self.line_start(point.line);
        let end = self.line_end(point.line);
        self.clip((start + point.column).min(end), Bias::Left)
    }

    /// Clamp a point to the text.
    pub fn clip_point(&self, point: Point, bias: Bias) -> Point {
        if point.line >= self.line_count() {
            return self.offset_to_point(self.len());
        }
        let start = self.line_start(point.line);
        let end = self.line_end(point.line);
        let o = self.clip((start + point.column).min(end), bias).min(end);
        Point { line: point.line, column: o - start }
    }

    /// Characters (Unicode scalar values) before `offset`.
    pub fn offset_to_char(&self, offset: usize) -> usize {
        self.rope.byte_to_char(self.clip(offset, Bias::Left))
    }

    pub fn char_to_offset(&self, chars: usize) -> usize {
        self.rope.char_to_byte(chars.min(self.rope.len_chars()))
    }

    /// UTF-16 code units before `offset` (what JavaScript, LSP and AppKit count).
    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.rope.char_to_utf16_cu(self.offset_to_char(offset))
    }

    /// The offset of a UTF-16 position. One in the middle of a surrogate
    /// pair rounds to the start of that character.
    pub fn utf16_to_offset(&self, units: usize) -> usize {
        let units = units.min(self.rope.len_utf16_cu());
        self.rope.char_to_byte(self.rope.utf16_cu_to_char(units))
    }

    /// Line and column counted in characters, for a status bar.
    pub fn offset_to_line_char(&self, offset: usize) -> (usize, usize) {
        let p = self.offset_to_point(offset);
        let start = self.line_start(p.line);
        (p.line, self.offset_to_char(start + p.column) - self.offset_to_char(start))
    }

    /// The characters from `offset` on.
    pub fn chars_from(&self, offset: usize) -> ropey::iter::Chars<'_> {
        self.rope.chars_at(self.offset_to_char(offset))
    }

    /// The characters before `offset`, nearest first.
    pub fn chars_before(&self, offset: usize) -> impl Iterator<Item = char> + '_ {
        let mut it = self.rope.chars_at(self.offset_to_char(offset));
        std::iter::from_fn(move || it.prev())
    }
}

/// The buffer: the current snapshot, the edit log and undo history.
#[derive(Clone, Debug)]
pub struct Buffer {
    snapshot: Snapshot,
    log: Vec<Change>,
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    open: Option<Transaction>,
    /// Whether the next transaction may merge into the last undo step.
    can_merge: bool,
    /// The last appended chunk ended in `\r`: a `\n` starting the next one
    /// belongs to the same line ending.
    pending_cr: bool,
}

impl Default for Buffer {
    fn default() -> Self {
        Buffer::new("")
    }
}

impl std::ops::Deref for Buffer {
    type Target = Snapshot;
    fn deref(&self) -> &Snapshot {
        &self.snapshot
    }
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        let (text, ending) = normalize(text);
        Buffer {
            snapshot: Snapshot { rope: Rope::from_str(&text), version: 0, line_ending: ending.unwrap_or_default() },
            log: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            open: None,
            can_merge: false,
            pending_cr: false,
        }
    }

    /// A cheap copy of the current text, for background work.
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }

    /// The edits after `version`, oldest first, each in the coordinates of
    /// the text just before it. A version from the future gives nothing.
    pub fn edits_since(&self, version: u64) -> &[Change] {
        let start = (version as usize).min(self.log.len());
        &self.log[start..]
    }

    /// An anchor at `offset` (clipped) for the current version.
    pub fn anchor(&self, offset: usize, bias: Bias) -> Anchor {
        Anchor { offset: self.clip(offset, bias), version: self.version, bias }
    }

    /// Where an anchor is now. For each edit since it was made, replacing
    /// `s..e` with `n` bytes:
    ///
    /// * before `s` it stays; after `e` it shifts by `n - (e - s)`;
    /// * at an insertion point (`s == e`) it stays with `Left` and moves
    ///   past the inserted text with `Right`;
    /// * at the start of a replaced range it stays at `s`; at its end it
    ///   goes to the end of the new text; strictly inside it goes to the
    ///   start (`Left`) or the end (`Right`) of the new text.
    pub fn resolve(&self, anchor: Anchor) -> usize {
        let mut o = anchor.offset;
        for change in self.edits_since(anchor.version) {
            o = transform(o, &change.edit, anchor.bias);
        }
        self.clip(o, anchor.bias)
    }

    /// The same position, re-made at the current version so later resolves
    /// replay nothing.
    pub fn refresh(&self, anchor: Anchor) -> Anchor {
        Anchor { offset: self.resolve(anchor), version: self.version, bias: anchor.bias }
    }

    /// Start an undo step. Edits until [`Buffer::end_transaction`] undo
    /// together, and undoing restores `selections`.
    pub fn start_transaction(&mut self, selections: Vec<Range<usize>>) {
        if self.open.is_none() {
            self.open = Some(Transaction { edits: Vec::new(), before: selections, after: Vec::new(), kind: EditKind::Other });
        }
    }

    /// Finish the undo step; redoing restores `selections`. A step of the
    /// same `kind` as the last one (typing after typing) merges into it
    /// unless [`Buffer::break_undo_group`] was called in between.
    pub fn end_transaction(&mut self, selections: Vec<Range<usize>>, kind: EditKind) {
        let Some(mut tx) = self.open.take() else { return };
        if tx.edits.is_empty() {
            return;
        }
        tx.after = selections;
        tx.kind = kind;
        self.redo.clear();
        if self.can_merge
            && kind != EditKind::Other
            && let Some(last) = self.undo.last_mut()
            && last.kind == kind
        {
            last.edits.extend(tx.edits);
            last.after = tx.after;
        } else {
            self.undo.push(tx);
        }
        self.can_merge = kind != EditKind::Other;
    }

    /// The next edit starts a new undo step (the caret moved, say).
    pub fn break_undo_group(&mut self) {
        self.can_merge = false;
    }

    /// Replace each range with its text, as one batch. Ranges are in the
    /// coordinates of the text before the batch; they are clipped, and
    /// overlapping ones are merged (their texts joined in order). Returns
    /// the ranges the new texts occupy afterwards, in the order given.
    pub fn edit<S: AsRef<str>>(&mut self, edits: impl IntoIterator<Item = (Range<usize>, S)>) -> Vec<Range<usize>> {
        let mut items: Vec<(usize, Range<usize>, String)> = edits
            .into_iter()
            .enumerate()
            .map(|(i, (range, text))| (i, self.clip_range(range), normalize(text.as_ref()).0.into_owned()))
            .collect();
        items.sort_by_key(|(_, r, _)| (r.start, r.end));
        // Merge overlaps.
        let mut merged: Vec<(Vec<usize>, Range<usize>, String)> = Vec::new();
        for (i, range, text) in items {
            match merged.last_mut() {
                Some((ids, last, joined)) if range.start < last.end => {
                    last.end = last.end.max(range.end);
                    joined.push_str(&text);
                    ids.push(i);
                }
                _ => merged.push((vec![i], range, text)),
            }
        }
        let auto = self.open.is_none();
        if auto {
            self.start_transaction(Vec::new());
        }
        // Apply back to front so earlier ranges stay valid; then compute
        // where each new text ends up.
        for (_, range, text) in merged.iter().rev() {
            self.replace(range.clone(), text);
        }
        let mut out = vec![0..0; merged.iter().map(|(ids, _, _)| ids.len()).sum()];
        let mut shift: isize = 0;
        for (ids, range, text) in &merged {
            let start = (range.start as isize + shift) as usize;
            for &i in ids {
                if let Some(slot) = out.get_mut(i) {
                    *slot = start..start + text.len();
                }
            }
            shift += text.len() as isize - (range.end - range.start) as isize;
        }
        if auto {
            self.end_transaction(Vec::new(), EditKind::Other);
        }
        out
    }

    /// One primitive replacement; clipped ranges only.
    fn replace(&mut self, range: Range<usize>, text: &str) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        let rope = &mut self.snapshot.rope;
        let start_line = rope.byte_to_line(range.start);
        let end_line = rope.byte_to_line(range.end);
        let old_text = if range.is_empty() { String::new() } else { rope.byte_slice(range.clone()).to_string() };
        let c0 = rope.byte_to_char(range.start);
        let c1 = rope.byte_to_char(range.end);
        rope.remove(c0..c1);
        rope.insert(c0, text);
        self.snapshot.version += 1;
        let new_lines = 1 + memchr_count(text.as_bytes());
        self.log.push(Change {
            version: self.snapshot.version,
            edit: Edit { old: range.clone(), new: range.start..range.start + text.len() },
            lines: LineEdit { start: start_line, old_lines: end_line - start_line + 1, new_lines },
        });
        if let Some(tx) = &mut self.open {
            tx.edits.push(Undoable { start: range.start, old_text, new_text: text.to_string() });
        }
    }

    /// Append at the end, for streamed output. Costs O(chunk + log n): the
    /// rest of the text is not touched or copied. Not recorded for undo. A
    /// `\r\n` split across two chunks is still one line ending.
    pub fn append(&mut self, chunk: &str) {
        let mut chunk = chunk;
        if self.pending_cr && chunk.starts_with('\n') {
            chunk = &chunk[1..];
        }
        if chunk.is_empty() {
            return;
        }
        self.pending_cr = chunk.ends_with('\r');
        let (text, _) = normalize(chunk);
        let end = self.len();
        let open = self.open.take();
        self.replace(end..end, &text);
        self.open = open;
    }

    /// Replace the whole text (a reload). One undo step.
    pub fn set_text(&mut self, text: &str) {
        let len = self.len();
        self.edit([(0..len, text)]);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the last step. Returns the selections to restore.
    pub fn undo(&mut self) -> Option<Vec<Range<usize>>> {
        self.open = None;
        let tx = self.undo.pop()?;
        for e in tx.edits.iter().rev() {
            self.replace(e.start..e.start + e.new_text.len(), &e.old_text);
        }
        let before = tx.before.clone();
        self.redo.push(tx);
        self.can_merge = false;
        Some(before)
    }

    /// Redo the last undone step. Returns the selections to restore.
    pub fn redo(&mut self) -> Option<Vec<Range<usize>>> {
        self.open = None;
        let tx = self.redo.pop()?;
        for e in &tx.edits {
            self.replace(e.start..e.start + e.old_text.len(), &e.new_text);
        }
        let after = tx.after.clone();
        self.undo.push(tx);
        self.can_merge = false;
        Some(after)
    }
}

/// Map one offset through one edit (see [`Buffer::resolve`]).
pub fn transform(o: usize, edit: &Edit, bias: Bias) -> usize {
    let (s, e) = (edit.old.start, edit.old.end);
    let n = edit.new.end - edit.new.start;
    if o < s {
        o
    } else if o > e {
        o + n - (e - s)
    } else if s == e {
        if bias == Bias::Left { s } else { s + n }
    } else if o == s {
        s
    } else if o == e {
        s + n
    } else if bias == Bias::Left {
        s
    } else {
        s + n
    }
}

fn memchr_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_is_normalized_and_restored() {
        let b = Buffer::new("a\r\nb\r\nc");
        assert_eq!(b.text(), "a\nb\nc");
        assert_eq!(b.line_ending(), LineEnding::CrLf);
        assert_eq!(b.text_with_line_endings(), "a\r\nb\r\nc");
    }

    #[test]
    fn split_crlf_across_appends_is_one_newline() {
        let mut b = Buffer::new("");
        b.append("one\r");
        b.append("\ntwo");
        assert_eq!(b.text(), "one\ntwo");
    }
}
