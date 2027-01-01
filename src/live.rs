//! Numbers that move without a build.
//!
//! A [`Live`] is declared by name like a state, but nothing rebuilds when it
//! changes: elements bind their place, size and look to it
//! ([`El::bind`](crate::El::bind)), and paint reads it. A finger sets it, a
//! spring takes it over at the finger's speed, and another finger catches it
//! on the way, all without running a view.
//!
//! ```
//! # use secant::prelude::*;
//! fn sheet(cx: &mut Cx) -> El {
//!     let y = cx.live("y", 400.0);
//!     stack().fill_width().fill_height()
//!         // One number, many looks: the page dims as the sheet comes up.
//!         .child(el().inset(0.0).fill(Paint::black(0.4)).bind(Prop::Opacity, y.map([400.0, 0.0], [0.0, 1.0])))
//!         .child(
//!             column().fill_width().height(400.0).fill(Tok::Raised)
//!                 .bind(Prop::Y, y)
//!                 .gesture(Gesture::drag(y, PanAxis::Vertical).snap([0.0, 400.0])),
//!         )
//! }
//! ```

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::device::KeyboardDismiss;
use crate::motion::{self, Spring, Sprung};
use crate::store::{Act, Cx, Dep, Reads, Store, Writes};
use crate::theme::Paint;

/// The longest first step of a motion: time the host spent idle before it
/// began is not part of it.
const FIRST_STEP: f32 = 1.0 / 60.0;

/// A handle to one live number, made with [`Cx::live`]. Copy it into
/// handlers and bindings freely.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    pub(crate) id: u64,
    /// `None`: [`motion::THROW`] with speed, [`motion::SETTLE`] without.
    pub(crate) spring: Option<Spring>,
}

/// What a live number is doing by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Going {
    /// Nothing, or following a finger.
    Still,
    Spring { target: f32, spring: Spring, rest: f32 },
    /// Thrown, slowing down; past an end of `within` it springs back to it.
    Thrown { rate: f64, within: [f32; 2] },
}

pub(crate) struct LiveCell {
    at: Sprung,
    going: Going,
    /// Seconds of the first step the finger already moved it (see
    /// [`Lives::lead`]); `None` once under way.
    lead: Option<f32>,
    arrived: Option<Box<dyn FnOnce(&mut Act)>>,
}

/// What a view picked from a live value: it is built again when it differs.
pub(crate) struct Watch {
    same: Rc<dyn Fn(&Store) -> bool>,
    pub(crate) build: u64,
}

/// Every live value that is moving, and who watches.
#[derive(Default)]
pub(crate) struct Lives {
    moving: Vec<u64>,
    /// One was set since the last frame.
    touched: bool,
    pub(crate) watches: RefCell<HashMap<u64, Watch>>,
    next_watch: std::cell::Cell<u64>,
    /// While a release handler runs: how much of the coming frame the
    /// finger's last movement already covers. What is thrown starts after
    /// it, so the frame it is let go in shows one frame of movement, not two.
    pub(crate) lead: f32,
    /// The open one of each swipe group: its value, and its element.
    pub(crate) open: HashMap<Rc<str>, (Live, String)>,
}

impl Lives {
    pub(crate) fn awake(&self) -> bool {
        self.touched || !self.moving.is_empty()
    }
}

impl Live {
    /// This value, going by `spring` from here on instead of
    /// [`THROW`](motion::THROW) when it is let go with speed and
    /// [`SETTLE`](motion::SETTLE) when not.
    pub fn spring(mut self, spring: Spring) -> Live {
        self.spring = Some(spring);
        self
    }

    /// Where it is now. Reading it in a view does not subscribe the view:
    /// bind it ([`El::bind`](crate::El::bind)), or build on what it means
    /// with [`Live::select`].
    pub fn get(self, from: &impl Reads) -> f32 {
        self.cell(from.store()).map_or(0.0, |cell| cell.at.value)
    }

