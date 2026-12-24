//! Inlays: text shown in the display that is not in the buffer (type hints,
//! parameter names, ghost completions). An inlay sits before the character
//! at its offset and follows edits like an anchor.

use crate::buffer::{Anchor, Bias, Buffer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InlayId(pub u32);

#[derive(Clone, Debug)]
pub struct Inlay {
    pub id: InlayId,
    anchor: Anchor,
    pub text: String,
}

/// The inlay layer.
#[derive(Clone, Debug, Default)]
pub struct InlaySet {
    items: Vec<Inlay>,
    /// `(offset, index into items)`, sorted by offset then insertion order.
    resolved: Vec<(usize, usize)>,
    next: u32,
}

impl InlaySet {
    /// Add an inlay before the character at `offset`. Line breaks in `text`
    /// are shown as spaces: an inlay never adds a line.
    pub fn add(&mut self, buffer: &Buffer, offset: usize, text: &str) -> InlayId {
        let id = InlayId(self.next);
        self.next += 1;
        let text: String = text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
        // Right bias: text typed at the inlay's offset goes before it, so a
        // hint stays attached to what follows.
        self.items.push(Inlay { id, anchor: buffer.anchor(offset, Bias::Right), text });
        self.resolve(buffer);
        id
    }

    /// Remove an inlay; returns the offset it was at.
    pub fn remove(&mut self, id: InlayId) -> Option<usize> {
        let at = self.items.iter().position(|i| i.id == id)?;
        let offset = self.resolved.iter().find(|(_, i)| *i == at).map(|(o, _)| *o);
        self.items.remove(at);
        self.reindex();
        offset
    }

    pub fn clear(&mut self) -> Vec<usize> {
        let offsets = self.resolved.iter().map(|(o, _)| *o).collect();
        self.items.clear();
        self.resolved.clear();
        offsets
    }

    pub fn resolve(&mut self, buffer: &Buffer) {
        for item in &mut self.items {
            item.anchor = buffer.refresh(item.anchor);
        }
        self.reindex();
    }

    fn reindex(&mut self) {
        self.resolved = self.items.iter().enumerate().map(|(i, item)| (item.anchor.offset, i)).collect();
        self.resolved.sort();
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Inlays with offsets in `from..=to`, in display order.
    pub fn in_range(&self, from: usize, to: usize) -> impl Iterator<Item = (usize, &Inlay)> {
        let a = self.resolved.partition_point(|(o, _)| *o < from);
        let b = self.resolved.partition_point(|(o, _)| *o <= to);
        self.resolved[a..b.max(a)].iter().map(|&(o, i)| (o, &self.items[i]))
    }

    pub fn get(&self, id: InlayId) -> Option<&Inlay> {
        self.items.iter().find(|i| i.id == id)
    }
}
