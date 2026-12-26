//! A scroll area under a finger, as `UIScrollView` has it: point for point
//! while held, `v(t) = v0·d^(1000t)` once thrown, a rubber band past the
//! ends and a critically damped way back that starts at the speed it
//! arrived with, or quicker for having been pulled there. Measured against
//! the real one in `tests/scroll_curve.rs`. Every step is the closed form, so any frame rate shows the
//! same motion.

use super::*;
use crate::gesture::{ScrollMotion, Snap};
use crate::motion::{self, RETURN, STOPPED};

/// Settling on a page or a snap point.
const SETTLE: Spring = Spring::new(0.4, 0.0);
/// A flick slower than this does not turn a page, points a second.
const PAGE_FLICK: f32 = 100.0;
/// The longest first step after a finger lets go.
const FIRST_STEP: f32 = 1.0 / 60.0;
/// What is let go past an end starts back at this many times the way it has
/// to go, points a second, on top of the finger's own speed. With [`RETURN`]
/// it fits every release of `UIScrollView`'s in `tests/curves` to a point.
const PULL_BACK: f32 = 10.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Going {
    #[default]
    Nowhere,
    Thrown { rate: f64 },
    /// To a snap point, or `back` to an end.
    Home { target: f32, spring: Spring, back: bool },
}

/// What a finger left a scroll area doing.
#[derive(Default)]
pub(crate) struct Momentum {
    going: Going,
    /// Position and speed, in more digits than the offset: a long glide is
    /// many small steps.
    x: f64,
    v: f64,
    /// The offset this last gave, to notice when something else moved it.
    gave: f32,
    /// How much of its first step the finger covered; `None` once under way.
    lead: Option<f32>,
    /// It has an area around it to pass its speed on to at its end.
    passes: bool,
    /// The speed it reached its end with, and the rest of that step.
    pub(crate) spill: Option<(f32, f32)>,
    source: ScrollMotion,
}

impl Momentum {
    /// A wheel or trackpad took over.
    pub(super) fn device(&mut self, phase: ScrollPhase) {
        self.going = Going::Nowhere;
        self.source = match phase {
            ScrollPhase::Momentum => ScrollMotion::Momentum,
            ScrollPhase::MomentumEnded => ScrollMotion::Still,
            _ => ScrollMotion::Finger,
        };
    }

    /// The app asked for a place.
    pub(super) fn asked(&mut self) {
        self.going = Going::Nowhere;
        self.source = ScrollMotion::Asked;
    }
}

impl Scroller {
    pub(crate) fn motion(&self) -> ScrollMotion {
        if self.touching {
            return ScrollMotion::Finger;
        }
        if self.target.is_some() {
            return self.momentum.source;
        }
        match self.momentum.going {
            Going::Home { back: true, .. } => ScrollMotion::Returning,
            Going::Thrown { .. } | Going::Home { .. } => ScrollMotion::Momentum,
            Going::Nowhere if self.out_of_bounds() => ScrollMotion::Returning,
            Going::Nowhere if self.momentum.source == ScrollMotion::Momentum => ScrollMotion::Momentum,
            Going::Nowhere => ScrollMotion::Still,
        }
    }

    /// A finger came down on it: it stays where it is. Returns how fast it
    /// was going (of its offset, points a second).
    pub(crate) fn catch(&mut self) -> f32 {
        let gliding = self.target.is_some() || self.out_of_bounds();
        let speed = if self.momentum.going != Going::Nowhere {
            self.momentum.v as f32
        } else if gliding {
            self.offset.velocity
        } else {
            0.0
        };
        self.momentum.going = Going::Nowhere;
        self.momentum.source = ScrollMotion::Finger;
        self.target = None;
        self.bounced = false;
        self.touching = true;
        self.raw = self.unrubber(self.offset.value);
        self.offset = Sprung::at(self.offset.value);
        speed
    }

    /// How far the offset can go toward `delta` before its end; what is
    /// past the other end counts, since that way is back.
    pub(crate) fn room(&self, delta: f32) -> f32 {
        if delta < 0.0 { delta.max(-self.raw.max(0.0)) } else { delta.min((self.max() - self.raw).max(0.0)) }
    }