    /// How fast it is going, per second.
    pub fn velocity(self, from: &impl Reads) -> f32 {
        self.cell(from.store()).map_or(0.0, |cell| cell.at.velocity)
    }

    /// Where it will come to rest: its spring's target, or itself.
    pub fn target(self, from: &impl Reads) -> f32 {
        self.cell(from.store()).map_or(0.0, |cell| match cell.going {
            Going::Spring { target, .. } => target,
            _ => cell.at.value,
        })
    }

    /// Whether it is moving by itself.
    pub fn moving(self, from: &impl Reads) -> bool {
        self.moving_in(from.store())
    }

    pub(crate) fn moving_in(self, store: &Store) -> bool {
        self.cell(store).is_some_and(|cell| cell.going != Going::Still)
    }

    fn cell(self, store: &Store) -> Option<&LiveCell> {
        store.get_ref::<LiveCell>(self.id)
    }

    fn change(self, store: &mut Store, change: impl FnOnce(&mut LiveCell)) {
        store.lives.touched = true;
        let lead = store.lives.lead;
        let Some(cell) = store.slot_mut::<LiveCell>(self.id) else { return };
        cell.arrived = None;
        change(cell);
        cell.lead = Some(lead);
        let going = cell.going != Going::Still;
        let moving = &mut store.lives.moving;
        moving.retain(|id| *id != self.id);
        if going {
            moving.push(self.id);
        }
    }

    /// Put it at `value`, now: what a finger does. Whatever it was doing by
    /// itself stops.
    pub fn set(self, to: &mut impl Writes, value: f32) {
        if value.is_finite() {
            self.change(to.store_mut(), |cell| {
                cell.at = Sprung::at(value);
                cell.going = Going::Still;
            });
        }
    }

    /// Let it go: from where it is, starting at `velocity` (per second),
    /// it springs to `target`.
    pub fn spring_to(self, to: &mut impl Writes, target: f32, velocity: f32) {
        if !target.is_finite() {
            return;
        }
        let store = to.store_mut();
        let still = store.reduced_motion;
        self.change(store, |cell| {
            cell.at.velocity = if velocity.is_finite() { velocity } else { 0.0 };
            let spring = self.spring.unwrap_or(if cell.at.velocity == 0.0 { motion::SETTLE } else { motion::THROW });
            let span = (target - cell.at.value).abs().max(cell.at.velocity.abs() * 0.1);
            cell.going = Going::Spring { target, spring, rest: (span * 5e-4).clamp(1e-5, 0.05) };
            if still {
                // Less motion: it is there at once, and still arrives.
                cell.at = Sprung::at(target);
            }
        });
    }

    /// Change its mind: spring to `target` at the speed it already has.
    pub fn animate_to(self, to: &mut impl Writes, target: f32) {
        let velocity = self.cell(to.store_mut()).map_or(0.0, |cell| cell.at.velocity);
        self.spring_to(to, target, velocity);
    }

    /// Throw it at `velocity`: it slows as a scroll view does, and springs
    /// back to an end of `within` it runs past.
    pub fn throw(self, to: &mut impl Writes, velocity: f32, within: [f32; 2]) {
        if !velocity.is_finite() {
            return;
        }
        let store = to.store_mut();
        if store.reduced_motion {
            let at = self.cell(store).map_or(0.0, |cell| cell.at.value);
            return self.spring_to_in(store, at.clamp(within[0].min(within[1]), within[1].max(within[0])));
        }
        let within = [within[0].min(within[1]), within[0].max(within[1])];
        self.change(store, |cell| {
            cell.at.velocity = velocity;
            cell.going = Going::Thrown { rate: motion::DECELERATE, within };
        });
    }

    fn spring_to_in(self, store: &mut Store, target: f32) {
        self.spring_to(&mut Act { store }, target, 0.0);
    }

