//! Scroll containers: offsets owned by the runtime, not by views.
//!
//! An offset changes on every wheel tick and every frame of a bounce, so it
//! never goes through state: changing it repaints with every node inside
//! shifted, and the tree is not rebuilt. Past either end a finger drags the
//! content with rubber-band resistance; once nothing holds it, a spring
//! brings it back exactly to the end.

use crate::input::{Handled, ScrollPhase};
use crate::pointer::ScrollDelta;
use crate::motion::{Spring, Sprung};
use crate::ui::Ui;

pub(crate) mod touch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    X,
    Y,
}

/// Pixels one mouse-wheel line moves.
const LINE: f32 = 32.0;
/// How stiff the rubber band is: the fraction of the viewport an infinite
/// pull approaches.
const RUBBER: f32 = 0.55;
/// Coming back from an overscroll.
const BOUNCE: Spring = Spring::new(0.42, 0.0);
/// Wheel notches and `scroll_to`.
const GLIDE: Spring = Spring::new(0.3, 0.0);
/// The scrollbar: shown this long after the content last moved, then
/// faded out over `BAR_FADE` seconds.
const BAR_HOLD: f32 = 0.8;
const BAR_FADE: f32 = 0.25;
/// The scrollbar thumb: thickness, inset from the container's edges, pointer
/// hit strip along that edge, and shortest length, logical pixels.
pub(crate) const BAR_WIDTH: f32 = 3.0;
pub(crate) const BAR_INSET: f32 = 2.0;
const BAR_HIT_STRIP: f32 = 8.0;
const BAR_MIN: f32 = 24.0;

/// Closer than this to an end counts as at it, so a spring settling the
/// last fraction of a pixel does not flip an edge.
const AT_END: f32 = 0.5;

/// Where a scroll container is, in points along its axis
/// ([`Cx::scroll_state`](crate::Cx::scroll_state)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollState {
    /// How far it is scrolled, from 0 to `max`. A rubber band past either
    /// end reads as that end.
    pub offset: f32,
    /// The furthest it scrolls: content beyond the viewport, 0 if it fits.
    pub max: f32,
}

impl ScrollState {
    /// Which sides have content out of view.
    pub fn edges(self) -> ScrollEdges {
        ScrollEdges { before: self.offset > AT_END, after: self.offset < self.max - AT_END }
    }
}

/// The side of a scroll container that an indicator watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollEdge {
    /// Above the viewport, or to its left.
    Before,
    /// Below the viewport, or to its right.
    After,
}

/// Which sides of a scroll container have content out of view
/// ([`Cx::scroll_edges`](crate::Cx::scroll_edges)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollEdges {
    /// Scrolled past the start: content above (or left of) the viewport.
    pub before: bool,
    /// More content below (or right of) the viewport.
    pub after: bool,
}

/// A scroll container as views can name it, from the last layout.
pub(crate) struct ScrollArea {
    pub(crate) path: String,
    pub(crate) label: Option<String>,
    pub(crate) state: ScrollState,
    pub(crate) viewport: f32,
    pub(crate) motion: crate::gesture::ScrollMotion,
}

/// What a view last read of a scroll container: a change to it builds the
/// view again.
pub(crate) struct ScrollRead {
    pub(crate) target: String,
    pub(crate) watch: ScrollWatch,
    pub(crate) build: u64,
}

pub(crate) enum ScrollWatch {
    State(Option<ScrollState>),
    Edges(Option<ScrollEdges>),
    Motion(crate::gesture::ScrollMotion),
    Window { origin: Option<(f32, f32)>, overscan: f32 },
}

impl ScrollRead {
    pub(crate) fn sees(&self, area: Option<&ScrollArea>) -> bool {
        match self.watch {
            ScrollWatch::State(seen) => seen == area.map(|a| a.state),
            ScrollWatch::Edges(seen) => seen == area.map(|a| a.state.edges()),
            ScrollWatch::Motion(seen) => seen == area.map(|a| a.motion).unwrap_or_default(),
            ScrollWatch::Window { origin, overscan } => match (origin, area) {
                (Some((offset, viewport)), Some(a)) => {
                    viewport == a.viewport && (offset - a.state.offset).abs() <= overscan * 0.5
                }
                (None, None) => true,
                _ => false,
            },
        }
    }
}

pub(crate) struct Scroller {
    pub(crate) axis: Axis,
    pub(crate) offset: Sprung,
    /// Where the finger has the content, before resistance.
    raw: f32,
    content: [f32; 2],
    viewport: [f32; 2],
    touching: bool,
    /// Momentum reached an end in this gesture: the rest of it is spent.
    bounced: bool,
    target: Option<f32>,
    seen: u64,
    /// Seconds since the content last moved, and where it was then: the
    /// scrollbar shows while this is young.
    rest: f32,
    rested_at: f32,
    /// Where it was when what is under the pointer was last looked up.
    hovered_at: f32,
    /// The pointer is over its scrollbar, or dragging it: it stays shown.
    pub(crate) pinned: bool,
    /// What a finger on a touch screen left it doing.
    pub(crate) momentum: touch::Momentum,
    /// Room past the content's end, for what covers the viewport's (the
    /// software keyboard).
    pub(crate) room: f32,
}

