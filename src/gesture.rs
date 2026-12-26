//! Gestures: what an element does with fingers besides being tapped.
//!
//! Every gesture on the way from the finger to the root is a candidate,
//! together with the scroll areas there and the tap itself, and they are
//! told of the finger from its first moment. The first that is sure wins,
//! and the others hear nothing more:
//!
//! - a pan or a scroll area is sure once the finger has gone [`SLOP`]
//!   points mostly along its axis, a long press once it has rested, a
//!   pinch once two fingers part, an edge pan once the finger comes in;
//! - of two that are sure at once, the higher [`Gesture::priority`] wins,
//!   then the inner one;
//! - a tap waits for all of them and loses only to one that won, so a
//!   finger that trembles on a button next to a pan still taps it.
//!
//! [`Gesture::together`] lets one run beside the others (a pan with a
//! pinch), and [`Gesture::over_scroll`] shares one pull between a pan and
//! the list inside it.
//!
//! ```
//! # use secant::prelude::*;
//! fn card(cx: &mut Cx) -> El {
//!     let x = cx.live("x", 0.0);
//!     el().size(300.0, 200.0).fill(Tok::Raised).bind(Prop::X, x).gesture(Gesture::pan(
//!         PanAxis::Horizontal,
//!         move |act, pan| match pan.phase {
//!             GesturePhase::Began | GesturePhase::Changed => x.set(act, pan.translation.0),
//!             GesturePhase::Ended | GesturePhase::Cancelled => x.spring_to(act, 0.0, pan.velocity.0),
//!         },
//!     ))
//! }
//! ```

use std::rc::Rc;

use crate::live::Live;
use crate::motion;
use crate::pointer::{Pointer, PointerHandler};
use crate::scroll::ScrollEdge;
use crate::store::Act;

/// How far a finger goes before it is a pan and no longer a tap, points:
/// `UIPanGestureRecognizer`'s. What it went to get there is not made up
/// for, so nothing jumps.
pub const SLOP: f32 = 10.0;
/// How far it goes when it goes clearly one way, twice as far as across it,
/// as a share of the slop.
pub(crate) const CLEARLY: f32 = 0.6;
/// How long a finger rests for a long press, seconds, as on iOS.
pub const LONG_PRESS: f64 = 0.5;
/// How soon the second tap of a double tap must come, seconds. The cost of
/// a double tap: a tap on the same element waits this long.
pub const DOUBLE_TAP: f64 = 0.3;
/// How close to the screen's edge an edge pan begins, points.
pub const EDGE: f32 = 16.0;

/// How far ahead a drag looks to decide where it settles, seconds of the
/// speed it is let go with: what UIKit's back swipe does.
const AHEAD: f32 = 0.35;
/// From this speed on, points a second, the way the finger goes counts for
/// more than where it is: moving back means no.
const MEANT: f32 = 150.0;

/// Where a gesture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GesturePhase {
    /// It won.
    Began,
    Changed,
    /// The fingers let go: `velocity` says how fast.
    Ended,
    /// Taken away by the system: undo, do not complete.
    Cancelled,
}

/// Which way a pan goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanAxis {
    Horizontal,
    Vertical,
    /// Any way: a photo, a map.
    Both,
}

/// An edge of the surface, for [`Gesture::edge_pan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEdge {
    Left,
    Right,
    Top,
    Bottom,
}

/// A pan, an edge pan or a long press, as its handler hears it. Surface
/// points and seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pan {
    pub phase: GesturePhase,
    /// How far the fingers have taken it since it began. Along one axis for
    /// a pan with one; the slop is not in it.
    pub translation: (f32, f32),
    /// How fast the fingers go now, along the same axes. Zero after a rest.
    pub velocity: (f32, f32),
    /// Where the finger is (between them, with more than one).
    pub location: (f32, f32),
    /// Where it came down.
    pub start: (f32, f32),
    /// `location` inside the element, from its top-left.
    pub local: (f32, f32),
    /// Where the finger is expected to be by the time this frame shows, on
    /// the host's word; `location` when it does not say. For something drawn
    /// right under the finger (ink), never to decide by: it can be wrong.
    pub predicted: (f32, f32),
}

/// Two fingers parting or closing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    pub phase: GesturePhase,
    /// How far apart they are, over how far they were when it began.
    pub scale: f32,
    /// How fast `scale` changes, per second.
    pub velocity: f32,
    /// The point between them, and that point inside the element.
    pub center: (f32, f32),
    pub local: (f32, f32),
}