    /// Run `then` once, when the motion it is on now arrives. Not run when
    /// something else takes the value first (a finger catching a sheet on
    /// its way out keeps the sheet).
    pub fn then(self, to: &mut impl Writes, then: impl FnOnce(&mut Act) + 'static) {
        if let Some(cell) = to.store_mut().slot_mut::<LiveCell>(self.id)
            && cell.going != Going::Still
        {
            cell.arrived = Some(Box::new(then));
        }
    }

    /// Build on what the value means, not on the value: the view runs again
    /// only when `pick` comes out different (an icon that changes once the
    /// row is pulled far enough).
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn hint(cx: &mut Cx, x: Live) -> El {
    ///     let far = x.select(cx, |x| x < -120.0);
    ///     text(if far { "Release to delete" } else { "Delete" })
    /// }
    /// ```
    pub fn select<R: PartialEq + 'static>(self, cx: &Cx, pick: impl Fn(f32) -> R + 'static) -> R {
        let seen = pick(self.get(cx));
        let lives = &cx.store.lives;
        let slot = lives.next_watch.get();
        lives.next_watch.set(slot + 1);
        cx.reads.borrow_mut().push(Dep::Live(slot));
        let was = pick(self.get(cx));
        let same = Rc::new(move |store: &Store| self.cell(store).is_none_or(|cell| pick(cell.at.value) == was));
        lives.watches.borrow_mut().insert(slot, Watch { same, build: cx.store.build });
        seen
    }
}

impl Cx<'_> {
    /// Declare a named [`Live`] number in the current scope, starting at
    /// `init` the first time.
    pub fn live(&mut self, name: &str, init: f32) -> Live {
        let path = self.named(name);
        let cell = || LiveCell { at: Sprung::at(init), going: Going::Still, lead: None, arrived: None };
        Live { id: self.store.declare(path, cell), spring: None }
    }
}

impl crate::Ui {
    /// Move every live value by `dt`. Returns whether any still moves; what
    /// waited for one to arrive runs before the build.
    pub(crate) fn step_lives(&mut self, dt: f32) -> bool {
        if !self.store.lives.awake() {
            return false;
        }
        self.store.lives.touched = false;
        let mut arrived = Vec::new();
        for id in std::mem::take(&mut self.store.lives.moving) {
            let Some(cell) = self.store.slot_mut::<LiveCell>(id) else { continue };
            if cell.step(dt) {
                self.store.lives.moving.push(id);
            } else {
                arrived.extend(cell.arrived.take());
            }
        }
        for then in arrived {
            then(&mut Act { store: &mut self.store });
        }
        let changed: Vec<u64> = {
            let watches = self.store.lives.watches.borrow();
            watches.iter().filter(|(_, watch)| !(watch.same)(&self.store)).map(|(slot, _)| *slot).collect()
        };
        self.store.dirty |= !changed.is_empty();
        self.store.changed.extend(changed.into_iter().map(Dep::Live));
        self.store.lives.awake()
    }
}

impl LiveCell {
    fn step(&mut self, dt: f32) -> bool {
        let dt = match self.lead.take() {
            Some(lead) => (dt.min(FIRST_STEP) - lead).max(0.0),
            None => dt,
        };
        match self.going {
            Going::Still => false,
            Going::Spring { target, spring, rest } => {
                let moving = self.at.step(target, spring, dt, rest);
                if !moving {
                    self.going = Going::Still;
                }
                moving
            }
            Going::Thrown { rate, within } => {
                let v = self.at.velocity as f64;
                let (dx, left) = motion::decelerate(v, rate, dt as f64);
                self.at = Sprung { value: (self.at.value as f64 + dx) as f32, velocity: left as f32 };
                let home = self.at.value.clamp(within[0], within[1]);
                if home != self.at.value {
                    self.going = Going::Spring { target: home, spring: motion::RETURN, rest: 0.05 };
                } else if self.at.velocity.abs() < motion::STOPPED as f32 {
                    self.at.velocity = 0.0;
                    self.going = Going::Still;
                    return false;
                }
                true
            }
        }
    }
}

