//! The display map: buffer positions to display rows and columns, and back.
//!
//! Layers, from the buffer up:
//!
//! 1. **folds** ([`fold`]) hide ranges behind a `⋯` and join lines;
//! 2. **inlays** ([`inlay`]) insert text that is not in the buffer;
//! 3. **tabs** ([`tab`]) expand to the next stop and give every character
//!    its width in columns;
//! 4. **soft wrap** ([`wrap`]) breaks a display line into rows;
//! 5. **blocks** ([`block`]) insert whole rows above or below a line.
//!
//! The map keeps one count per buffer line (the rows it takes) in a
//! [`SumVec`], so "which row does line L start at" and "which line holds row
//! R" cost microseconds on a million lines. [`DisplayMap::sync`] reads the
//! buffer's edit log and recomputes only the lines that changed; a line's
//! full layout (where its rows start) is computed when it is shown or
//! queried, and cached until it changes.
//!
//! Conversions take a [`Bias`] wherever a position is ambiguous: inside a
//! fold, at an inlay, inside a tab or a wide character, on a wrap boundary,
//! on a block row, past the end of a row.

pub mod block;
pub mod fold;
pub mod inlay;
pub mod tab;
pub mod wrap;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use crate::buffer::{Bias, Buffer, Snapshot};
use crate::sumvec::SumVec;
pub use block::{Block, BlockId, BlockSet, BlockStyle, Placement};
pub use fold::{FoldId, FoldSet};
pub use inlay::{InlayId, InlaySet};

/// The placeholder a fold shows.
pub const FOLD_PLACEHOLDER: char = '⋯';

/// Cells between checkpoints in a long display line.
const MARK_EVERY: u32 = 1024;

/// A row and a column in the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct DisplayPoint {
    pub row: u32,
    pub col: u32,
}

impl DisplayPoint {
    pub fn new(row: u32, col: u32) -> DisplayPoint {
        DisplayPoint { row, col }
    }
}

/// One piece of a display line.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Buffer text, never containing a line break.
    Text(Range<usize>),
    /// An inlay at a buffer offset.
    Inlay { id: InlayId, at: usize, text: Rc<str> },
    /// A fold's placeholder, standing for a buffer range.
    Fold { id: FoldId, range: Range<usize> },
}

/// A place inside a display line: a piece, a byte inside it, and the
/// column there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Pos {
    piece: u32,
    byte: u32,
    col: u32,
    /// The buffer offset at this place.
    offset: usize,
}

/// Where a display line's rows start, and checkpoints for long rows.
#[derive(Debug)]
struct LineLayout {
    pieces: Vec<Piece>,
    /// Starts of rows; the first is the line's start.
    rows: Vec<Pos>,
    /// Every `MARK_EVERY` cells, for jumping into a long row.
    marks: Vec<Pos>,
    width: u32,
    end_offset: usize,
}

/// What a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Text,
    Tab,
    /// A control character shown as its control picture.
    Control,
    Inlay(InlayId),
    Fold(FoldId),
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    pos: Pos,
    ch: char,
    width: u32,
    /// Bytes of buffer text it stands for (0 for inlays).
    len: usize,
    kind: CellKind,
}

/// A run of cells in a row of the same kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// What to draw: the buffer text itself for `Text`, spaces for a tab,
    /// the control picture, the inlay's text, or the fold placeholder.
    pub text: String,
    /// Column within the row where the chunk starts.
    pub col: u32,
    /// Columns it takes.
    pub cols: u32,
    /// The buffer range it stands for (empty for an inlay).
    pub range: Range<usize>,
    pub kind: CellKind,
}

/// What a display row shows.
#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    /// Text of a buffer line; `wrap` is the row's index within the line.
    Text { wrap: u32 },
    /// A block row.
    Block { id: BlockId, index: u32, text: String, style: BlockStyle },
}

