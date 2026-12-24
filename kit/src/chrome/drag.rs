//! Dragging in the sidebar:
//!
//! * The ghost: a full-width clone of the row on the panels' opaque plate,
//!   riding the pointer up and down but staying over the rows. It lifts as
//!   the drag starts (2% larger about its centre, the page card's shadow
//!   arriving, ease-out over 120 ms). Over the favourites it turns into the
//!   tile it would become (120 ms, ease-out cubic): the plate shrinks to a
//!   tile centred on the pointer, the title fades over the first 40%, the
//!   favicon travels to the middle. A favourite dragged out turns into a
//!   row the same way.
//! * No insertion line: the slot under the pointer opens a room one row
//!   pitch tall on the layout spring (response 0.265 s, damping 0.91),
//!   every other slot closing on the same spring, and the lifted row's seat
//!   folds shut on it as the row rises into the ghost (reopening if the
//!   drag is cancelled).
//! * Landing: let go, the ghost springs (on the same layout spring) onto
//!   the place it was dropped, the room held open and the seat folded
//!   until the list shows the move (at most 400 ms), then ghost and row
//!   swap in one frame, the row arriving with no grow and leaving no
//!   collapse. Cancelled, it flies home.
//! * Haptics: one gateway ([`retarget`]) holds the drag's one
//!   [`DropAim`], and only a new place a drop would land taps. The lift
//!   and the drop are silent, the lifted row's own two slots are one
//!   place, and a few points of hysteresis keep a boundary from chattering.
//!
//! What the person is doing is presentation, so the kit keeps it
//! ([`ChromeDrag`]); the app hears only drops.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;
use secant::theme::Theme;
use secant::{DragSource, Ghost};

use super::spacing::{ICON, ICON_GAP, ROW_GAP, ROW_HEIGHT, ROW_LEAD, TILE_HEIGHT};
use super::{Glyph, mark};

/// How much larger a fully lifted ghost is than what it lifted off.
const LIFT_SCALE: f32 = 0.02;
/// How long the lift takes.
const LIFT: f64 = 0.120;
/// How long the ghost settles its plate, border, shadow, and lift scale back
/// into the steady-state row/tile look on landing.
const SETTLE: f64 = 0.180;
/// How long the row-to-tile morph takes.
const MORPH: f64 = 0.120;
/// Over the first this much of the morph, the title fades out.
const TITLE_GONE: f32 = 0.4;
/// The tile the ghost becomes: the narrowest favourite tile.
pub(crate) const GHOST_TILE_WIDTH: f32 = 54.0;
const TILE_RADIUS: f32 = 11.0;
const ROW_RADIUS: f32 = 8.5;
/// One row and the list's gap: the room a slot opens.
pub(crate) const PITCH: f32 = ROW_HEIGHT + ROW_GAP;

/// The layout spring: response 0.265 s, damping ratio 0.91.
const RESPONSE: f32 = 0.265;
const DAMPING: f32 = 0.91;
/// At rest within a quarter point.
const REST: f32 = 0.25;

/// Where a drop under the pointer would land now: the one fact a sidebar
/// drag's look is derived from (the open room, the lit folder or header,
/// the ghost's tile form, the favourites' landing well), and the only one
/// its haptics answer to. Holes are canonical: the lifted row's own place
/// (the slot before it and the one after) is one hole, its home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropAim {
    /// Between the rows of the list (or folder) `list`: before row `hole`,
    /// or at its end. A space's header is the top of its Saved list.
    Slot { list: String, hole: usize },
    /// Into the folder `folder`, at its end.
    Into { folder: String },
    /// Onto row `row` of `list`, the dropped row taking its `side`.
    Onto { list: String, row: usize, side: super::OntoSide },
    /// Into the favourites, at `slot`.
    Favorite { slot: usize },
    /// Onto the page's drop zone `zone` (outside the sidebar).
    Page { zone: usize },
}

/// What a drag in the sidebar is doing, as the kit shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChromeDrag {
    /// Where a drop would land now ([`retarget`] is its one gateway).
    pub target: Option<DropAim>,
    /// The last place a tap was played for: the lifted row's home when the
    /// drag begins, and kept while no place is aimed at, so leaving and
    /// coming back (or letting go nowhere) is silent.
    snapped: Option<DropAim>,
    /// `snapped` has been set from the drag's home.
    seeded: bool,
    /// The last slot aimed at in a list, kept while a drop onto one of its
    /// rows is engaged, so no row moves out from under the pointer.
    held_room: Option<(String, usize)>,
    /// A drop just landed: rooms and seats let go at once (but those its
    /// ghost is landing in).
    pub landed: bool,
    /// What the target that just lost the drag was aiming at, for the one
    /// taking over in the same breath.
    left: Option<LeftAim>,
    /// The row whose middle band the pointer rests on (a drop onto a row,
    /// [`RowList::on_drop_onto`](super::RowList::on_drop_onto)).
    pub middle: Option<Middle>,
    /// The list row the pointer was last over: a boundary's hysteresis
    /// holds only for the row it was crossed in.
    pub under: Option<(String, usize)>,
    /// The last drop's ghost landing, until the next drag lifts.
    pub landing: Option<Landing>,
    /// The folder that just absorbed a dropped item (`(folder_title, at)`),
    /// driving its tactile catch-pulse & `+1` confirmation animation.
    pub absorbed: Option<(String, f64)>,
    /// What one build tells the ghost built after it.
    pub live: Rc<DragLive>,
}

