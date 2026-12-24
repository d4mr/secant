//! Soft wrap: breaking one display line into rows no wider than a number of
//! columns, preferring to break after whitespace.
//!
//! The wrapper is fed one cell at a time and carries an opaque token per
//! cell (the display map uses a position in the line), so a whole line is
//! wrapped in one pass with no allocation per cell.

/// Greedy wrapping state for one line.
#[derive(Clone, Debug)]
pub struct Wrapper<T: Clone> {
    width: u32,
    row_start: u32,
    col: u32,
    /// The latest place a row may start: just after whitespace.
    opportunity: Option<(T, u32)>,
    prev_space: bool,
}

impl<T: Clone> Wrapper<T> {
    /// Wrap at `width` columns (at least 1).
    pub fn new(width: u32) -> Self {
        Wrapper { width: width.max(1), row_start: 0, col: 0, opportunity: None, prev_space: false }
    }

    /// The next cell: `token` names it, `w` is its width in columns. Returns
    /// the tokens (with their columns) where new rows start, in order:
    /// usually none, sometimes one, two for a long word after a break.
    pub fn push(&mut self, token: T, w: u32, is_space: bool, out: &mut Vec<(T, u32)>) {
        if self.prev_space && !is_space && self.col > self.row_start {
            self.opportunity = Some((token.clone(), self.col));
        }
        while w > 0 && !is_space && self.col + w > self.row_start + self.width && self.col > self.row_start {
            match self.opportunity.take() {
                Some((at, col)) if col > self.row_start => {
                    self.row_start = col;
                    out.push((at, col));
                }
                _ => {
                    self.row_start = self.col;
                    out.push((token.clone(), self.col));
                }
            }
        }
        self.col += w;
        self.prev_space = is_space;
    }
}

/// Wrap a whole sequence of `(width, is_space)` cells; returns the cell
/// index where each row after the first starts.
pub fn wrap_cells(cells: &[(u32, bool)], width: u32) -> Vec<usize> {
    let mut wrapper = Wrapper::new(width);
    let mut out = Vec::new();
    let mut starts = Vec::new();
    for (i, &(w, space)) in cells.iter().enumerate() {
        wrapper.push(i, w, space, &mut out);
        starts.extend(out.drain(..).map(|(i, _)| i));
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;

    /// A different formulation: build rows word by word.
    fn reference(cells: &[(u32, bool)], width: u32) -> Vec<usize> {
        let width = width.max(1);
        // Words: maximal runs of non-space cells followed by their spaces.
        let mut words: Vec<(usize, usize)> = Vec::new(); // [start, end) cell ranges
        let mut i = 0;
        while i < cells.len() {
            let start = i;
            while i < cells.len() && !cells[i].1 {
                i += 1;
            }
            while i < cells.len() && cells[i].1 {
                i += 1;
            }
            words.push((start, i));
        }
        let mut starts = Vec::new();
        let mut row_w = 0u32;
        let mut row_has = false;
        for (a, b) in words {
            // Width of the word without trailing spaces decides the fit, but
            // spaces count once placed.
            let mut j = a;
            if row_has {
                // Would the word's first non-space part fit on this row?
                let mut need = 0;
                let mut k = a;
                while k < b && !cells[k].1 {
                    need += cells[k].0;
                    k += 1;
                }
                if row_w > 0 && need > 0 && row_w + need > width {
                    starts.push(a);
                    row_w = 0;
                }
            }
            while j < b {
                let (w, space) = cells[j];
                if w > 0 && !space && row_w + w > width && row_w > 0 {
                    starts.push(j);
                    row_w = 0;
                }
                row_w += w;
                row_has = true;
                j += 1;
            }
        }
        starts
    }

    #[test]
    fn breaks_after_spaces() {
        // "aaa bbb ccc" at width 6: "aaa " / "bbb " / "ccc".
        let cells: Vec<(u32, bool)> = "aaa bbb ccc".chars().map(|c| (1, c == ' ')).collect();
        assert_eq!(wrap_cells(&cells, 6), vec![4, 8]);
        // Spaces hang: at width 3 "aaa " stays one row.
        assert_eq!(wrap_cells(&cells, 3), vec![4, 8]);
        // A word longer than the width is broken hard.
        let long: Vec<(u32, bool)> = "abcdefghij".chars().map(|_| (1, false)).collect();
        assert_eq!(wrap_cells(&long, 4), vec![4, 8]);
        // A wide cell that does not fit moves whole.
        assert_eq!(wrap_cells(&[(1, false), (2, false)], 2), vec![1]);
    }

    #[test]
    fn matches_the_word_by_word_reference() {
        let mut rng = Rng::new(3);
        for _ in 0..4000 {
            let n = rng.below(40);
            let cells: Vec<(u32, bool)> =
                (0..n).map(|_| if rng.chance(4) { (1, true) } else { (rng.below(3) as u32, false) }).collect();
            let width = 1 + rng.below(12) as u32;
            let got = wrap_cells(&cells, width);
            assert_eq!(got, reference(&cells, width), "cells {cells:?} width {width}");
            // No row is wider than the width unless it is a single cell.
            let mut bounds = vec![0];
            bounds.extend(&got);
            bounds.push(cells.len());
            for pair in bounds.windows(2) {
                // Trailing spaces hang past the edge; the rest must fit.
                let mut row = &cells[pair[0]..pair[1]];
                while let Some((last, rest)) = row.split_last() {
                    if !last.1 && last.0 > 0 { break; }
                    row = rest;
                }
                let w: u32 = row.iter().map(|c| c.0).sum();
                let nonzero = row.iter().filter(|c| c.0 > 0).count();
                assert!(w <= width || nonzero <= 1, "row {pair:?} is {w} wide in {cells:?} at {width}");
            }
        }
    }
}
