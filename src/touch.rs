//! Fingers: from [`Input::Touch`](crate::Input::Touch) to taps, scrolling
//! and gestures.
//!
//! Fingers that belong together are one [`Session`]. It holds everything on
//! the way from the finger to the root that could want it, and decides who
//! gets it ([`gesture`](crate::gesture) says by which rules). Until then
//! nobody has heard anything: a tap runs the ordinary press path in one
//! piece when the finger lifts, so a finger that scrolls away from a button
//! or a field has not pressed or focused it.
//!
//! Handlers run at once, during the input, and set live values and offsets.
//! None of it builds.

use std::rc::Rc;

use crate::el::{PressHandler, Role};
use crate::gesture::{Does, Gesture, GesturePhase, Kind, Pan, PanAxis, Pinch, ScreenEdge, Tracker};
use crate::input::{Handled, Input, Modifiers, ScrollPhase, Touch, TouchClaim, TouchPhase};
use crate::motion;
use crate::pointer::{Button, Pointer, PointerHandler, ScrollDelta, ScrollHandler};
use crate::scroll::{Axis, ScrollEdge};
use crate::store::Act;
use crate::ui::{Node, Queued, Ui};

/// A press inside something that scrolls shows after this long, so a flick
/// does not flash every row it starts on. Shorter than UIKit's 150 ms: a
/// flick has gone its slop by then.
const PRESS_DELAY: f64 = 0.06;
/// A control that follows the pointer itself (a slider) inside something
/// that scrolls gets the finger once it has rested this long.
const HOLD_DELAY: f64 = 0.15;
/// How far outside a pressed element a finger may lift and still tap it.
const REACH: f32 = 70.0;
/// What a finger is sure to hit, points: Apple's own measure for a control.
const FINGERTIP: f32 = 44.0;
/// What moves faster than this, points a second, is caught by a finger;
/// below it the finger taps what it lands on.
const CATCH: f32 = 100.0;
/// A caught area is let go into a faster throw if the finger is quick.
const CARRY_WITHIN: f64 = 0.4;
/// How far a finger that caught something goes before it says which way.
const CAUGHT_SLOP: f32 = 3.0;
/// How far behind the finger the place slop is measured from may be.
const TRAIL: f32 = 20.0;
/// Two fingers pinch once their distance changed by this share, SwiftUI's,
/// and by this many points, which two fingers panning together do not.
const PINCH_SHARE: f32 = 0.01;
const PINCH_SLOP: f32 = 4.0;
/// A finger this far from where it came down that has not come in from the
/// edge by now does not: what waited for that may go on.
const EDGE_TURNS: f32 = 24.0;
/// A tap shorter than the press delay still shows the press this long.
const FLASH: f32 = 0.05;

/// Fingers on the glass and what they are doing.
#[derive(Default)]
pub(crate) struct Touches {
    sessions: Vec<Session>,
    /// Elements that scroll themselves, going on from a throw.
    throws: Vec<Throw>,
    /// A tap waiting to see whether it is the first of two.
    waiting: Option<Waiting>,
    /// The element that shows its pressed look, and for how much longer
    /// once its finger is gone.
    lit: Option<(String, Option<f32>)>,
    /// The last tap, for the click count.
    last_tap: Option<(f64, (f32, f32), u8)>,
    /// The last tap a pointer made on an element with a double tap, and
    /// where, for the next one to know it is the second.
    pointer_tap: Option<(f64, (f32, f32), String)>,
    /// The pointer input being handled stands for a finger: it hovers
    /// nothing and grabs no scrollbar.
    pub(crate) by_finger: bool,
    /// A long press lifts what it holds, without a threshold.
    pub(crate) lifting: bool,
}

struct Throw {
    path: String,
    handler: ScrollHandler,
    velocity: [f64; 2],
    at: (f32, f32),
}

struct Waiting {
    path: String,
    at: (f32, f32),
    clicks: u8,
    ended: f64,
    framed: Option<f64>,
}

struct Finger {
    id: u64,
    at: (f32, f32),
}

struct Session {
    fingers: Vec<Finger>,
    /// Where it came down, and when (on the samples' clock).
    start: (f32, f32),
    began: f64,
    /// The newest sample's time.
    now: f64,
    /// The frame clock when a frame first saw it.
    framed: Option<f64>,
    /// Where the fingers are together: moved by the mean of their moves, so
    /// one more or one less does not make it jump.
    center: (f32, f32),
    /// Where the slop is measured from.
    origin: (f32, f32),
    tracker: Tracker,
    /// The time of the last movement, and of the last one a frame showed.
    moved: f64,
    shown: f64,
    /// Innermost first.
    candidates: Vec<Candidate>,
    /// Areas shared by one scroll, once one won.
    route: Option<Route>,
    tap: Option<Tap>,
    /// Scroll areas held still since the finger came down, and how fast
    /// each was going.
    caught: Vec<(String, Axis, f32)>,
    /// Where the host expects the finger next.
    predicted: Option<(f32, f32)>,
    /// The primary pointer button stands for it, not a finger on glass.
    pointer: bool,
}

struct Tap {
    /// Where it presses: under the finger, or a small control beside it.
    at: (f32, f32),
    /// The element that shows the press.
    lit: Option<String>,
    delay: f64,
    /// Inside something that scrolls, a finger that went further than a
    /// tap's is not coming back to tap.
    strict: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Possible,
    Won,
    Lost,
}

struct Candidate {
    path: String,
    claim: Claim,
    stage: Stage,
    priority: i32,
    together: bool,
    /// The finger's place this has heard of.
    heard: (f32, f32),
    translation: (f32, f32),
    /// For a drag: what the value was held at, before resistance.
    held: f32,
    found: f32,
    /// For a pinch: how far apart the fingers were, and how that changes.
    span: f32,
    spans: Tracker,
    /// For a caught drag: where it was going.
    caught: Option<f32>,
}

#[derive(Clone)]
enum Claim {
    Gesture(usize, Gesture),
    Scroll(Axis),
    /// An element that scrolls itself (`.on_scroll(..)`).
    Own(ScrollHandler),
    /// An element that follows the pointer (`.capture()`).
    Follow,
    /// `.on_hold(..)`.
    Hold(f64, PointerHandler, Option<f32>),
    /// A drag source or a sortable list's item.
    Lift,
    /// `.on_context_menu(..)`.
    Menu,
}

/// One finger's scroll: the areas along its axis, innermost first, and the
/// pan that shares the pull with them.
struct Route {
    axis: Axis,
    areas: Vec<String>,
    pan: Option<usize>,
    heard: f32,
}

fn along(axis: Axis, (x, y): (f32, f32)) -> f32 {
    if axis == Axis::X { x } else { y }
}

fn on_axis(axis: PanAxis, (x, y): (f32, f32)) -> (f32, f32) {
    match axis {
        PanAxis::Horizontal => (x, 0.0),
        PanAxis::Vertical => (0.0, y),
        PanAxis::Both => (x, y),
    }
}

fn sub(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0 - b.0, a.1 - b.1)
}

fn length((x, y): (f32, f32)) -> f32 {
    x.hypot(y)
}

fn inside(rect: [f32; 4], (x, y): (f32, f32), by: f32) -> bool {
    x >= rect[0] - by && x <= rect[0] + rect[2] + by && y >= rect[1] - by && y <= rect[1] + rect[3] + by
}

impl Candidate {
    fn new(path: &str, claim: Claim) -> Candidate {
        let (priority, together) = match &claim {
            Claim::Gesture(_, gesture) => (gesture.priority, gesture.together),
            _ => (0, false),
        };
        Candidate {
            path: path.to_string(),
            claim,
            stage: Stage::Possible,
            priority,
            together,
            heard: (0.0, 0.0),
            translation: (0.0, 0.0),
            held: 0.0,
            found: 0.0,
            span: 0.0,
            spans: Tracker::default(),
            caught: None,
        }
    }