/// What the parts tell the ghost within one build (the ghost is built
/// after them).
#[derive(Debug, Default, PartialEq)]
pub(crate) struct DragLive {
    /// The width of the favourites' landing well, when one is open.
    pub well_width: Cell<f32>,
    /// Size of the destination card, independent of its pointer hit zone.
    pub page_size: Cell<Option<[f32; 2]>>,
    /// Where the ghost's box is kept while the drag is on
    /// ([`ghost_within`]).
    pub within: Cell<Option<[f32; 4]>>,
}

impl ChromeDrag {
    /// The room a list opens: its aimed slot, or (while a drop onto one of
    /// its rows is engaged) the slot it last aimed at.
    pub fn room(&self) -> Option<(&str, usize)> {
        match &self.target {
            Some(DropAim::Slot { list, hole }) => Some((list.as_str(), *hole)),
            Some(DropAim::Onto { list, .. }) => self.held_room.as_ref().filter(|(l, _)| l == list).map(|(l, h)| (l.as_str(), *h)),
            _ => None,
        }
    }

    /// The pointer is over the favourites: a tab's ghost is a tile.
    pub fn over_favorites(&self) -> bool {
        matches!(self.target, Some(DropAim::Favorite { .. }))
    }
}

/// A drop's ghost landing (where the dropped row goes, until the list
/// shows it there).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Landing {
    pub serial: u64,
    /// Where it went.
    pub to: DropAim,
    /// The dragged element as its drag began (where it came from).
    pub from: Option<DragSource>,
    /// When it was let go.
    pub at: f64,
    /// The list it went to shows it there now (set by that list's build).
    pub reflected: Rc<Cell<bool>>,
}

impl Landing {
    /// The list (or the favourites, `None`) it lands in, and the hole.
    pub fn place(&self) -> Option<(Option<&str>, usize)> {
        match &self.to {
            DropAim::Slot { list, hole } => Some((Some(list.as_str()), *hole)),
            DropAim::Favorite { slot } => Some((None, *slot)),
            _ => None,
        }
    }
}

/// How long a landed ghost and its open room wait for the host to show
/// the move before letting go.
pub(crate) const LAND_TIMEOUT: f64 = 0.4;

/// How long after a drop its record still says something to the lists.
pub(crate) const LANDED: f64 = 1.0;

/// The time, for a list's motion. The list's view depends on it only while a
/// drag or what follows one is timed by it. What moves by itself asks for its
/// frames (`animate_while`), so at rest a list is not built again because a
/// clock somewhere else runs.
pub(super) fn motion_now(cx: &mut Cx) -> f64 {
    let now = cx.peek_now();
    let drag = cx.read::<ChromeDrag>();
    let recent = |at: f64| now - at < LANDED;
    let timed = drag.landing.as_ref().is_some_and(|l| recent(l.at)) || drag.absorbed.as_ref().is_some_and(|(_, at)| recent(*at));
    if timed || cx.drag_source().is_some() || cx.drag_landing().is_some() { cx.now() } else { now }
}

/// The pointer over the middle band of row `row` of the list `list`;
/// `dwelled` once it has stayed there [`ONTO_DWELL`], so passing over rows
/// during a reorder never engages a drop onto one. `side` is the half of
/// the engaged row the pointer is over (none until it has crossed the
/// engaged band): the slot opens there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Middle {
    pub list: String,
    pub row: usize,
    pub dwelled: bool,
    pub side: Option<super::OntoSide>,
}

/// A row's middle band, as fractions of its height: above and below it a
/// drop reorders.
pub(crate) const ONTO_BAND: (f32, f32) = (0.22, 0.78);
/// How long the pointer stays in a row's middle band before a drop onto
/// the row engages.
pub(crate) const ONTO_DWELL: f64 = 0.090;
const ONTO_TIMER: &str = "kit-onto-dwell";
/// How far past a boundary between two places the pointer goes before the
/// aim crosses it (back and forth on the line is one place).
pub(crate) const HYSTERESIS: f32 = 3.0;