fn band(x: f32, d: f32) -> f32 {
    (1.0 - 1.0 / (x * RUBBER / d + 1.0)) * d
}

fn unband(y: f32, d: f32) -> f32 {
    let y = y.min(d * 0.999);
    d / RUBBER * (1.0 / (1.0 - y / d) - 1.0)
}

impl Scroller {
    fn index(&self) -> usize {
        match self.axis {
            Axis::X => 0,
            Axis::Y => 1,
        }
    }

    fn span(&self) -> f32 {
        self.viewport[self.index()].max(1.0)
    }

    pub(crate) fn max(&self) -> f32 {
        (self.content[self.index()] - self.viewport[self.index()]).max(0.0) + self.room
    }

    /// A scroller at `path` for content that is not elements: made if there
    /// is none, and told its size.
    pub(crate) fn fit(all: &mut std::collections::HashMap<String, Scroller>, path: &str, axis: Axis, viewport: [f32; 2], content: [f32; 2], build: u64) {
        if all.get(path).is_none_or(|scroller| scroller.axis != axis) {
            all.insert(path.to_string(), Scroller::new(axis, content, viewport, build));
        }
        let scroller = all.get_mut(path).expect("there now");
        let held = scroller.touching || scroller.out_of_bounds();
        (scroller.viewport, scroller.content, scroller.seen) = (viewport, content, build);
        if !held {
            scroller.offset.value = scroller.clamp(scroller.offset.value);
        }
    }

    fn new(axis: Axis, content: [f32; 2], viewport: [f32; 2], build: u64) -> Scroller {
        Scroller {
            axis,
            offset: Sprung::at(0.0),
            raw: 0.0,
            content,
            viewport,
            touching: false,
            bounced: false,
            target: None,
            seen: build,
            rest: BAR_HOLD + BAR_FADE + 1.0,
            rested_at: 0.0,
            hovered_at: 0.0,
            pinned: false,
            momentum: Default::default(),
            room: 0.0,
        }
    }

    /// Be at `offset` now: something other than a finger moved the content.
    pub(crate) fn put(&mut self, offset: f32) {
        self.touching = false;
        self.target = None;
        self.momentum.asked();
        self.offset = Sprung::at(self.clamp(offset));
        self.raw = self.offset.value;
    }

    /// As much room past the end; content that stood in it comes back with
    /// what goes away.
    pub(crate) fn make_room(&mut self, room: f32) {
        self.room = room;
        if !self.touching && self.offset.value > self.max() {
            self.offset = Sprung::at(self.max());
            self.raw = self.offset.value;
        }
        if let Some(target) = self.target {
            self.target = Some(self.clamp(target));
        }
    }

    /// Scroll on by `by`, at once or by a spring, as far as it goes: how far
    /// that is.
    pub(crate) fn reveal(&mut self, by: f32, at_once: bool) -> f32 {
        let from = self.offset.value;
        let to = self.clamp(from + by);
        if at_once {
            self.put(to);
        } else if (to - self.target.unwrap_or(from)).abs() > 0.05 {
            self.touching = false;
            self.momentum.asked();
            self.target = Some(to);
        }
        to - from
    }

    fn clamp(&self, offset: f32) -> f32 {
        offset.clamp(0.0, self.max())
    }

    fn state(&self) -> ScrollState {
        ScrollState { offset: self.clamp(self.offset.value), max: self.max() }
    }

    /// The offset a finger at `raw` shows, resisted past the ends.
    fn rubber(&self, raw: f32) -> f32 {
        let (max, d) = (self.max(), self.span());
        if raw < 0.0 {
            -band(-raw, d)
        } else if raw > max {
            max + band(raw - max, d)
        } else {
            raw
        }
    }

    fn unrubber(&self, offset: f32) -> f32 {
        let (max, d) = (self.max(), self.span());
        if offset < 0.0 {
            -unband(-offset, d)
        } else if offset > max {
            max + unband(offset - max, d)
        } else {
            offset
        }
    }

    /// Whether an offset change of `delta` would move it (it is not
    /// already at that end).
    fn can_move(&self, delta: f32) -> bool {
        let at = self.target.unwrap_or(self.offset.value);
        (delta < 0.0 && at > 0.0) || (delta > 0.0 && at < self.max())
    }

    fn out_of_bounds(&self) -> bool {
        self.offset.value < 0.0 || self.offset.value > self.max()
    }