    /// How much of `delta` undoes a pull past an end.
    pub(crate) fn unwinds(&self, delta: f32) -> f32 {
        if delta > 0.0 && self.raw < 0.0 {
            delta.min(-self.raw)
        } else if delta < 0.0 && self.raw > self.max() {
            delta.max(self.max() - self.raw)
        } else {
            0.0
        }
    }

    /// The finger moves the offset by `delta`, against the rubber band past
    /// an end.
    pub(crate) fn pull(&mut self, delta: f32) {
        self.raw += delta;
        self.offset = Sprung::at(self.rubber(self.raw));
    }

    /// The finger let go of the offset at `velocity`.
    pub(crate) fn release(&mut self, velocity: f32, settle: Settle) {
        self.touching = false;
        self.momentum.spill = None;
        let past = self.raw - self.clamp(self.raw);
        // Past an end the content moves slower than the finger.
        let shown = if past == 0.0 { velocity } else { velocity * motion::rubber_band_slope(past, self.span()) };
        let at = self.offset.value;
        let max = self.max();
        self.momentum.x = at as f64;
        self.momentum.v = shown as f64;
        self.momentum.gave = at;
        self.momentum.lead = Some(settle.lead);
        self.momentum.passes = settle.passes;
        self.momentum.source = ScrollMotion::Still;
        let lands = at + motion::project_at(shown, settle.rate);
        let inward = (past < 0.0 && lands > 0.0) || (past > 0.0 && lands < max);
        self.momentum.going = if past != 0.0 && !inward {
            let home = self.clamp(at);
            self.momentum.v = (velocity - PULL_BACK * (at - home)) as f64;
            Going::Home { target: home, spring: RETURN, back: true }
        } else if let Some(target) = settle.snap.and_then(|snap| self.snap_to(&snap, at, shown, lands)) {
            let ahead = target - at;
            // What the throw nearly reaches it glides to without running
            // past; what lies behind it is sprung to.
            let spring = if ahead * shown > 0.0 { SETTLE.no_overshoot(ahead, shown) } else { SETTLE };
            Going::Home { target, spring, back: false }
        } else if shown.abs() < STOPPED as f32 {
            self.momentum.v = 0.0;
            Going::Nowhere
        } else {
            Going::Thrown { rate: settle.rate }
        };
    }

    /// Where it comes to rest, thrown from `at` at `v` toward `lands`.
    fn snap_to(&self, snap: &SnapAt, at: f32, v: f32, lands: f32) -> Option<f32> {
        let max = self.max();
        let target = match snap {
            SnapAt::Page => {
                let page = self.span();
                let on = at / page;
                let to = if v > PAGE_FLICK {
                    on.floor() + 1.0
                } else if v < -PAGE_FLICK {
                    on.ceil() - 1.0
                } else {
                    on.round()
                };
                to * page
            }
            SnapAt::Every(step) => (lands / step).round() * step,
            SnapAt::At(places) => places.iter().copied().min_by(|a, b| (a - lands).abs().total_cmp(&(b - lands).abs()))?,
        };
        Some(target.clamp(0.0, max))
    }

    /// One frame of what a finger left it doing. `None` when that is
    /// nothing, else whether it still moves.
    pub(super) fn glide(&mut self, dt: f32) -> Option<bool> {
        if self.momentum.going == Going::Nowhere {
            return None;
        }
        if self.target.is_some() {
            self.momentum.going = Going::Nowhere;
            return None;
        }
        let dt = match self.momentum.lead.take() {
            Some(lead) => (dt.min(FIRST_STEP) - lead).max(0.0),
            None => dt,
        };
        if self.offset.value != self.momentum.gave {
            // A list moved it to keep its rows in place: go on from there.
            self.momentum.x = self.offset.value as f64;
        }
        let moving = match self.momentum.going {
            Going::Nowhere => false,
            Going::Thrown { rate } => self.thrown(rate, dt as f64),
            Going::Home { target, spring, back } => self.homeward(target, spring, back, dt),
        };
        if !moving {
            self.momentum.going = Going::Nowhere;
            self.momentum.v = 0.0;
        }
        self.offset = Sprung { value: self.momentum.x as f32, velocity: self.momentum.v as f32 };
        self.momentum.gave = self.offset.value;
        Some(moving || self.momentum.spill.is_some())
    }

