//! Line and intra-line diffs between two texts, as data a view can lay out
//! as gutter marks, a unified diff or two columns, and apply or revert one
//! hunk at a time. Built on `similar` (Patience over lines, Myers over
//! characters inside a changed hunk).

use std::ops::Range;

use similar::{Algorithm, DiffOp, TextDiff};

use crate::buffer::Buffer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkKind {
    Added,
    Deleted,
    Modified,
}

/// One changed region: lines `old` of the old text became lines `new` of
/// the new text (either may be empty).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub kind: HunkKind,
    /// For a modified hunk, the changed byte ranges inside the old and the
    /// new hunk text (relative to the hunk's first byte).
    pub inline_old: Vec<Range<usize>>,
    pub inline_new: Vec<Range<usize>>,
}

/// A gutter mark for a line of the new text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GutterMark {
    Added,
    Modified,
    /// Lines were deleted just above this line.
    DeletedAbove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Context,
    Added,
    Deleted,
}

/// One row of a unified diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedRow {
    pub kind: RowKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
    /// Changed byte ranges within `text` (intra-line).
    pub changed: Vec<Range<usize>>,
    /// The hunk this row belongs to, if any.
    pub hunk: Option<usize>,
}

/// One side of a side-by-side row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideRow {
    pub line: usize,
    pub kind: RowKind,
    pub text: String,
    pub changed: Vec<Range<usize>>,
}

/// The diff of two texts.
#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub hunks: Vec<Hunk>,
    old: String,
    new: String,
    old_starts: Vec<usize>,
    new_starts: Vec<usize>,
}

/// Byte offset of each line start, plus the length at the end. Lines are
/// split after `\n`, as the buffer does.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    if *starts.last().unwrap() != text.len() || text.is_empty() {
        starts.push(text.len());
    }
    starts
}

/// Changed ranges between two strings, by character.
fn inline(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old.len() + new.len() > 20_000 {
        return (vec![0..old.len()], vec![0..new.len()]);
    }
    let diff = TextDiff::configure().algorithm(Algorithm::Myers).diff_chars(old, new);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let old_bytes: Vec<usize> = old.char_indices().map(|(i, _)| i).chain([old.len()]).collect();
    let new_bytes: Vec<usize> = new.char_indices().map(|(i, _)| i).chain([new.len()]).collect();
    let push = |v: &mut Vec<Range<usize>>, r: Range<usize>| match v.last_mut() {
        Some(last) if last.end == r.start => last.end = r.end,
        _ if r.is_empty() => {}
        _ => v.push(r),
    };
    let (mut po, mut pn) = (0, 0);
    for op in diff.ops() {
        let (o, n) = (po..po + op.old_range().len(), pn..pn + op.new_range().len());
        po = o.end;
        pn = n.end;
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        push(&mut a, old_bytes[o.start]..old_bytes[o.end]);
        push(&mut b, new_bytes[n.start]..new_bytes[n.end]);
    }
    (a, b)
}

impl Diff {
    pub fn new(old: &str, new: &str) -> Diff {
        let diff = TextDiff::configure().algorithm(Algorithm::Patience).diff_lines(old, new);
        let old_starts = line_starts(old);
        let new_starts = line_starts(new);
        let mut hunks: Vec<Hunk> = Vec::new();
        // Walk the ops by their lengths, keeping our own positions.
        let (mut op_old, mut op_new) = (0, 0);
        for op in diff.ops() {
            let (ol, nl) = (op.old_range().len(), op.new_range().len());
            let (o, n) = (op_old..op_old + ol, op_new..op_new + nl);
            op_old += ol;
            op_new += nl;
            if matches!(op, DiffOp::Equal { .. }) {
                continue;
            }
            match hunks.last_mut() {
                Some(h) if h.old.end == o.start && h.new.end == n.start => {
                    h.old.end = o.end;
                    h.new.end = n.end;
                }
                _ => hunks.push(Hunk { old: o, new: n, kind: HunkKind::Modified, inline_old: vec![], inline_new: vec![] }),
            }
        }
        for h in &mut hunks {
            h.kind = match (h.old.is_empty(), h.new.is_empty()) {
                (true, _) => HunkKind::Added,
                (_, true) => HunkKind::Deleted,
                _ => HunkKind::Modified,
            };
            if h.kind == HunkKind::Modified {
                let ot = &old[old_starts[h.old.start]..old_starts[h.old.end]];
                let nt = &new[new_starts[h.new.start]..new_starts[h.new.end]];
                (h.inline_old, h.inline_new) = inline(ot, nt);
            }
        }
        Diff { hunks, old: old.to_string(), new: new.to_string(), old_starts, new_starts }
    }

