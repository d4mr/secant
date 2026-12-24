//! Folds: ranges of the buffer shown as one placeholder (`⋯`). A fold that
//! spans lines joins them into one display line.
//!
//! Folds are anchored, so they follow edits. After every sync they are
//! resolved, empty ones dropped and overlapping ones merged, leaving a
//! sorted list of disjoint, non-empty ranges.

use std::ops::Range;

use crate::buffer::{Anchor, Bias, Buffer, Snapshot};

/// Names one fold for [`super::DisplayMap::unfold`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FoldId(pub u32);

#[derive(Clone, Debug)]
struct Fold {
    id: FoldId,
    start: Anchor,
    end: Anchor,
}

/// The fold layer.
#[derive(Clone, Debug, Default)]
pub struct FoldSet {
    folds: Vec<Fold>,
    /// Disjoint, sorted, non-empty; each with the id of the fold it came from.
    resolved: Vec<(Range<usize>, FoldId)>,
    next: u32,
}

impl FoldSet {
    pub fn add(&mut self, buffer: &Buffer, range: Range<usize>) -> FoldId {
        let range = buffer.clip_range(range);
        let id = FoldId(self.next);
        self.next += 1;
        // The start sticks to the text after it, the end to the text
        // before it, so typing at either edge happens outside the fold.
        self.folds.push(Fold { id, start: buffer.anchor(range.start, Bias::Right), end: buffer.anchor(range.end, Bias::Left) });
        self.resolve(buffer);
        id
    }

    /// Remove a fold. Returns the range it covered (with any fold it had
    /// merged with), so the caller can lay those lines out again.
    pub fn remove(&mut self, buffer: &Buffer, id: FoldId) -> Option<Range<usize>> {
        let fold = self.folds.iter().find(|f| f.id == id)?;
        let (s, e) = (buffer.resolve(fold.start), buffer.resolve(fold.end));
        let covered = self
            .resolved
            .iter()
            .find(|(r, _)| r.start <= s && e <= r.end)
            .map(|(r, _)| r.clone())
            .unwrap_or(s..e);
        self.folds.retain(|f| f.id != id);
        self.resolve(buffer);
        Some(covered)
    }

    pub fn clear(&mut self) -> Vec<Range<usize>> {
        self.folds.clear();
        std::mem::take(&mut self.resolved).into_iter().map(|(r, _)| r).collect()
    }

    /// Re-resolve every fold against the buffer.
    pub fn resolve(&mut self, buffer: &Buffer) {
        let mut ranges: Vec<(Range<usize>, FoldId)> = Vec::with_capacity(self.folds.len());
        for fold in &mut self.folds {
            fold.start = buffer.refresh(fold.start);
            fold.end = buffer.refresh(fold.end);
            let (s, e) = (fold.start.offset, fold.end.offset);
            if s < e {
                ranges.push((s..e, fold.id));
            }
        }
        // Folds whose text was deleted are gone for good.
        let live: std::collections::HashSet<FoldId> = ranges.iter().map(|(_, id)| *id).collect();
        self.folds.retain(|f| live.contains(&f.id));
        ranges.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
        let mut merged: Vec<(Range<usize>, FoldId)> = Vec::with_capacity(ranges.len());
        for (r, id) in ranges {
            match merged.last_mut() {
                Some((last, _)) if r.start < last.end => last.end = last.end.max(r.end),
                _ => merged.push((r, id)),
            }
        }
        self.resolved = merged;
    }

    /// Resolved folds: sorted, disjoint, non-empty.
    pub fn ranges(&self) -> &[(Range<usize>, FoldId)] {
        &self.resolved
    }

    pub fn is_empty(&self) -> bool {
        self.resolved.is_empty()
    }

    /// The first fold starting in `from..=to`.
    pub fn starting_in(&self, from: usize, to: usize) -> Option<&(Range<usize>, FoldId)> {
        let i = self.resolved.partition_point(|(r, _)| r.start < from);
        self.resolved.get(i).filter(|(r, _)| r.start <= to)
    }

    /// The fold that strictly contains `offset` (`start < offset < end`),
    /// or that starts before it and ends at or after it when `inclusive_end`.
    pub fn containing(&self, offset: usize) -> Option<&(Range<usize>, FoldId)> {
        let i = self.resolved.partition_point(|(r, _)| r.start < offset);
        let f = self.resolved.get(i.checked_sub(1)?)?;
        (f.0.end > offset).then_some(f)
    }

    /// Whether line `line` is hidden: joined into the display line of an
    /// earlier line by a fold that starts before the line and reaches it.
    pub fn hides_line(&self, snapshot: &Snapshot, line: usize) -> bool {
        if line == 0 || self.resolved.is_empty() {
            return false;
        }
        let start = snapshot.line_start(line);
        let i = self.resolved.partition_point(|(r, _)| r.start < start);
        i > 0 && self.resolved[i - 1].0.end >= start
    }

    /// The first line of the display line that `line` belongs to.
    pub fn visual_start(&self, snapshot: &Snapshot, mut line: usize) -> usize {
        while self.hides_line(snapshot, line) {
            let start = snapshot.line_start(line);
            let i = self.resolved.partition_point(|(r, _)| r.start < start);
            line = snapshot.line_of(self.resolved[i - 1].0.start);
        }
        line
    }

    /// Lines that folds hide or join, as `first..=last` line ranges.
    pub fn line_spans(&self, snapshot: &Snapshot) -> Vec<Range<usize>> {
        self.resolved
            .iter()
            .map(|(r, _)| snapshot.line_of(r.start)..snapshot.line_of(r.end) + 1)
            .collect()
    }
}