    fn thrown(&mut self, rate: f64, dt: f64) -> bool {
        let max = self.max() as f64;
        let Momentum { x, v, .. } = self.momentum;
        let (dx, left) = motion::decelerate(v, rate, dt);
        let end = if v > 0.0 { max } else { 0.0 };
        if (v > 0.0 && x + dx > end) || (v < 0.0 && x + dx < end) {
            // It reaches its end within this step: go there at the speed it
            // has then, and spend what is left of the step on the way back.
            let k = 1000.0 * rate.ln();
            let share = (1.0 + (end - x) * k / v).clamp(1e-9, 1.0);
            let spent = (share.ln() / k).clamp(0.0, dt);
            let rest = (dt - spent) as f32;
            let inside = if v > 0.0 { x <= end } else { x >= end };
            if inside {
                self.momentum.x = end;
            }
            self.momentum.v = v * share;
            if self.momentum.passes {
                self.momentum.spill = Some((self.momentum.v as f32, rest));
                return false;
            }
            self.momentum.going = Going::Home { target: end as f32, spring: RETURN, back: true };
            return self.homeward(end as f32, RETURN, true, rest);
        }
        self.momentum.x = x + dx;
        self.momentum.v = left;
        if left.abs() >= STOPPED {
            return true;
        }
        if self.momentum.x < 0.0 || self.momentum.x > max {
            let home = self.momentum.x.clamp(0.0, max) as f32;
            self.momentum.going = Going::Home { target: home, spring: RETURN, back: true };
            return true;
        }
        false
    }

    fn homeward(&mut self, target: f32, spring: Spring, back: bool, dt: f32) -> bool {
        let max = self.max();
        // The content may have grown or shrunk on the way.
        let target = if back { if target <= 0.0 { 0.0 } else { max } } else { target.clamp(0.0, max) };
        self.momentum.going = Going::Home { target, spring, back };
        let mut at = Sprung { value: self.momentum.x as f32, velocity: self.momentum.v as f32 };
        let moving = at.step(target, spring, dt, 0.1);
        self.momentum.x = at.value as f64;
        self.momentum.v = at.velocity as f64;
        moving
    }

    /// Thrown on at `velocity` by an area inside it that came to its end,
    /// `dt` of the frame still to go.
    fn takes_on(&mut self, velocity: f32, dt: f32, settle: Settle) {
        self.catch();
        self.release(velocity, settle);
        self.momentum.lead = None;
        self.glide(dt);
    }
}

/// What a scroll area is told when a finger lets go of it.
#[derive(Clone)]
pub(crate) struct Settle {
    pub(crate) rate: f64,
    pub(crate) snap: Option<SnapAt>,
    /// Seconds of the coming frame the finger's last movement covers.
    pub(crate) lead: f32,
    pub(crate) passes: bool,
}

/// A [`Snap`] with its children's places looked up.
#[derive(Clone, Debug)]
pub(crate) enum SnapAt {
    Page,
    Every(f32),
    At(Vec<f32>),
}