    fn gesture(&self) -> Option<&Gesture> {
        match &self.claim {
            Claim::Gesture(_, gesture) => Some(gesture),
            _ => None,
        }
    }

    /// The axis it moves along, for what is sure once a finger has moved.
    fn pans(&self) -> Option<PanAxis> {
        match &self.claim {
            Claim::Gesture(_, gesture) if gesture.does().is_some() => Some(gesture.axis()),
            Claim::Scroll(Axis::X) => Some(PanAxis::Horizontal),
            Claim::Scroll(Axis::Y) => Some(PanAxis::Vertical),
            Claim::Own(_) => Some(PanAxis::Both),
            _ => None,
        }
    }

    /// How long the finger must rest for it.
    fn rests(&self) -> Option<f64> {
        match &self.claim {
            Claim::Gesture(_, Gesture { kind: Kind::LongPress(delay, _), .. }) | Claim::Hold(delay, ..) => Some(*delay),
            Claim::Lift | Claim::Menu => Some(crate::gesture::LONG_PRESS),
            Claim::Follow => Some(HOLD_DELAY),
            _ => None,
        }
    }

    fn pinches(&self) -> bool {
        matches!(&self.claim, Claim::Gesture(_, Gesture { kind: Kind::Pinch(_), .. }))
    }
}

impl Session {
    fn span(&self) -> f32 {
        match &self.fingers[..] {
            [a, b, ..] => length(sub(a.at, b.at)),
            _ => 0.0,
        }
    }

    fn won(&self) -> bool {
        self.route.is_some() || self.candidates.iter().any(|c| c.stage == Stage::Won)
    }

    /// The movement no frame has shown yet, in seconds of it.
    fn lead(&self) -> f32 {
        (self.moved - self.shown).max(0.0) as f32
    }

    fn rested(&self, clock: f64) -> f64 {
        (self.now - self.began).max(self.framed.map_or(0.0, |at| clock - at))
    }
}

impl Ui {
    pub(crate) fn touch(&mut self, touch: Touch) -> Handled {
        if !(touch.x.is_finite() && touch.y.is_finite() && touch.time.is_finite()) {
            return Handled::No;
        }
        if self.painted.len() != self.nodes.len() {
            // Not a frame yet: there is nothing to touch.
            return Handled::No;
        }
        let holds = |s: &Session| !s.pointer && s.fingers.iter().any(|f| f.id == touch.id);
        let found = self.touches.sessions.iter().position(holds);
        if touch.phase == TouchPhase::Began {
            if let Some(at) = found {
                // The host lost its end: that touch is over.
                let session = self.touches.sessions.remove(at);
                self.touch_over(session, false);
            }
            return self.touch_began(touch, false);
        }
        let Some(at) = found else { return Handled::No };
        let mut session = self.touches.sessions.remove(at);
        if touch.phase == TouchPhase::Cancelled {
            self.touch_over(session, false);
            return Handled::Yes;
        }
        let (n, time) = (session.fingers.len() as f32, touch.time.max(session.now));
        // Where a finger leaves the glass is not where it meant to go: what
        // it moves stays where the last movement took it, as UIKit has it.
        let leaves = touch.phase == TouchPhase::Ended && session.won();
        if leaves {
            session.now = time;
        }
        if let Some(finger) = session.fingers.iter_mut().find(|f| f.id == touch.id && !leaves) {
            let (dx, dy) = sub((touch.x, touch.y), finger.at);
            finger.at = (touch.x, touch.y);
            session.now = time;
            session.center = (session.center.0 + dx / n, session.center.1 + dy / n);
            session.tracker.add(time, session.center.0, session.center.1);
            session.predicted = touch.predicted.filter(|_| n == 1.0);
            if (dx, dy) != (0.0, 0.0) {
                session.moved = time;
                self.touch_moved(&mut session);
            }
        }
        if touch.phase == TouchPhase::Ended {
            if session.fingers.len() == 1 {
                self.touch_over(session, true);
                return Handled::Yes;
            }
            if session.fingers.len() == 2 {
                self.end_pinches(&mut session, GesturePhase::Ended);
            }
            session.fingers.retain(|f| f.id != touch.id);
        }
        self.touches.sessions.push(session);
        Handled::Yes
    }

    /// Whose the fingers on the glass are. A host whose own views take
    /// touches too tells its gesture system by this: once they are
    /// [`Taken`](TouchClaim::Taken) nobody else may act on them. A finger
    /// that rests can be taken between two inputs, by the frame a long press
    /// is due in, so ask after frames too.
    pub fn touch_claim(&self) -> TouchClaim {
        let open = |s: &Session| !s.pointer && (s.tap.is_some() || s.caught.iter().any(|(.., speed)| *speed != 0.0) || s.candidates.iter().any(|c| c.stage == Stage::Possible));
        if self.touches.sessions.iter().any(|s| !s.pointer && s.won()) {
            TouchClaim::Taken
        } else if self.touches.sessions.iter().any(open) {
            TouchClaim::Undecided
        } else {
            TouchClaim::Free
        }
    }

    /// Take every finger away, as the system does with
    /// [`TouchPhase::Cancelled`]: for a host that lost track of them (its
    /// view left the window, another view's gesture won).
    pub fn cancel_touches(&mut self) {
        for session in std::mem::take(&mut self.touches.sessions) {
            if session.pointer {
                self.touches.sessions.push(session);
            } else {
                self.touch_over(session, false);
            }
        }
    }

    /// Whether a touch at this point is for the host's view there *and* for
    /// Secant: the point shows the host's content through a
    /// [`cut`](crate::El::cut), and what listens around it is only what a
    /// movement or a rest makes sure (a pan, a pinch, a long press, a scroll
    /// area). The host gives such a touch to both, and takes it from its own
    /// view once [`Ui::touch_claim`] says it is taken. Then the page in a
    /// card that swipes away can still be tapped.
    ///
    /// Never true where [`Ui::takes_touch_at`] is false. False over anything
    /// that is moving: the finger is there to stop it.
    pub fn shares_touch_at(&self, x: f32, y: f32) -> bool {
        if self.listens_everywhere() || !self.takes_at(x, y) {
            return false;
        }
        let chain = self.chain_at(x, y);
        let Some(&top) = chain.first() else { return true };
        self.nodes[top].cut
            && chain.iter().all(|&i| {
                let node = &self.nodes[i];
                let moves = |g: &Gesture| g.dragging().is_some_and(|track| track.live.moving_in(&self.store));
                !(node.on_press.is_some()
                    || node.on_press_down.is_some()
                    || node.field.is_some()
                    || node.pointer.handles_presses()
                    || node.pointer.scroll.is_some()
                    || node.pointer.gestures.iter().any(|g| matches!(g.kind, Kind::DoubleTap(_)) || moves(g))
                    || node.scroll.is_some() && self.scrolls.get(&node.path).is_some_and(|s| s.motion() != crate::gesture::ScrollMotion::Still))
            })
    }

    /// Whether an edge pan or an edge drag starts at this point: the host's
    /// own scrolling there waits until it is clear that this is not one.
    pub fn starts_edge_gesture_at(&self, x: f32, y: f32) -> bool {
        self.edge_gesture_at(x, y)
    }