    fn old_line(&self, l: usize) -> &str {
        self.old[self.old_starts[l]..self.old_starts[l + 1]].trim_end_matches('\n')
    }

    fn new_line(&self, l: usize) -> &str {
        self.new[self.new_starts[l]..self.new_starts[l + 1]].trim_end_matches('\n')
    }

    /// Byte range of a hunk in the old and the new text.
    pub fn byte_ranges(&self, hunk: &Hunk) -> (Range<usize>, Range<usize>) {
        (
            self.old_starts[hunk.old.start]..self.old_starts[hunk.old.end],
            self.new_starts[hunk.new.start]..self.new_starts[hunk.new.end],
        )
    }

    /// The gutter mark for a line of the new text.
    pub fn gutter(&self, new_line: usize) -> Option<GutterMark> {
        let i = self.hunks.partition_point(|h| h.new.end <= new_line && !(h.new.is_empty() && h.new.start == new_line));
        let h = self.hunks.get(i)?;
        if h.new.contains(&new_line) {
            return Some(if h.kind == HunkKind::Added { GutterMark::Added } else { GutterMark::Modified });
        }
        (h.new.is_empty() && h.new.start == new_line).then_some(GutterMark::DeletedAbove)
    }

    /// Changed ranges within one hunk line, relative to the line.
    fn line_changes(&self, starts: &[usize], hunk_start: usize, ranges: &[Range<usize>], line: usize, len: usize) -> Vec<Range<usize>> {
        let base = starts[hunk_start];
        let (a, b) = (starts[line] - base, starts[line] - base + len);
        ranges.iter().filter(|r| r.start < b && r.end > a).map(|r| r.start.max(a) - a..r.end.min(b) - a).collect()
    }

    /// A unified diff with `context` lines around each hunk.
    pub fn unified(&self, context: usize) -> Vec<UnifiedRow> {
        let mut rows = Vec::new();
        let old_lines = self.old_starts.len() - 1;
        let mut old_at = 0;
        let mut new_at = 0;
        for (k, h) in self.hunks.iter().enumerate() {
            let skip_to = h.old.start.saturating_sub(context).max(old_at);
            new_at += skip_to - old_at;
            old_at = skip_to;
            while old_at < h.old.start {
                rows.push(UnifiedRow { kind: RowKind::Context, old_line: Some(old_at), new_line: Some(new_at), text: self.old_line(old_at).into(), changed: vec![], hunk: None });
                old_at += 1;
                new_at += 1;
            }
            for l in h.old.clone() {
                let text = self.old_line(l).to_string();
                let changed = self.line_changes(&self.old_starts, h.old.start, &h.inline_old, l, text.len());
                rows.push(UnifiedRow { kind: RowKind::Deleted, old_line: Some(l), new_line: None, text, changed, hunk: Some(k) });
            }
            for l in h.new.clone() {
                let text = self.new_line(l).to_string();
                let changed = self.line_changes(&self.new_starts, h.new.start, &h.inline_new, l, text.len());
                rows.push(UnifiedRow { kind: RowKind::Added, old_line: None, new_line: Some(l), text, changed, hunk: Some(k) });
            }
            old_at = h.old.end;
            new_at = h.new.end;
            let until = self.hunks.get(k + 1).map(|n| n.old.start).unwrap_or(old_lines).min(old_at + context);
            while old_at < until {
                rows.push(UnifiedRow { kind: RowKind::Context, old_line: Some(old_at), new_line: Some(new_at), text: self.old_line(old_at).into(), changed: vec![], hunk: None });
                old_at += 1;
                new_at += 1;
            }
        }
        rows
    }