pub(crate) type PanHandler = Rc<dyn Fn(&mut Act, &Pan)>;
type Displaced = Rc<dyn Fn(&Act) -> f32>;

#[derive(Clone)]
pub(crate) enum Kind {
    Pan(PanAxis, Does),
    Edge(ScreenEdge, Does),
    LongPress(f64, PanHandler),
    Pinch(Rc<dyn Fn(&mut Act, &Pinch)>),
    DoubleTap(PointerHandler),
}

/// What a pan does.
#[derive(Clone)]
pub(crate) enum Does {
    Handler(PanHandler),
    Drags(Rc<Track>),
}

/// A live value held by a finger ([`Gesture::drag`]).
#[derive(Clone)]
pub(crate) struct Track {
    pub(crate) live: Live,
    /// How much the value changes for each point the finger goes.
    pub(crate) unit: f32,
    range: Option<[f32; 2]>,
    /// Places to settle, and whether a throw may reach them.
    snaps: Vec<(f32, bool)>,
    on_snap: Option<Rc<dyn Fn(&mut Act, f32)>>,
    on_rest: Option<Rc<dyn Fn(&mut Act, f32)>>,
    group: Option<Rc<str>>,
    firm: bool,
}

/// One gesture, given to an element with [`El::gesture`](crate::El::gesture).
#[derive(Clone)]
pub struct Gesture {
    pub(crate) kind: Kind,
    pub(crate) slop: f32,
    pub(crate) priority: i32,
    pub(crate) together: bool,
    pub(crate) allowed: Option<Rc<dyn Fn(&Act, &Pan) -> bool>>,
    pub(crate) over_scroll: Option<(ScrollEdge, Option<Displaced>)>,
}

impl Gesture {
    fn new(kind: Kind) -> Gesture {
        Gesture { kind, slop: SLOP, priority: 0, together: false, allowed: None, over_scroll: None }
    }

    /// The finger moves along `axis`. The handler hears it while it lasts.
    pub fn pan(axis: PanAxis, handler: impl Fn(&mut Act, &Pan) + 'static) -> Gesture {
        Gesture::new(Kind::Pan(axis, Does::Handler(Rc::new(handler))))
    }

    /// The finger holds `live` and moves it point for point, from where it
    /// is, also when it is on its way somewhere. Let go, it settles at the
    /// [`snap`](Gesture::snap) nearest to where it would be a third of a
    /// second later, and starts at the speed the finger had. A quick finger
    /// is never sent back against its way. A sheet, a drawer, a swiped row, a card.
    pub fn drag(live: Live, axis: PanAxis) -> Gesture {
        Gesture::new(Kind::Pan(axis, Does::Drags(Rc::new(Track::new(live)))))
    }

    /// A pan that starts within [`EDGE`] points of an edge of the surface
    /// and comes in from it: going back. It wins over the pans and scroll
    /// areas under it, and leaves every other touch there alone.
    pub fn edge_pan(edge: ScreenEdge, handler: impl Fn(&mut Act, &Pan) + 'static) -> Gesture {
        Gesture::new(Kind::Edge(edge, Does::Handler(Rc::new(handler)))).priority(100)
    }

    /// [`drag`](Gesture::drag) from an edge of the surface.
    pub fn edge_drag(edge: ScreenEdge, live: Live) -> Gesture {
        Gesture::new(Kind::Edge(edge, Does::Drags(Rc::new(Track::new(live))))).priority(100)
    }

    /// The finger rests for [`LONG_PRESS`]: `Began` then, without waiting
    /// for it to lift, `Changed` as it moves on, `Ended` when it lifts.
    pub fn long_press(handler: impl Fn(&mut Act, &Pan) + 'static) -> Gesture {
        Gesture::new(Kind::LongPress(LONG_PRESS, Rc::new(handler)))
    }

    /// Two fingers part or close.
    pub fn pinch(handler: impl Fn(&mut Act, &Pinch) + 'static) -> Gesture {
        Gesture::new(Kind::Pinch(Rc::new(handler)))
    }

    /// Two taps in quick succession. Taps on the element then wait
    /// [`DOUBLE_TAP`] to see whether another comes.
    pub fn double_tap(handler: impl Fn(&mut Act, Pointer) + 'static) -> Gesture {
        Gesture::new(Kind::DoubleTap(Rc::new(handler)))
    }

    /// How long a long press takes, seconds.
    pub fn after(mut self, seconds: f64) -> Gesture {
        if let Kind::LongPress(delay, _) = &mut self.kind
            && seconds.is_finite()
        {
            *delay = seconds.max(0.0);
        }
        self
    }

