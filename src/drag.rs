//! Drag and drop within a surface, and reordering keyed lists.
//!
//! A press on a `.draggable(payload)` element (or an item of a
//! `.sortable(..)` list) becomes a drag once the pointer has moved
//! [`THRESHOLD`] points; until then it is an ordinary press. While it
//! lasts:
//!
//! - the element's `.drag_preview(..)`, if any, is drawn above everything,
//!   held where it was grabbed, and never hit;
//! - drop targets for the payload's type hear `on_drag_enter`,
//!   `on_drag_over`, `on_drag_leave`, and `on_drop` on release;
//! - a scroll container under the pointer scrolls when the pointer is
//!   within [`EDGE`] points of its start or end;
//! - views can read [`Cx::dragging`](crate::Cx::dragging) and
//!   [`Cx::sorting`](crate::Cx::sorting).
//!
//! The press does not also press or click. Escape cancels.

use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::el::El;
use crate::pointer::{PlainHandler, Pointer, PointerHandler};
use crate::store::Act;

/// Points the pointer must travel with the button held before a press
/// becomes a drag.
pub const THRESHOLD: f32 = 4.0;
/// Distance from a scroll container's edge at which a drag scrolls it.
pub const EDGE: f32 = 32.0;
/// Fastest autoscroll, points per second, reached at the very edge.
pub const AUTOSCROLL_SPEED: f32 = 900.0;

/// What a sortable list's drag has done so far: the item at `from` would
/// land at `to` if released now. See [`reorder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sorting {
    pub from: usize,
    pub to: usize,
}

/// `items` in the order a sort in progress shows them (or as they are
/// without one): the dragged item moved from `from` to `to`. Render the
/// list from this, keyed and with `.animate(..)`, and the other items
/// spring out of the way.
///
/// ```
/// use secant::{reorder, Sorting};
/// assert_eq!(reorder(&["a", "b", "c"], Some(Sorting { from: 0, to: 2 })), ["b", "c", "a"]);
/// assert_eq!(reorder(&["a", "b", "c"], None), ["a", "b", "c"]);
/// ```
pub fn reorder<T: Clone>(items: &[T], sorting: Option<Sorting>) -> Vec<T> {
    let mut out = items.to_vec();
    if let Some(Sorting { from, to }) = sorting
        && from < out.len()
    {
        let item = out.remove(from);
        out.insert(to.min(out.len()), item);
    }
    out
}

pub(crate) type DropHandler = Rc<dyn Fn(&mut Act, &dyn Any, Pointer)>;
pub(crate) type ReorderHandler = Rc<dyn Fn(&mut Act, usize, usize)>;
pub(crate) type Preview = Rc<dyn Fn(&mut crate::Cx) -> Ghost>;

/// What follows the pointer while an element is dragged
/// ([`El::drag_ghost`](crate::El::drag_ghost)): an element laid out at the
/// dragged element's place and held, by default, where the pointer took
/// hold of it. [`follow_x`](Ghost::follow_x) below 1 keeps it toward the
/// source's own left edge across: a sidebar row's ghost rides the pointer
/// up and down but stays over the rows, and eases over to the pointer as
/// it turns into something else.
pub struct Ghost {
    pub(crate) el: El,
    pub(crate) follow_x: f32,
    pub(crate) within: Option<[f32; 4]>,
    pub(crate) holding: bool,
}

impl Ghost {
    /// Show `el` under the pointer.
    pub fn new(el: impl Into<El>) -> Self {
        Ghost { el: el.into(), follow_x: 1.0, within: None, holding: false }
    }

    /// Keep the ghost's own box (its element's box, moved by its own
    /// `.translate(..)`) inside `rect` (`[x, y, width, height]`, surface
    /// points) wherever the pointer goes: a sidebar's ghost never rides up
    /// over the traffic lights. An axis whose extent is not finite (an
    /// infinite width, say) is held only at its finite edge.
    pub fn within(mut self, rect: [f32; 4]) -> Self {
        self.within = rect.iter().all(|v| !v.is_nan()).then_some(rect);
        self
    }

    /// While landing (after a drop that asked for it with
    /// [`Act::land_ghost`](crate::Act::land_ghost)): stay on screen where it
    /// came to rest, even once there, until this is `false` (what it stands
    /// for has not shown up yet). Ignored while the drag is on.
    pub fn holding(mut self, holding: bool) -> Self {
        self.holding = holding;
        self
    }

    /// How far across it follows the pointer: 0 keeps it at the source's
    /// left edge, 1 (the default) holds it where it was taken.
    pub fn follow_x(mut self, weight: f32) -> Self {
        self.follow_x = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 1.0 };
        self
    }
}

/// The dragged element as it was when the drag began, for building its
/// ghost: [`Cx::drag_source`](crate::Cx::drag_source).
#[derive(Clone, Debug, PartialEq)]
pub struct DragSource {
    /// Only the innermost key participates in list lift and landing motion.
    pub independent: bool,
    /// Its path in the tree (its key is the last part): a list can tell
    /// which of its rows was lifted.
    pub path: Rc<str>,
    /// Its box, in surface points.
    pub rect: [f32; 4],
    /// Where in it the pointer took hold, from its top-left.
    pub grab: (f32, f32),
}

#[derive(Clone)]
pub(crate) struct DragSpec {
    pub independent: bool,
    pub payload: Rc<dyn Any>,
    pub ty: TypeId,
    pub preview: Option<Preview>,
}