/// The pointer moved over row `row` of `list`, `local_y` down it: in its
/// middle band it starts (or keeps) the dwell; elsewhere it ends it.
pub(crate) fn over_row(act: &mut Act, list: &str, row: usize, local_y: f32) {
    let (top, bottom) = (ROW_HEIGHT * ONTO_BAND.0, ROW_HEIGHT * ONTO_BAND.1);
    if !(top..=bottom).contains(&local_y) {
        clear_middle(act);
        return;
    }
    let same = act.read::<ChromeDrag>().middle.as_ref().is_some_and(|m| m.list == list && m.row == row);
    if same {
        return;
    }
    let middle = Middle { list: list.to_string(), row, dwelled: false, side: None };
    act.update::<ChromeDrag>(|d| d.middle = Some(middle.clone()));
    act.after(ONTO_TIMER, ONTO_DWELL, move |act| {
        let waiting = act.read::<ChromeDrag>().middle.as_ref().is_some_and(|m| m.list == middle.list && m.row == middle.row && !m.dwelled);
        if waiting {
            act.update::<ChromeDrag>(|d| {
                if let Some(m) = d.middle.as_mut() {
                    m.dwelled = true;
                }
            });
        }
    });
}

/// The pointer is over the `side` half of the engaged row `row` of
/// `list`: its slot opens there, and a drop gives the dropped row that
/// side. A place of its own: one tap as it engages or changes side, none
/// as the pointer moves within it. Any insertion room stays as it stood,
/// so no row moves out from under the pointer.
pub(crate) fn aim_onto(act: &mut Act, list: &str, row: usize, side: super::OntoSide) {
    let moved = act.read::<ChromeDrag>().middle.as_ref().is_some_and(|m| m.side != Some(side));
    if moved {
        act.update::<ChromeDrag>(|d| {
            if let Some(m) = d.middle.as_mut() {
                m.side = Some(side);
            }
        });
    }
    retarget(act, Some(DropAim::Onto { list: list.to_string(), row, side }));
}

/// The pointer is over no row's middle band.
pub(crate) fn clear_middle(act: &mut Act) {
    if act.read::<ChromeDrag>().middle.is_some() {
        act.update::<ChromeDrag>(|d| d.middle = None);
    }
}

/// A target's aim as it let the drag go, at host time `at`.
#[derive(Clone, Debug, PartialEq)]
struct LeftAim {
    at: f64,
    target: Option<DropAim>,
    held_room: Option<(String, usize)>,
}

/// A haptic the chrome asks for while dragging: each new place a drop would
/// land (a zone or a slot). A drag lifts and lands silently, and taps only
/// when it snaps to a place it was not at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragFeel {
    /// A drop would land somewhere new (macOS's `Alignment` feedback).
    Align,
}

/// Where the chrome's drag haptics go: provide one
/// (`ui.provide(DragHaptics::new(..))`) and the host plays each.
#[derive(Clone, Default)]
pub struct DragHaptics(Option<Rc<dyn Fn(&mut Act, DragFeel)>>);

impl DragHaptics {
    pub fn new(play: impl Fn(&mut Act, DragFeel) + 'static) -> Self {
        DragHaptics(Some(Rc::new(play)))
    }
}

/// Ask the host for a drag haptic, if it listens.
pub(crate) fn feel(act: &mut Act, what: DragFeel) {
    if let Some(play) = act.read::<DragHaptics>().0.clone() {
        play(act, what);
    }
}

/// Record that `folder` just absorbed a dropped row so it can play its
/// catch-pulse and `+1` confirmation immediately on release (silently:
/// a landing has no tap).
pub(crate) fn folder_absorbed(act: &mut Act, folder: &str) {
    let at = act.now();
    let name = folder.to_string();
    act.update::<ChromeDrag>(|d| d.absorbed = Some((name.clone(), at)));
}

/// Where a drop would land now: the one gateway to the drag's aim. A tap
/// plays only when it snaps to a place other than the last one it tapped
/// for (the drag's home to begin with); losing the aim (`None`) is silent
/// and keeps that place, so coming back to it is silent too.
pub fn retarget(act: &mut Act, next: Option<DropAim>) {
    retarget_from(act, next, None);
}

/// [`retarget`] from a target that knows the drag's home (the lifted
/// row's own hole): the first aim of a drag measures from there.
pub(crate) fn retarget_from(act: &mut Act, next: Option<DropAim>, home: Option<DropAim>) {
    let d = act.read::<ChromeDrag>();
    let seed = !d.seeded;
    if d.target == next && !seed {
        return;
    }
    let snapped = if seed { home.clone() } else { d.snapped.clone() };
    let tap = next.is_some() && next != snapped;
    let changed = d.target != next;
    act.update::<ChromeDrag>(|d| {
        if seed {
            d.seeded = true;
            d.snapped = home;
        }
        if changed {
            match &next {
                Some(DropAim::Slot { list, hole }) => d.held_room = Some((list.clone(), *hole)),
                Some(DropAim::Onto { .. }) => {}
                _ => d.held_room = None,
            }
            d.target = next.clone();
            d.landed = false;
        }
        if tap {
            d.snapped = next.clone();
        }
    });
    if tap {
        feel(act, DragFeel::Align);
    }
}

/// Where a drop under the pointer would land now, for parts outside the
/// kit that show it (a page's drop zones light by it).
pub fn drop_aim(cx: &mut Cx) -> Option<DropAim> {
    cx.read::<ChromeDrag>().target.clone()
}