    /// How far the finger goes before this is sure, instead of [`SLOP`].
    pub fn slop(mut self, points: f32) -> Gesture {
        self.slop = if points.is_finite() { points.max(0.0) } else { SLOP };
        self
    }

    /// Win over what has a lower priority when both are sure at once. 0
    /// unless said, and scroll areas have 0.
    pub fn priority(mut self, priority: i32) -> Gesture {
        self.priority = priority;
        self
    }

    /// Run beside whatever else is running instead of against it.
    pub fn together(mut self) -> Gesture {
        self.together = true;
        self
    }

    /// Begin only when `allowed` says so, asked once the finger has shown
    /// its direction (`translation` says which): no going back on the first
    /// page. A refused gesture leaves the finger to the others.
    pub fn when(mut self, allowed: impl Fn(&Act, &Pan) -> bool + 'static) -> Gesture {
        self.allowed = Some(Rc::new(allowed));
        self
    }

    /// Share one pull with the list inside this element, back and forth
    /// under one finger. Pulling the list past its `edge` moves this
    /// instead; going back, this comes home first, and then the list
    /// scrolls on. The sheet over a list is `.over_scroll(ScrollEdge::Before)`.
    /// For a [`drag`](Gesture::drag): home is the end of its range (or
    /// its snaps) the pull starts from.
    pub fn over_scroll(mut self, edge: ScrollEdge) -> Gesture {
        self.over_scroll = Some((edge, None));
        self
    }

    /// [`over_scroll`](Gesture::over_scroll) for a pan with its own handler:
    /// `displaced` says how many points it is away from home, positive when
    /// the finger took it down or right.
    pub fn over_scroll_with(mut self, edge: ScrollEdge, displaced: impl Fn(&Act) -> f32 + 'static) -> Gesture {
        self.over_scroll = Some((edge, Some(Rc::new(displaced))));
        self
    }

    fn track(mut self, change: impl FnOnce(&mut Track)) -> Gesture {
        if let Kind::Pan(_, Does::Drags(track)) | Kind::Edge(_, Does::Drags(track)) = &mut self.kind {
            change(Rc::make_mut(track));
        }
        self
    }

    /// For a [`drag`](Gesture::drag): the places it settles at. It can be
    /// pulled past the outermost ones only against a rubber band.
    pub fn snap(self, places: impl IntoIterator<Item = f32>) -> Gesture {
        self.track(|track| track.snaps.extend(places.into_iter().filter(|p| p.is_finite()).map(|p| (p, true))))
    }

    /// For a [`drag`](Gesture::drag): a place it settles at only when it was
    /// dragged nearest to it, never thrown there: deleting by a full swipe.
    pub fn snap_dragged(self, place: f32) -> Gesture {
        self.track(|track| track.snaps.extend(place.is_finite().then_some((place, false))))
    }

    /// For a [`drag`](Gesture::drag): how far it goes freely, when its snaps
    /// do not say. Without snaps it glides when thrown and stops in here.
    pub fn range(self, from: f32, to: f32) -> Gesture {
        self.track(|track| track.range = Some([from.min(to), from.max(to)]))
    }

    /// For a [`drag`](Gesture::drag): the value goes from 0 to 1 over this
    /// many points of finger, for one that says how far along something is
    /// (a transition). Negative goes up as the finger goes up or left.
    pub fn over(self, points: f32) -> Gesture {
        self.track(|track| track.unit = if points.is_finite() && points.abs() > 1e-3 { 1.0 / points } else { 1.0 })
    }

    /// For a [`drag`](Gesture::drag): however hard it is thrown it stops at
    /// its place and never passes it, for something whose far side must not
    /// show (a sheet at the top of the screen).
    pub fn firm(self) -> Gesture {
        self.track(|track| track.firm = true)
    }

    /// For a [`drag`](Gesture::drag): the finger let go and it is going to
    /// the place given: the moment to decide, and to tap a haptic.
    pub fn on_snap(self, handler: impl Fn(&mut Act, f32) + 'static) -> Gesture {
        self.track(|track| track.on_snap = Some(Rc::new(handler)))
    }

    /// For a [`drag`](Gesture::drag): it arrived at the place given and
    /// nothing caught it on the way: the moment to take away what is gone.
    pub fn on_rest(self, handler: impl Fn(&mut Act, f32) + 'static) -> Gesture {
        self.track(|track| track.on_rest = Some(Rc::new(handler)))
    }