    /// Whether an edge pan or an edge drag could start anywhere along each
    /// edge: `[top, right, bottom, left]`. For a host whose system has
    /// gestures of its own there, which the person's first swipe is not to
    /// set off (`preferredScreenEdgesDeferringSystemGestures`).
    pub fn gesture_edges(&self) -> [bool; 4] {
        let mut edges = [false; 4];
        if self.painted.len() != self.nodes.len() {
            return edges;
        }
        let floor = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        for (node, _) in self.nodes.iter().zip(&self.painted).skip(floor).filter(|(_, painted)| !painted.unreachable) {
            for gesture in &node.pointer.gestures {
                if let Kind::Edge(edge, _) = gesture.kind {
                    edges[match edge {
                        ScreenEdge::Top => 0,
                        ScreenEdge::Right => 1,
                        ScreenEdge::Bottom => 2,
                        ScreenEdge::Left => 3,
                    }] = true;
                }
            }
        }
        edges
    }

    /// Whether an edge pan would take a touch at this point.
    pub(crate) fn edge_gesture_at(&self, x: f32, y: f32) -> bool {
        !self.edge_gestures((x, y)).is_empty()
    }

    fn edge_gestures(&self, (x, y): (f32, f32)) -> Vec<(usize, usize)> {
        let floor = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        let (w, h) = self.size;
        let mut out = Vec::new();
        for (i, node) in self.nodes.iter().enumerate().skip(floor) {
            for (at, gesture) in node.pointer.gestures.iter().enumerate() {
                let Kind::Edge(edge, _) = gesture.kind else { continue };
                let from = match edge {
                    ScreenEdge::Left => x,
                    ScreenEdge::Right => w - x,
                    ScreenEdge::Top => y,
                    ScreenEdge::Bottom => h - y,
                };
                if from <= crate::gesture::EDGE && !self.painted[i].unreachable {
                    out.push((i, at));
                }
            }
        }
        out
    }

    fn touch_began(&mut self, touch: Touch, pointer: bool) -> Handled {
        let at = (touch.x, touch.y);
        if !self.takes_touch_at(at.0, at.1) {
            return Handled::No;
        }
        let mut chain = self.chain_at(at.0, at.1);
        // What is around a layer is not around the finger on it.
        if let Some(top) = chain.iter().position(|&i| self.nodes[i].layer.is_some() || self.nodes[i].modal) {
            chain.truncate(top + 1);
        }
        let within = |ui: &Ui, path: &str| chain.iter().any(|&i| ui.nodes[i].path == path);
        if self.touches.waiting.as_ref().is_some_and(|w| !within(self, &w.path) || touch.time - w.ended > crate::gesture::DOUBLE_TAP) {
            self.flush_tap();
        }
        // A swiped row goes home when a finger comes down elsewhere.
        let away: Vec<Rc<str>> =
            self.store.lives.open.iter().filter(|(_, (_, path))| !within(self, path)).map(|(group, _)| group.clone()).collect();
        for group in away {
            if let Some((live, _)) = self.store.lives.open.remove(&group) {
                live.animate_to(&mut Act { store: &mut self.store }, 0.0);
            }
        }
        // One more finger on what fingers already hold, or could pinch.
        let joins = self.touches.sessions.iter().position(|s| {
            if s.pointer {
                return false;
            }
            let shares = |c: &Candidate| within(self, &c.path) && (c.stage == Stage::Won && c.pans().is_some() || c.stage != Stage::Lost && c.pinches());
            s.candidates.iter().any(shares) || s.route.as_ref().is_some_and(|r| r.areas.iter().any(|path| within(self, path)))
        });
        if let Some(i) = joins {
            let session = &mut self.touches.sessions[i];
            session.fingers.push(Finger { id: touch.id, at });
            session.now = session.now.max(touch.time);
            session.tap = None;
            let span = session.span();
            for c in session.candidates.iter_mut().filter(|c| c.pinches()) {
                c.span = span;
            }
            self.unlight(None);
            return Handled::Yes;
        }

        let mut session = Session {
            fingers: vec![Finger { id: touch.id, at }],
            start: at,
            began: touch.time,
            now: touch.time,
            framed: None,
            center: at,
            origin: at,
            tracker: Tracker::default(),
            moved: touch.time,
            shown: touch.time,
            candidates: Vec::new(),
            route: None,
            tap: None,
            caught: Vec::new(),
            predicted: touch.predicted,
            pointer,
        };
        session.tracker.add(touch.time, at.0, at.1);
        for (i, g) in self.edge_gestures(at) {
            let node = &self.nodes[i];
            session.candidates.push(Candidate::new(&node.path, Claim::Gesture(g, node.pointer.gestures[g].clone())));
        }
        for &i in &chain {
            let node = &self.nodes[i];
            let mut add = |claim| session.candidates.push(Candidate::new(&node.path, claim));
            for (g, gesture) in node.pointer.gestures.iter().enumerate() {
                if !matches!(gesture.kind, Kind::Edge(..)) {
                    add(Claim::Gesture(g, gesture.clone()));
                }
            }
            if pointer {
                // Presses, drags and scrollbars keep to the pointer; a
                // pointer's gestures share only the gesture rules.
                continue;
            }
            if let Some((delay, handler)) = &node.pointer.hold {
                add(Claim::Hold(*delay, handler.clone(), node.pointer.pull_down));
            }
            if node.pointer.capture {
                add(Claim::Follow);
            }
            if node.pointer.drag.is_some() || node.parent.is_some_and(|p| self.nodes[p].pointer.sort.is_some()) {
                add(Claim::Lift);
            }
            if node.pointer.context.is_some() {
                add(Claim::Menu);
            }
            if let Some(handler) = &node.pointer.scroll {
                add(Claim::Own(handler.clone()));
            }
            // A field's own text scrolls when it does not fit.
            if let Some(axis) = node.scroll.or_else(|| node.scrolls_along().filter(|_| self.scrolls.contains_key(&node.path))) {
                add(Claim::Scroll(axis));
            }
        }

        // A tap on the host's content is the host's.
        let shared = !pointer && self.shares_touch_at(at.0, at.1);
        let swallowed = self.catch(&mut session);
        let scrolls = session.candidates.iter().any(|c| match c.claim {
            Claim::Scroll(_) => self.scrolls.get(&c.path).is_some_and(|s| s.max() > 0.0),
            Claim::Own(_) => true,
            _ => false,
        });
        if !pointer && !swallowed && !shared {
            let aim = self.aim(at);
            let lit = self.hit(aim.0, aim.1, |node, _| node.on_press.is_some() || node.on_press_down.is_some()).map(|i| self.nodes[i].path.clone());
            if let (Some(path), false) = (&lit, scrolls) {
                self.touches.lit = Some((path.clone(), None));
            }
            session.tap = Some(Tap { at: aim, lit, delay: if scrolls { PRESS_DELAY } else { 0.0 }, strict: scrolls });
        }
        // A control that follows the finger has it at once when nothing
        // around it could want it.
        let follows = session.candidates.iter().position(|c| matches!(c.claim, Claim::Follow));
        if !pointer
            && let Some(i) = follows.filter(|_| !swallowed && !scrolls && session.candidates.iter().all(|c| c.pans().is_none()))
        {
            self.win(&mut session, i, at);
        }
        self.touches.sessions.push(session);
        Handled::Yes
    }

    /// The primary pointer button as one finger. Pan, drag and long press
    /// answer a mouse or trackpad through the same arbitration as a finger;
    /// its presses and drags keep their own path.
    pub(crate) fn pointer_gesture_down(&mut self, x: f32, y: f32) {
        if self.painted.len() != self.nodes.len() {
            return;
        }
        if let Some(at) = self.touches.sessions.iter().position(|s| s.pointer) {
            let old = self.touches.sessions.remove(at);
            self.touch_over(old, false);
        }
        let touch = Touch::new(0, TouchPhase::Began, x, y, self.time);
        let _ = self.touch_began(touch, true);
    }