impl Ui {
    /// How the area at `path` settles, from what its element says.
    pub(crate) fn settle_for(&self, path: &str, lead: f32) -> Settle {
        let mut settle = Settle { rate: motion::DECELERATE, snap: None, lead, passes: false };
        let Some(index) = self.index_of(path) else { return settle };
        let node = &self.nodes[index];
        let Some(bound) = &node.bound else { return settle };
        if bound.fast || matches!(bound.snap, Some(Snap::Page)) {
            settle.rate = motion::DECELERATE_FAST;
        }
        settle.snap = match &bound.snap {
            None => None,
            Some(Snap::Page) => Some(SnapAt::Page),
            Some(Snap::Every(step)) => (step.is_finite() && *step > 0.0).then_some(SnapAt::Every(*step)),
            Some(Snap::At(places)) => (!places.is_empty()).then(|| SnapAt::At(places.clone())),
            Some(Snap::Children) => {
                let axis = if node.scroll == Some(Axis::X) { 0 } else { 1 };
                let children = (index + 1..node.end).filter(|&i| self.nodes[i].parent == Some(index));
                let places: Vec<f32> = children.map(|i| self.nodes[i].rect[axis] - node.rect[axis] - node.padding[axis]).collect();
                (!places.is_empty()).then_some(SnapAt::At(places))
            }
        };
        settle
    }

    /// An area thrown past its end passes what speed it has left to the
    /// one around it that can still go that way.
    pub(super) fn pass_throws_on(&mut self) {
        let spilt: Vec<(String, f32, f32)> =
            self.scrolls.iter_mut().filter_map(|(path, s)| s.momentum.spill.take().map(|(v, rest)| (path.clone(), v, rest))).collect();
        for (path, velocity, rest) in spilt {
            let Some(axis) = self.scrolls.get(&path).map(|s| s.axis) else { continue };
            let mut at = self.index_of(&path);
            let mut heir = None;
            while let Some(parent) = at.and_then(|i| self.nodes[i].parent) {
                at = Some(parent);
                let around = &self.nodes[parent].path;
                if self.scrolls.get(around).is_some_and(|s| s.axis == axis && !s.touching && s.can_move(velocity)) {
                    heir = Some(around.clone());
                    break;
                }
            }
            let to = heir.unwrap_or(path);
            let settle = Settle { passes: false, ..self.settle_for(&to, 0.0) };
            if let Some(scroller) = self.scrolls.get_mut(&to) {
                scroller.takes_on(velocity, rest, settle);
            }
        }
    }

    /// What moves the scroll area with this label or key path now.
    pub fn scroll_motion(&self, target: &str) -> ScrollMotion {
        self.store.scroll_area(target).and_then(|area| self.scrolls.get(&area.path)).map_or(ScrollMotion::Still, Scroller::motion)
    }

    /// Take the page back to its top: what a tap on the status bar does.
    /// The vertical scroll area that shows the most of itself goes, in the
    /// topmost layer that has one; [`El::scrolls_to_top`](crate::El::scrolls_to_top)
    /// leaves one out. False when there is none, or it is there already.
    pub fn scroll_to_top(&mut self) -> bool {
        self.top_area().is_some_and(|index| self.a11y_scroll_to(index, 0.0))
    }

    /// Whether [`Ui::scroll_to_top`] would move anything: for a host that
    /// has to say beforehand whether a tap on the status bar is its own.
    pub fn can_scroll_to_top(&self) -> bool {
        self.top_area().is_some_and(|index| self.scrolls.get(&self.nodes[index].path).is_some_and(|s| s.offset.value > 0.5))
    }

    fn top_area(&self) -> Option<usize> {
        if self.painted.len() != self.nodes.len() {
            return None;
        }
        let floor = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        let shows = |index: usize| {
            let painted = &self.painted[index];
            let [x, y, w, h] = painted.on_screen();
            let [cx, cy, cw, ch] = painted.clip.map_or([0.0, 0.0, f32::MAX, f32::MAX], |clip| clip.rect);
            ((x + w).min(cx + cw) - x.max(cx)).max(0.0) * ((y + h).min(cy + ch) - y.max(cy)).max(0.0)
        };
        let best = (floor..self.nodes.len())
            .filter(|&i| {
                let node = &self.nodes[i];
                node.scroll == Some(Axis::Y)
                    && !node.bound.as_ref().is_some_and(|b| b.keeps_place)
                    && !self.painted[i].unreachable
                    && self.scrolls.get(&node.path).is_some_and(|s| s.max() > 0.0)
            })
            .map(|i| (i, shows(i)))
            .filter(|(_, area)| *area > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        best.map(|(index, _)| index)
    }
}
