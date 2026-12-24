//! The layout tree, kept from build to build.
//!
//! Every build flattens the whole element tree, but the taffy nodes behind
//! it are kept, keyed by element path, and only told what changed: a new
//! style, a new measure (a text's content or style, a field's value), new
//! children. Taffy marks those nodes and their ancestors dirty and keeps
//! every other node's cached layout, so a change lays out its own branch
//! and nothing beside it; a text that did not change is not measured again.
//! (Each leaf also keeps the sizes it was measured at, [`Leaf`]: taffy's
//! cache holds one size per kind of question, and a leaf whose parent is
//! laid out again is asked several that share one.)

use std::collections::HashMap;

use taffy::prelude::*;

use crate::text::TextStyle;

/// What a leaf is measured by.
#[derive(Clone, PartialEq)]
pub(crate) enum Measure {
    Text(String, TextStyle, Option<std::rc::Rc<[crate::text::ShapeSpan]>>),
    Field { content: String, style: TextStyle, multiline: bool, lines: (u32, u32) },
    Picture(f32, f32),
}

/// The most sizes a leaf keeps: as many as one layout asks it for.
const SIZES: usize = 12;

/// A leaf's context in the taffy tree: what it is measured by and the
/// sizes it was measured at, for each width and height known and space
/// available. Replaced (the sizes forgotten) whenever the measure changes.
pub(crate) struct Leaf {
    pub(crate) measure: Measure,
    sizes: Vec<(Size<Option<f32>>, Size<AvailableSpace>, Size<f32>)>,
}

impl Leaf {
    fn new(measure: Measure) -> Leaf {
        Leaf { measure, sizes: Vec::new() }
    }

    /// The size for these inputs: kept from before, or measured now.
    pub(crate) fn size(&mut self, known: Size<Option<f32>>, available: Size<AvailableSpace>, measure: impl FnOnce(&Measure) -> Size<f32>) -> Size<f32> {
        if let Some(&(.., size)) = self.sizes.iter().find(|(k, a, _)| *k == known && *a == available) {
            return size;
        }
        let size = measure(&self.measure);
        if self.sizes.len() == SIZES {
            self.sizes.remove(0);
        }
        self.sizes.push((known, available, size));
        size
    }
}

struct Kept {
    id: NodeId,
    style: Style,
    measure: Option<Measure>,
    children: Vec<NodeId>,
    seen: u64,
}

pub(crate) struct LayoutTree {
    pub(crate) taffy: TaffyTree<Leaf>,
    kept: HashMap<String, Kept>,
    /// Nodes made for a path already used in this build (a duplicate key):
    /// not kept, removed at the start of the next build.
    spare: Vec<NodeId>,
    build: u64,
    /// The units the tree is laid out in: device pixels per point, or
    /// `None` for points. Cached sizes are in these units, so a tree is
    /// never reused across a change of units.
    pub(crate) units: Option<f32>,
    /// Leaves measured, for `ui.stats()`.
    pub(crate) measures: u64,
}

impl Default for LayoutTree {
    fn default() -> Self {
        LayoutTree::in_units(None)
    }
}

impl LayoutTree {
    pub(crate) fn in_units(units: Option<f32>) -> Self {
        let mut taffy = TaffyTree::new();
        taffy.disable_rounding();
        LayoutTree { taffy, kept: HashMap::new(), spare: Vec::new(), build: 0, units, measures: 0 }
    }

    pub(crate) fn begin(&mut self) {
        self.build += 1;
        for id in std::mem::take(&mut self.spare) {
            let _ = self.taffy.remove(id);
        }
    }

    /// Drop the nodes of elements that are gone.
    pub(crate) fn end(&mut self) {
        let build = self.build;
        let taffy = &mut self.taffy;
        self.kept.retain(|_, kept| {
            let keep = kept.seen == build;
            if !keep {
                let _ = taffy.remove(kept.id);
            }
            keep
        });
    }