/// Keep the chrome's drag ghosts' boxes inside `rect` (`[x, y, width,
/// height]`; an infinite extent holds only its finite edge): a sidebar's
/// ghost never rides up over its traffic lights or down over its footer.
/// Say it each build of the part that holds the rows; `None` frees it.
pub fn ghost_within(cx: &mut Cx, rect: Option<[f32; 4]>) {
    cx.read::<ChromeDrag>().live.within.set(rect);
}

/// Supply the final page bounds for this build's aimed drop. During a
/// reveal the visible clip can be much smaller than the destination.
pub fn page_ghost_size(cx: &mut Cx, width: f32, height: f32) {
    let scale = (0.21_f32).max(100. / width.min(height).max(1.)).min(264. / width.max(height).max(1.));
    cx.read::<ChromeDrag>().live.page_size.set(Some([width * scale, height * scale]));
}

/// [`drop_aim`] from a handler: a target leaving the drag lets the aim go
/// only when it is its own.
pub fn aimed(act: &mut Act) -> Option<DropAim> {
    act.read::<ChromeDrag>().target.clone()
}

/// A drag lifted: a new drag, measured afresh (silently: a lift has
/// no tap).
pub(crate) fn lifted(act: &mut Act) {
    act.update::<ChromeDrag>(|d| {
        let live = d.live.clone();
        *d = ChromeDrag { live, ..ChromeDrag::default() };
        d.live.well_width.set(0.0);
        d.live.page_size.set(None);
    });
}

/// A target lost the drag: its aim goes unless another target takes over
/// in the same batch of handlers ([`keep_aim`]).
pub(crate) fn leave_aim(act: &mut Act) {
    let at = act.now();
    let (target, held_room) = {
        let d = act.read::<ChromeDrag>();
        (d.target.clone(), d.held_room.clone())
    };
    if target.is_some() {
        act.update::<ChromeDrag>(|d| d.left = Some(LeftAim { at, target: target.clone(), held_room: held_room.clone() }));
    }
    retarget(act, None);
}

/// A target took the drag from the one that just left: the aim carries
/// over as it was (silently: nothing a drop would do has changed), until
/// the pointer moves and the target says where it aims.
pub(crate) fn keep_aim(act: &mut Act) {
    let now = act.now();
    let Some(left) = act.read::<ChromeDrag>().left.clone().filter(|l| l.at == now) else { return };
    act.update::<ChromeDrag>(|d| {
        d.left = None;
        d.held_room = left.held_room.clone();
    });
    retarget(act, left.target);
}

/// A drop landed on `to`: the aim goes, and the ghost lands there (the
/// list it went to keeps its room open until it shows the move, at most
/// [`LAND_TIMEOUT`]).
pub(crate) fn landed_on(act: &mut Act, to: Option<DropAim>) {
    let at = act.now();
    let from = act.drag_landing();
    act.update::<ChromeDrag>(|d| {
        let serial = d.landing.as_ref().map_or(1, |l| l.serial + 1);
        d.landing = to.map(|to| Landing { serial, to, from, at, reflected: Rc::new(Cell::new(false)) });
        d.landed = true;
        d.target = None;
        d.held_room = None;
        d.left = None;
        d.middle = None;
    });
    if act.read::<ChromeDrag>().landing.is_some() {
        act.land_ghost();
    }
}

/// A drop landed somewhere the kit does not show it arriving.
pub(crate) fn landed(act: &mut Act) {
    landed_on(act, None);
}

pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// A spring toward a target, integrated against the host clock:
/// semi-implicit Euler in 4 ms steps, at most 64 ms
/// a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sprung {
    pub value: f32,
    velocity: f32,
    target: f32,
}

impl Sprung {
    pub fn at(value: f32) -> Self {
        Sprung { value, velocity: 0.0, target: value }
    }

    pub fn aim(&mut self, target: f32) {
        self.target = target;
    }

    pub fn jump(&mut self, value: f32) {
        *self = Sprung::at(value);
    }

    pub fn at_rest(&self) -> bool {
        (self.value - self.target).abs() < REST && self.velocity.abs() < REST * 4.0
    }

    /// Step `dt` seconds on; returns whether it still moves.
    pub fn step(&mut self, dt: f32, still: bool) -> bool {
        self.step_to_rest(dt, still, REST)
    }

    /// [`step`](Self::step), at rest within `rest` (a fraction's spring
    /// rests much closer in than a length's).
    pub fn step_to_rest(&mut self, dt: f32, still: bool, rest: f32) -> bool {
        let at_rest = |s: &Sprung| (s.value - s.target).abs() < rest && s.velocity.abs() < rest * 4.0;
        if still || at_rest(self) {
            self.jump(self.target);
            return false;
        }
        let omega = std::f32::consts::TAU / RESPONSE;
        let (k, c) = (omega * omega, 2.0 * DAMPING * omega);
        let mut left = dt.clamp(0.0, 0.064);
        while left > 1e-6 {
            let h = left.min(0.004);
            let a = -k * (self.value - self.target) - c * self.velocity;
            self.velocity += a * h;
            self.value += self.velocity * h;
            left -= h;
        }
        if at_rest(self) {
            self.jump(self.target);
            return false;
        }
        true
    }