    fn apply(&mut self, delta: f32, precise: bool, phase: ScrollPhase) {
        self.momentum.device(phase);
        match phase {
            ScrollPhase::Wheel if !precise => {
                let from = self.target.unwrap_or(self.offset.value);
                self.target = Some(self.clamp(from + delta * LINE));
            }
            ScrollPhase::Wheel => {
                self.target = None;
                self.offset = Sprung::at(self.clamp(self.offset.value + delta));
            }
            ScrollPhase::Began | ScrollPhase::Changed | ScrollPhase::Ended => {
                if !self.touching {
                    self.touching = true;
                    self.bounced = false;
                    self.target = None;
                    self.raw = self.unrubber(self.offset.value);
                }
                self.raw += delta;
                self.offset = Sprung::at(self.rubber(self.raw));
                if phase == ScrollPhase::Ended {
                    self.touching = false;
                }
            }
            ScrollPhase::Momentum => {
                self.touching = false;
                self.target = None;
                // Momentum that reaches an end overshoots by what is left of
                // this step, resisted; the rest of it is spent while the
                // spring brings the content back.
                if !self.bounced && !self.out_of_bounds() {
                    let next = self.offset.value + delta;
                    let (max, d) = (self.max(), self.span());
                    let shown = if next < 0.0 {
                        -band(-next, d)
                    } else if next > max {
                        max + band(next - max, d)
                    } else {
                        next
                    };
                    self.bounced = shown != next;
                    self.offset = Sprung::at(shown);
                }
            }
            ScrollPhase::MomentumEnded => self.touching = false,
        }
    }

    /// How much of the scrollbar shows, 0 to 1.
    pub(crate) fn bar_alpha(&self) -> f32 {
        if self.max() <= 0.0 {
            return 0.0;
        }
        (1.0 - (self.rest - BAR_HOLD) / BAR_FADE).clamp(0.0, 1.0)
    }

    /// The scrollbar thumb along the container's axis: its start and
    /// length, from the start of the track (the viewport less the insets).
    /// Shorter while the content is pulled past an end.
    pub(crate) fn thumb(&self) -> (f32, f32) {
        let view = self.span();
        let track = (view - 2.0 * BAR_INSET).max(0.0);
        let content = self.content[self.index()].max(view);
        let max = self.max();
        let over = if self.offset.value < 0.0 { -self.offset.value } else { (self.offset.value - max).max(0.0) };
        let length = (track * view / content).max(BAR_MIN.min(track));
        let length = (length - over).max(BAR_WIDTH.min(track));
        let at = if max > 0.0 { (self.offset.value / max).clamp(0.0, 1.0) } else { 0.0 };
        (at * (track - length), length)
    }

    /// The time until the scrollbar starts to fade, while it shows and holds
    /// still: nothing changes on screen before that.
    fn fades_in(&self) -> Option<f32> {
        (!self.pinned && self.rest < BAR_HOLD && self.max() > 0.0).then(|| BAR_HOLD - self.rest)
    }

    /// Note whether the content moved since the last frame, for the
    /// scrollbar. True while the scrollbar is fading; until then the host is
    /// woken for the fade ([`Self::fades_in`]) and draws nothing.
    fn rest_after(&mut self, dt: f32) -> bool {
        if self.pinned {
            // Shown while held there; no frames needed to keep it so.
            self.rest = 0.0;
            self.rested_at = self.offset.value;
            return false;
        }
        if (self.offset.value - self.rested_at).abs() > 1e-3 {
            self.rest = 0.0;
            self.rested_at = self.offset.value;
        } else if self.rest < BAR_HOLD {
            // A host that wakes late still starts the fade from its start.
            self.rest = (self.rest + dt).min(BAR_HOLD);
        } else {
            self.rest = (self.rest + dt).min(BAR_HOLD + BAR_FADE + 1.0);
        }
        self.rest >= BAR_HOLD && self.bar_alpha() > 0.0
    }

    /// Advance a glide or a bounce. True while still moving.
    fn advance(&mut self, dt: f32) -> bool {
        if self.touching {
            return false;
        }
        if let Some(moving) = self.glide(dt) {
            return moving;
        }
        if let Some(target) = self.target {
            let moving = self.offset.step(target, GLIDE, dt, 0.1);
            if !moving {
                self.target = None;
            }
            return moving;
        }
        if self.out_of_bounds() {
            let home = self.clamp(self.offset.value);
            return self.offset.step(home, BOUNCE, dt, 0.1);
        }
        false
    }

    pub(crate) fn json(&self) -> serde_json::Value {
        let round = |v: f32| (v as f64 * 100.0).round() / 100.0;
        let offset = match self.axis {
            Axis::X => [round(self.offset.value), 0.0],
            Axis::Y => [0.0, round(self.offset.value)],
        };
        serde_json::json!({
            "axis": if self.axis == Axis::X { "x" } else { "y" },
            "offset": offset,
            "content": self.content.map(round),
            "viewport": self.viewport.map(round),
            "max": round(self.max()),
        })
    }
}