/// A drag lane ([`El::drag_lane`](crate::El::drag_lane)): for a payload
/// type, the strip a drag of it that began inside stays in across, while
/// the pointer is no further than `reach` past its right edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LaneSpec {
    pub ty: TypeId,
    pub reach: f32,
    pub breakout: Option<(f32, f32)>,
}

#[derive(Clone)]
pub(crate) struct DropSpec {
    pub ty: TypeId,
    pub drop: Option<DropHandler>,
    pub enter: Option<PlainHandler>,
    pub leave: Option<PlainHandler>,
    pub over: Option<PointerHandler>,
}

#[derive(Clone)]
pub(crate) struct SortSpec {
    pub name: Rc<str>,
    pub on_reorder: Option<ReorderHandler>,
}

/// The drag in progress, as views see it.
#[derive(Clone)]
pub(crate) struct DragView {
    pub(crate) payload: Option<Rc<dyn Any>>,
    pub(crate) source: DragSource,
    pub(crate) sorting: Option<(Rc<str>, Sorting)>,
    /// Whether its drag lane let it go ([`Cx::drag_off_lane`](crate::Cx::drag_off_lane)).
    pub(crate) off_lane: bool,
}

pub(crate) enum DragKind {
    Payload(DragSpec),
    /// An item of the sortable list at `list` (a path), dragged along `axis`
    /// (0 for x, 1 for y).
    Sort { list: String, name: Rc<str>, from: usize, to: usize, axis: usize },
}

/// A press that may become a drag, or the drag it became.
pub(crate) struct Dnd {
    pub source: String,
    pub start: (f32, f32),
    /// Where in the source the pointer took hold, from its top-left.
    pub grab: (f32, f32),
    /// The source's box when the press began.
    pub rect: [f32; 4],
    pub active: bool,
    pub kind: DragKind,
    /// The drop target under the pointer.
    pub over: Option<String>,
    /// Whether its drag lane holds it: `None` until it is known (or when
    /// no lane applies).
    pub lane: Option<bool>,
}

/// Where a ghost lands after its drag ends.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LandTo {
    /// Not decided yet: a drop's handler may still ask for a landing.
    Undecided,
    /// Back onto its source (a cancelled drag), wherever that is now.
    Source(String),
    /// Onto the element marked [`El::ghost_lands_here`](crate::El::ghost_lands_here).
    Marked,
}

/// A drag's ghost after the drag: springing to where it lands, then gone.
pub(crate) struct Landing {
    pub preview: Preview,
    pub to: LandTo,
    /// The preview's top-left, sprung (set from where it was last shown).
    pub pos: Option<[crate::motion::Sprung; 2]>,
    /// Where it was last shown, as the drag ended.
    pub from: Option<[f32; 2]>,
    /// The host time it came to rest at its target.
    pub rested: Option<f64>,
    /// Its view asked to stay on ([`Ghost::holding`]).
    pub holding: bool,
    pub began: f64,
    /// It is done: shown one last time where it came to rest, and gone at
    /// the next build, the same build that shows what it stood for.
    pub ended: bool,
}

/// A landing ghost's spring: the layout spring (response 0.265 s,
/// damping 0.91).
pub(crate) const LAND_SPRING: crate::motion::Spring = crate::motion::Spring::new(0.265, 0.09);
/// The longest a landed ghost waits for what it stands for to show up.
pub(crate) const LAND_HOLD: f64 = 0.4;
/// The longest a landing lasts at all, however it goes.
pub(crate) const LAND_MAX: f64 = 1.5;

impl crate::store::Act<'_> {
    /// From a drop handler: the drag's ghost does not vanish but springs
    /// onto the element marked [`El::ghost_lands_here`](crate::El::ghost_lands_here)
    /// (following it as it moves), and goes once there and no longer
    /// [`holding`](Ghost::holding). Without a marked element it holds
    /// where it was let go. A cancelled drag's ghost always springs back
    /// onto its source.
    pub fn land_ghost(&mut self) {
        self.store.land_ghost = true;
    }

    /// While a drag is on (in its targets' handlers): the dragged element
    /// as its drag began. `None` otherwise.
    pub fn drag_source(&self) -> Option<DragSource> {
        Some(self.store.drag.as_ref()?.source.clone())
    }

    /// In a drop handler (and while its ghost lands): the dragged element
    /// as its drag began. `None` otherwise.
    pub fn drag_landing(&self) -> Option<DragSource> {
        self.store.landing_source.clone()
    }
}

impl crate::store::Cx<'_> {
    /// The dragged element as the drag began, while its ghost is landing
    /// after the drag ended (see [`Act::land_ghost`](crate::Act::land_ghost)):
    /// a ghost's view builds from this when [`drag_source`](crate::Cx::drag_source)
    /// is gone. Builds again when a landing starts or ends.
    pub fn drag_landing(&self) -> Option<DragSource> {
        self.reads.borrow_mut().push(crate::store::Dep::Drag);
        self.store.landing_source.clone()
    }

    /// Whether the drag in progress has left its drag lane
    /// ([`El::drag_lane`](crate::El::drag_lane)): the pointer went past the
    /// lane's reach, so targets beyond it take the drag (a sidebar row's
    /// ghost goes with the pointer onto the page). False without a drag, a
    /// lane, or while the lane holds it. Builds again when it changes.
    pub fn drag_off_lane(&self) -> bool {
        self.reads.borrow_mut().push(crate::store::Dep::Drag);
        self.store.drag.as_ref().is_some_and(|d| d.off_lane)
    }
}
