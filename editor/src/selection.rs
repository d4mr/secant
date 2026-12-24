//! Selections: many at once, each a tail and a head that follow edits.

use std::ops::Range;

use crate::buffer::{Anchor, Bias, Buffer};

/// One selection. The head is where the caret is; the tail is where the
/// selection started. Equal means a caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub id: u64,
    pub(crate) tail: Anchor,
    pub(crate) head: Anchor,
    /// The display column vertical motion aims for, kept across short lines.
    pub goal: Option<u32>,
}

/// A selection resolved to offsets at the current version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sel {
    pub id: u64,
    pub tail: usize,
    pub head: usize,
    pub goal: Option<u32>,
}

impl Sel {
    pub fn caret(id: u64, at: usize) -> Sel {
        Sel { id, tail: at, head: at, goal: None }
    }

    pub fn start(&self) -> usize {
        self.tail.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.tail.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.tail == self.head
    }

    pub fn reversed(&self) -> bool {
        self.head < self.tail
    }
}

impl Selection {
    pub(crate) fn resolve(&self, buffer: &Buffer) -> Sel {
        Sel { id: self.id, tail: buffer.resolve(self.tail), head: buffer.resolve(self.head), goal: self.goal }
    }

    pub(crate) fn from_sel(buffer: &Buffer, sel: Sel) -> Selection {
        // A caret moves past text inserted at it (so streamed output
        // carries a caret at the end along); a selection's edges do not
        // grow to take in text inserted at them.
        let (tail_bias, head_bias) = if sel.is_empty() {
            (Bias::Right, Bias::Right)
        } else if sel.reversed() {
            (Bias::Left, Bias::Right)
        } else {
            (Bias::Right, Bias::Left)
        };
        Selection { id: sel.id, tail: buffer.anchor(sel.tail, tail_bias), head: buffer.anchor(sel.head, head_bias), goal: sel.goal }
    }
}

/// Sort selections and merge any that overlap (or, for carets, coincide).
/// The merged selection keeps the direction and id of the newer one.
pub fn merge(mut sels: Vec<Sel>) -> Vec<Sel> {
    sels.sort_by_key(|s| (s.start(), s.end()));
    let mut out: Vec<Sel> = Vec::with_capacity(sels.len());
    for s in sels {
        if let Some(last) = out.last_mut() {
            // Overlapping, or the same caret twice. A caret at the edge of
            // a selection stays its own.
            let overlaps = s.start() < last.end() || (s.range() == last.range());
            if overlaps {
                let start = last.start().min(s.start());
                let end = last.end().max(s.end());
                let newer = if s.id > last.id { s } else { *last };
                let reversed = newer.reversed();
                *last = Sel {
                    id: newer.id,
                    tail: if reversed { end } else { start },
                    head: if reversed { start } else { end },
                    goal: newer.goal,
                };
                continue;
            }
        }
        out.push(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging() {
        let a = Sel { id: 1, tail: 0, head: 5, goal: None };
        let b = Sel { id: 2, tail: 7, head: 3, goal: None };
        let c = Sel::caret(3, 9);
        let d = Sel::caret(4, 9);
        let merged = merge(vec![c, a, b, d]);
        assert_eq!(merged.len(), 2, "{merged:?}");
        assert_eq!(merged[0].range(), 0..7);
        assert!(merged[0].reversed(), "keeps the newer one's direction");
        assert_eq!(merged[1].range(), 9..9);
        // Touching selections stay apart; a caret at a selection's edge too.
        let touching = merge(vec![Sel { id: 1, tail: 0, head: 3, goal: None }, Sel { id: 2, tail: 3, head: 6, goal: None }]);
        assert_eq!(touching.len(), 2);
    }
}