impl Ui {
    /// After a build: measure each scroll container's content and viewport,
    /// and forget the offsets of containers that are gone.
    pub(crate) fn sync_scrollers(&mut self) {
        let build = self.store.build;
        let mut ends_came_in: Vec<(usize, Axis, f32)> = Vec::new();
        let mut extent: Vec<[f32; 2]> = vec![[0.0; 2]; self.nodes.len()];
        for node in &self.nodes {
            let Some(parent) = node.parent else { continue };
            if self.nodes[parent].scroll.is_none() {
                continue;
            }
            let origin = self.nodes[parent].rect;
            extent[parent][0] = extent[parent][0].max(node.rect[0] + node.rect[2] - origin[0]);
            extent[parent][1] = extent[parent][1].max(node.rect[1] + node.rect[3] - origin[1]);
        }
        for (index, node) in self.nodes.iter().enumerate() {
            let Some(axis) = node.scroll else { continue };
            let viewport = [node.rect[2], node.rect[3]];
            let content = [
                (extent[index][0] + node.padding[2]).max(viewport[0]),
                (extent[index][1] + node.padding[3]).max(viewport[1]),
            ];
            let scroller = self.scrolls.entry(node.path.clone()).or_insert_with(|| {
                let mut scroller = Scroller::new(axis, content, viewport, build);
                if let Some(from) = node.bound.as_ref().map(|bound| bound.starts_at).filter(|from| from.is_finite()) {
                    scroller.raw = scroller.clamp(from);
                    scroller.offset = Sprung::at(scroller.raw);
                }
                scroller
            });
            let pulled = scroller.touching || scroller.out_of_bounds();
            scroller.axis = axis;
            scroller.content = content;
            scroller.viewport = viewport;
            scroller.seen = build;
            // The end came in past the offset: hold on to it. Only a pull of
            // the user's own springs back. A spring here would trail a list
            // that closes over some frames, and what follows the list would
            // slide past its place and come back.
            let past = scroller.offset.value - scroller.max();
            if !pulled && past > 0.0 {
                scroller.offset = Sprung::at(scroller.max());
                ends_came_in.push((index, axis, past));
            }
            if let Some(target) = scroller.target {
                scroller.target = Some(scroller.clamp(target));
            }
        }
        // What moves by a spring of its own starts from where it's seen.
        for (index, axis, past) in ends_came_in {
            let at = if axis == Axis::X { 0 } else { 1 };
            for node in &self.nodes[index + 1..self.nodes[index].end] {
                if node.spring.is_some()
                    && !node.look_only
                    && let Some(entry) = self.presented.get_mut(&node.path)
                {
                    entry.rect[at].value -= past;
                }
            }
        }
        let scrolls = &self.scrolls;
        self.store.scroll_areas = self
            .nodes
            .iter()
            .filter_map(|node| {
                let scroller = scrolls.get(&node.path).filter(|_| node.scroll.is_some())?;
                Some(ScrollArea { path: node.path.clone(), label: node.label.clone(), state: scroller.state(), viewport: scroller.viewport[scroller.index()], motion: scroller.motion() })
            })
            .collect();
    }

    /// Retire inputs only after transitions have copied the outgoing
    /// content position. The new build's scroll areas are already live.
    pub(crate) fn retire_scrollers(&mut self) {
        let build = self.store.build;
        self.scrolls.retain(|_, scroller| scroller.seen == build);
        if self.scroll_latch.as_ref().is_some_and(|path| !self.scrolls.contains_key(path)) {
            self.scroll_latch = None;
        }
        if self.bar_drag.as_ref().is_some_and(|(path, _)| !self.scrolls.contains_key(path)) {
            self.bar_drag = None;
        }
    }

    /// Bring what views read of each scroll container up to date.
    pub(crate) fn refresh_scroll_areas(&mut self) {
        for area in &mut self.store.scroll_areas {
            if let Some(scroller) = self.scrolls.get(&area.path) {
                area.state = scroller.state();
                area.motion = scroller.motion();
            }
        }
    }

    /// Each frame, after scrolling: whether a view read something of a
    /// scroll container that is no longer so. Marks those reads changed.
    pub(crate) fn scroll_reads_moved(&mut self) -> bool {
        if self.store.scroll_reads.borrow().is_empty() {
            return false;
        }
        self.refresh_scroll_areas();
        let moved: Vec<u64> = self
            .store
            .scroll_reads
            .borrow()
            .iter()
            .filter(|(_, read)| !read.sees(self.store.scroll_area(&read.target)))
            .map(|(slot, _)| *slot)
            .collect();
        let any = !moved.is_empty();
        self.store.changed.extend(moved.into_iter().map(crate::store::Dep::ScrollRead));
        self.store.dirty |= any;
        any
    }

    /// Where the scroll container with this label or key path is, as of
    /// now: [`Cx::scroll_state`](crate::Cx::scroll_state) for the host.
    pub fn scroll_state(&self, target: &str) -> Option<ScrollState> {
        let area = self.store.scroll_area(target)?;
        self.scrolls.get(&area.path).map(Scroller::state)
    }