    /// For a [`drag`](Gesture::drag) that rests at 0: only one of the group
    /// is away from 0 at a time. Another one's swipe, or a touch anywhere
    /// else, sends it home. The rows of a list.
    pub fn group(self, name: &str) -> Gesture {
        self.track(|track| track.group = Some(name.into()))
    }

    pub(crate) fn does(&self) -> Option<&Does> {
        match &self.kind {
            Kind::Pan(_, does) | Kind::Edge(_, does) => Some(does),
            _ => None,
        }
    }

    pub(crate) fn dragging(&self) -> Option<&Rc<Track>> {
        match self.does() {
            Some(Does::Drags(track)) => Some(track),
            _ => None,
        }
    }

    pub(crate) fn axis(&self) -> PanAxis {
        match self.kind {
            Kind::Pan(axis, _) => axis,
            Kind::Edge(ScreenEdge::Left | ScreenEdge::Right, _) => PanAxis::Horizontal,
            Kind::Edge(..) => PanAxis::Vertical,
            _ => PanAxis::Both,
        }
    }

    /// How far from home it is, for sharing a pull with a list.
    pub(crate) fn displaced(&self, act: &Act) -> f32 {
        match (&self.over_scroll, self.dragging()) {
            (Some((_, Some(displaced))), _) => displaced(act),
            (Some((edge, None)), Some(track)) => {
                let [lo, hi] = track.span().unwrap_or([0.0; 2]);
                // The end the pull starts from: the low one when pulling
                // past the start raises the value.
                let home = if (*edge == ScrollEdge::Before) == (track.unit > 0.0) { lo } else { hi };
                (track.live.get(act) - home) / track.unit
            }
            _ => 0.0,
        }
    }
}

impl Track {
    fn new(live: Live) -> Track {
        Track { live, unit: 1.0, range: None, snaps: Vec::new(), on_snap: None, on_rest: None, group: None, firm: false }
    }

    /// How far it goes without resistance.
    pub(crate) fn span(&self) -> Option<[f32; 2]> {
        self.range.or_else(|| {
            let at = self.snaps.iter().map(|snap| snap.0);
            Some([at.clone().min_by(f32::total_cmp)?, at.max_by(f32::total_cmp)?])
        })
    }

    /// Take hold: what the finger's movement is added to, before resistance.
    pub(crate) fn hold(&self, act: &mut Act, size: f32, path: &str) -> f32 {
        if let Some(group) = &self.group {
            if let Some((other, _)) = act.store.lives.open.get(group).filter(|(other, _)| other.id != self.live.id).cloned() {
                other.animate_to(act, 0.0);
            }
            act.store.lives.open.insert(group.clone(), (self.live, path.to_string()));
        }
        let at = self.live.get(act);
        self.live.set(act, at);
        let Some([lo, hi]) = self.span() else { return at };
        let end = at.clamp(lo, hi);
        end + motion::rubber_band_pull(at - end, size * self.unit.abs())
    }

    /// The finger has pulled it to `pulled`.
    pub(crate) fn pull(&self, act: &mut Act, pulled: f32, size: f32) {
        let at = match self.span() {
            Some([lo, hi]) => {
                let end = pulled.clamp(lo, hi);
                end + motion::rubber_band(pulled - end, size * self.unit.abs())
            }
            None => pulled,
        };
        self.live.set(act, at);
    }