    /// The node for the element at `key` this build, with this style,
    /// measure and children: last build's node, told only what changed.
    pub(crate) fn node(&mut self, key: &str, style: Style, measure: Option<Measure>, children: &[NodeId]) -> Option<NodeId> {
        let build = self.build;
        let taffy = &mut self.taffy;
        match self.kept.get_mut(key) {
            Some(kept) if kept.seen != build => {
                kept.seen = build;
                let id = kept.id;
                if kept.style != style {
                    taffy.set_style(id, style.clone()).ok()?;
                    kept.style = style;
                }
                if kept.measure != measure {
                    taffy.set_node_context(id, measure.clone().map(Leaf::new)).ok()?;
                    kept.measure = measure;
                }
                if kept.children != children {
                    taffy.set_children(id, children).ok()?;
                    kept.children = children.to_vec();
                }
                Some(id)
            }
            Some(_) => {
                // The same path twice in one build (a duplicate key, already
                // diagnosed): a node of its own, not kept.
                let id = Self::make(taffy, style, measure, children)?;
                self.spare.push(id);
                Some(id)
            }
            None => {
                let id = Self::make(taffy, style.clone(), measure.clone(), children)?;
                self.kept.insert(key.to_string(), Kept { id, style, measure, children: children.to_vec(), seen: build });
                Some(id)
            }
        }
    }

    /// Nodes made outside the kept ones so far (duplicate paths): they do
    /// not live to the next build.
    pub(crate) fn spares(&self) -> usize {
        self.spare.len()
    }

    /// The children of the kept node `id` at `key`, as of the last build,
    /// if this build has not met that path yet.
    pub(crate) fn kept_children(&self, key: &str, id: NodeId) -> Option<Vec<NodeId>> {
        let kept = self.kept.get(key)?;
        (kept.id == id && kept.seen != self.build).then(|| kept.children.clone())
    }

    /// Keep the node `id` at `key` through this build as it is, style and
    /// children untouched: its element was not built again. A field is
    /// given its `measure` afresh, since its text changes without its
    /// view. False if that node is not the one kept at `key`, or this
    /// build already met the path.
    pub(crate) fn keep(&mut self, key: &str, id: NodeId, measure: Option<Measure>) -> bool {
        let build = self.build;
        let Some(kept) = self.kept.get_mut(key) else { return false };
        if kept.id != id || kept.seen == build {
            return false;
        }
        kept.seen = build;
        if let Some(measure) = measure
            && kept.measure.as_ref() != Some(&measure)
        {
            if self.taffy.set_node_context(id, Some(Leaf::new(measure.clone()))).is_err() {
                return false;
            }
            kept.measure = Some(measure);
        }
        true
    }

    fn make(taffy: &mut TaffyTree<Leaf>, style: Style, measure: Option<Measure>, children: &[NodeId]) -> Option<NodeId> {
        match measure {
            Some(measure) => taffy.new_leaf_with_context(style, Leaf::new(measure)).ok(),
            None => taffy.new_with_children(style, children).ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A size is kept for exactly the inputs it was measured at: any other
    /// width or height known, or space available, is measured afresh.
    #[test]
    fn a_leaf_keeps_each_size_for_its_own_inputs() {
        let mut leaf = Leaf::new(Measure::Picture(10.0, 10.0));
        let known = |w: Option<f32>, h: Option<f32>| Size { width: w, height: h };
        let space = |w: AvailableSpace, h: AvailableSpace| Size { width: w, height: h };
        let asks = [
            (known(None, None), space(AvailableSpace::MaxContent, AvailableSpace::MaxContent)),
            (known(None, None), space(AvailableSpace::MinContent, AvailableSpace::MaxContent)),
            (known(None, None), space(AvailableSpace::Definite(120.0), AvailableSpace::MaxContent)),
            (known(None, None), space(AvailableSpace::MaxContent, AvailableSpace::Definite(17.0))),
            (known(Some(120.0), None), space(AvailableSpace::MaxContent, AvailableSpace::MaxContent)),
            (known(None, Some(17.0)), space(AvailableSpace::MaxContent, AvailableSpace::MaxContent)),
        ];
        let mut measured = 0;
        for round in 0..2 {
            for (i, &(k, a)) in asks.iter().enumerate() {
                let size = leaf.size(k, a, |_| {
                    measured += 1;
                    Size { width: i as f32, height: 0.0 }
                });
                assert_eq!(size.width, i as f32, "round {round}: ask {i} answered with another's size");
            }
        }
        assert_eq!(measured, asks.len(), "each measured once");
    }
}