    pub fn target(&self) -> f32 {
        self.target
    }
}

/// A list's rooms (one per slot) and its lifted row's seat, kept across
/// builds and stepped on the host clock.
#[derive(Default)]
pub(crate) struct Rooms {
    pub rooms: Vec<Sprung>,
    /// The lifted row's key and how far its seat has folded.
    pub seat: Option<(String, Sprung)>,
    last: Option<f64>,
    /// The landing this list last saw, and its rows' keys as it began.
    pub landing: Option<(u64, Vec<String>)>,
}

/// Where a landing ghost goes in a list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Mark {
    /// The room open at this slot.
    Room(usize),
    /// The row with this key (it arrived; the ghost stands for it).
    Row(String),
}

/// This frame's rooms and seat for a list.
pub(crate) struct RoomsNow {
    /// Room height per slot.
    pub rooms: Vec<f32>,
    /// The folded row's key and how far it has folded, 0..PITCH.
    pub seat: Option<(String, f32)>,
    /// A drag is on.
    pub dragging: bool,
    /// Rows shown as nothing while a ghost stands for them (the lifted
    /// row, from the moment it lifts; the row a ghost is landing as).
    pub hidden: Vec<String>,
    /// The lifted row's index: its hole is the drag's home.
    pub home: Option<usize>,
    /// Rows that arrived as a ghost landed in them: no arrival motion.
    pub quiet: Vec<String>,
    /// Where the row a landing took away came from: it leaves with no
    /// departure motion.
    pub gone_quiet: Option<DragSource>,
    /// Where a landing ghost goes.
    pub mark: Option<Mark>,
}

impl RoomsNow {
    pub fn none() -> Self {
        RoomsNow { rooms: Vec::new(), seat: None, dragging: false, hidden: Vec::new(), home: None, quiet: Vec::new(), gone_quiet: None, mark: None }
    }
}

impl Rooms {
    /// Aim the rooms at `slot` (of `slots`) and the seat at `folded`, step
    /// them to `now`; `jump` lets every room go at once. Returns the
    /// rooms' and seat's heights and whether they still move.
    pub fn step(&mut self, now: f64, slots: usize, slot: Option<usize>, folded: Option<&str>, jump: bool, still: bool) -> (Vec<f32>, Option<(String, f32)>, bool) {
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t) as f32);
        self.last = Some(now);
        self.rooms.resize(slots, Sprung::at(0.0));
        let mut moving = false;
        for (i, room) in self.rooms.iter_mut().enumerate() {
            room.aim(if slot == Some(i) { PITCH } else { 0.0 });
            if jump && slot != Some(i) {
                room.jump(0.0);
            }
            moving |= room.step(dt, still);
        }
        if let Some(key) = folded
            && self.seat.as_ref().is_none_or(|(k, _)| k != key)
        {
            self.seat = Some((key.to_string(), Sprung::at(0.0)));
        }
        if let Some((_, seat)) = &mut self.seat {
            seat.aim(if folded.is_some() { PITCH } else { 0.0 });
            if jump && folded.is_none() {
                seat.jump(0.0);
            }
            moving |= seat.step(dt, still);
        }
        if self.seat.as_ref().is_some_and(|(_, s)| s.at_rest() && s.value == 0.0) && folded.is_none() {
            self.seat = None;
        }
        if !moving {
            self.last = None;
        }
        (self.rooms.iter().map(|r| r.value).collect(), self.seat.as_ref().map(|(k, s)| (k.clone(), s.value)), moving)
    }
}

/// Whether the drag's source is the row keyed `key`: the row itself, its
/// motion holder, or the list item (a split tile) one of whose parts was
/// taken. A folder isn't its rows: one lifted out of it leaves it standing.
pub(crate) fn is_source(source: &DragSource, key: &str) -> bool {
    let mut segments = source.path.rsplit('/');
    !key.is_empty()
        && (segments.next() == Some(key)
            || (!source.independent && segments.take_while(|segment| *segment != super::rows::FOLDER_ROWS).any(|segment| segment == key)))
}

/// A split tile's other pane, for a ghost dragged off one half: the ghost
/// is the whole tile, both halves on one card with the accent rail
/// between them.
#[derive(Clone)]
pub struct GhostPartner {
    pub title: String,
    pub favicon: Option<Bitmap>,
    /// The whole tile's width.
    pub full_width: f32,
    /// How far the grabbed half's left edge is from the tile's.
    pub grabbed_offset: f32,
}

