//! Virtualized lists: only the rows in view (plus overscan) are built.
//!
//! [`virtual_list`] is a vertical scroll container over `count` rows of
//! known heights (one height for all, or one per row). Each build asks the
//! item view for just the rows from the top of the viewport, less the
//! overscan, to its bottom, plus the overscan; the rest of the content is
//! empty space of the right height, so the scroll bar, wheel, trackpad
//! rubber band and `scroll_to` behave as if every row were there.
//!
//! Scrolling does not rebuild: rows are moved by the scroll offset like any
//! scroll content, and the list builds again (in the same frame, before
//! painting) only when the rows within half the overscan of the view are
//! not all built; it then builds the full overscan around the view again.
//!
//! **Scroll anchoring.** When rows above the viewport change height, or
//! rows are inserted or removed above it, the row at the top of the
//! viewport stays where it was on screen: the offset moves with it. Rows
//! are recognised by [`VirtualList::key`] (by index without one). A list
//! scrolled to its very top stays at the top.

use std::collections::HashMap;
use std::rc::Rc;

use crate::el::{El, Id, column, el};
use crate::store::{Cx, Dep};

type HeightFn = Rc<dyn Fn(usize) -> f32>;
type KeyFn = Rc<dyn Fn(usize) -> u64>;

/// The rows of a [`virtual_list`]: how many, how tall, and how much to
/// build beyond the viewport.
#[derive(Clone)]
pub struct VirtualList {
    count: usize,
    uniform: f32,
    each: Option<HeightFn>,
    overscan: f32,
    key: Option<KeyFn>,
}

impl VirtualList {
    /// `count` rows, each `height` points tall.
    pub fn uniform(count: usize, height: f32) -> VirtualList {
        VirtualList { count, uniform: clean(height), each: None, overscan: 200.0, key: None }
    }

    /// `count` rows, row `i` being `height(i)` points tall. Called for every
    /// row on each build of the list (keep it cheap: a lookup).
    pub fn variable(count: usize, height: impl Fn(usize) -> f32 + 'static) -> VirtualList {
        VirtualList { count, uniform: 0.0, each: Some(Rc::new(height)), overscan: 200.0, key: None }
    }

    /// Points built beyond each end of the viewport (200 by default), so a
    /// fast fling shows rows, not gaps, while the next build catches up.
    pub fn overscan(mut self, points: f32) -> VirtualList {
        self.overscan = clean(points);
        self
    }

    /// A stable identity for row `i`: its state, focus and animation follow
    /// it when rows move, and the scroll anchor finds it again after rows
    /// are inserted or removed above it.
    pub fn key(mut self, key: impl Fn(usize) -> u64 + 'static) -> VirtualList {
        self.key = Some(Rc::new(key));
        self
    }

    fn key_of(&self, i: usize) -> u64 {
        match &self.key {
            Some(key) => key(i),
            None => i as u64,
        }
    }
}