/// Reads live values and scroll offsets for a [`Driver`].
pub struct Values<'a> {
    pub(crate) store: &'a Store,
    pub(crate) scrolls: &'a HashMap<String, crate::scroll::Scroller>,
}

impl crate::store::sealed::Sealed for Values<'_> {}
impl Reads for Values<'_> {
    #[allow(private_interfaces)]
    fn store(&self) -> &Store {
        self.store
    }
}

impl Values<'_> {
    /// Where `live` is now.
    pub fn get(&self, live: Live) -> f32 {
        live.get(self)
    }

    /// How far the scroll area with this label or key is scrolled, in
    /// points: below 0 while it is pulled past its start.
    pub fn scrolled(&self, target: &str) -> f32 {
        let named = |path: &str| path == target || path.strip_suffix(target).is_some_and(|rest| rest.ends_with('/'));
        let areas = &self.store.scroll_areas;
        let area = areas.iter().find(|a| named(&a.path)).or_else(|| areas.iter().find(|a| a.label.as_deref() == Some(target)));
        area.and_then(|a| self.scrolls.get(&a.path)).map_or(0.0, |s| s.offset.value)
    }
}

/// A number worked out from live values each time a frame is painted: what
/// an element is bound to. A [`Live`] is one as it is; [`Drive`] derives
/// others from it.
#[derive(Clone)]
pub struct Driver(Rc<dyn Fn(&Values) -> f32>);

impl Driver {
    /// Any function of any number of live values.
    pub fn new(of: impl Fn(&Values) -> f32 + 'static) -> Driver {
        Driver(Rc::new(of))
    }

    /// How far a scroll area is scrolled ([`Values::scrolled`]): a title
    /// that shrinks as its list goes up.
    pub fn scroll(target: impl Into<String>) -> Driver {
        let target = target.into();
        Driver::new(move |values| values.scrolled(&target))
    }

    pub(crate) fn read(&self, values: &Values) -> f32 {
        let v = (self.0)(values);
        if v.is_finite() { v } else { 0.0 }
    }
}

impl std::fmt::Debug for Driver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Driver")
    }
}

impl From<Live> for Driver {
    fn from(live: Live) -> Driver {
        Driver::new(move |values| values.get(live))
    }
}

/// Deriving one number from another: many looks from one finger.
pub trait Drive: Into<Driver> + Sized {
    /// Any function of it.
    fn with(self, of: impl Fn(f32) -> f32 + 'static) -> Driver {
        let Driver(from) = self.into();
        Driver(Rc::new(move |values| of(from(values))))
    }

    /// Where it is between the two numbers of `from`, said between the two
    /// of `to`, and held at them outside: `y.map([0.0, 300.0], [1.0, 0.0])`.
    fn map(self, from: [f32; 2], to: [f32; 2]) -> Driver {
        self.with(move |v| to[0] + (to[1] - to[0]) * share(v, from).clamp(0.0, 1.0))
    }

    /// [`map`](Drive::map) that goes on past both ends, so an overshoot
    /// shows.
    fn map_on(self, from: [f32; 2], to: [f32; 2]) -> Driver {
        self.with(move |v| to[0] + (to[1] - to[0]) * share(v, from))
    }

    /// Kept from `lo` to `hi`.
    fn clamp(self, lo: f32, hi: f32) -> Driver {
        self.with(move |v| v.max(lo).min(hi))
    }

    /// Free from `lo` to `hi`, and past them held back as a scroll view
    /// `size` long holds back.
    fn rubber_band(self, lo: f32, hi: f32, size: f32) -> Driver {
        self.with(move |v| {
            let at = v.max(lo).min(hi);
            at + motion::rubber_band(v - at, size)
        })
    }

    /// Both added.
    fn plus(self, other: impl Into<Driver>) -> Driver {
        let (Driver(a), Driver(b)) = (self.into(), other.into());
        Driver(Rc::new(move |values| a(values) + b(values)))
    }
}

impl Drive for Live {}
impl Drive for Driver {}