    /// Let go at the finger's `velocity` (points a second).
    pub(crate) fn release(&self, act: &mut Act, pulled: f32, velocity: f32, size: f32) {
        let mut velocity = velocity * self.unit;
        if let Some([lo, hi]) = self.span() {
            let past = pulled - pulled.clamp(lo, hi);
            if past != 0.0 {
                // What shows moves slower than the finger out there.
                velocity *= motion::rubber_band_slope(past, size * self.unit.abs());
            }
        }
        let at = self.live.get(act);
        if self.snaps.is_empty() {
            let [lo, hi] = self.range.unwrap_or([f32::NEG_INFINITY, f32::INFINITY]);
            self.live.throw(act, velocity, [lo, hi]);
            return;
        }
        let meant = (velocity / self.unit).abs() > MEANT;
        let ahead = |place: f32| (place - at) * velocity >= 0.0;
        let near = |to: f32, thrown: bool| {
            let reachable = self.snaps.iter().filter(|snap| snap.1 || !thrown).map(|snap| snap.0);
            let onward = reachable.clone().filter(|place| ahead(*place)).count() > 0;
            let reachable = reachable.filter(|place| !meant || !onward || ahead(*place));
            reachable.min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs()))
        };
        let thrown = at + velocity * AHEAD;
        // A place only a drag reaches counts when it is nearest to where
        // the finger left it, and the throw does not take it away again.
        // Nearest of all of them, also those behind: just past a button on
        // the way out, only the far place is ahead, and that is no wish for it.
        let left = self.snaps.iter().min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs()));
        let dragged = left.filter(|snap| !snap.1).map(|snap| snap.0).filter(|place| near(thrown, false) == Some(*place));
        let Some(place) = dragged.or_else(|| near(thrown, true)) else { return };
        let mut live = self.live;
        if live.spring.is_none() {
            live.spring = Some(if meant { motion::THROW } else { motion::SETTLE });
        }
        if self.firm {
            live.spring = live.spring.map(|spring| spring.no_overshoot(place - at, velocity));
        }
        Track { live, ..self.clone() }.settle(act, place, velocity);
        if let Some(on_snap) = &self.on_snap {
            on_snap(act, place);
        }
    }

    /// Go on to `place` from where it is.
    pub(crate) fn settle(&self, act: &mut Act, place: f32, velocity: f32) {
        self.live.spring_to(act, place, velocity);
        if let Some(on_rest) = self.on_rest.clone() {
            self.live.then(act, move |act| on_rest(act, place));
        }
        if place == 0.0
            && let Some(group) = &self.group
            && act.store.lives.open.get(group).is_some_and(|(open, _)| open.id == self.live.id)
        {
            act.store.lives.open.remove(group);
        }
    }

    /// Back to the place nearest to where the finger found it.
    pub(crate) fn undo(&self, act: &mut Act, found: f32) {
        let place = self.snaps.iter().map(|s| s.0).min_by(|a, b| (a - found).abs().total_cmp(&(b - found).abs()));
        self.settle(act, place.unwrap_or(found), 0.0);
    }
}

/// Where a scroll area may come to rest ([`El::scroll_snap`](crate::El::scroll_snap)).
#[derive(Clone, Debug, PartialEq)]
pub enum Snap {
    /// A viewport at a time, and one flick turns one page.
    Page,
    /// Every so many points. A throw goes as far as it would and stops at
    /// the nearest.
    Every(f32),
    /// At these offsets.
    At(Vec<f32>),
    /// With one of its children at its start.
    Children,
}

/// How a scroll area came to be moving ([`Ui::scroll_motion`](crate::Ui::scroll_motion)):
/// a toolbar hides for a finger or its momentum, and not because the app
/// scrolled to something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollMotion {
    #[default]
    Still,
    /// Fingers are on it, or a wheel or trackpad moves it now.
    Finger,
    /// It goes on from a throw.
    Momentum,
    /// It comes back from past an end.
    Returning,
    /// The app or the keyboard took it somewhere.
    Asked,
}

/// Where a finger has been, for how fast it goes. Times are the samples'
/// own, so coalesced samples count for what they are and a late delivery
/// changes nothing.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tracker {
    samples: [(f64, f32, f32); Tracker::KEEP],
    len: usize,
}

impl Tracker {
    const KEEP: usize = 24;
    /// The speeds over the last three spans of this many seconds count, and
    /// for how much each, the last one first: what `UIScrollView` throws its
    /// content with (`tests/scroll_curve.rs`). The end of a flick, where the
    /// finger already leaves the glass, says little.
    /// Measured at 60 Hz: whether a 120 Hz iPhone takes spans half as long is
    /// not known.
    const SPAN: f64 = 1.0 / 60.0;
    const SAY: [f64; 3] = [0.05, 0.35, 0.6];
    /// A finger that rests this long, and this much longer, keeps all and
    /// none of its speed. Lifting takes some milliseconds in one place.
    const REST: (f64, f64) = (0.03, 0.08);

    /// The finger was at (x, y) at `time`. Samples from before the last one
    /// are too late to matter.
    pub(crate) fn add(&mut self, time: f64, x: f32, y: f32) {
        if let Some(last) = self.len.checked_sub(1).map(|i| &mut self.samples[i]) {
            if time < last.0 {
                return;
            }
            if time - last.0 < 1e-4 {
                (last.1, last.2) = (x, y);
                return;
            }
        }
        if self.len == Self::KEEP {
            self.samples.copy_within(1.., 0);
            self.len -= 1;
        }
        self.samples[self.len] = (time, x, y);
        self.len += 1;
    }