/// One row, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayRow {
    pub row: u32,
    /// The buffer line it belongs to (the first line of a folded run).
    pub line: usize,
    pub kind: RowKind,
    /// Columns in the row.
    pub width: u32,
    /// Buffer range the row covers.
    pub range: Range<usize>,
    pub chunks: Vec<Chunk>,
}

/// Iterates the cells of a display line from a position.
struct Cells<'a> {
    snapshot: &'a Snapshot,
    pieces: &'a [Piece],
    tab_size: u32,
    pos: Pos,
    text: Option<ropey::iter::Chars<'a>>,
}

impl<'a> Cells<'a> {
    fn new(snapshot: &'a Snapshot, pieces: &'a [Piece], tab_size: u32, pos: Pos) -> Cells<'a> {
        let mut cells = Cells { snapshot, pieces, tab_size, pos, text: None };
        cells.open();
        cells
    }

    fn open(&mut self) {
        self.text = match self.pieces.get(self.pos.piece as usize) {
            Some(Piece::Text(r)) => Some(self.snapshot.rope().byte_slice(r.start + self.pos.byte as usize..r.end).chars()),
            _ => None,
        };
    }

    fn advance_piece(&mut self) {
        self.pos.piece += 1;
        self.pos.byte = 0;
        self.pos.offset = match self.pieces.get(self.pos.piece as usize) {
            Some(Piece::Text(r)) => r.start,
            Some(Piece::Inlay { at, .. }) => *at,
            Some(Piece::Fold { range, .. }) => range.start,
            None => self.pos.offset,
        };
        self.open();
    }
}

impl Iterator for Cells<'_> {
    type Item = Cell;
    fn next(&mut self) -> Option<Cell> {
        loop {
            let piece = self.pieces.get(self.pos.piece as usize)?;
            let here = self.pos;
            match piece {
                Piece::Text(_) => {
                    let Some(c) = self.text.as_mut().and_then(|t| t.next()) else {
                        self.advance_piece();
                        continue;
                    };
                    let w = tab::width(c, here.col, self.tab_size);
                    let kind = if c == '\t' {
                        CellKind::Tab
                    } else if tab::shown(c) != c {
                        CellKind::Control
                    } else {
                        CellKind::Text
                    };
                    self.pos.byte += c.len_utf8() as u32;
                    self.pos.offset += c.len_utf8();
                    self.pos.col += w;
                    return Some(Cell { pos: here, ch: c, width: w, len: c.len_utf8(), kind });
                }
                Piece::Inlay { id, text, at } => {
                    let Some(c) = text[here.byte as usize..].chars().next() else {
                        self.advance_piece();
                        continue;
                    };
                    let w = if c == '\t' { 1 } else { tab::width(c, here.col, self.tab_size) };
                    self.pos.byte += c.len_utf8() as u32;
                    self.pos.offset = *at;
                    self.pos.col += w;
                    return Some(Cell { pos: here, ch: c, width: w, len: 0, kind: CellKind::Inlay(*id) });
                }
                Piece::Fold { id, range } => {
                    if here.byte > 0 {
                        self.advance_piece();
                        continue;
                    }
                    self.pos.byte = 1;
                    self.pos.offset = range.end;
                    self.pos.col += 1;
                    return Some(Cell { pos: here, ch: FOLD_PLACEHOLDER, width: 1, len: range.len(), kind: CellKind::Fold(*id) });
                }
            }
        }
    }
}

/// Buffer positions to display positions and back. See the module docs.
pub struct DisplayMap {
    snapshot: Snapshot,
    version: u64,
    tab_size: u32,
    wrap: Option<u32>,
    folds: FoldSet,
    inlays: InlaySet,
    blocks: BlockSet,
    /// Rows per buffer line (0 for a line hidden by a fold).
    rows: SumVec,
    layouts: RefCell<HashMap<usize, Rc<LineLayout>>>,
}

