//! A field's text as assistive technology walks it: runs of one direction
//! on one line, each with its characters' lengths, places and widths and
//! where its words start, so a reader's cursor stands where the text is.

use parley::Layout;

/// AccessKit counts the characters of a run in bytes: a longer run is cut.
const LONGEST: usize = 255;

/// Text of one direction on one line, in logical order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TextRun {
    /// Its first byte in the text.
    pub start: usize,
    /// Its box, relative to the text's top-left.
    pub rect: [f32; 4],
    pub rtl: bool,
    /// Each character's bytes, its place from the run's leading edge (the
    /// right one in right-to-left text) and its width.
    pub lengths: Vec<u8>,
    pub positions: Vec<f32>,
    pub widths: Vec<f32>,
    /// The characters that start a word.
    pub words: Vec<u8>,
    /// The next run goes on along the same line.
    pub continues: bool,
}

impl TextRun {
    pub fn end(&self) -> usize {
        self.start + self.bytes(self.lengths.len())
    }

    /// The bytes of its first `n` characters.
    pub fn bytes(&self, n: usize) -> usize {
        self.lengths[..n.min(self.lengths.len())].iter().map(|&l| l as usize).sum()
    }

    /// The character holding the byte `at` of the text (its length past the
    /// end).
    pub fn character(&self, at: usize) -> usize {
        let mut end = self.start;
        self.lengths.iter().take_while(|&&l| {
            end += l as usize;
            end <= at
        }).count()
    }
}

/// Characters as they are laid out, before runs are cut to what AccessKit
/// counts.
struct Piece {
    start: usize,
    rect: [f32; 4],
    rtl: bool,
    /// Bytes, place, width, starts a word.
    chars: Vec<(u8, f32, f32, bool)>,
}

impl Piece {
    fn end(&self) -> usize {
        self.start + self.chars.iter().map(|c| c.0 as usize).sum::<usize>()
    }

    fn push(&mut self, text: &str, at: f32, width: f32, word: bool) {
        // One character can be longer than AccessKit counts (a letter under
        // a tower of marks): the rest of it takes no room.
        let (mut rest, mut width, mut word) = (text, width, word);
        while !rest.is_empty() {
            let mut cut = rest.len().min(LONGEST);
            while !rest.is_char_boundary(cut) {
                cut -= 1;
            }
            self.chars.push((cut as u8, at, width, word));
            (rest, width, word) = (&rest[cut..], 0.0, false);
        }
    }

    /// Take `next` on, if it goes on from this one in reading order and on
    /// the line.
    fn join(&mut self, next: &Piece) -> bool {
        let meets = if self.rtl { next.rect[0] + next.rect[2] - self.rect[0] } else { self.rect[0] + self.rect[2] - next.rect[0] };
        if self.rtl != next.rtl || self.end() != next.start || meets.abs() > 0.01 {
            return false;
        }
        let width = self.rect[2];
        self.chars.extend(next.chars.iter().map(|&(l, at, w, word)| (l, at + width, w, word)));
        self.rect[0] = self.rect[0].min(next.rect[0]);
        self.rect[2] += next.rect[2];
        true
    }

    fn cut(self, last: bool, out: &mut Vec<TextRun>) {
        let mut start = self.start;
        let mut chunks = self.chars.chunks(LONGEST).peekable();
        while let Some(chunk) = chunks.next() {
            let from = chunk[0].1;
            let width = match chunks.peek() {
                Some(next) => next[0].1 - from,
                None => self.rect[2] - from,
            };
            let x = if self.rtl { self.rect[0] + self.rect[2] - from - width } else { self.rect[0] + from };
            let run = TextRun {
                start,
                rect: [x, self.rect[1], width.max(0.0), self.rect[3]],
                rtl: self.rtl,
                lengths: chunk.iter().map(|c| c.0).collect(),
                positions: chunk.iter().map(|c| c.1 - from).collect(),
                widths: chunk.iter().map(|c| c.2).collect(),
                words: chunk.iter().enumerate().filter(|(_, c)| c.3).map(|(i, _)| i as u8).collect(),
                continues: chunks.peek().is_some() || !last,
            };
            start = run.end();
            out.push(run);
        }
    }
}