/// What a ghost shows and where it lies at rest.
#[derive(Clone)]
pub(crate) struct GhostSpec {
    pub theme: Theme,
    pub title: String,
    pub favicon: Option<Bitmap>,
    /// The badge a favourite tile wears, kept on its icon in the tile form.
    pub peek: Option<super::PeekBadge>,
    /// Whether the source row/tile is selected at rest (so the ghost morphs
    /// back into the selected plate rather than popping to it on swap).
    pub selected: bool,
    /// It becomes a tile over the favourites (a tab or a favourite; a
    /// saved row keeps its row form there).
    pub tiles: bool,
    /// Taken off a favourite tile: it lifts as that tile, this wide.
    pub from_tile: Option<f32>,
    /// The row form's box across: its left edge from the source's, and its
    /// width (a row's own; the sidebar's rows' for a tile).
    pub row_dx: f32,
    pub row_width: f32,
    /// The rest of a split tile the source is half of.
    pub partner: Option<GhostPartner>,
}

/// The panels' opaque plate: graphite with a
/// whisper of the theme's hue, so the rows it passes over never show
/// through.
pub(crate) fn plate(theme: &Theme) -> Oklch {
    let hue = theme.seed().h_deg;
    let chroma = theme.accent.c;
    if theme.dark { Oklch::new(0.215, (chroma * 0.30).min(0.018), hue) } else { Oklch::new(0.972, (chroma * 0.15).min(0.007), hue) }
}

/// The gap between a split tile's halves, where its rail stands.
const SPLIT_GAP: f32 = 8.0;

