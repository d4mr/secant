//! Blocks: whole rows inserted above or below a buffer line that are not
//! part of the text (a diagnostic, a deleted diff hunk, a review comment).

use std::collections::BTreeMap;

use crate::buffer::{Anchor, Bias, Buffer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Above,
    Below,
}

/// What a block row shows, and how. Rows past the text's lines are blank.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub placement: Placement,
    /// At least one row.
    pub rows: u32,
    /// One entry per row (fewer is fine).
    pub lines: Vec<String>,
    pub style: BlockStyle,
    anchor: Anchor,
}

/// How a block is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockStyle {
    Note,
    Error,
    Warning,
    /// Lines removed by a diff hunk.
    Deleted,
}

/// The block layer.
#[derive(Clone, Debug, Default)]
pub struct BlockSet {
    blocks: Vec<Block>,
    /// line -> (rows above, rows below, block indices in order)
    by_line: BTreeMap<usize, (u32, u32, Vec<usize>)>,
    next: u32,
}

impl BlockSet {
    /// Add a block at the line holding `offset`. Returns its id and line.
    pub fn add(
        &mut self,
        buffer: &Buffer,
        offset: usize,
        placement: Placement,
        lines: Vec<String>,
        style: BlockStyle,
    ) -> (BlockId, usize) {
        let id = BlockId(self.next);
        self.next += 1;
        let line = buffer.line_of(buffer.clip(offset, Bias::Left));
        let rows = (lines.len() as u32).max(1);
        // Anchored at the start of its line, sticking to the line's text.
        let anchor = buffer.anchor(buffer.line_start(line), Bias::Right);
        self.blocks.push(Block { id, placement, rows, lines, style, anchor });
        self.resolve(buffer);
        (id, line)
    }

    /// Remove a block; returns the line it was on.
    pub fn remove(&mut self, buffer: &Buffer, id: BlockId) -> Option<usize> {
        let at = self.blocks.iter().position(|b| b.id == id)?;
        let line = buffer.line_of(buffer.resolve(self.blocks[at].anchor));
        self.blocks.remove(at);
        self.resolve(buffer);
        Some(line)
    }

    pub fn clear(&mut self, buffer: &Buffer) -> Vec<usize> {
        let lines = self.by_line.keys().copied().collect();
        self.blocks.clear();
        self.resolve(buffer);
        lines
    }

    pub fn resolve(&mut self, buffer: &Buffer) {
        self.by_line.clear();
        for (i, block) in self.blocks.iter_mut().enumerate() {
            block.anchor = buffer.refresh(block.anchor);
            let line = buffer.line_of(block.anchor.offset);
            let entry = self.by_line.entry(line).or_insert((0, 0, Vec::new()));
            match block.placement {
                Placement::Above => entry.0 += block.rows,
                Placement::Below => entry.1 += block.rows,
            }
            entry.2.push(i);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Rows above and below `line`.
    pub fn rows_at(&self, line: usize) -> (u32, u32) {
        self.by_line.get(&line).map(|e| (e.0, e.1)).unwrap_or((0, 0))
    }

    /// The block and its row index for the `k`th block row above (`above`)
    /// or below the line.
    pub fn row(&self, line: usize, placement: Placement, mut k: u32) -> Option<(&Block, u32)> {
        let entry = self.by_line.get(&line)?;
        for &i in &entry.2 {
            let block = &self.blocks[i];
            if block.placement != placement {
                continue;
            }
            if k < block.rows {
                return Some((block, k));
            }
            k -= block.rows;
        }
        None
    }

    pub fn lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.by_line.keys().copied()
    }
}