    /// Points a second at the last movement, for a finger that lifts (or is
    /// asked about) at `now`.
    pub(crate) fn velocity(&self, now: f64) -> (f32, f32) {
        let samples = &self.samples[..self.len];
        // Samples in one place at the end are the finger resting.
        let Some(last) = samples.last() else { return (0.0, 0.0) };
        let moved = samples.iter().rposition(|s| (s.1, s.2) != (last.1, last.2)).map_or(0, |i| i + 1);
        let end = samples[moved].0;
        let keeps = 1.0 - ((now - end - Self::REST.0) / (Self::REST.1 - Self::REST.0)).clamp(0.0, 1.0);
        // Back to where it last rested.
        let from = (1..=moved).rev().find(|&i| samples[i].0 - samples[i - 1].0 > Self::REST.1).unwrap_or(0);
        let samples = &samples[from..=moved];
        let (mut said, mut vx, mut vy) = (0.0, 0.0, 0.0);
        for (i, say) in Self::SAY.into_iter().enumerate() {
            let until = end - i as f64 * Self::SPAN;
            let since = (until - Self::SPAN).max(samples[0].0);
            let span = until - since;
            // Less than half a span is mostly the finger coming down.
            if span < 1e-4 || i > 0 && span < Self::SPAN / 2.0 {
                break;
            }
            let ((ax, ay), (bx, by)) = (Self::at(samples, since), Self::at(samples, until));
            (said, vx, vy) = (said + say, vx + say * (bx - ax) / span, vy + say * (by - ay) / span);
        }
        if said == 0.0 {
            return (0.0, 0.0);
        }
        ((vx / said * keeps) as f32, (vy / said * keeps) as f32)
    }

    /// Where the finger was at `time`, between its samples.
    fn at(samples: &[(f64, f32, f32)], time: f64) -> (f64, f64) {
        let next = samples.iter().position(|s| s.0 >= time).unwrap_or(samples.len() - 1);
        let (a, b) = (samples[next.saturating_sub(1)], samples[next]);
        let part = if b.0 > a.0 { ((time - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
        let mix = |a: f32, b: f32| a as f64 + (b as f64 - a as f64) * part;
        (mix(a.1, b.1), mix(a.2, b.2))
    }
}

#[cfg(test)]
mod tests {
    use super::Tracker;

    fn along(hz: f64, seconds: f64, at: impl Fn(f64) -> f64) -> (Tracker, f64) {
        let mut tracker = Tracker::default();
        let n = (seconds * hz).round() as usize;
        for i in 0..=n {
            tracker.add(i as f64 / hz, at(i as f64 / hz) as f32, 0.0);
        }
        (tracker, n as f64 / hz)
    }

    #[test]
    fn a_steady_finger_has_its_speed_at_any_rate() {
        for hz in [60.0, 120.0, 240.0] {
            let (tracker, end) = along(hz, 0.3, |t| 800.0 * t);
            assert!((tracker.velocity(end).0 - 800.0).abs() < 1.0, "{hz}: {:?}", tracker.velocity(end));
        }
    }

    #[test]
    fn a_flick_that_speeds_up_keeps_most_of_what_it_reached() {
        // From rest to 2000 pt/s in a tenth of a second. What counts is
        // the last 50 milliseconds, over which it went 1500 on average.
        let (tracker, end) = along(120.0, 0.1, |t| 10_000.0 * t * t);
        let v = tracker.velocity(end).0;
        assert!((1250.0..=2000.0).contains(&v), "{v}");
    }

    #[test]
    fn a_finger_that_rests_stops_and_one_that_lifts_does_not() {
        let (mut tracker, end) = along(120.0, 0.2, |t| 1000.0 * t);
        // Lifting: the last place once more, a frame later.
        tracker.add(end + 0.008, 200.0, 0.0);
        assert!((tracker.velocity(end + 0.008).0 - 1000.0).abs() < 5.0);
        assert_eq!(tracker.velocity(end + 0.09), (0.0, 0.0));
    }

    #[test]
    fn nothing_moves_it_backwards_or_to_infinity() {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.velocity(0.0), (0.0, 0.0));
        tracker.add(1.0, 5.0, 5.0);
        assert_eq!(tracker.velocity(1.0), (0.0, 0.0));
        tracker.add(1.0, 500.0, 5.0);
        tracker.add(0.5, 0.0, 0.0);
        assert_eq!(tracker.velocity(1.0), (0.0, 0.0));
    }
}