/// Build the ghost for the drag in progress, or for its landing after it
/// (call from `drag_ghost`).
pub(crate) fn ghost(cx: &mut Cx, spec: &GhostSpec) -> Ghost {
    let live = cx.drag_source();
    let Some(source) = live.clone().or_else(|| cx.drag_landing()) else { return Ghost::new(el()) };
    let dragging = live.is_some();
    let now = cx.now();
    let still = cx.reduced_motion() || cx.instant();
    let drag = cx.read::<ChromeDrag>();
    // Landing, it keeps the form of where it lands.
    let landing = if dragging { None } else { drag.landing.clone().filter(|l| l.from.as_ref().is_some_and(|f| f.path == source.path)) };
    let over = match &landing {
        Some(l) => matches!(l.to, DropAim::Favorite { .. }),
        None if dragging => drag.over_favorites(),
        None => false,
    };
    let as_tile = over && spec.tiles;
    // Born when the drag starts (the lift; the ghost's scope ends with the
    // drag). The form starts as a row (or the tile it was taken off) and
    // morphs over 120 ms each time the zone flips, restarting toward the
    // new form.
    let born_tile = spec.from_tile.is_some();
    // The ghost's own names, whatever its caller's scope holds.
    let (lifted_at, form, freed, portrait, page_motion, onto_state, landed_at) = cx.component("ghost", |cx| {
        (
            cx.state("lift", || now).get(cx),
            cx.state("form", || Rc::new(Cell::new((born_tile, None::<(f64, bool)>)))).get(cx),
            cx.state("freed", || Rc::new(Cell::new((0f32, false, now)))).get(cx),
            cx.state("portrait", || Rc::new(Cell::new((0f32, false, now)))).get(cx),
            cx.state("page-size", || Rc::new(Cell::new(None::<([f32; 2], [f32; 2], f64)>))).get(cx),
            cx.state("onto", || Rc::new(Cell::new((false, None::<f64>)))).get(cx),
            cx.state("landed", || Rc::new(Cell::new(None::<f64>))).get(cx),
        )
    });
    let (prev, mut morph) = form.get();
    if as_tile != prev {
        morph = Some((now, as_tile));
        form.set((as_tile, morph));
    }
    // Let go of the lane, it goes with the pointer onto the page.
    let off_lane = dragging && cx.drag_off_lane();
    let over_page = off_lane && matches!(drag.target, Some(DropAim::Page { .. }));
    // Aimed onto another row to form a split folder: tuck gently inward like
    // a nested child row.
    let onto = dragging && matches!(drag.target, Some(DropAim::Onto { .. }));
    let (was_onto, _) = onto_state.get();
    if onto != was_onto {
        onto_state.set((onto, Some(now)));
    }
    if !dragging && landed_at.get().is_none() {
        landed_at.set(Some(now));
    }
    let progress = |since: f64, over: f64| if still { 1.0 } else { ((now - since) / over).clamp(0.0, 1.0) as f32 };
    // Lifting, and settling back down as it lands.
    let lift = match landed_at.get() {
        Some(at) => 1.0 - ease_out_cubic(progress(at, SETTLE)),
        None => ease_out_cubic(progress(lifted_at, LIFT)),
    };
    let k = match morph {
        Some((since, target)) => {
            let e = ease_out_cubic(progress(since, MORPH));
            if target { e } else { 1.0 - e }
        }
        None => if as_tile { 1.0 } else { 0.0 },
    };
    // Retarget from the presented shape, even on a quick return to the lane.
    // Follow the pull immediately, but keep the row shape until a page
    // target accepts it. Both transitions can reverse mid-flight.
    let ramp = |state: &Cell<(f32, bool, f64)>, enabled: bool, duration| {
        let (from, was, since) = state.get();
        let goal = if enabled { 1. } else { 0. };
        let previous = if was { 1. } else { 0. };
        let value = if still { goal } else { from + (previous - from) * ease_out_cubic(progress(since, duration)) };
        if enabled != was {
            state.set((value, enabled, now));
        }
        (value, value != goal)
    };
    let (free, following) = ramp(&freed, off_lane, 0.080);
    let (p, shaping) = ramp(&portrait, over_page, MORPH);
    let onto_k = match onto_state.get() {
        (on, Some(since)) => {
            let e = ease_out_cubic(progress(since, MORPH));
            if on { e } else { 1.0 - e }
        }
        (on, None) => if on { 1.0 } else { 0.0 },
    };
    // A landing ghost stays until the list shows the row it stands for.
    // Lifting goes up to 1, landing down to 0; a landing ghost is held on
    // until it is set down, so it is the row's size when they swap.
    let settling = if dragging { lift < 1.0 } else { lift > 0.0 };
    let holding = (!dragging && settling) || landing.as_ref().is_some_and(|l| !l.reflected.get() && now - l.at < LAND_TIMEOUT);
    cx.animate_while(settling || (k > 0.0 && k < 1.0) || following || shaping || (onto_k > 0.0 && onto_k < 1.0) || holding);
    let lerp = |a: f32, b: f32| a + (b - a) * k;
    let (grab_x, grab_y) = source.grab;
    let src_h = source.rect[3];
    // A row's ghost is the row's width (a split half's, the whole tile's);
    // a tile's, the rows'.
    let partner = spec.partner.as_ref().filter(|_| !as_tile);
    let row_width = match partner {
        Some(partner) => partner.full_width,
        None if spec.row_width > 0.0 => spec.row_width,
        None => source.rect[2],
    };
    // The tile it becomes is the landing well's size (the cell it would
    // fill), or the tile it was taken off.
    let well = drag.live.well_width.get();
    let tile_width = if well > 0.0 { well } else { spec.from_tile.unwrap_or(GHOST_TILE_WIDTH) };
    let onto_indent = onto_k * (1.0 - k) * super::spacing::INDENT * 0.75;
    let (rest_w, rest_h) = ((lerp(row_width, tile_width) - onto_indent).max(TILE_HEIGHT), lerp(ROW_HEIGHT, TILE_HEIGHT));
    let scale = 1.0 + LIFT_SCALE * lift * (1.0 - onto_k) - 0.02 * onto_k;
    let card = |row: f32, portrait: f32| row + (portrait - row) * p;
    // The row morph and changes between two page shapes are independent.
    // Retarget from the current frame, including on a mid-flight reversal.
    let target = drag.live.page_size.take();
    let page = match page_motion.get() {
        Some((from, to, since)) if p > 0. => {
            let t = ease_out_cubic(progress(since, MORPH));
            let size = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
            let next = target.unwrap_or(to);
            if next != to {
                page_motion.set(Some((size, next, now)));
            }
            cx.animate_while(!still && (t < 1. || next != to));
            if still { next } else { size }
        }
        _ => {
            page_motion.set(target.map(|size| (size, size, now)));
            target.unwrap_or([rest_w, rest_h])
        }
    };
    let (w, h) = (card(rest_w * scale, page[0]), card(rest_h * scale, page[1]));
    // Across: the row form lies over the rows (a split half's, over its
    // tile); the tile form centres on the pointer (where the source was
    // taken, plus the follow core adds).
    let row_dx = spec.row_dx - partner.map_or(0.0, |p| p.grabbed_offset) + onto_indent;
    let row_x = (1.0 - k) * row_dx + k * (grab_x - tile_width / 2.0);
    let x = card(row_x, grab_x - rest_w / 2.) - (w - rest_w) / 2.;
    // Down: held where it was taken (from its middle), letting go of the
    // hold as it tiles; the tile centres on the pointer.
    let held = (1.0 - k) * (grab_y - src_h / 2.0);
    let y = grab_y - held * (1. - p) - h / 2.;
    let edge_pad = ROW_LEAD + rest_w * (scale - 1.) / 2.;
    let favicon_in = k * ((w - ICON) / 2.0 - edge_pad);
    let title_opacity = (1.0 - k / TITLE_GONE).clamp(0.0, 1.0) * (1. - p);
    let dark = spec.theme.dark;
    let g = super::glaze(&spec.theme);
    let shadow = Shadow::drop(card(1., 8.), card(3., 22.)).paint(Paint::black(card(0.25, 0.4) * lift));
    let icon_of = |favicon: &Option<Bitmap>| match favicon {
        Some(bitmap) => image(bitmap).size(ICON, ICON).radius(4.0).squircle().decorative(),
        None => mark(Glyph::Globe, 14.0, Ink::Quiet),
    };
    let title_of = |title: &str| text(title.to_string()).font_size(12.0).weight(500.0).ink(Ink::Primary).truncate().grow().opacity(title_opacity);
    let radius = card(lerp(ROW_RADIUS, TILE_RADIUS), (page[0].min(page[1]) * 0.19).min(24.));
    let mut body = row()
        .size(w, h)
        .translate(x, y)
        .align(Align::Center)
        .radius(radius)
        .squircle()
        .clip()
        .shadows([shadow])
        .decorative();
    if spec.selected && k < 1.0 {
        // Steady-state selected row face underneath: revealed smoothly as
        // the dragging plate dissolves on landing.
        body = body.child(
            el().key("row-face")
                .left(0.0)
                .top(0.0)
                .right(0.0)
                .bottom(0.0)
                .radius(radius)
                .squircle()
                .border_place(secant::paint::BorderPlace::Inside)
                .fill(g.row_selected)
                .hairline(super::candy_rim(&spec.theme))
                .opacity(1.0 - k)
                .pass_through(),
        );
    }
    if lift > 0.0 {
        // The dragging card plate: opaque at full lift (nothing passes
        // through), dissolving smoothly into the steady-state look as it
        // sets down. Over a split target (`onto_k`), its border picks up a
        // subtle accent tint.
        let drag_border = if onto_k > 0.05 {
            Paint::Raw(spec.theme.accent, 0.55 * onto_k)
        } else if dark {
            Paint::white(0.10)
        } else {
            Paint::black(0.08)
        };
        body = body.child(
            el().key("drag-plate")
                .left(0.0)
                .top(0.0)
                .right(0.0)
                .bottom(0.0)
                .radius(radius)
                .squircle()
                .border_place(secant::paint::BorderPlace::Inside)
                .fill(Paint::Raw(plate(&spec.theme), 1.0))
                .border(1.0, drag_border)
                .opacity(lift)
                .pass_through(),
        );
    }
    if k > 0.0 {
        // The tile form wears a favourite tile's own face: its candy fill
        // and rim, coming in as it morphs.
        body = body.child(
            el().key("tile-face")
                .left(0.0)
                .top(0.0)
                .right(0.0)
                .bottom(0.0)
                .radius(TILE_RADIUS)
                .squircle()
                .border_place(secant::paint::BorderPlace::Inside)
                .fill(if spec.selected { g.tile_selected } else { g.tile })
                .hairline(super::candy_rim(&spec.theme))
                .opacity(k)
                .pass_through(),
        );
    }
    if p > 0. {
        body = body.child(
            column().key("page-drag-card")
                .inset(0.)
                .radius(radius)
                .squircle()
                .padding_sides([12., 0., 12., 0.])
                .align(Align::Center)
                .justify(Justify::Center)
                .gap(if h >= 106. { 16. } else { 6. })
                .opacity(p)
                .pass_through()
                .child(icon_of(&spec.favicon).size(16., 16.))
                .child(text(spec.title.clone())
                    .key("page-drag-title")
                    .fill_width()
                    .min_width(0.)
                    .font_size(12.)
                    .line_height(1.25)
                    .weight(600.)
                    .ink(Ink::Primary)
                    .text_align(TextAlign::Center)
                    .max_lines(if h >= 84. { 3 } else if h >= 68. { 2 } else { 1 })),
        );
    }
    match partner {
        Some(partner) => {
            // The whole split tile: the grabbed half where it was, the
            // other beside it, the accent rail between.
            let half = |icon: El, title: El| {
                row().grow().basis(0.0).min_width(0.0).fill_height().padding_sides([ROW_LEAD, 0.0, ROW_LEAD, 0.0]).gap(ICON_GAP).align(Align::Center).child(icon).child(title)
            };
            let own = half(icon_of(&spec.favicon), title_of(&spec.title));
            let other = half(icon_of(&partner.favicon), title_of(&partner.title));
            let rail = row()
                .size(SPLIT_GAP, h)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(el().size(2.0, 16.0).radius(1.0).fill(Paint::Raw(spec.theme.accent, 0.7)).opacity(title_opacity));
            let (lead, trail) = if partner.grabbed_offset > 0.0 { (other, own) } else { (own, other) };
            body = body.child(lead).child(rail).child(trail);
        }
        None => {
            let badge = spec.peek.as_ref().filter(|_| k > 0.0).map(|badge| {
                let (left, top) = super::PeekBadge::at(0.0, 0.0);
                badge.build(&spec.theme).left(left).top(top).opacity(k)
            });
            body = body
                .padding_sides([edge_pad, 0.0, edge_pad, 0.0])
                .child(row().size(ICON, ICON).margin_sides([favicon_in, 0.0, lerp(ICON_GAP, 0.0), 0.0]).align(Align::Center).justify(Justify::Center).child(icon_of(&spec.favicon)).children(badge).opacity(1. - p));
            if title_opacity > 0.0 {
                body = body.child(title_of(&spec.title));
            }
        }
    }
    let follow = 1.0 - (1.0 - k) * (1.0 - free);
    let ghost = Ghost::new(body).follow_x(follow).holding(holding);
    match drag.live.within.get() {
        Some(rect) => ghost.within(rect),
        None => ghost,
    }
}