    /// Two columns, aligned: each row is `(old side, new side)`; a side is
    /// `None` where the other side has lines this one does not.
    pub fn side_by_side(&self) -> Vec<(Option<SideRow>, Option<SideRow>)> {
        let mut rows = Vec::new();
        let (old_n, new_n) = (self.old_starts.len() - 1, self.new_starts.len() - 1);
        let (mut o, mut n) = (0, 0);
        let context = |o: usize, n: usize| {
            (
                Some(SideRow { line: o, kind: RowKind::Context, text: self.old_line(o).into(), changed: vec![] }),
                Some(SideRow { line: n, kind: RowKind::Context, text: self.new_line(n).into(), changed: vec![] }),
            )
        };
        for h in &self.hunks {
            while o < h.old.start && n < h.new.start {
                rows.push(context(o, n));
                o += 1;
                n += 1;
            }
            let height = h.old.len().max(h.new.len());
            for i in 0..height {
                let left = (i < h.old.len()).then(|| {
                    let l = h.old.start + i;
                    let text = self.old_line(l).to_string();
                    let changed = self.line_changes(&self.old_starts, h.old.start, &h.inline_old, l, text.len());
                    SideRow { line: l, kind: RowKind::Deleted, text, changed }
                });
                let right = (i < h.new.len()).then(|| {
                    let l = h.new.start + i;
                    let text = self.new_line(l).to_string();
                    let changed = self.line_changes(&self.new_starts, h.new.start, &h.inline_new, l, text.len());
                    SideRow { line: l, kind: RowKind::Added, text, changed }
                });
                rows.push((left, right));
            }
            o = h.old.end;
            n = h.new.end;
        }
        while o < old_n && n < new_n {
            rows.push(context(o, n));
            o += 1;
            n += 1;
        }
        rows
    }

    /// Undo hunk `index` in a buffer holding the new text (as it was when
    /// diffed): its lines go back to the old ones. One undo step.
    pub fn revert_hunk(&self, new_buffer: &mut Buffer, index: usize) -> bool {
        let Some(h) = self.hunks.get(index) else { return false };
        let (old, new) = self.byte_ranges(h);
        new_buffer.edit([(new, &self.old[old])]);
        true
    }

    /// Apply hunk `index` to a buffer holding the old text: its lines
    /// become the new ones. One undo step.
    pub fn apply_hunk(&self, old_buffer: &mut Buffer, index: usize) -> bool {
        let Some(h) = self.hunks.get(index) else { return false };
        let (old, new) = self.byte_ranges(h);
        old_buffer.edit([(old, &self.new[new])]);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_inline_and_presentations() {
        let old = "a\nb\nc\nd\ne\n";
        let new = "a\nB!\nc\ne\nf\n";
        let d = Diff::new(old, new);
        let kinds: Vec<HunkKind> = d.hunks.iter().map(|h| h.kind).collect();
        assert_eq!(kinds, vec![HunkKind::Modified, HunkKind::Deleted, HunkKind::Added]);
        assert_eq!(d.hunks[0].inline_new, vec![0..2], "B! replaced b");
        assert_eq!(d.gutter(1), Some(GutterMark::Modified));
        assert_eq!(d.gutter(3), Some(GutterMark::DeletedAbove));
        assert_eq!(d.gutter(4), Some(GutterMark::Added));
        assert_eq!(d.gutter(0), None);
        let u = d.unified(1);
        let shown: Vec<String> = u
            .iter()
            .map(|r| format!("{}{}", match r.kind { RowKind::Context => ' ', RowKind::Added => '+', RowKind::Deleted => '-' }, r.text))
            .collect();
        assert_eq!(shown, vec![" a", "-b", "+B!", " c", "-d", " e", "+f"]);
        let s = d.side_by_side();
        assert_eq!(s.len(), 6);
        assert!(s[3].0.as_ref().is_some_and(|l| l.text == "d") && s[3].1.is_none());
    }

    #[test]
    fn revert_and_apply_every_hunk_round_trips() {
        let mut rng = crate::testing::Rng::new(5);
        for _ in 0..200 {
            let lines = ["x", "y", "z", "", "w"];
            let make = |rng: &mut crate::testing::Rng| (0..rng.below(8)).map(|_| *rng.pick(&lines)).collect::<Vec<_>>().join("\n");
            let old = make(&mut rng);
            let new = make(&mut rng);
            let d = Diff::new(&old, &new);
            // Revert back to front so earlier byte ranges stay put.
            let mut b = Buffer::new(&new);
            for i in (0..d.hunks.len()).rev() {
                d.revert_hunk(&mut b, i);
            }
            assert_eq!(b.text(), old, "{old:?} -> {new:?}");
            let mut b = Buffer::new(&old);
            for i in (0..d.hunks.len()).rev() {
                d.apply_hunk(&mut b, i);
            }
            assert_eq!(b.text(), new, "{old:?} -> {new:?}");
        }
    }
}