impl DisplayMap {
    pub fn new(buffer: &Buffer) -> DisplayMap {
        let mut map = DisplayMap {
            snapshot: buffer.snapshot(),
            version: buffer.version(),
            tab_size: 4,
            wrap: None,
            folds: FoldSet::default(),
            inlays: InlaySet::default(),
            blocks: BlockSet::default(),
            rows: SumVec::new(),
            layouts: RefCell::new(HashMap::new()),
        };
        map.rebuild();
        map
    }

    /// Recompute every line: after a tab size or wrap width change.
    fn rebuild(&mut self) {
        self.layouts.borrow_mut().clear();
        let lines = self.snapshot.line_count();
        if self.wrap.is_none() && self.folds.is_empty() && self.blocks.is_empty() {
            self.rows = SumVec::filled(lines, 1);
            return;
        }
        let counts: Vec<u32> = (0..lines).map(|l| self.count_rows(l)).collect();
        self.rows = SumVec::from_values(counts);
    }

    pub fn tab_size(&self) -> u32 {
        self.tab_size
    }

    pub fn set_tab_size(&mut self, tab_size: u32) {
        let tab_size = tab_size.clamp(1, 32);
        if tab_size != self.tab_size {
            self.tab_size = tab_size;
            self.rebuild();
        }
    }

    pub fn wrap_width(&self) -> Option<u32> {
        self.wrap
    }