fn share(v: f32, [a, b]: [f32; 2]) -> f32 {
    if (b - a).abs() < 1e-9 { if v < a { 0.0 } else { 1.0 } } else { (v - a) / (b - a) }
}

/// What of an element a [`Driver`] moves ([`El::bind`](crate::El::bind)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    /// Points right of and below its place, on top of its own
    /// `.translate(..)`.
    X,
    Y,
    /// Times its own size, about its `.origin(..)`.
    Scale,
    ScaleX,
    ScaleY,
    /// Degrees clockwise.
    Rotate,
    /// Times its own opacity. At 0 it takes no touch or pointer.
    Opacity,
    /// Its box, in points. What is inside keeps the layout it has.
    Width,
    Height,
    /// Every corner's radius.
    Radius,
    /// Its backdrop's blur.
    Blur,
}

#[derive(Clone)]
pub(crate) enum Bind {
    Number(Prop, Driver),
    Fill(Driver, [Paint; 2]),
    Ink(Driver, [Paint; 2]),
}

/// One end of a scrubbed shared element.
#[derive(Clone)]
pub(crate) struct Hero {
    pub(crate) id: Rc<str>,
    /// On the destination: how far along it is, 0 at the source.
    pub(crate) along: Option<Driver>,
}

/// What an element has for fingers and live values, apart from its
/// gestures.
#[derive(Clone, Default)]
pub(crate) struct Bound {
    pub(crate) binds: Vec<Bind>,
    pub(crate) hero: Option<Hero>,
    pub(crate) snap: Option<crate::gesture::Snap>,
    pub(crate) fast: bool,
    pub(crate) keeps_place: bool,
    /// Where a scroll area starts out, from its content's start.
    pub(crate) starts_at: f32,
    pub(crate) puts_away: KeyboardDismiss,
}

/// The place and look its bindings give an element this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moved {
    pub(crate) translate: [f32; 2],
    pub(crate) scale: [f32; 2],
    pub(crate) rotate: f32,
    pub(crate) size: [Option<f32>; 2],
    pub(crate) opacity: f32,
    pub(crate) radius: Option<f32>,
    pub(crate) blur: Option<f32>,
}

impl Bound {
    pub(crate) fn moved(&self, values: &Values) -> Moved {
        let mut out = Moved { translate: [0.0; 2], scale: [1.0; 2], rotate: 0.0, size: [None; 2], opacity: 1.0, radius: None, blur: None };
        for bind in &self.binds {
            let Bind::Number(prop, driver) = bind else { continue };
            let v = driver.read(values);
            match prop {
                Prop::X => out.translate[0] += v,
                Prop::Y => out.translate[1] += v,
                Prop::Scale => out.scale = out.scale.map(|s| s * v),
                Prop::ScaleX => out.scale[0] *= v,
                Prop::ScaleY => out.scale[1] *= v,
                Prop::Rotate => out.rotate += v,
                Prop::Opacity => out.opacity *= v.clamp(0.0, 1.0),
                Prop::Width => out.size[0] = Some(v.max(0.0)),
                Prop::Height => out.size[1] = Some(v.max(0.0)),
                Prop::Radius => out.radius = Some(v.max(0.0)),
                Prop::Blur => out.blur = Some(v.max(0.0)),
            }
        }
        out
    }

    fn colors(&self, values: &Values, ink: bool) -> Option<(f32, [Paint; 2])> {
        self.binds.iter().rev().find_map(|bind| match (bind, ink) {
            (Bind::Fill(t, ends), false) | (Bind::Ink(t, ends), true) => Some((t.read(values).clamp(0.0, 1.0), *ends)),
            _ => None,
        })
    }

    pub(crate) fn fill(&self, values: &Values) -> Option<(f32, [Paint; 2])> {
        self.colors(values, false)
    }

    pub(crate) fn ink(&self, values: &Values) -> Option<(f32, [Paint; 2])> {
        self.colors(values, true)
    }
}