    /// After a build: move virtual lists to keep their anchor rows in
    /// place, without animating (the rows moved; the view did not).
    pub(crate) fn apply_scroll_fixes(&mut self) {
        for (scope, offset) in std::mem::take(&mut self.store.scroll_fixes) {
            let Some(path) = self.store.lists.get(&scope).and_then(|l| l.path.clone()) else { continue };
            if let Some(scroller) = self.scrolls.get_mut(&path) {
                let offset = scroller.clamp(offset);
                let shift = offset - scroller.offset.value;
                scroller.offset.value = offset;
                scroller.raw += shift;
                if let Some(target) = scroller.target {
                    scroller.target = Some(scroller.clamp(target + shift));
                }
                self.store.scroll_tops.insert(scope, offset);
            }
        }
    }

    /// Each frame, after scrolling: whether a virtual list now needs other
    /// rows than it built. Keeps their anchors current.
    pub(crate) fn lists_moved(&mut self) -> bool {
        let mut moved = false;
        let scrolls = &self.scrolls;
        for (scope, list) in self.store.lists.iter_mut() {
            let Some(scroller) = list.path.as_ref().and_then(|p| scrolls.get(p)) else { continue };
            let offset = scroller.offset.value;
            self.store.scroll_tops.insert(scope.clone(), offset);
            list.anchor = (offset > 0.0 && list.tops.count() > 0).then(|| {
                let i = list.tops.index_at(offset);
                ((list.keys)(i), offset - list.tops.top(i))
            });
            // Rebuild once the rows within half the overscan of the view
            // are not all built: small scrolls ride on the overscan.
            let (first, last) = list.tops.range(offset, list.viewport, list.overscan / 2.0);
            if first < list.built.0 || last > list.built.1 {
                moved = true;
            }
        }
        moved
    }

    /// The time until the first scrollbar that holds still starts to fade.
    pub(crate) fn bars_fade_in(&self) -> Option<f32> {
        self.scrolls.values().filter_map(Scroller::fades_in).min_by(f32::total_cmp)
    }

    /// Whether anything has scrolled since this was last asked, by input or
    /// by itself: other things may be under a still pointer now.
    pub(crate) fn scrolled(&mut self) -> bool {
        self.scrolls.values_mut().fold(false, |any, scroller| {
            let now = scroller.offset.value;
            any | (std::mem::replace(&mut scroller.hovered_at, now) != now)
        })
    }