    pub(crate) fn pointer_gesture_move(&mut self, x: f32, y: f32) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let Some(at) = self.touches.sessions.iter().position(|s| s.pointer) else { return };
        let mut session = self.touches.sessions.remove(at);
        let time = self.time.max(session.now);
        let finger = &mut session.fingers[0];
        let (dx, dy) = sub((x, y), finger.at);
        finger.at = (x, y);
        session.now = time;
        session.center = (x, y);
        session.tracker.add(time, x, y);
        session.predicted = None;
        if (dx, dy) != (0.0, 0.0) {
            session.moved = time;
            self.touch_moved(&mut session);
        }
        self.touches.sessions.push(session);
    }

    pub(crate) fn pointer_gesture_up(&mut self, x: f32, y: f32, lifted: bool) {
        let Some(at) = self.touches.sessions.iter().position(|s| s.pointer) else { return };
        let mut session = self.touches.sessions.remove(at);
        let time = self.time.max(session.now);
        session.now = time;
        if lifted && !session.won() {
            let finger = &mut session.fingers[0];
            let (dx, dy) = sub((x, y), finger.at);
            finger.at = (x, y);
            session.center = (x, y);
            session.tracker.add(time, x, y);
            if (dx, dy) != (0.0, 0.0) {
                session.moved = time;
                self.touch_moved(&mut session);
            }
        }
        self.touch_over(session, lifted);
    }

    pub(crate) fn pointer_gesture_cancel(&mut self) {
        if let Some(at) = self.touches.sessions.iter().position(|s| s.pointer) {
            let session = self.touches.sessions.remove(at);
            self.touch_over(session, false);
        }
    }

    /// Where a finger that came down at `at` presses. A control smaller than
    /// a fingertip has room around it, unless what is under the finger can
    /// be pressed itself; between two of them it is the nearer one's.
    fn aim(&self, at: (f32, f32)) -> (f32, f32) {
        let presses = |node: &Node| {
            node.on_press.is_some() && node.a11y_role() != Some(Role::Group) || node.on_press_down.is_some() || node.field.is_some() || node.pointer.handles_presses()
        };
        if self.hit(at.0, at.1, |node, _| presses(node)).is_some() {
            return at;
        }
        let mut nearest = (f32::INFINITY, at);
        for (i, _) in self.nodes.iter().enumerate().filter(|(_, node)| presses(node)) {
            let [x, y, w, h] = self.painted[i].on_screen();
            let middle = (x + w / 2.0, y + h / 2.0);
            let (dx, dy) = ((at.0 - middle.0).abs(), (at.1 - middle.1).abs());
            let past = length(((dx - w / 2.0).max(0.0), (dy - h / 2.0).max(0.0)));
            if dx <= w.max(FINGERTIP) / 2.0 && dy <= h.max(FINGERTIP) / 2.0 && past < nearest.0 && self.hit(middle.0, middle.1, |node, _| presses(node)) == Some(i) {
                nearest = (past, middle);
            }
        }
        nearest.1
    }

    /// Hold still whatever moves under a finger that came down. Returns
    /// whether it moved so much that the finger is for that, and not a tap.
    fn catch(&mut self, session: &mut Session) -> bool {
        let mut swallowed = false;
        for c in &mut session.candidates {
            match &c.claim {
                Claim::Scroll(axis) => {
                    let Some(scroller) = self.scrolls.get_mut(&c.path) else { continue };
                    let past = scroller.offset.value < -0.5 || scroller.offset.value > scroller.max() + 0.5;
                    let speed = scroller.catch();
                    swallowed |= speed.abs() > CATCH || past;
                    session.caught.push((c.path.clone(), *axis, speed));
                }
                Claim::Gesture(_, gesture) => {
                    let Some(track) = gesture.dragging() else { continue };
                    if track.live.moving(&self.store_act()) && (track.live.velocity(&self.store_act()) / track.unit).abs() > CATCH {
                        c.caught = Some(track.live.target(&self.store_act()));
                        let at = track.live.get(&self.store_act());
                        track.live.set(&mut Act { store: &mut self.store }, at);
                        swallowed = true;
                    }
                }
                _ => {}
            }
        }
        let before = self.touches.throws.len();
        self.touches.throws.retain(|t| !session.candidates.iter().any(|c| c.path == t.path));
        swallowed |= self.touches.throws.len() != before;
        if swallowed {
            // Nor is it a long press on what happened to pass by.
            for c in session.candidates.iter_mut().filter(|c| c.rests().is_some()) {
                c.stage = Stage::Lost;
            }
        }
        swallowed
    }

    fn store_act(&mut self) -> Act<'_> {
        Act { store: &mut self.store }
    }

    fn touch_moved(&mut self, session: &mut Session) {
        self.decide(session);
        if !session.won() && length(sub(session.center, session.start)) > EDGE_TURNS {
            // It did not come in from the edge.
            for c in session.candidates.iter_mut().filter(|c| matches!(c.claim, Claim::Gesture(_, Gesture { kind: Kind::Edge(..), .. }))) {
                c.stage = Stage::Lost;
            }
        }
        self.follow(session, GesturePhase::Changed);
        // The press shows while the finger is near enough to tap.
        if let Some(tap) = &session.tap {
            let lit = tap.lit.clone();
            if !self.taps(session) {
                self.unlight(None);
                if tap.strict {
                    session.tap = None;
                }
            } else if let Some(path) = lit
                && session.rested(self.time) >= tap.delay
            {
                self.touches.lit = Some((path, None));
            }
        }
        if !session.won() {
            // Someone who first went the wrong way is not locked out: only
            // the last stretch says which way the finger goes.
            let (dx, dy) = sub(session.center, session.origin);
            let far = length((dx, dy));
            if far > TRAIL {
                let keep = TRAIL / far;
                session.origin = (session.center.0 - dx * keep, session.center.1 - dy * keep);
            }
        }
    }

    /// Whether the finger, lifted now, taps.
    fn taps(&self, session: &Session) -> bool {
        let Some(tap) = &session.tap else { return false };
        let target = tap.lit.as_deref().and_then(|path| self.index_of(path)).and_then(|i| self.painted.get(i));
        match target {
            Some(painted) if !tap.strict => inside(painted.on_screen(), session.center, REACH),
            _ => length(sub(session.center, session.start)) <= crate::gesture::SLOP,
        }
    }

    /// Let everyone who is sure by now have the finger, best first.
    fn decide(&mut self, session: &mut Session) {
        // Each turn one wins or is refused, so this ends.
        for _ in 0..=session.candidates.len() {
            let taken = session.route.is_some() || session.candidates.iter().any(|c| c.stage == Stage::Won && !c.together);
            let sure = (0..session.candidates.len())
                .filter_map(|i| {
                    let c = &session.candidates[i];
                    let open = c.stage == Stage::Possible && (c.together || !taken);
                    open.then(|| self.sure(session, i)).flatten().map(|from| (i, from))
                })
                // The first of the best: `max_by_key` would take the last.
                .min_by_key(|(i, _)| (std::cmp::Reverse(session.candidates[*i].priority), *i));
            let Some((i, from)) = sure else { return };
            self.win(session, i, from);
        }
    }

    /// Whether a candidate is sure the finger is its own, and from where it
    /// then follows it: the point where that became clear.
    fn sure(&self, session: &Session, i: usize) -> Option<(f32, f32)> {
        let c = &session.candidates[i];
        let gone = sub(session.center, session.origin);
        if c.pinches() {
            let parted = (session.span() - c.span).abs();
            return (session.fingers.len() >= 2 && parted > PINCH_SLOP.max(c.span * PINCH_SHARE)).then_some(session.center);
        }
        if let Some(delay) = c.rests() {
            let still = length(sub(session.center, session.start)) <= crate::gesture::SLOP;
            if still && session.rested(self.time) >= delay && session.fingers.len() == 1 {
                return Some(session.start);
            }
            return match &c.claim {
                // A slider in a list: the way the list does not go.
                Claim::Follow if !still => {
                    let across = |axis| axis == if gone.0.abs() > gone.1.abs() { PanAxis::Horizontal } else { PanAxis::Vertical };
                    let wanted = session.candidates.iter().any(|o| {
                        let fits = matches!(o.claim, Claim::Scroll(_)) && self.scrolls.get(&o.path).is_none_or(|s| s.max() <= 0.0);
                        o.stage == Stage::Possible && !fits && o.pans().is_some_and(|axis| axis == PanAxis::Both || across(axis))
                    });
                    (!wanted).then_some(session.start)
                }
                Claim::Hold(_, _, Some(pull)) if gone.1 >= *pull && gone.0.abs() <= gone.1 + pull => Some(session.start),
                _ => None,
            };
        }
        let axis = c.pans()?;
        let (d, other) = match axis {
            PanAxis::Horizontal => (gone.0, gone.1),
            PanAxis::Vertical => (gone.1, gone.0),
            PanAxis::Both => (length(gone), 0.0),
        };
        // Along its axis more than across it; a scroll area takes a tie.
        let scrolls = matches!(c.claim, Claim::Scroll(_));
        if d.abs() < other.abs() || (d.abs() == other.abs() && !scrolls) {
            return None;
        }
        let caught = c.caught.is_some() || scrolls && session.caught.iter().any(|(path, _, v)| *path == c.path && v.abs() > CATCH);
        let slop = match c.gesture() {
            _ if caught => CAUGHT_SLOP,
            Some(gesture) => gesture.slop,
            None => crate::gesture::SLOP,
        };
        let slop = if d.abs() >= 2.0 * other.abs() && axis != PanAxis::Both { slop * crate::gesture::CLEARLY } else { slop };
        if d.abs() <= slop {
            return None;
        }
        if let Some(Gesture { kind: Kind::Edge(edge, _), .. }) = c.gesture() {
            let inward = match edge {
                ScreenEdge::Left | ScreenEdge::Top => d > 0.0,
                ScreenEdge::Right | ScreenEdge::Bottom => d < 0.0,
            };
            if !inward {
                return None;
            }
        }
        if let Claim::Scroll(area) = c.claim {
            let scroller = self.scrolls.get(&c.path)?;
            if scroller.max() <= 0.0 {
                return None;
            }
            // Areas that are at their end leave the pull to a pan around
            // them, when there is one for it.
            let same = |o: &Candidate| o.stage == Stage::Possible && matches!(o.claim, Claim::Scroll(a) if a == area);
            let can = session.candidates.iter().filter(|o| same(o)).any(|o| self.scrolls.get(&o.path).is_some_and(|s| s.room(-d) != 0.0));
            let pan = session.candidates[i..].iter().any(|o| {
                o.stage == Stage::Possible && o.pans() == Some(axis) && o.gesture().is_some_and(|g| g.over_scroll.is_none())
            });
            if !can && pan {
                return None;
            }
        }
        if caught {
            // It is held already: what it moved while deciding counts.
            return Some(session.origin);
        }
        Some(match axis {
            PanAxis::Horizontal => (session.origin.0 + slop * d.signum(), session.center.1),
            PanAxis::Vertical => (session.center.0, session.origin.1 + slop * d.signum()),
            PanAxis::Both => (session.origin.0 + gone.0 / d * slop, session.origin.1 + gone.1 / d * slop),
        })
    }

    /// The finger is candidate `i`'s, from `from` on.
    fn win(&mut self, session: &mut Session, i: usize, from: (f32, f32)) {
        self.run_handlers();
        if session.pointer {
            self.cancel_press();
        }
        session.candidates[i].heard = from;
        let claim = session.candidates[i].claim.clone();
        if let Claim::Gesture(_, gesture) = &claim
            && let Some(allowed) = &gesture.allowed
            && !matches!(gesture.kind, Kind::Pinch(_))
        {
            let ask = self.pan_event(session, i, GesturePhase::Began, on_axis(gesture.axis(), sub(session.center, from)), session.now);
            if !allowed(&self.store_act(), &ask) {
                session.candidates[i].stage = Stage::Lost;
                return;
            }
        }
        match &claim {
            // A pan that shares its pull with the lists inside it.
            Claim::Gesture(_, gesture) if gesture.over_scroll.is_some() => {
                let axis = if gesture.axis() == PanAxis::Horizontal { Axis::X } else { Axis::Y };
                self.start_route(session, axis, from, Some(i));
            }
            Claim::Scroll(axis) => {
                let of = |c: &Candidate| c.pans() == session.candidates[i].pans() && c.gesture().is_some_and(|g| g.over_scroll.is_some());
                let pan = session.candidates.iter().position(|c| c.stage == Stage::Possible && of(c));
                self.start_route(session, *axis, from, pan);
            }
            Claim::Own(handler) => {
                if !self.own_scroll(&session.candidates[i].path, handler, session.center, (0.0, 0.0), ScrollPhase::Began).yes() {
                    session.candidates[i].stage = Stage::Lost;
                    return;
                }
            }
            _ => {}
        }
        let together = session.candidates[i].together;
        for (at, c) in session.candidates.iter_mut().enumerate() {
            if at != i && c.stage == Stage::Possible && !together && !c.together {
                c.stage = Stage::Lost;
            }
        }
        if !matches!(claim, Claim::Scroll(_)) {
            session.candidates[i].stage = Stage::Won;
        }
        session.tap = None;
        self.unlight(None);
        match claim {
            Claim::Gesture(_, gesture) => match &gesture.kind {
                Kind::Pan(..) | Kind::Edge(..) if gesture.over_scroll.is_none() => self.pan_starts(session, i),
                Kind::LongPress(..) => self.pan(session, i, GesturePhase::Began, session.now),
                Kind::Pinch(_) => {
                    session.candidates[i].span = session.span().max(1.0);
                    self.pinch(session, i, GesturePhase::Began);
                }
                _ => {}
            },
            Claim::Follow => {
                self.touches.by_finger = true;
                self.pointer_button(session.start.0, session.start.1, Button::Primary, true, 1, Modifiers::NONE);
                self.touches.by_finger = false;
            }
            Claim::Hold(_, handler, _) => {
                let (x, y) = session.start;
                if let Some(index) = self.index_of(&session.candidates[i].path) {
                    let origin = self.pointer_at(index, Pointer::at(x, y));
                    let press: PressHandler = Rc::new(move |act| handler(act, origin));
                    self.queue.push(Queued::PointerPress(press, (x, y)));
                }
            }
            Claim::Lift => self.lift_at(session.center),
            Claim::Menu => self.menu_at(session.center),
            Claim::Scroll(_) | Claim::Own(_) => {}
        }
    }

    fn start_route(&mut self, session: &mut Session, axis: Axis, from: (f32, f32), pan: Option<usize>) {
        let mut areas = Vec::new();
        for c in &mut session.candidates {
            if matches!(c.claim, Claim::Scroll(a) if a == axis) && c.stage == Stage::Possible {
                areas.push(c.path.clone());
                c.stage = Stage::Lost;
            }
        }
        if areas.iter().any(|path| self.puts_keyboard_away(path)) {
            self.blur();
        }
        if let Some(i) = pan {
            session.candidates[i].stage = Stage::Won;
            session.candidates[i].heard = session.center;
        }
        session.route = Some(Route { axis, areas, pan, heard: along(axis, from) });
        if let Some(i) = pan {
            self.pan_starts(session, i);
        }
    }

    /// Take hold of what a drag moves, and say it began.
    fn pan_starts(&mut self, session: &mut Session, i: usize) {
        let size = self.track_size(&session.candidates[i]);
        let c = &mut session.candidates[i];
        if let Some(track) = c.gesture().and_then(|g| g.dragging()).cloned() {
            let mut act = Act { store: &mut self.store };
            c.found = c.caught.take().unwrap_or_else(|| track.live.target(&act));
            c.held = track.hold(&mut act, size, &c.path);
        }
        self.pan(session, i, GesturePhase::Began, session.now);
    }

    /// How long the view is that a drag's rubber band is measured by.
    fn track_size(&self, c: &Candidate) -> f32 {
        let (w, h) = self.size;
        if c.pans() == Some(PanAxis::Horizontal) { w } else { h }
    }

    /// Hand on the finger's movement since each last heard of it.
    fn follow(&mut self, session: &mut Session, phase: GesturePhase) {
        if session.route.is_some() {
            self.scroll_along(session);
        }
        for i in 0..session.candidates.len() {
            if session.candidates[i].stage != Stage::Won || session.route.as_ref().is_some_and(|r| r.pan == Some(i)) {
                continue;
            }
            let c = &mut session.candidates[i];
            let d = sub(session.center, c.heard);
            c.heard = session.center;
            match c.claim.clone() {
                Claim::Gesture(_, gesture) => match &gesture.kind {
                    Kind::Pan(..) | Kind::Edge(..) | Kind::LongPress(..) => {
                        let (dx, dy) = on_axis(gesture.axis(), d);
                        c.translation = (c.translation.0 + dx, c.translation.1 + dy);
                        self.pan(session, i, phase, session.now);
                    }
                    Kind::Pinch(_) => {
                        let (now, span) = (session.now, session.span());
                        session.candidates[i].spans.add(now, span, 0.0);
                        if session.fingers.len() >= 2 {
                            self.pinch(session, i, phase);
                        }
                    }
                    Kind::DoubleTap(_) => {}
                },
                Claim::Own(handler) => {
                    let path = c.path.clone();
                    self.own_scroll(&path, &handler, session.center, d, ScrollPhase::Changed);
                }
                Claim::Follow | Claim::Lift => {
                    self.touches.by_finger = true;
                    self.input(Input::PointerMove { x: session.center.0, y: session.center.1 });
                    self.touches.by_finger = false;
                }
                Claim::Scroll(_) | Claim::Hold(..) | Claim::Menu => {}
            }
        }
    }

    /// One finger's movement among a pan and the scroll areas inside it.
    /// Everything it moves goes to someone, so all of it stays under the
    /// finger: first what is pulled past an end comes back, then the pan
    /// comes home, then the areas scroll, inner before outer, and the rest
    /// goes to the pan, or stretches the innermost area.
    fn scroll_along(&mut self, session: &mut Session) {
        let Some(route) = &mut session.route else { return };
        let axis = route.axis;
        let now = along(axis, session.center);
        let mut left = now - route.heard;
        route.heard = now;
        let (areas, pan) = (route.areas.clone(), route.pan);
        for path in &areas {
            if let Some(scroller) = self.scrolls.get_mut(path) {
                // The offset goes the other way than the finger.
                let back = scroller.unwinds(-left);
                if back != 0.0 {
                    scroller.pull(back);
                    left += back;
                }
            }
        }
        let gesture = pan.and_then(|i| session.candidates[i].gesture().cloned());
        if let (Some(i), Some(gesture)) = (pan, &gesture) {
            // Past the end of its own range it answers less than it is
            // moved, so ask again until it is home.
            for _ in 0..8 {
                let away = gesture.displaced(&self.store_act());
                if left == 0.0 || away.abs() < 1e-3 || (away > 0.0) == (left > 0.0) {
                    break;
                }
                let part = if left < 0.0 { left.max(-away) } else { left.min(-away) };
                self.pan_by(session, i, axis, part);
                left -= part;
            }
        }
        for path in &areas {
            if let Some(scroller) = self.scrolls.get_mut(path) {
                let part = scroller.room(-left);
                if part != 0.0 {
                    scroller.pull(part);
                    left += part;
                }
            }
        }
        if left.abs() > 1e-4 {
            let takes = gesture.as_ref().and_then(|g| g.over_scroll.as_ref()).is_some_and(|(edge, _)| (*edge == ScrollEdge::Before) == (left > 0.0));
            let stretches = areas.iter().find(|path| self.scrolls.get(*path).is_some_and(|s| s.max() > 0.0)).cloned();
            match (pan, stretches) {
                (Some(i), stretches) if takes || stretches.is_none() => {
                    self.pan_by(session, i, axis, left);
                }
                (_, Some(path)) => {
                    if let Some(scroller) = self.scrolls.get_mut(&path) {
                        scroller.pull(-left);
                    }
                }
                _ => {}
            }
        }
        self.animating = true;
    }

    /// Give a pan its share of the finger's movement.
    fn pan_by(&mut self, session: &mut Session, i: usize, axis: Axis, by: f32) {
        let translation = &mut session.candidates[i].translation;
        match axis {
            Axis::X => translation.0 += by,
            Axis::Y => translation.1 += by,
        }
        self.pan(session, i, GesturePhase::Changed, session.now);
    }

    fn pan_event(&self, session: &Session, i: usize, phase: GesturePhase, translation: (f32, f32), now: f64) -> Pan {
        let c = &session.candidates[i];
        let axis = c.gesture().map_or(PanAxis::Both, Gesture::axis);
        let velocity = if phase == GesturePhase::Cancelled { (0.0, 0.0) } else { on_axis(axis, session.tracker.velocity(now)) };
        let (x, y) = session.center;
        let local = self.index_of(&c.path).map_or((x, y), |index| self.pointer_at(index, Pointer::at(x, y)).local);
        Pan { phase, translation, velocity, location: (x, y), start: session.start, local, predicted: session.predicted.unwrap_or((x, y)) }
    }

    /// Tell a pan or a long press where it is.
    fn pan(&mut self, session: &mut Session, i: usize, phase: GesturePhase, now: f64) {
        self.run_handlers();
        let c = &session.candidates[i];
        let Claim::Gesture(at, gesture) = &c.claim else { return };
        // The handler of the newest build, if the element is still there: it
        // knows more than the one the finger came down on.
        let newest = self.node(&c.path).and_then(|node| node.pointer.gestures.get(*at));
        let gesture = newest.filter(|g| std::mem::discriminant(&g.kind) == std::mem::discriminant(&gesture.kind)).unwrap_or(gesture).clone();
        let pan = self.pan_event(session, i, phase, c.translation, now);
        let (held, found, size) = (c.held, c.found, self.track_size(c));
        let mut act = Act { store: &mut self.store };
        match &gesture.kind {
            Kind::LongPress(_, handler) => handler(&mut act, &pan),
            _ => match gesture.does() {
                Some(Does::Handler(handler)) => handler(&mut act, &pan),
                Some(Does::Drags(track)) => {
                    // One of the two is always 0 for a drag along an axis.
                    let pulled = held + (pan.translation.0 + pan.translation.1) * track.unit;
                    match phase {
                        GesturePhase::Began | GesturePhase::Changed => track.pull(&mut act, pulled, size),
                        GesturePhase::Ended => track.release(&mut act, pulled, pan.velocity.0 + pan.velocity.1, size),
                        GesturePhase::Cancelled => track.undo(&mut act, found),
                    }
                }
                None => {}
            },
        }
    }

    fn pinch(&mut self, session: &mut Session, i: usize, phase: GesturePhase) {
        self.run_handlers();
        let c = &session.candidates[i];
        let Some(Gesture { kind: Kind::Pinch(handler), .. }) = c.gesture() else { return };
        let center = match &session.fingers[..] {
            [a, b, ..] => ((a.at.0 + b.at.0) / 2.0, (a.at.1 + b.at.1) / 2.0),
            _ => session.center,
        };
        let local = self.index_of(&c.path).map_or(center, |index| self.pointer_at(index, Pointer::at(center.0, center.1)).local);
        let velocity = if phase == GesturePhase::Cancelled { 0.0 } else { c.spans.velocity(session.now).0 / c.span };
        let pinch = Pinch { phase, scale: session.span() / c.span, velocity, center, local };
        handler(&mut Act { store: &mut self.store }, &pinch);
    }

    fn end_pinches(&mut self, session: &mut Session, phase: GesturePhase) {
        self.store.lives.lead = session.lead();
        for i in 0..session.candidates.len() {
            if session.candidates[i].pinches() {
                if session.candidates[i].stage == Stage::Won {
                    self.pinch(session, i, phase);
                }
                session.candidates[i].stage = Stage::Lost;
            }
        }
        self.store.lives.lead = 0.0;
    }

    fn own_scroll(&mut self, path: &str, handler: &ScrollHandler, (x, y): (f32, f32), (dx, dy): (f32, f32), phase: ScrollPhase) -> Handled {
        self.run_handlers();
        let index = self.index_of(path);
        let local = index.map_or((x, y), |index| self.pointer_at(index, Pointer::at(x, y)).local);
        let handler = index.and_then(|i| self.nodes[i].pointer.scroll.clone()).unwrap_or_else(|| handler.clone());
        handler(&mut Act { store: &mut self.store }, ScrollDelta { dx, dy, precise: true, phase, local })
    }

    /// The last finger lifted, or the system took the touch away.
    fn touch_over(&mut self, mut session: Session, lifted: bool) {
        let phase = if lifted { GesturePhase::Ended } else { GesturePhase::Cancelled };
        let lead = session.lead();
        self.end_pinches(&mut session, phase);
        self.store.lives.lead = lead;
        let velocity = if lifted { session.tracker.velocity(session.now) } else { (0.0, 0.0) };
        let tapped = lifted && !session.won() && self.taps(&session);
        let scrolled = self.end_route(&mut session, phase, velocity, lead);
        for i in 0..session.candidates.len() {
            if let Some(goal) = session.candidates[i].caught.take()
                && session.candidates[i].stage != Stage::Won
                && let Some(track) = session.candidates[i].gesture().and_then(|g| g.dragging()).cloned()
            {
                // Held for a moment, and let go again: on it goes.
                track.settle(&mut Act { store: &mut self.store }, goal, 0.0);
            }
            if session.candidates[i].stage != Stage::Won || session.route.as_ref().is_some_and(|r| r.pan == Some(i)) {
                continue;
            }
            let (x, y) = session.center;
            match session.candidates[i].claim.clone() {
                Claim::Gesture(..) if session.candidates[i].pinches() => {}
                Claim::Gesture(..) => {
                    let now = session.now;
                    self.pan(&mut session, i, phase, now)
                }
                Claim::Own(handler) => {
                    let path = session.candidates[i].path.clone();
                    self.own_scroll(&path, &handler, (x, y), (0.0, 0.0), ScrollPhase::Ended);
                    if length(velocity) > motion::STOPPED as f32 {
                        self.touches.throws.push(Throw { path, handler, velocity: [velocity.0 as f64, velocity.1 as f64], at: (x, y) });
                    }
                }
                Claim::Follow => {
                    self.touches.by_finger = true;
                    if lifted {
                        self.pointer_button(x, y, Button::Primary, false, 1, Modifiers::NONE);
                    } else {
                        self.cancel_press();
                    }
                    self.input(Input::PointerLeave);
                    self.touches.by_finger = false;
                }
                Claim::Lift => self.drop_at((x, y), lifted, length(sub(session.center, session.start)) > crate::gesture::SLOP),
                Claim::Scroll(_) | Claim::Hold(..) | Claim::Menu => {}
            }
        }
        // Areas that were only held still settle where they are.
        for (path, ..) in session.caught.iter().filter(|(path, ..)| !scrolled.contains(path)) {
            let settle = self.settle_for(path, 0.0);
            if let Some(scroller) = self.scrolls.get_mut(path) {
                scroller.release(0.0, settle);
                self.animating = true;
            }
        }
        self.store.lives.lead = 0.0;
        if session.pointer {
            if lifted && !session.won() {
                self.pointer_tapped(&session);
            }
        } else if tapped {
            self.tapped(&session);
        } else {
            self.unlight(None);
        }
    }

    /// A pointer lifted without moving: two in quick succession on an element
    /// with a double tap are one.
    fn pointer_tapped(&mut self, session: &Session) {
        let double = session.candidates.iter().find_map(|c| match &c.claim {
            Claim::Gesture(_, Gesture { kind: Kind::DoubleTap(handler), .. }) => Some((c.path.clone(), handler.clone())),
            _ => None,
        });
        let Some((path, handler)) = double else { return };
        if length(sub(session.center, session.start)) > crate::gesture::SLOP {
            return;
        }
        let at = session.start;
        let clicks = match &self.touches.pointer_tap {
            Some((ended, place, previous))
                if *previous == path && session.began - ended <= crate::gesture::DOUBLE_TAP && length(sub(at, *place)) < 30.0 =>
            {
                2
            }
            _ => 1,
        };
        if clicks < 2 {
            self.touches.pointer_tap = Some((session.now, at, path));
            return;
        }
        self.touches.pointer_tap = None;
        self.run_handlers();
        let event = Pointer { clicks: 2, ..Pointer::at(at.0, at.1) };
        let event = self.index_of(&path).map_or(event, |index| self.pointer_at(index, event));
        handler(&mut Act { store: &mut self.store }, event);
    }

    fn end_route(&mut self, session: &mut Session, phase: GesturePhase, velocity: (f32, f32), lead: f32) -> Vec<String> {
        let Some(route) = &session.route else { return Vec::new() };
        let (axis, areas, pan) = (route.axis, route.areas.clone(), route.pan);
        let v = -along(axis, velocity);
        // The speed is the pan's while it is away from home, else a scroll
        // area's: the one that can still go that way, or the innermost.
        let away = pan.is_some_and(|i| session.candidates[i].gesture().cloned().is_some_and(|g| g.displaced(&self.store_act()).abs() > 0.5));
        let past = |s: &crate::scroll::Scroller| s.offset.value < 0.0 || s.offset.value > s.max();
        let goes = areas
            .iter()
            .find(|path| self.scrolls.get(*path).is_some_and(past))
            .or_else(|| areas.iter().find(|path| self.scrolls.get(*path).is_some_and(|s| s.room(v) != 0.0)))
            .or(areas.first())
            .filter(|_| !away)
            .cloned();
        for path in &areas {
            let mine = Some(path) == goes.as_ref();
            let mut speed = if mine { v } else { 0.0 };
            // A flick after a flick goes faster than either.
            let before = session.caught.iter().find(|(caught, ..)| caught == path).map_or(0.0, |(.., before)| *before);
            if speed * before > 0.0 && session.now - session.began < CARRY_WITHIN {
                speed += carried(before);
            }
            let mut settle = self.settle_for(path, lead);
            settle.passes = areas.len() > 1;
            if let Some(scroller) = self.scrolls.get_mut(path) {
                scroller.release(speed, settle);
            }
        }
        self.animating = true;
        if let Some(i) = pan {
            let still = Tracker::default();
            let tracker = if away { None } else { Some(std::mem::replace(&mut session.tracker, still)) };
            self.pan(session, i, phase, session.now);
            if let Some(tracker) = tracker {
                session.tracker = tracker;
            }
        }
        areas
    }

    /// A finger tapped: press there, in one piece.
    fn tapped(&mut self, session: &Session) {
        let at = session.tap.as_ref().map_or(session.start, |tap| tap.at);
        let lit = session.tap.as_ref().and_then(|tap| tap.lit.clone());
        let shown = self.touches.lit.is_some();
        self.unlight(lit.filter(|_| !shown));
        let clicks = match self.touches.last_tap {
            Some((time, place, clicks)) if session.began - time <= crate::gesture::DOUBLE_TAP && length(sub(at, place)) < 30.0 => clicks.saturating_add(1),
            _ => 1,
        };
        self.touches.last_tap = Some((session.now, at, clicks));
        let double = session.candidates.iter().find_map(|c| match &c.claim {
            Claim::Gesture(_, Gesture { kind: Kind::DoubleTap(handler), .. }) => Some((c.path.clone(), handler.clone())),
            _ => None,
        });
        if let Some((path, handler)) = double {
            if self.touches.waiting.as_ref().is_some_and(|w| w.path == path) {
                self.touches.waiting = None;
                self.touches.last_tap = None;
                self.run_handlers();
                let event = Pointer { clicks: 2, ..Pointer::at(at.0, at.1) };
                let event = self.index_of(&path).map_or(event, |index| self.pointer_at(index, event));
                handler(&mut Act { store: &mut self.store }, event);
                return;
            }
            self.touches.waiting = Some(Waiting { path, at, clicks, ended: session.now, framed: None });
            return;
        }
        self.press_at(at, clicks);
    }

    fn press_at(&mut self, (x, y): (f32, f32), clicks: u8) {
        self.touches.by_finger = true;
        self.pointer_button(x, y, Button::Primary, true, clicks, Modifiers::NONE);
        self.pointer_button(x, y, Button::Primary, false, clicks, Modifiers::NONE);
        self.input(Input::PointerLeave);
        self.touches.by_finger = false;
    }

    /// The tap that waited for a second one was a tap.
    fn flush_tap(&mut self) {
        if let Some(waiting) = self.touches.waiting.take() {
            self.press_at(waiting.at, waiting.clicks);
        }
    }

    fn menu_at(&mut self, (x, y): (f32, f32)) {
        self.touches.by_finger = true;
        self.pointer_button(x, y, Button::Secondary, true, 1, Modifiers::NONE);
        self.pointer_button(x, y, Button::Secondary, false, 1, Modifiers::NONE);
        self.input(Input::PointerLeave);
        self.touches.by_finger = false;
    }

    /// Lift the drag source or sortable item under a resting finger.
    fn lift_at(&mut self, (x, y): (f32, f32)) {
        let chain = self.chain_at(x, y);
        self.pointer = Some((x, y));
        self.held = Some(Button::Primary);
        self.dnd = self.drag_candidate(&chain, x, y);
        self.touches.lifting = true;
        self.touches.by_finger = true;
        self.input(Input::PointerMove { x, y });
        self.touches.by_finger = false;
        self.touches.lifting = false;
    }

    /// Let go of what a finger lifted. One that never carried it anywhere
    /// asked for its menu, if it has one.
    fn drop_at(&mut self, at: (f32, f32), lifted: bool, carried: bool) {
        self.touches.by_finger = true;
        let source = self.dnd.as_ref().and_then(|dnd| self.index_of(&dnd.source));
        let menu = lifted
            && !carried
            && std::iter::successors(source, |&i| self.nodes[i].parent).any(|i| self.nodes[i].pointer.context.is_some());
        if lifted && !menu {
            self.pointer_button(at.0, at.1, Button::Primary, false, 1, Modifiers::NONE);
        } else {
            self.cancel_press();
        }
        self.input(Input::PointerLeave);
        self.touches.by_finger = false;
        if menu {
            self.menu_at(at);
        }
    }

    /// The pressed look ends; `flash`, which never got to show it, does for
    /// a moment first.
    fn unlight(&mut self, flash: Option<String>) {
        self.touches.lit = flash.map(|path| (path, Some(FLASH)));
    }

    /// The element that shows a finger's press.
    pub(crate) fn finger_pressed(&self) -> Option<usize> {
        self.touches.lit.as_ref().and_then(|(path, _)| self.index_of(path))
    }

    /// Each frame, before handlers: what happens to a finger that rests, and
    /// to elements that scroll themselves after a throw. True while
    /// something of it moves.
    pub(crate) fn step_touches(&mut self, dt: f32) -> bool {
        let mut moving = false;
        if let Some((_, Some(left))) = &mut self.touches.lit {
            *left -= dt.min(1.0 / 60.0);
            moving = true;
            if *left <= 0.0 {
                self.touches.lit = None;
            }
        }
        let clock = self.time;
        if let Some(waiting) = &mut self.touches.waiting {
            let since = clock - *waiting.framed.get_or_insert(clock);
            let second = self.touches.sessions.iter().any(|s| !s.pointer && s.tap.is_some() && s.candidates.iter().any(|c| c.path == waiting.path));
            if since >= crate::gesture::DOUBLE_TAP && !second {
                self.flush_tap();
            }
        }
        for mut session in std::mem::take(&mut self.touches.sessions) {
            session.framed.get_or_insert(clock);
            if !session.won() {
                self.decide(&mut session);
                self.follow_new(&mut session);
            }
            if let Some(tap) = &session.tap
                && let Some(path) = &tap.lit
                && self.touches.lit.is_none()
                && session.rested(clock) >= tap.delay
                && self.taps(&session)
            {
                self.touches.lit = Some((path.clone(), None));
            }
            session.shown = session.moved;
            self.touches.sessions.push(session);
        }
        for mut throw in std::mem::take(&mut self.touches.throws) {
            let step = throw.velocity.map(|v| motion::decelerate(v, motion::DECELERATE, dt as f64));
            throw.velocity = step.map(|s| s.1);
            let d = (step[0].0 as f32, step[1].0 as f32);
            let taken = self.own_scroll(&throw.path, &throw.handler, throw.at, d, ScrollPhase::Momentum);
            if taken.yes() && throw.velocity[0].hypot(throw.velocity[1]) > motion::STOPPED && self.index_of(&throw.path).is_some() {
                self.touches.throws.push(throw);
                moving = true;
            } else {
                self.own_scroll(&throw.path, &throw.handler, throw.at, (0.0, 0.0), ScrollPhase::MomentumEnded);
            }
        }
        moving
    }

    /// Someone won by waiting: they have the finger from where it is.
    fn follow_new(&mut self, session: &mut Session) {
        for c in session.candidates.iter_mut().filter(|c| c.stage == Stage::Won) {
            c.heard = session.center;
        }
    }

    /// The time until something happens to a finger that rests.
    pub(crate) fn touch_wake(&self) -> Option<f32> {
        let waiting = self.touches.waiting.as_ref().map(|w| w.framed.map_or(0.0, |at| at + crate::gesture::DOUBLE_TAP - self.time));
        let resting = self.touches.sessions.iter().filter(|s| !s.won()).flat_map(|s| {
            let rested = s.rested(self.time);
            let due = s.candidates.iter().filter(|c| c.stage == Stage::Possible).filter_map(Candidate::rests);
            let lights = s.tap.iter().filter(|t| t.lit.is_some() && self.touches.lit.is_none()).map(|t| t.delay);
            let framed = s.framed.is_some();
            due.chain(lights).filter(move |at| *at > rested || !framed).map(move |at| if framed { at - rested } else { 0.0 })
        });
        waiting.into_iter().chain(resting).map(|t| t.max(0.0) as f32).min_by(f32::total_cmp)
    }
}

/// What a caught throw adds to the next one, points a second: little when
/// it was slow and as much again when it was fast. The curve is the
/// one Flutter measured on iOS (BSD-3-Clause, see THIRD_PARTY.md).
fn carried(speed: f32) -> f32 {
    (0.000_816 * speed.abs().powf(1.967)).min(40_000.0).copysign(speed)
}