    /// Soft wrap at this many columns, or not at all.
    pub fn set_wrap_width(&mut self, width: Option<u32>) {
        let width = width.map(|w| w.clamp(1, 1 << 20));
        if width != self.wrap {
            self.wrap = width;
            self.rebuild();
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Catch up with the buffer: splice the per-line counts for each edit
    /// since the last sync, re-resolve folds, inlays and blocks, and
    /// recompute only the lines that changed. Returns the dirty line ranges.
    pub fn sync(&mut self, buffer: &Buffer) -> Vec<Range<usize>> {
        let changes = buffer.edits_since(self.version);
        if changes.is_empty() {
            return Vec::new();
        }
        let mut dirty: Vec<Range<usize>> = Vec::new();
        for change in changes {
            let le = change.lines;
            for r in &mut dirty {
                *r = shift_lines(r.clone(), le.start, le.old_lines, le.new_lines);
            }
            self.rows.splice(le.start..le.start + le.old_lines, std::iter::repeat_n(0, le.new_lines));
            dirty.push(le.start..le.start + le.new_lines);
        }
        self.snapshot = buffer.snapshot();
        self.version = buffer.version();
        self.folds.resolve(buffer);
        self.inlays.resolve(buffer);
        self.blocks.resolve(buffer);
        let dirty = merge_ranges(dirty);
        self.layouts.borrow_mut().clear();
        self.recompute(&dirty);
        dirty
    }

    /// Recompute counts for these lines and for the display lines that
    /// contain them.
    fn recompute(&mut self, dirty: &[Range<usize>]) {
        let lines = self.snapshot.line_count();
        let mut starts = Vec::new();
        for r in dirty {
            for line in r.start.min(lines)..r.end.min(lines) {
                let count = self.count_rows(line);
                self.rows.set(line, count);
                if count == 0 {
                    starts.push(self.folds.visual_start(&self.snapshot, line));
                }
            }
        }
        starts.sort();
        starts.dedup();
        for line in starts {
            let count = self.count_rows(line);
            self.rows.set(line, count);
        }
        debug_assert_eq!(self.rows.len(), lines);
    }

    fn touch_lines(&mut self, lines: Vec<Range<usize>>) {
        self.layouts.borrow_mut().clear();
        let merged = merge_ranges(lines);
        self.recompute(&merged);
    }

    // ----- decorations

    /// Fold a range. Typing at either edge happens outside the fold.
    pub fn fold(&mut self, buffer: &Buffer, range: Range<usize>) -> FoldId {
        self.sync(buffer);
        let id = self.folds.add(buffer, range);
        let spans = self.folds.line_spans(&self.snapshot);
        self.touch_lines(spans);
        id
    }

    pub fn unfold(&mut self, buffer: &Buffer, id: FoldId) -> bool {
        self.sync(buffer);
        let Some(range) = self.folds.remove(buffer, id) else { return false };
        let span = self.snapshot.line_of(range.start)..self.snapshot.line_of(range.end) + 1;
        self.touch_lines(vec![span]);
        true
    }

    /// Remove every fold touching `offset`. Returns whether any was.
    pub fn unfold_at(&mut self, buffer: &Buffer, offset: usize) -> bool {
        self.sync(buffer);
        let ids: Vec<FoldId> = self
            .folds
            .ranges()
            .iter()
            .filter(|(r, _)| r.start <= offset && offset <= r.end)
            .map(|(_, id)| *id)
            .collect();
        let mut any = false;
        for id in ids {
            any |= self.unfold(buffer, id);
        }
        any
    }

    pub fn unfold_all(&mut self, buffer: &Buffer) {
        self.sync(buffer);
        let spans: Vec<Range<usize>> = self
            .folds
            .clear()
            .into_iter()
            .map(|r| self.snapshot.line_of(r.start)..self.snapshot.line_of(r.end) + 1)
            .collect();
        self.touch_lines(spans);
    }

    /// Resolved folds: sorted, disjoint.
    pub fn folds(&self) -> &[(Range<usize>, FoldId)] {
        self.folds.ranges()
    }

    pub fn insert_inlay(&mut self, buffer: &Buffer, offset: usize, text: &str) -> InlayId {
        self.sync(buffer);
        let id = self.inlays.add(buffer, offset, text);
        let line = self.snapshot.line_of(offset.min(self.snapshot.len()));
        self.touch_lines(vec![line..line + 1]);
        id
    }

    /// Every inlay as `(offset, text)`, in display order.
    pub fn inlays(&self) -> Vec<(InlayId, usize, String)> {
        self.inlays.in_range(0, usize::MAX).map(|(o, i)| (i.id, o, i.text.clone())).collect()
    }

    /// Every block as `(line, block)`, in display order per line.
    pub fn blocks(&self) -> Vec<(usize, Block)> {
        let mut out = Vec::new();
        for line in self.blocks.lines() {
            for placement in [Placement::Above, Placement::Below] {
                let mut k = 0;
                while let Some((b, i)) = self.blocks.row(line, placement, k) {
                    if i == 0 {
                        out.push((line, b.clone()));
                    }
                    k += 1;
                }
            }
        }
        out
    }

    pub fn remove_inlay(&mut self, buffer: &Buffer, id: InlayId) {
        self.sync(buffer);
        if let Some(offset) = self.inlays.remove(id) {
            let line = self.snapshot.line_of(offset);
            self.touch_lines(vec![line..line + 1]);
        }
    }

    pub fn clear_inlays(&mut self, buffer: &Buffer) {
        self.sync(buffer);
        let lines = self.inlays.clear().into_iter().map(|o| self.snapshot.line_of(o)).map(|l| l..l + 1).collect();
        self.touch_lines(lines);
    }

    /// Insert rows above or below the line holding `offset`.
    pub fn insert_block(
        &mut self,
        buffer: &Buffer,
        offset: usize,
        placement: Placement,
        lines: Vec<String>,
        style: BlockStyle,
    ) -> BlockId {
        self.sync(buffer);
        let (id, line) = self.blocks.add(buffer, offset, placement, lines, style);
        self.touch_lines(vec![line..line + 1]);
        id
    }

    pub fn remove_block(&mut self, buffer: &Buffer, id: BlockId) {
        self.sync(buffer);
        if let Some(line) = self.blocks.remove(buffer, id) {
            self.touch_lines(vec![line..line + 1]);
        }
    }

    pub fn clear_blocks(&mut self, buffer: &Buffer) {
        self.sync(buffer);
        let lines = self.blocks.clear(buffer).into_iter().map(|l| l..l + 1).collect();
        self.touch_lines(lines);
    }

    // ----- layout of one display line

    /// The pieces of the display line starting at buffer line `line`.
    fn pieces(&self, line: usize) -> (Vec<Piece>, usize) {
        let s = &self.snapshot;
        let mut pieces = Vec::new();
        let mut pos = s.line_start(line);
        let mut line_end = s.line_end(line);
        loop {
            let fold = self.folds.starting_in(pos, line_end).cloned();
            let stop = fold.as_ref().map(|(r, _)| r.start).unwrap_or(line_end);
            for (at, inlay) in self.inlays.in_range(pos, stop) {
                if at > pos {
                    pieces.push(Piece::Text(pos..at));
                    pos = at;
                }
                pieces.push(Piece::Inlay { id: inlay.id, at, text: inlay.text.as_str().into() });
            }
            if stop > pos {
                pieces.push(Piece::Text(pos..stop));
            }
            match fold {
                Some((range, id)) => {
                    // Inlays inside the fold are hidden; ones at its end show after it.
                    pieces.push(Piece::Fold { id, range: range.clone() });
                    pos = range.end;
                    line_end = s.line_end(s.line_of(pos));
                    // Inlays exactly at the fold's end come next round; skip
                    // those strictly inside (they were before `pos`).
                }
                None => break,
            }
        }
        // Avoid repeating inlays at the fold end and the next stop: in_range
        // is inclusive on both ends, so an inlay at `pos` after a fold is
        // picked up once by the next round only.
        dedup_inlays(&mut pieces);
        (pieces, line_end)
    }

    /// Rows the line takes, blocks included; 0 when a fold hides it.
    fn count_rows(&self, line: usize) -> u32 {
        if self.folds.hides_line(&self.snapshot, line) {
            return 0;
        }
        let (above, below) = self.blocks.rows_at(line);
        above + self.wrap_rows(line) + below
    }

    fn wrap_rows(&self, line: usize) -> u32 {
        let Some(width) = self.wrap else { return 1 };
        let s = &self.snapshot;
        let start = s.line_start(line);
        let end = s.line_end(line);
        // Fast path: no tab, no decoration, and fewer bytes than columns
        // (no character is wider in columns than in UTF-8 bytes, tabs aside).
        if end - start <= width as usize
            && self.folds.starting_in(start, end).is_none()
            && self.inlays.in_range(start, end).next().is_none()
            && !s.rope().byte_slice(start..end).bytes().any(|b| b == b'\t')
        {
            return 1;
        }
        self.layout(line).rows.len() as u32
    }

    fn layout(&self, line: usize) -> Rc<LineLayout> {
        if let Some(layout) = self.layouts.borrow().get(&line) {
            return layout.clone();
        }
        let (pieces, end_offset) = self.pieces(line);
        let start = Pos { offset: self.snapshot.line_start(line), ..Pos::default() };
        let mut rows = vec![start];
        let mut marks = vec![start];
        let mut wrapper = self.wrap.map(wrap::Wrapper::<Pos>::new);
        let mut breaks = Vec::new();
        let mut width = 0;
        let mut n = 0u32;
        for cell in Cells::new(&self.snapshot, &pieces, self.tab_size, start) {
            if let Some(w) = &mut wrapper {
                w.push(cell.pos, cell.width, cell.ch == ' ' || cell.ch == '\t', &mut breaks);
                rows.extend(breaks.drain(..).map(|(p, _)| p));
            }
            n += 1;
            if n.is_multiple_of(MARK_EVERY) {
                marks.push(cell.pos);
            }
            width = cell.pos.col + cell.width;
        }
        let layout = Rc::new(LineLayout { pieces, rows, marks, width, end_offset });
        let mut cache = self.layouts.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(line, layout.clone());
        layout
    }

    /// Cells of a layout from the last checkpoint at or before `pos`.
    fn cells_from<'a>(&'a self, layout: &'a LineLayout, from: Pos) -> Cells<'a> {
        Cells::new(&self.snapshot, &layout.pieces, self.tab_size, from)
    }

    /// The nearest checkpoint (row start or mark) at or before column `col`.
    fn seek_col(layout: &LineLayout, col: u32) -> Pos {
        let a = layout.rows.partition_point(|p| p.col <= col).saturating_sub(1);
        let b = layout.marks.partition_point(|p| p.col <= col).saturating_sub(1);
        let (ra, mb) = (layout.rows[a], layout.marks[b]);
        if mb.col > ra.col { mb } else { ra }
    }

    /// The nearest checkpoint before buffer offset `offset`.
    fn seek_offset(layout: &LineLayout, offset: usize) -> Pos {
        let a = layout.rows.partition_point(|p| p.offset < offset).saturating_sub(1);
        let b = layout.marks.partition_point(|p| p.offset < offset).saturating_sub(1);
        let (ra, mb) = (layout.rows[a], layout.marks[b]);
        if mb.col > ra.col { mb } else { ra }
    }

    // ----- queries

    /// Rows in the whole display.
    pub fn row_count(&self) -> u32 {
        self.rows.total().min(u32::MAX as u64) as u32
    }

    /// The row where buffer line `line` starts (its first block row above,
    /// if it has one).
    pub fn line_row(&self, line: usize) -> u32 {
        self.rows.prefix(line) as u32
    }

    /// The buffer line a row belongs to.
    pub fn row_line(&self, row: u32) -> usize {
        match self.rows.find(row as u64) {
            Some((line, _)) => line,
            None => self.snapshot.line_count() - 1,
        }
    }

    /// The display position of a buffer offset.
    pub fn to_display(&self, offset: usize, bias: Bias) -> DisplayPoint {
        let s = &self.snapshot;
        let offset = s.clip(offset, bias);
        let mut line = s.line_of(offset);
        if self.folds.hides_line(s, line) {
            line = self.folds.visual_start(s, line);
        }
        let layout = self.layout(line);
        let base = self.rows.prefix(line) as u32 + self.blocks.rows_at(line).0;
        // Find the column: walk cells from the nearest checkpoint.
        let mut col = layout.width;
        let from = Self::seek_offset(&layout, offset);
        let mut prev_end: Option<u32> = None;
        for cell in self.cells_from(&layout, from) {
            let cell_offset = cell.pos.offset;
            match cell.kind {
                CellKind::Fold(_) => {
                    let end = cell_offset + cell.len;
                    if offset < cell_offset {
                        col = prev_end.unwrap_or(cell.pos.col);
                        break;
                    }
                    if offset == cell_offset {
                        col = cell.pos.col;
                        break;
                    }
                    if offset < end {
                        col = if bias == Bias::Left { cell.pos.col } else { cell.pos.col + 1 };
                        break;
                    }
                    if offset == end {
                        // Right after the fold, unless inlays follow and the
                        // bias says to go past them.
                        col = cell.pos.col + 1;
                        if bias == Bias::Left {
                            break;
                        }
                        prev_end = Some(col);
                        continue;
                    }
                }
                CellKind::Inlay(_) => {
                    if cell_offset > offset {
                        col = prev_end.unwrap_or(cell.pos.col);
                        break;
                    }
                    if cell_offset == offset && bias == Bias::Left {
                        col = cell.pos.col;
                        break;
                    }
                }
                _ => {
                    if cell_offset >= offset {
                        col = cell.pos.col;
                        break;
                    }
                }
            }
            prev_end = None;
        }
        // Which row of the line.
        let r = layout.rows.partition_point(|p| p.col <= col).saturating_sub(1);
        let r = if bias == Bias::Left && r > 0 && layout.rows[r].col == col { r - 1 } else { r };
        DisplayPoint { row: base + r as u32, col: col - layout.rows[r].col }
    }

    /// The buffer offset at a display position. Past the end of a row is
    /// the end of the row; past the last row is the end of the text; a block
    /// row maps to the start (above) or end (below) of its line.
    pub fn to_buffer(&self, point: DisplayPoint, bias: Bias) -> usize {
        let s = &self.snapshot;
        let Some((line, k)) = self.rows.find(point.row as u64) else { return s.len() };
        let k = k as u32;
        let (above, _) = self.blocks.rows_at(line);
        let layout = self.layout(line);
        if k < above {
            return s.line_start(line);
        }
        let r = k - above;
        if r as usize >= layout.rows.len() {
            return layout.end_offset;
        }
        let row_start = layout.rows[r as usize];
        let row_end_col = layout.rows.get(r as usize + 1).map(|p| p.col).unwrap_or(layout.width);
        let target = row_start.col.saturating_add(point.col).min(row_end_col);
        let from = Self::seek_col(&layout, target).max_col(row_start);
        let next = layout.rows.get(r as usize + 1).copied();
        let mut past_row = false;
        for cell in self.cells_from(&layout, from) {
            // The end of a wrapped row is where the next row's first visible
            // cell is (a zero-width cell there shares its place).
            past_row |= next.is_some_and(|n| cell.pos.same_place(n));
            if past_row && cell.width > 0 {
                return cell.pos.offset;
            }
            // Zero-width cells (combining marks) belong to the cell before.
            if past_row || cell.width == 0 || cell.pos.col + cell.width <= target {
                continue;
            }
            if cell.pos.col == target {
                return cell.pos.offset;
            }
            // Inside a wide cell: a tab, a wide character, the placeholder.
            return match (cell.kind, bias) {
                (CellKind::Inlay(_), _) | (_, Bias::Left) => cell.pos.offset,
                (_, Bias::Right) => cell.pos.offset + cell.len,
            };
        }
        layout.end_offset
    }

    /// The nearest valid display position.
    pub fn clip(&self, point: DisplayPoint, bias: Bias) -> DisplayPoint {
        self.to_display(self.to_buffer(point, bias), bias)
    }

    /// Whether a row is a block row (not text).
    pub fn is_block_row(&self, row: u32) -> bool {
        let Some((line, k)) = self.rows.find(row as u64) else { return false };
        let (above, _) = self.blocks.rows_at(line);
        if (k as u32) < above {
            return true;
        }
        let (_, below) = self.blocks.rows_at(line);
        below > 0 && (k as u32) >= self.rows.get(line).unwrap_or(0) - below
    }

    /// Columns in a display row.
    pub fn row_width(&self, row: u32) -> u32 {
        let Some((line, k)) = self.rows.find(row as u64) else { return 0 };
        let (above, _) = self.blocks.rows_at(line);
        if (k as u32) < above {
            return 0;
        }
        let layout = self.layout(line);
        let r = k as usize - above as usize;
        if r >= layout.rows.len() {
            return 0;
        }
        let end = layout.rows.get(r + 1).map(|p| p.col).unwrap_or(layout.width);
        end - layout.rows[r].col
    }

    /// The rows in `rows`, each cut to the columns in `cols` (pass `0..u32::MAX`
    /// for everything). Only these rows are laid out.
    pub fn rows(&self, rows: Range<u32>, cols: Range<u32>) -> Vec<DisplayRow> {
        let mut out = Vec::new();
        let total = self.row_count();
        let mut row = rows.start;
        while row < rows.end.min(total) {
            let Some((line, k)) = self.rows.find(row as u64) else { break };
            let (above, below) = self.blocks.rows_at(line);
            let layout = self.layout(line);
            let text_rows = layout.rows.len() as u32;
            let line_rows = above + text_rows + below;
            for k in k as u32..line_rows {
                if row >= rows.end {
                    break;
                }
                out.push(self.make_row(row, line, k, above, &layout, cols.clone()));
                row += 1;
            }
        }
        out
    }

    fn make_row(&self, row: u32, line: usize, k: u32, above: u32, layout: &LineLayout, cols: Range<u32>) -> DisplayRow {
        let text_rows = layout.rows.len() as u32;
        let block = |placement, index| {
            let (b, i) = self.blocks.row(line, placement, index).expect("block row in range");
            DisplayRow {
                row,
                line,
                kind: RowKind::Block {
                    id: b.id,
                    index: i,
                    text: b.lines.get(i as usize).cloned().unwrap_or_default(),
                    style: b.style,
                },
                width: 0,
                range: 0..0,
                chunks: Vec::new(),
            }
        };
        if k < above {
            let mut r = block(Placement::Above, k);
            r.range = self.snapshot.line_start(line)..self.snapshot.line_start(line);
            return r;
        }
        if k >= above + text_rows {
            let mut r = block(Placement::Below, k - above - text_rows);
            r.range = layout.end_offset..layout.end_offset;
            return r;
        }
        let r = (k - above) as usize;
        let start = layout.rows[r];
        let end_col = layout.rows.get(r + 1).map(|p| p.col).unwrap_or(layout.width);
        let end_offset = layout.rows.get(r + 1).map(|p| p.offset).unwrap_or(layout.end_offset);
        let lo = start.col.saturating_add(cols.start);
        let hi = start.col.saturating_add(cols.end.min(u32::MAX - start.col));
        let from = Self::seek_col(layout, lo).max_col(start);
        let next = layout.rows.get(r + 1).copied();
        let mut chunks: Vec<Chunk> = Vec::new();
        for cell in self.cells_from(layout, from) {
            if next.is_some_and(|n| cell.pos.same_place(n)) || cell.pos.col > hi || (cell.pos.col == hi && cell.width > 0) {
                break;
            }
            if cell.pos.col < lo {
                continue;
            }
            let col = cell.pos.col - start.col;
            let range = cell.pos.offset..cell.pos.offset + cell.len;
            let joinable = matches!(cell.kind, CellKind::Text | CellKind::Inlay(_));
            if let Some(last) = chunks.last_mut()
                && joinable
                && last.kind == cell.kind
                && last.range.end == range.start
            {
                last.text.push(cell.ch);
                last.cols += cell.width;
                last.range.end = range.end;
                continue;
            }
            let text = match cell.kind {
                CellKind::Tab => " ".repeat(cell.width as usize),
                CellKind::Control => tab::shown(cell.ch).to_string(),
                _ => cell.ch.to_string(),
            };
            chunks.push(Chunk { text, col, cols: cell.width, range, kind: cell.kind });
        }
        DisplayRow {
            row,
            line,
            kind: RowKind::Text { wrap: r as u32 },
            width: end_col - start.col,
            range: start.offset..end_offset,
            chunks,
        }
    }

    /// The text of every display row, cells joined, blocks as their text,
    /// for tests and agents.
    pub fn debug_text(&self) -> String {
        self.rows(0..self.row_count(), 0..u32::MAX)
            .into_iter()
            .map(|r| match r.kind {
                RowKind::Block { text, .. } => format!("[{text}]"),
                RowKind::Text { .. } => r.chunks.iter().map(|c| c.text.as_str()).collect::<String>(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Pos {
    fn same_place(self, other: Pos) -> bool {
        self.piece == other.piece && self.byte == other.byte
    }

    /// The later of two positions by column.
    fn max_col(self, other: Pos) -> Pos {
        if other.col > self.col { other } else { self }
    }
}

fn dedup_inlays(pieces: &mut Vec<Piece>) {
    let mut seen = std::collections::HashSet::new();
    pieces.retain(|p| match p {
        Piece::Inlay { id, .. } => seen.insert(*id),
        _ => true,
    });
}

/// Where a line range lands after lines `start..start+old` became `new` lines.
fn shift_lines(r: Range<usize>, start: usize, old: usize, new: usize) -> Range<usize> {
    let map = |l: usize, end: bool| {
        if l < start || (l == start && !end) {
            l
        } else if l >= start + old {
            l + new - old
        } else if end {
            start + new
        } else {
            start
        }
    };
    map(r.start, false)..map(r.end, true)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}