    pub(crate) fn advance_scrolls(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for scroller in self.scrolls.values_mut() {
            moving |= scroller.advance(dt);
            moving |= scroller.rest_after(dt);
        }
        self.pass_throws_on();
        moving
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn scroll_input(
        &mut self,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        precise: bool,
        phase: ScrollPhase,
    ) -> Handled {
        if ![x, y, dx, dy].iter().all(|v| v.is_finite()) {
            self.diagnose(format!(
                "`Input::Scroll` carried a value that is not a finite number ({x}, {y}, {dx}, {dy}); \
                 it was ignored. Check the host's conversion of the platform event."
            ));
            return Handled::No;
        }
        // A handler that let the gesture's start pass is offered each of its
        // moves first, until one takes it (a horizontal swipe over a list
        // that scrolls vertically): what it takes, it keeps.
        if phase == ScrollPhase::Changed && !self.scroll_offers.is_empty() {
            let event = ScrollDelta { dx, dy, precise, phase, local: (0.0, 0.0) };
            for path in self.scroll_offers.clone() {
                let Some(index) = self.index_of(&path) else { continue };
                let Some(handler) = self.nodes[index].pointer.scroll.clone() else { continue };
                let local = self.pointer_at(index, crate::Pointer::at(x, y)).local;
                self.run_handlers();
                let mut act = crate::store::Act { store: &mut self.store };
                if handler(&mut act, ScrollDelta { local, ..event }).yes() {
                    self.scroll_offers.clear();
                    self.scroll_latch = Some(path);
                    return Handled::Yes;
                }
            }
        }
        if matches!(phase, ScrollPhase::Began | ScrollPhase::Ended | ScrollPhase::Wheel | ScrollPhase::Momentum | ScrollPhase::MomentumEnded) {
            self.scroll_offers.clear();
        }
        // A gesture stays with the container it started on, even when the
        // content moving under the pointer brings another one there.
        let continuing = matches!(
            phase,
            ScrollPhase::Changed | ScrollPhase::Ended | ScrollPhase::Momentum | ScrollPhase::MomentumEnded
        );
        let latched = if continuing {
            self.scroll_latch.clone().filter(|p| self.scrolls.contains_key(p) || self.node(p).is_some_and(|n| n.pointer.scroll.is_some()))
        } else {
            None
        };
        let wanted = if dx.abs() > dy.abs() { Axis::X } else { Axis::Y };
        let any = dx == 0.0 && dy == 0.0;
        // Innermost first: an element that scrolls itself, or a container.
        let chain: Vec<usize> = match &latched {
            Some(path) => self.index_of(path).into_iter().collect(),
            None => self.chain_at(x, y),
        };
        let mut path = None;
        // A new gesture or a wheel tick that the innermost container cannot
        // follow (it is at that end, or has nothing to scroll) goes to the
        // next one out on the same axis that can; when none can (or the
        // gesture is latched to it), to the innermost, which bounces.
        let mut stuck = None;
        for (at, &index) in chain.iter().enumerate() {
            let node = &self.nodes[index];
            if let Some(handler) = node.pointer.scroll.clone() {
                let event = ScrollDelta { dx, dy, precise, phase, local: (0.0, 0.0) };
                let local = self.pointer_at(index, crate::Pointer::at(x, y)).local;
                self.run_handlers();
                let mut act = crate::store::Act { store: &mut self.store };
                if handler(&mut act, ScrollDelta { local, ..event }).yes() {
                    self.scroll_latch = match phase {
                        ScrollPhase::Wheel | ScrollPhase::MomentumEnded => None,
                        _ => self.nodes.get(index).map(|n| n.path.clone()),
                    };
                    return Handled::Yes;
                }
                if phase == ScrollPhase::Began {
                    self.scroll_offers.push(self.nodes[index].path.clone());
                }
                continue;
            }
            if node.scrolls_along().is_some_and(|axis| latched.is_some() || any || axis == wanted) {
                let delta = -if wanted == Axis::X { dx } else { dy };
                let moves = any || self.scrolls.get(&node.path).is_none_or(|s| s.can_move(delta));
                if moves {
                    path = Some(node.path.clone());
                    if phase == ScrollPhase::Began {
                        self.offer_start(&chain[at + 1..], x, y, ScrollDelta { dx, dy, precise, phase, local: (0.0, 0.0) });
                    }
                    break;
                }
                stuck.get_or_insert_with(|| node.path.clone());
            }
        }
        let Some(path) = path.or(stuck) else { return Handled::No };
        self.scroll_latch = match phase {
            ScrollPhase::Wheel | ScrollPhase::MomentumEnded => None,
            _ => Some(path.clone()),
        };
        let Some(scroller) = self.scrolls.get_mut(&path) else { return Handled::No };
        // Content moves by the delta; the offset moves the other way.
        let delta = -match scroller.axis {
            Axis::X => dx,
            Axis::Y => dy,
        };
        scroller.apply(delta, precise, phase);
        self.animating = true;
        Handled::Yes
    }

    /// A gesture's start that a container took: the scroll handlers
    /// around it hear it too (to arm, say, a swipe), and are offered its
    /// moves before the container.
    fn offer_start(&mut self, outer: &[usize], x: f32, y: f32, event: ScrollDelta) {
        for &index in outer {
            let Some(handler) = self.nodes[index].pointer.scroll.clone() else { continue };
            let local = self.pointer_at(index, crate::Pointer::at(x, y)).local;
            self.run_handlers();
            let mut act = crate::store::Act { store: &mut self.store };
            // The container has the start; the handler only hears it.
            let _ = handler(&mut act, ScrollDelta { local, ..event });
            self.scroll_offers.push(self.nodes[index].path.clone());
        }
    }

    /// A press inside a gliding container stops it where it is.
    pub(crate) fn stop_scrolls_at(&mut self, x: f32, y: f32) {
        let paths: Vec<String> = self
            .nodes
            .iter()
            .zip(&self.painted)
            .filter(|(node, painted)| node.scroll.is_some() && painted.contains(x, y))
            .map(|(node, _)| node.path.clone())
            .collect();
        for path in paths {
            if let Some(scroller) = self.scrolls.get_mut(&path)
                && scroller.target.is_some()
                && !scroller.out_of_bounds()
            {
                scroller.target = None;
                scroller.offset.velocity = 0.0;
            }
        }
    }

    /// While a drag is on: scroll the container under the pointer when the
    /// pointer is near its start or end. Returns whether it moved.
    pub(crate) fn autoscroll(&mut self, x: f32, y: f32, dt: f32) -> bool {
        use crate::drag::{AUTOSCROLL_SPEED, EDGE};
        let Some(index) = self.hit(x, y, |node, _| node.scroll.is_some()) else { return false };
        let (Some(axis), Some(painted)) = (self.nodes[index].scroll, self.painted.get(index)) else { return false };
        let i = if axis == Axis::X { 0 } else { 1 };
        let r = painted.rect;
        let [lx, ly] = painted.local(x, y);
        let p = if i == 0 { lx } else { ly };
        let (start, end) = (p - r[i], r[i] + r[i + 2] - p);
        let edge = EDGE.min(r[i + 2] / 3.0);
        let push = if start < edge {
            -(1.0 - start.max(0.0) / edge)
        } else if end < edge {
            1.0 - end.max(0.0) / edge
        } else {
            return false;
        };
        let path = self.nodes[index].path.clone();
        let Some(scroller) = self.scrolls.get_mut(&path) else { return false };
        let before = scroller.offset.value;
        let after = scroller.clamp(before + push * AUTOSCROLL_SPEED * dt);
        scroller.offset = Sprung::at(after);
        scroller.raw = after;
        scroller.target = None;
        (after - before).abs() > 1e-4
    }

    /// Scroll every container around `index` so that it is fully visible,
    /// innermost first, each by as little as it takes.
    pub(crate) fn scroll_into_view(&mut self, index: usize) {
        let mut rect = self.nodes[index].rect;
        let mut at = self.nodes[index].parent;
        while let Some(container) = at {
            let node = &self.nodes[container];
            if node.scroll.is_some() {
                if let Some(scroller) = self.scrolls.get_mut(&node.path) {
                    let (i, pad_start, pad_end) = match scroller.axis {
                        Axis::X => (0, node.padding[0], node.padding[2]),
                        Axis::Y => (1, node.padding[1], node.padding[3]),
                    };
                    let start = rect[i] - node.rect[i] - pad_start;
                    let end = rect[i] + rect[i + 2] - node.rect[i] + pad_end;
                    let current = scroller.target.unwrap_or(scroller.offset.value);
                    let view = scroller.viewport[i];
                    let wanted = if start < current {
                        start
                    } else if end > current + view {
                        end - view
                    } else {
                        current
                    };
                    let wanted = scroller.clamp(wanted);
                    if (wanted - scroller.offset.value).abs() > 0.05 {
                        scroller.touching = false;
                        scroller.momentum.asked();
                        scroller.target = Some(wanted);
                        self.animating = true;
                    }
                }
                rect = node.rect;
            }
            at = node.parent;
        }
    }
}

// The scrollbar under the pointer: shown while the pointer is over it,
// dragged by its thumb, paged by its track.
impl Ui {
    /// The innermost scroll area with something to scroll whose scrollbar
    /// strip (the edge it is drawn at) is under the point, and where along
    /// its track the point is.
    fn bar_at(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        if !(x.is_finite() && y.is_finite()) {
            return None;
        }
        self.chain_at(x, y).into_iter().find_map(|index| {
            let scroller = self.scrolls.get(&self.nodes[index].path).filter(|s| s.max() > 0.0)?;
            let painted = self.painted.get(index)?;
            let [lx, ly] = painted.local(x, y);
            let r = painted.rect;
            let strip = BAR_HIT_STRIP.max(BAR_WIDTH + 2.0 * BAR_INSET);
            match scroller.axis {
                Axis::Y if lx >= r[0] + r[2] - strip => Some((index, ly - r[1] - BAR_INSET)),
                Axis::X if ly >= r[1] + r[3] - strip => Some((index, lx - r[0] - BAR_INSET)),
                _ => None,
            }
        })
    }