fn clean(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Row tops: `tops[i]` is the top of row `i`, `tops[count]` the total.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tops {
    Uniform { count: usize, height: f32 },
    Each(Rc<[f32]>),
}

impl Tops {
    fn of(list: &VirtualList) -> Tops {
        match &list.each {
            None => Tops::Uniform { count: list.count, height: list.uniform },
            Some(height) => {
                let mut tops = Vec::with_capacity(list.count + 1);
                let mut y = 0.0f64;
                tops.push(0.0);
                for i in 0..list.count {
                    y += clean(height(i)) as f64;
                    tops.push(y as f32);
                }
                Tops::Each(tops.into())
            }
        }
    }

    pub(crate) fn count(&self) -> usize {
        match self {
            Tops::Uniform { count, .. } => *count,
            Tops::Each(tops) => tops.len() - 1,
        }
    }

    pub(crate) fn top(&self, i: usize) -> f32 {
        match self {
            Tops::Uniform { count, height } => i.min(*count) as f32 * height,
            Tops::Each(tops) => tops[i.min(tops.len() - 1)],
        }
    }

    fn total(&self) -> f32 {
        self.top(self.count())
    }

    /// The row containing `y` (clamped to the rows).
    pub(crate) fn index_at(&self, y: f32) -> usize {
        let count = self.count();
        if count == 0 {
            return 0;
        }
        let y = if y.is_finite() { y.max(0.0) } else { 0.0 };
        let i = match self {
            Tops::Uniform { height, .. } if *height > 0.0 => (y / height) as usize,
            Tops::Uniform { .. } => 0,
            Tops::Each(tops) => tops.partition_point(|&top| top <= y).saturating_sub(1),
        };
        i.min(count - 1)
    }

    /// The rows to build for a viewport at `offset`, `height` tall.
    pub(crate) fn range(&self, offset: f32, height: f32, overscan: f32) -> (usize, usize) {
        if self.count() == 0 {
            return (0, 0);
        }
        let first = self.index_at(offset - overscan);
        // Rows that start before the far edge (one starting exactly on it
        // is not in view).
        let end = offset + height + overscan;
        let last = match self {
            _ if !end.is_finite() => self.count(),
            Tops::Uniform { height, .. } if *height > 0.0 => (end / height).ceil().max(0.0) as usize,
            Tops::Uniform { .. } => self.count(),
            Tops::Each(tops) => tops[..tops.len() - 1].partition_point(|&top| top < end),
        };
        (first, last.clamp(first + 1, self.count()))
    }
}

/// What a list registered in its last build, for the runtime to check
/// each frame whether scrolling needs other rows built.
pub(crate) struct Registered {
    pub tops: Tops,
    pub overscan: f32,
    pub viewport: f32,
    pub built: (usize, usize),
    /// The row at the top of the viewport and how far the viewport's top is
    /// into it, as of the last frame.
    pub anchor: Option<(u64, f32)>,
    /// The key of each row, as of the last build, from `built.0`.
    pub keys: Rc<dyn Fn(usize) -> u64>,
    /// The scroll container's path, once laid out.
    pub path: Option<String>,
    pub seen: u64,
}

/// Lists by scope path.
pub(crate) type Lists = HashMap<String, Registered>;

/// A vertical, virtualized list in its own scope `key`. Give the returned
/// element a size (or fill) as for any scroll container; it reads the
/// height it was laid out at with [`Cx::size`]. `item(cx, i)` builds row
/// `i` in its own scope; it is placed at the row's top, as wide as the
/// list and as tall as the row says.
///
/// ```
/// # use secant::prelude::*;
/// use secant::list::{VirtualList, virtual_list};
/// fn log(cx: &mut Cx) -> El {
///     let lines = cx.read::<Vec<String>>();
///     let rows = VirtualList::uniform(lines.len(), 20.0).key(|i| i as u64);
///     virtual_list(cx, "log", rows, move |_, i| text(lines[i].clone())).fill_width().fill_height()
/// }
/// ```
pub fn virtual_list(cx: &mut Cx, key: impl Into<Id>, list: VirtualList, item: impl Fn(&mut Cx, usize) -> El) -> El {
    cx.scope(key, |cx| {
        let scope = cx.scope.join("/");
        let slot = crate::store::slot_id(&scope);
        cx.store.depend(Dep::Size(slot));
        cx.store.depend(Dep::Scroll);
        cx.store.sizes_read.borrow_mut().insert(slot);
        let viewport = cx.store.sizes.get(&scope).map(|s| s.1).unwrap_or(0.0);
        let tops = Tops::of(&list);
        let mut offset = cx.store.scroll_tops.get(&scope).copied().unwrap_or(0.0);
        // Keep the row at the top where it was if rows above it changed.
        let previous = cx.store.lists.get(&scope).map(|p| (p.anchor, p.tops.clone(), p.path.clone()));
        // (There is no anchor at the very top: a list there stays there.)
        if let Some((Some((anchor, into)), old_tops, _)) = &previous {
            let (anchor, into) = (*anchor, *into);
            let old_index = old_tops.index_at(offset);
            let found = if old_index < tops.count() && list.key_of(old_index) == anchor {
                Some(old_index)
            } else {
                (0..tops.count()).find(|&i| list.key_of(i) == anchor)
            };
            if let Some(index) = found {
                let want = (tops.top(index) + into).clamp(0.0, (tops.total() - viewport).max(0.0));
                if (want - offset).abs() > 0.01 {
                    offset = want;
                    cx.store.scroll_fixes.push((scope.clone(), want));
                }
            }
        }
        let (first, last) = tops.range(offset, viewport, list.overscan);
        let mut rows = Vec::with_capacity(last - first + 1);
        rows.push(el().key("__extent").size(0.0, tops.total()));
        for i in first..last {
            let row_key = list.key_of(i);
            let row = cx.scope(row_key, |cx| item(cx, i));
            let height = tops.top(i + 1) - tops.top(i);
            rows.push(row.key(row_key).top(tops.top(i)).left(0.0).right(0.0).height(height));
        }
        let build = cx.store.build;
        let keys: Rc<dyn Fn(usize) -> u64> = match &list.key {
            Some(key) => key.clone(),
            None => Rc::new(|i| i as u64),
        };
        let anchor = (offset > 0.0 && tops.count() > 0).then(|| {
            let i = tops.index_at(offset);
            (keys(i), offset - tops.top(i))
        });
        let path = previous.and_then(|p| p.2);
        cx.store.list_built(&scope);
        cx.store.lists.insert(
            scope,
            Registered { tops, overscan: list.overscan, viewport, built: (first, last), anchor, keys, path, seen: build },
        );
        column().scroll().children(rows)
    })
}