/// The runs of `text` as `layout` set it. A line break belongs to the line
/// it ends, and text that is empty or ends in one ends with an empty run,
/// for the caret to stand on.
pub(crate) fn text_runs(layout: &Layout<u32>, text: &str) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut below = [0.0, 0.0];
    for line in layout.lines() {
        let metrics = line.metrics();
        let (top, height) = (metrics.block_min_coord, metrics.block_max_coord - metrics.block_min_coord);
        below = [top, height];
        let mut x = metrics.offset;
        let mut pieces: Vec<Piece> = Vec::new();
        for run in line.runs() {
            let width = run.advance();
            let mut piece = Piece { start: run.text_range().start, rect: [x, top, width, height], rtl: run.is_rtl(), chars: Vec::new() };
            let mut at = 0.0;
            for cluster in run.clusters() {
                let advance = cluster.advance();
                let word = cluster.is_word_boundary() && !cluster.is_space_or_nbsp() && !cluster.is_hard_line_break();
                piece.push(text.get(cluster.text_range()).unwrap_or(""), at, advance, word);
                at += advance;
            }
            x += width;
            if !piece.chars.is_empty() {
                pieces.push(piece);
            }
        }
        pieces.sort_by_key(|piece| piece.start);
        // A line break no run carries still ends the line.
        let end = line.text_range().end.min(text.len());
        let carried = pieces.last().map_or(line.text_range().start, Piece::end);
        if carried < end {
            match pieces.last_mut() {
                Some(piece) => {
                    let width = piece.rect[2];
                    piece.push(&text[carried..end], width, 0.0, false);
                }
                None => {
                    let mut piece = Piece { start: carried, rect: [metrics.offset, top, 0.0, height], rtl: false, chars: Vec::new() };
                    piece.push(&text[carried..end], 0.0, 0.0, false);
                    pieces.push(piece);
                }
            }
        }
        let mut whole: Vec<Piece> = Vec::with_capacity(pieces.len());
        for piece in pieces {
            if !whole.last_mut().is_some_and(|before| before.join(&piece)) {
                whole.push(piece);
            }
        }
        let count = whole.len();
        for (i, piece) in whole.into_iter().enumerate() {
            piece.cut(i + 1 == count, &mut out);
        }
    }
    if text.is_empty() || text.ends_with('\n') {
        // The layout has a line for it, with nothing on it.
        let y = if out.last().is_some_and(|run| run.rect[1] >= below[0]) { below[0] + below[1] } else { below[0] };
        out.push(TextRun { start: text.len(), rect: [0.0, y, 0.0, below[1]], ..TextRun::default() });
    }
    out
}

/// The runs of text nothing here laid out, one per line, without places.
pub(crate) fn plain_runs(text: &str) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let mut piece = Piece { start, rect: [0.0; 4], rtl: false, chars: Vec::new() };
        let mut space = true;
        for (at, c) in line.char_indices() {
            piece.push(&line[at..at + c.len_utf8()], 0.0, 0.0, space && !c.is_whitespace());
            space = c.is_whitespace();
        }
        piece.cut(true, &mut out);
        start += line.len();
    }
    if text.is_empty() || text.ends_with('\n') {
        out.push(TextRun { start: text.len(), ..TextRun::default() });
    }
    for run in &mut out {
        run.positions.clear();
        run.widths.clear();
    }
    out
}

/// The runs of lines of cells, one per line.
pub(crate) fn cell_runs(text: &str, cells: &super::TextCells) -> Vec<TextRun> {
    let mut out = plain_runs(text);
    let mut widths = cells.widths.iter();
    let (mut x, mut y) = (0.0, 0.0);
    for run in &mut out {
        let from = x;
        for &length in &run.lengths {
            // A `char` each, but for the pieces of one: none is over 4 bytes.
            debug_assert!(length <= 4);
            let width = widths.next().copied().unwrap_or(0.0);
            run.positions.push(x - from);
            run.widths.push(width);
            x += width;
        }
        run.rect = [from, y, x - from, cells.line];
        if !run.continues {
            (x, y) = (0.0, y + cells.line);
        }
    }
    out
}