    /// Keep the scrollbar under the pointer shown, and let the others fade.
    pub(crate) fn bar_hover(&mut self, x: f32, y: f32) {
        let over = self.bar_at(x, y).map(|(index, _)| self.nodes[index].path.clone());
        let dragging = self.bar_drag.as_ref().map(|(path, _)| path.clone());
        for (path, scroller) in self.scrolls.iter_mut() {
            let pinned = over.as_ref() == Some(path) || dragging.as_ref() == Some(path);
            if pinned && !scroller.pinned {
                scroller.rest = 0.0;
                scroller.rested_at = scroller.offset.value;
            } else if scroller.pinned && !pinned {
                // Fading from here on asks for frames.
                self.animating = true;
            }
            scroller.pinned = pinned;
        }
    }

    /// A primary press on a scrollbar: on the thumb it takes the thumb, on
    /// the track beside it the content moves a page toward the press.
    /// False when the press is on no scrollbar that shows.
    pub(crate) fn bar_press(&mut self, x: f32, y: f32) -> bool {
        let Some((index, along)) = self.bar_at(x, y) else { return false };
        let path = self.nodes[index].path.clone();
        let Some(scroller) = self.scrolls.get_mut(&path).filter(|s| s.bar_alpha() > 0.0) else { return false };
        let (start, length) = scroller.thumb();
        scroller.pinned = true;
        if along < start {
            self.a11y_scroll_by(index, -1.0, true);
        } else if along > start + length {
            self.a11y_scroll_by(index, 1.0, true);
        } else {
            self.bar_drag = Some((path, along - start));
        }
        true
    }

    /// Follow the pointer with the dragged thumb. False when none is held.
    pub(crate) fn bar_drag_to(&mut self, x: f32, y: f32) -> bool {
        let Some((path, grab)) = self.bar_drag.clone() else { return false };
        let Some(index) = self.index_of(&path) else {
            self.bar_drag = None;
            return false;
        };
        let (Some(painted), Some(scroller)) = (self.painted.get(index), self.scrolls.get_mut(&path)) else { return false };
        let [lx, ly] = painted.local(x, y);
        let r = painted.rect;
        let along = match scroller.axis {
            Axis::Y => ly - r[1] - BAR_INSET,
            Axis::X => lx - r[0] - BAR_INSET,
        };
        let (_, length) = scroller.thumb();
        let room = (scroller.span() - 2.0 * BAR_INSET - length).max(1e-3);
        let offset = ((along - grab) / room).clamp(0.0, 1.0) * scroller.max();
        scroller.offset = Sprung::at(offset);
        scroller.raw = offset;
        scroller.target = None;
        self.animating = true;
        true
    }
}

// Scrolling asked for by assistive technology (`a11y.rs`).
impl Ui {
    /// Glide the container at `index` to `offset` along its axis, clamped
    /// to its ends. False if it is not a scroll container or cannot move.
    pub(crate) fn a11y_scroll_to(&mut self, index: usize, offset: f32) -> bool {
        let Some(node) = self.nodes.get(index) else { return false };
        let Some(scroller) = self.scrolls.get_mut(&node.path) else { return false };
        let wanted = scroller.clamp(if offset.is_finite() { offset } else { 0.0 });
        if (wanted - scroller.target.unwrap_or(scroller.offset.value)).abs() <= 0.05 {
            return false;
        }
        scroller.touching = false;
        scroller.momentum.asked();
        scroller.target = Some(wanted);
        self.animating = true;
        true
    }

    /// Glide the container at `index` by `steps` lines (or viewports, with
    /// `page`); negative goes back toward the start.
    pub(crate) fn a11y_scroll_by(&mut self, index: usize, steps: f32, page: bool) -> bool {
        let Some(node) = self.nodes.get(index) else { return false };
        let Some(scroller) = self.scrolls.get(&node.path) else { return false };
        let axis = if scroller.axis == Axis::X { 0 } else { 1 };
        // A page keeps one line of what was on screen.
        let step = if page { (scroller.viewport[axis] - LINE).max(LINE) } else { LINE };
        let from = scroller.target.unwrap_or(scroller.offset.value);
        self.a11y_scroll_to(index, from + steps * step)
    }

    /// The scroll area of the page focus is in (`page_keys`), and whether
    /// focus is inside it. `None` for a page that fits.
    fn page_area(&self) -> Option<(usize, bool)> {
        let focused = self.focused_index()?;
        let mut at = Some(focused);
        let mut name = loop {
            let node = &self.nodes[at?];
            if let Some(name) = &node.page_keys {
                break name;
            }
            at = node.parent;
        };
        // A stand-in names the page, and the page its area.
        for _ in 0..2 {
            let index = self.nodes.iter().position(|node| node.path.rsplit('/').next() == Some(&**name))?;
            let node = &self.nodes[index];
            if let Some(scroller) = self.scrolls.get(&node.path) {
                return (scroller.axis == Axis::Y && scroller.max() > 0.0).then_some((index, focused >= index && focused < node.end));
            }
            name = node.page_keys.as_ref()?;
        }
        None
    }

    /// Page Up and Page Down glide a vertical scroll area a viewport less a
    /// line, Home and End to its ends: the innermost around what has focus
    /// that can still move that way, or with no scroll area around it, around
    /// what is under the pointer. In a page with its own area (`page_keys`)
    /// it is that one also for focus elsewhere in the page, and the Up and
    /// Down arrows move it a line.
    /// `None` for any other key, or with a modifier, or when none moved.
    pub(crate) fn page_key(&mut self, press: crate::input::KeyPress) -> Option<Handled> {
        use crate::input::{Key, Modifiers};
        let arrow = matches!(press.key, Key::Up | Key::Down);
        if press.modifiers != Modifiers::NONE || !(arrow || matches!(press.key, Key::PageUp | Key::PageDown | Key::Home | Key::End)) {
            return None;
        }
        let page = self.page_area();
        if arrow && page.is_none() {
            return None;
        }
        if let Some((area, false)) = page {
            return self.key_scroll(area, press.key).then_some(Handled::Yes);
        }
        let vertical = |ui: &Ui, i: usize| ui.scrolls.get(&ui.nodes[i].path).is_some_and(|s| s.axis == Axis::Y);
        let under_pointer = self.pointer.and_then(|(x, y)| self.hit(x, y, |_, _| true));
        for start in [self.focused_index(), under_pointer] {
            let mut at = start;
            let mut inside = false;
            while let Some(index) = at {
                if vertical(self, index) {
                    inside = true;
                    if self.key_scroll(index, press.key) {
                        return Some(Handled::Yes);
                    }
                }
                at = self.nodes[index].parent;
            }
            if inside {
                break;
            }
        }
        None
    }

    /// Move the scroll area at `index` as `key` asks; false if it cannot.
    fn key_scroll(&mut self, index: usize, key: crate::input::Key) -> bool {
        use crate::input::Key;
        match key {
            Key::PageUp => self.a11y_scroll_by(index, -1.0, true),
            Key::PageDown => self.a11y_scroll_by(index, 1.0, true),
            Key::Up => self.a11y_scroll_by(index, -1.0, false),
            Key::Down => self.a11y_scroll_by(index, 1.0, false),
            Key::Home => self.a11y_scroll_to(index, 0.0),
            _ => self.a11y_scroll_to(index, f32::MAX),
        }
    }

    /// The container's offset and how far it can go, along its axis.
    pub(crate) fn a11y_scroll_extent(&self, path: &str) -> Option<(Axis, f32, f32)> {
        self.scrolls.get(path).map(|s| (s.axis, s.offset.value, s.max()))
    }
}
