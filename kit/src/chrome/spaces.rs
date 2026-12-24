//! Spaces: the rail of space icons at the sidebar's
//! foot, the sheet of space columns that slides between them, the swipe
//! that drives it and the colour travel of the frame. Their frame
//! sequences are pinned by `kit/tests/spaces.rs`.
//!
//! The motion is driven by progress the app passes in. The app keeps a
//! [`SpaceSwipe`] in its model (the scroll handler [`SpaceSwipe::scroll`]
//! updates it); each build reads [`SpaceSwipe::display`] at
//! [`Cx::now`](secant::Cx::now) and hands the progress to [`space_sheet`],
//! [`space_rail`] and [`WindowFrame::travel`](super::WindowFrame::travel).
//! A rail click or Ctrl+1..9 is the discrete slide: [`slide_progress`] over
//! [`SPACE_SLIDE`] seconds. Nothing here keeps a fact of its own; the rail
//! keeps only which entry the pointer is over and its reveal morph.

use std::cell::RefCell;
use std::rc::Rc;

use secant::color::{self, Oklch};
use secant::prelude::*;
use secant::theme::Theme;
use secant::{Pointer, ScrollDelta, ScrollPhase};

use super::{Glyph, candy_rim, contact_shadow, glaze, mark};
use crate::Themed;

type Pick = Rc<dyn Fn(&mut Act, usize)>;

// --- The rail's layout -----------------------------------

/// An entry's box at full size, and when the run compresses smoothly before
/// collapsing inactive spaces into dots.
pub const RAIL_ITEM_FULL: f32 = 24.0;
pub const RAIL_ITEM_TIGHT: f32 = 18.0;
/// The icon inside it.
pub const RAIL_GLYPH_FULL: f32 = 14.0;
pub const RAIL_GLYPH_TIGHT: f32 = 13.0;
/// The revealed (active or hovered) icon size in Cramped (dot-collapsed) mode.
pub const RAIL_GLYPH_CRAMPED: f32 = 14.0;
/// A space shown as a dot (Cramped): a delicate dot.
pub const RAIL_DOT_SIZE: f32 = 4.0;
/// Minimum breathing room kept on each flank between Downloads / New Space and
/// the space run, so the rail never crowds or touches its flanking buttons.
pub const RAIL_FLANK_GAP: f32 = 8.0;
/// Slot widths in Cramped mode: the revealed icon stays crisp while dot spacing
/// continuously compresses from `RAIL_CRAMPED_DOT_MAX` down to
/// `RAIL_CRAMPED_DOT_MIN` (and proportionally beyond) as available width shrinks.
const RAIL_CRAMPED_ICON_SLOT: f32 = 24.0;
const RAIL_CRAMPED_DOT_MAX: f32 = 18.0;
const RAIL_CRAMPED_DOT_MIN: f32 = 6.0;
/// The Cramped reveal's dot-to-icon morph, in seconds.
pub const RAIL_MORPH: f64 = 0.150;
/// The wash behind an emoji, in the mark colour.
pub const RAIL_EMOJI_WASH_ALPHA: f32 = 0.07;
/// An inactive space's emoji opacity.
pub const RAIL_EMOJI_REST_OPACITY: f32 = 0.45;
/// How much of the primary ink an inactive mark shows (the active one all
/// of it), on dark and light frames alike. Downloads and New Space rest
/// here too, so only the active space stands out on the rail.
pub const RAIL_INK_REST: f32 = 0.42;
/// A mark under the pointer shows at least this much.
pub const RAIL_INK_HOVER: f32 = 0.75;
/// The active space's candy plate, and its radius.
pub const RAIL_PLATE: f32 = 24.0;
const RAIL_PLATE_RADIUS: f32 = 7.0;
/// The rail's compact vertical height.
pub const RAIL_HEIGHT: f32 = 28.0;
const RAIL_PAD: f32 = 2.0;
const FULL_GAP: f32 = 4.0;
/// The gap a rail with room to spare opens to.
const WIDEST_GAP: f32 = 7.0;
const TIGHT_GAP: f32 = 2.0;

/// How the rail fits its spaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RailTier {
    /// Every space at full size.
    Roomy,
    /// Squeezed toward the tight size; `pressure` 0 (full) to 1 (tight).
    Tight { pressure: f32 },
    /// Too many to show: one icon (hovered, else active), the rest dots.
    Cramped,
}

/// The rail's run of entries: each `item` wide, `gap` apart, icons
/// `glyph` big, `run` wide in all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailLayout {
    pub tier: RailTier,
    pub item: f32,
    pub gap: f32,
    pub glyph: f32,
    pub run: f32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// The width the entries may take in a rail `width` wide: the rail's padding,
/// one 28-point slot per flank (Downloads, New Space), and guaranteed flank
/// breathing room on both sides off.
pub fn rail_available(width: f32) -> f32 {
    (width - RAIL_PAD * 2.0 - RAIL_ITEM_FULL * 2.0 - RAIL_FLANK_GAP * 2.0).max(0.0)
}

/// Slot widths `(revealed_icon_slot, dot_slot)` in `RailTier::Cramped`:
/// the active/hovered space stays crisp and unclipped while inactive dot pitch
/// continuously expands up to `RAIL_CRAMPED_DOT_MAX` when room allows and
/// shrinks progressively down to `RAIL_CRAMPED_DOT_MIN` (and proportionally
/// beyond) as available width narrows.
fn cramped_slots(avail: f32, n: usize) -> (f32, f32) {
    if n == 0 {
        return (RAIL_CRAMPED_ICON_SLOT, RAIL_CRAMPED_DOT_MAX);
    }
    if n == 1 {
        let slot = avail.min(RAIL_ITEM_FULL);
        return (slot, slot);
    }
    let dots = (n - 1) as f32;
    let max_run = RAIL_CRAMPED_ICON_SLOT + dots * RAIL_CRAMPED_DOT_MAX;
    if avail >= max_run {
        (RAIL_CRAMPED_ICON_SLOT, RAIL_CRAMPED_DOT_MAX)
    } else if avail >= RAIL_CRAMPED_ICON_SLOT + dots * RAIL_CRAMPED_DOT_MIN {
        (RAIL_CRAMPED_ICON_SLOT, (avail - RAIL_CRAMPED_ICON_SLOT) / dots)
    } else {
        // Extreme density: scale proportionally while keeping the revealed icon
        // wider than a dot and guaranteeing `icon_slot + dots * dot_slot == avail`.
        let weight = RAIL_CRAMPED_ICON_SLOT + dots * RAIL_CRAMPED_DOT_MIN;
        let scale = if weight > 0.0 { avail / weight } else { 0.0 };
        (RAIL_CRAMPED_ICON_SLOT * scale, RAIL_CRAMPED_DOT_MIN * scale)
    }
}

/// The rail's layout: `n` spaces in `avail` points.
pub fn rail_layout(avail: f32, n: usize) -> RailLayout {
    if n == 0 {
        return RailLayout { tier: RailTier::Roomy, item: RAIL_ITEM_FULL, gap: FULL_GAP, glyph: RAIL_GLYPH_FULL, run: 0.0 };
    }
    let k = n as f32;
    let roomy = k * RAIL_ITEM_FULL + (k - 1.0) * FULL_GAP;
    let tight = k * RAIL_ITEM_TIGHT + (k - 1.0) * TIGHT_GAP;
    if avail >= roomy {
        // Room to spare goes between the spaces, and as much beside them.
        let gap = ((avail - k * RAIL_ITEM_FULL) / (k + 1.0)).clamp(FULL_GAP, WIDEST_GAP);
        RailLayout { tier: RailTier::Roomy, item: RAIL_ITEM_FULL, gap, glyph: RAIL_GLYPH_FULL, run: k * RAIL_ITEM_FULL + (k - 1.0) * gap }
    } else if avail >= tight {
        let pressure = ((roomy - avail) / (roomy - tight)).clamp(0.0, 1.0);
        let item = lerp(RAIL_ITEM_FULL, RAIL_ITEM_TIGHT, pressure);
        let gap = lerp(FULL_GAP, TIGHT_GAP, pressure);
        RailLayout { tier: RailTier::Tight { pressure }, item, gap, glyph: lerp(RAIL_GLYPH_FULL, RAIL_GLYPH_TIGHT, pressure), run: k * item + (k - 1.0) * gap }
    } else {
        let (icon_slot, dot_slot) = cramped_slots(avail, n);
        let run = if n == 1 { icon_slot } else { icon_slot + (k - 1.0) * dot_slot };
        let glyph = RAIL_GLYPH_CRAMPED.min(icon_slot.max(RAIL_DOT_SIZE));
        RailLayout { tier: RailTier::Cramped, item: dot_slot, gap: 0.0, glyph, run }
    }
}

/// The house easing: `1 - (1 - t)^3`.
pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A rail click's (and Ctrl+1..9's) slide, in seconds: the columns and the
/// frame's colour both travel on [`ease_out_cubic`] over it.
pub const SPACE_SLIDE: f64 = 0.200;

/// The discrete slide's eased progress `elapsed` seconds in (1 at once
/// under Reduce Motion).
pub fn slide_progress(elapsed: f64, reduced: bool) -> f32 {
    if reduced { 1.0 } else { ease_out_cubic((elapsed / SPACE_SLIDE) as f32) }
}

/// The emoji for a space with no icon, chosen by the first byte of
/// its id.
pub fn default_space_emoji(id: &str) -> &'static str {
    const DEFAULTS: [&str; 8] = ["\u{1FA90}", "\u{1F30A}", "\u{1F33F}", "\u{1F525}", "\u{1F319}", "\u{2B50}", "\u{1F98B}", "\u{1F349}"];
    DEFAULTS[id.as_bytes().first().copied().unwrap_or(0) as usize % 8]
}

// --- The swipe ---------------------------------------------

/// The rubber band's asymptote, in sidebar widths.
pub const BAND_LIMIT: f32 = 0.22;
/// At or past this, a release always commits.
pub const COMMIT_PROGRESS: f32 = 0.5;
/// A flick commits from this far...
pub const FLICK_MIN_PROGRESS: f32 = 0.15;
/// ...at this many widths a second, the same way.
pub const FLICK_MIN_VELOCITY: f32 = 2.5;
const SPRING_RATE: f32 = 16.0;
const VELOCITY_DECAY: f32 = 12.0;
const SETTLE_EPSILON: f32 = 0.004;
const VELOCITY_EMA_KEEP: f32 = 0.75;
const MAX_TICK_DT: f32 = 0.05;
/// The settle clock: a 16 ms timer, not the display's frames.
pub const SETTLE_TICK: f64 = 0.016;
const SWIPE_ARM_TTL: f64 = 1.5;
const WHEEL_QUIET_START: f64 = 0.35;
/// A wheel swipe (no phases) ends after this much silence.
const WHEEL_END_SILENCE: f64 = 0.090;

/// The rubber band past a rail end: slope 1 at 0, toward [`BAND_LIMIT`].
pub fn band(x: f32) -> f32 {
    BAND_LIMIT * x / (x + BAND_LIMIT)
}

/// One settle step: the velocity carries, decays, and the error closes
/// exponentially. Not clamped (a carried flick may overshoot).
pub fn spring_step(p: f32, target: f32, v: &mut f32, dt: f32) -> f32 {
    let carried = p + *v * dt;
    *v *= (-dt * VELOCITY_DECAY).exp();
    carried + (target - carried) * (1.0 - (-dt * SPRING_RATE).exp())
}

pub fn spring_done(p: f32, target: f32) -> bool {
    (target - p).abs() < SETTLE_EPSILON
}

fn sign(p: f32) -> f32 {
    if p >= 0.0 { 1.0 } else { -1.0 }
}

/// Where a release at raw progress `p`, velocity `v` settles: the
/// neighbour's side (±1) or back (0).
pub fn release_target(p: f32, v: f32, has_neighbour: bool) -> f32 {
    if !has_neighbour {
        return 0.0;
    }
    let s = sign(p);
    if p.abs() >= COMMIT_PROGRESS || (p.abs() >= FLICK_MIN_PROGRESS && v.abs() >= FLICK_MIN_VELOCITY && v * s > 0.0) {
        s
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Dragging,
    /// Released at `at` from `progress`, `velocity` toward `target`.
    Settling { at: f64, progress: f32, velocity: f32, target: f32 },
}

/// A live swipe between spaces, in sidebar widths: positive toward the
/// next space. Its state is the app's (keep it in the model).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swipe {
    /// The space the gesture started on; the sheet is keyed off it until
    /// the swipe ends, so a commit landing mid-settle moves nothing.
    pub anchor: usize,
    pub has_prev: bool,
    pub has_next: bool,
    pub progress: f32,
    pub velocity: f32,
    last_event: f64,
    /// A gesture is stamped after its event's time is read, so its
    /// first move's interval reads 0 and clamps to 1 ms.
    fresh: bool,
    phase: Phase,
    reduced: bool,
}

impl Swipe {
    /// A gesture starting on `anchor`.
    pub fn begin(anchor: usize, has_prev: bool, has_next: bool, now: f64, reduced: bool) -> Swipe {
        Swipe { anchor, has_prev, has_next, progress: 0.0, velocity: 0.0, last_event: now, fresh: true, phase: Phase::Dragging, reduced }
    }

    fn has_neighbour_at(&self, p: f32) -> bool {
        if p >= 0.0 { self.has_next } else { self.has_prev }
    }

    /// The fingers moved `dx` points over a sidebar `width` wide.
    pub fn drag(&mut self, dx: f32, width: f32, now: f64) {
        let w = width.max(1.0);
        let dp = -dx / w;
        let dt = if self.fresh { 0.001 } else { ((now - self.last_event) as f32).max(0.001) };
        self.fresh = false;
        self.last_event = now;
        self.velocity = VELOCITY_EMA_KEEP * self.velocity + (1.0 - VELOCITY_EMA_KEEP) * (dp / dt);
        self.progress = (self.progress + dp).clamp(-1.0, 1.0);
    }

    /// The fingers lifted: settle toward the target, which is ±1 (the
    /// neighbour's side: the app switches to it now) or 0.
    pub fn release(&mut self, now: f64) -> f32 {
        let target = release_target(self.progress, self.velocity, self.has_neighbour_at(self.progress));
        self.phase = Phase::Settling { at: now, progress: self.progress, velocity: self.velocity, target };
        self.last_event = now;
        target
    }

    /// The fingers came down on the sheet while it settles: hold it where
    /// it is, keeping its velocity.
    pub fn catch(&mut self, now: f64) {
        let (p, v) = self.settled(now);
        self.progress = p;
        self.velocity = v;
        self.phase = Phase::Dragging;
        self.last_event = now;
    }

    pub fn dragging(&self) -> bool {
        self.phase == Phase::Dragging
    }

    /// Where it settles to, once released.
    pub fn target(&self) -> Option<f32> {
        match self.phase {
            Phase::Settling { target, .. } => Some(target),
            Phase::Dragging => None,
        }
    }

    /// Raw progress and velocity at `now`: the settle runs on its
    /// 16 ms ticks from the release (at once under Reduce Motion).
    fn settled(&self, now: f64) -> (f32, f32) {
        let Phase::Settling { at, progress, velocity, target } = self.phase else { return (self.progress, self.velocity) };
        if self.reduced {
            return (target, 0.0);
        }
        let ticks = ((now - at) / SETTLE_TICK + 1e-9).floor().clamp(0.0, 600.0) as usize;
        let (mut p, mut v) = (progress, velocity);
        for _ in 0..ticks {
            if spring_done(p, target) {
                break;
            }
            p = spring_step(p, target, &mut v, (SETTLE_TICK as f32).min(MAX_TICK_DT));
        }
        (p, v)
    }

    /// The raw progress at `now`.
    pub fn progress_at(&self, now: f64) -> f32 {
        self.settled(now).0
    }

    /// What the sheet shows at `now`: the progress, rubber-banded where
    /// there is no neighbour that way.
    pub fn display(&self, now: f64) -> f32 {
        let p = self.progress_at(now);
        if self.has_neighbour_at(p) { p.clamp(-1.0, 1.0) } else { band(p.abs()) * sign(p) }
    }

    /// Whether the swipe is over at `now` (released and settled): the
    /// steady single column shows again.
    pub fn done(&self, now: f64) -> bool {
        match self.phase {
            Phase::Dragging => false,
            Phase::Settling { target, .. } => spring_done(self.progress_at(now), target),
        }
    }

    /// The neighbour shown with the anchor at display progress `p`: the
    /// next space when `p >= 0`, else the previous; none past a rail end.
    pub fn neighbour(&self, p: f32) -> Option<usize> {
        match (p >= 0.0, self.has_neighbour_at(p)) {
            (true, true) => Some(self.anchor + 1),
            (false, true) => self.anchor.checked_sub(1),
            _ => None,
        }
    }
}

/// What a scroll over the sidebar did to the spaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SwipeEffect {
    /// Not a space swipe: let it scroll the sidebar.
    Pass,
    /// The swipe took it.
    Took,
    /// The swipe took it and committed to the space this way (+1 next,
    /// -1 previous): switch to it now.
    Commit(i32),
}

/// The space swipe, from the sidebar's scroll events to [`Swipe`]: what to
/// keep in the app's model. How a scroll is read:
/// fingers down arm it; a horizontal move begins it within 1.5 s of the
/// arm; a horizontal wheel after 350 ms of quiet begins it too; momentum
/// never moves it; fingers up release it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpaceSwipe {
    pub swipe: Option<Swipe>,
    armed: Option<f64>,
    last_scroll: Option<f64>,
    /// The drag came from a mouse wheel: silence, not Ended, releases it.
    wheel: bool,
}

/// What the swipe needs to know of the window when a scroll arrives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwipeContext {
    pub active: usize,
    pub spaces: usize,
    /// The sidebar's width: a swipe of this many points is one space.
    pub width: f32,
    /// Nothing may swipe now (an overlay is up, the window is full screen).
    pub inert: bool,
    pub reduced: bool,
}

impl SpaceSwipe {
    /// The live swipe at `now`, if one is showing.
    pub fn live(&self, now: f64) -> Option<&Swipe> {
        self.swipe.as_ref().filter(|s| !s.done(now))
    }

    /// Feed a scroll event over the sidebar at `now`.
    pub fn scroll(&mut self, delta: &ScrollDelta, now: f64, cx: SwipeContext) -> SwipeEffect {
        let last = self.last_scroll.replace(now);
        let dragging = self.swipe.as_ref().is_some_and(|s| s.dragging());
        if cx.inert {
            return if dragging { self.release(now) } else { SwipeEffect::Pass };
        }
        let dx = if delta.precise { delta.dx } else { delta.dx * 20.0 };
        // A wheel swipe's silence: it is released 90 ms
        // after the last notch. The scroll handler sets that timer
        // ([`SpaceSwipe::wheel_release_in`]); if a scroll comes after the
        // silence before it fired, that scroll releases it first.
        if dragging && self.wheel && last.is_some_and(|at| now - at >= WHEEL_END_SILENCE) {
            self.wheel = false;
            return self.release(now);
        }
        match delta.phase {
            ScrollPhase::Momentum | ScrollPhase::MomentumEnded => SwipeEffect::Pass,
            ScrollPhase::Began => {
                match self.swipe.as_mut().filter(|s| !s.done(now) && s.target().is_none_or(|t| t == 0.0) && s.anchor == cx.active) {
                    // A swipe still settling back: catch it.
                    Some(s) => {
                        self.wheel = false;
                        s.catch(now);
                        s.drag(dx, cx.width, now);
                        SwipeEffect::Took
                    }
                    None => {
                        self.armed = Some(now);
                        SwipeEffect::Pass
                    }
                }
            }
            ScrollPhase::Ended => {
                self.armed = None;
                if dragging { self.release(now) } else { SwipeEffect::Pass }
            }
            ScrollPhase::Changed | ScrollPhase::Wheel => {
                if dragging {
                    if let Some(s) = self.swipe.as_mut() {
                        s.drag(dx, cx.width, now);
                    }
                    return SwipeEffect::Took;
                }
                let horizontal = delta.dx.abs() > delta.dy.abs() && delta.dx != 0.0;
                let armed = self.armed.is_some_and(|at| now - at < SWIPE_ARM_TTL);
                let quiet = last.is_none_or(|at| now - at > WHEEL_QUIET_START);
                let begin = horizontal && ((delta.phase == ScrollPhase::Changed && armed) || (delta.phase == ScrollPhase::Wheel && quiet));
                if !begin || cx.spaces == 0 {
                    return SwipeEffect::Pass;
                }
                if delta.phase == ScrollPhase::Changed {
                    self.armed = None;
                }
                self.wheel = delta.phase == ScrollPhase::Wheel;
                // A committed swipe still settling is left alone.
                if self.swipe.as_ref().is_some_and(|s| !s.done(now) && s.target().is_some_and(|t| t != 0.0)) {
                    return SwipeEffect::Took;
                }
                let mut s = Swipe::begin(cx.active, cx.active > 0, cx.active + 1 < cx.spaces, now, cx.reduced);
                s.drag(dx, cx.width, now);
                self.swipe = Some(s);
                SwipeEffect::Took
            }
        }
    }

    /// How long after this scroll a wheel swipe is released if no other
    /// scroll comes: set `act.after(.., this, ..)` to call
    /// [`SpaceSwipe::wheel_silent`] then. None when no wheel swipe is held.
    pub fn wheel_release_in(&self) -> Option<f64> {
        (self.wheel && self.swipe.as_ref().is_some_and(|s| s.dragging())).then_some(WHEEL_END_SILENCE)
    }

    /// The wheel has been silent for [`SpaceSwipe::wheel_release_in`]:
    /// release the swipe it holds.
    pub fn wheel_silent(&mut self, now: f64) -> SwipeEffect {
        if self.wheel_release_in().is_none() {
            return SwipeEffect::Pass;
        }
        self.wheel = false;
        self.release(now)
    }

    fn release(&mut self, now: f64) -> SwipeEffect {
        match self.swipe.as_mut().map(|s| s.release(now)) {
            Some(t) if t > 0.0 => SwipeEffect::Commit(1),
            Some(t) if t < 0.0 => SwipeEffect::Commit(-1),
            Some(_) => SwipeEffect::Took,
            None => SwipeEffect::Pass,
        }
    }
}

// --- Mark colour ----------------------

const IDENTITY_RAMP_L: [f32; 4] = [0.88, 0.66, 0.42, 0.26];
const IDENTITY_RAMP_MIN_S: f32 = 0.45;

/// A space's identity mark against a frame surface of lightness
/// `surface_l`, at prominence `p`.
pub fn identity_mark(seed: Seed, surface_l: f32, p: f32) -> Oklch {
    let s = seed.s.clamp(0.0, 1.0).max(IDENTITY_RAMP_MIN_S);
    let tones = IDENTITY_RAMP_L.map(|l| color::constrain(l, s, seed.h_deg));
    let reach = |side: &[Oklch]| side.iter().map(|t| (t.l - surface_l).abs()).fold(0.0f32, f32::max);
    let (lighter, darker): (Vec<Oklch>, Vec<Oklch>) = tones.iter().partition(|t| t.l >= surface_l);
    let side = if darker.is_empty() || (!lighter.is_empty() && reach(&lighter) >= reach(&darker)) { lighter } else { darker };
    let far = |a: &&Oklch, b: &&Oklch| (a.l - surface_l).abs().total_cmp(&(b.l - surface_l).abs());
    let strong = *side.iter().max_by(far).expect("a ramp side has a tone");
    let quiet = side.iter().filter(|t| color::worst_case_lc(surface_l, 1.0, t.l).abs() >= 30.0).min_by(far).copied().unwrap_or(strong);
    color::lerp(quiet, strong, p)
}

/// A rail mark's colour and alpha: the frame's `primary` ink, from
/// [`RAIL_INK_REST`] to all of it by `activity`. Under the pointer
/// (`hovered`: the space's [`identity_mark`]) it takes that identity colour,
/// chroma capped at its lightness, and shows at least [`RAIL_INK_HOVER`].
pub fn rail_ink(primary: Oklch, activity: f32, hovered: Option<Oklch>) -> (Oklch, f32) {
    let alpha = lerp(RAIL_INK_REST, 1.0, activity);
    match hovered {
        Some(tint) => (Oklch { c: tint.c.min(color::c_max(tint.l, tint.h_deg)), ..tint }, alpha.max(RAIL_INK_HOVER)),
        None => (primary, alpha),
    }
}

/// An emoji's opacity on the rail by `activity`, and under the pointer.
fn rail_emoji(activity: f32, hovered: bool) -> f32 {
    let shown = lerp(RAIL_EMOJI_REST_OPACITY, 1.0, activity);
    if hovered { shown.max(RAIL_INK_HOVER) } else { shown }
}

/// The primary ink of chrome on `frame`'s band.
fn primary_ink(frame: &Theme) -> Oklch {
    let (lo, hi) = crate::host_band(frame.dark);
    frame.ink_over(Ink::Primary, lo, hi).color
}

// --- The rail ----------------------------------------------------------------

/// What a space shows on the rail.
#[derive(Clone, Debug, PartialEq)]
pub enum SpaceIcon {
    /// An emoji: full colour when the space is active.
    Emoji(String),
    /// A line icon, tinted with the mark.
    Glyph(Glyph),
    /// One of Phosphor's fill icons by name (`"house"`), tinted with the
    /// mark; a name Phosphor lacks shows nothing.
    Phosphor(String),
}

impl SpaceIcon {
    /// A space's icon as a string to store:
    /// `phosphor:<name>`, an emoji, or empty (`None`; so is any other
    /// namespace).
    pub fn parse(value: &str) -> Option<SpaceIcon> {
        let value = value.trim();
        if value.is_empty() {
            None
        } else if let Some(name) = value.strip_prefix("phosphor:") {
            Some(SpaceIcon::Phosphor(name.to_string()))
        } else if value.contains(':') {
            None
        } else {
            Some(SpaceIcon::Emoji(value.to_string()))
        }
    }
}

/// How prominent the draft's chip is.
const DRAFT_PROMINENCE: f32 = 0.72;
/// The other spaces' opacity while a draft is open.
pub const RAIL_DRAFT_DIM: f32 = 0.58;
/// The active dot under the draft's chip.
const RAIL_ACTIVE_DOT: f32 = 3.0;

#[derive(Clone)]
struct RailSpace {
    name: String,
    icon: SpaceIcon,
    seed: Seed,
}

/// The rail at the sidebar's foot: the Downloads chip, the
/// spaces' icons centred, and New Space. Marks are the primary ink, quiet
/// until a space is active (following a swipe's progress continuously);
/// the active one sits on a candy plate that slides with the swipe, and
/// under the pointer a mark takes its space's own hue. When too many spaces fit only as
/// dots, the hovered (else the active) one shows its icon, morphing in
/// over 150 ms. Pressing an entry picks it (on press-down);
/// its secondary click asks for its menu. Entries are tabs named for their
/// space, out of the Tab walk.
pub struct SpaceRail {
    theme: Theme,
    width: f32,
    spaces: Vec<RailSpace>,
    active: usize,
    swipe: Option<(usize, f32)>,
    now: f64,
    reduced: bool,
    reveal: Rc<RefCell<Reveal>>,
    hovered: State<Option<usize>>,
    hovered_now: Option<usize>,
    downloads: Option<Rc<dyn Fn(&mut Act)>>,
    downloads_hover: Option<Rc<dyn Fn(&mut Act, bool)>>,
    on_pick: Option<Pick>,
    on_menu: Option<Rc<dyn Fn(&mut Act, usize, Pointer)>>,
    on_add: Option<Rc<dyn Fn(&mut Act)>>,
    claims: bool,
    menu_press: MenuPress,
    draft: Option<(SpaceIcon, Seed)>,
    dock_capsule: bool,
}

/// The Cramped reveal's morph: from one revealed space to another.
#[derive(Clone, Debug, Default)]
struct Reveal {
    from: Option<usize>,
    to: Option<usize>,
    started: Option<f64>,
    seeded: bool,
}

/// A rail for a sidebar `width` wide, its presentation kept under `name`.
pub fn space_rail(cx: &mut Cx, name: &str, width: f32) -> SpaceRail {
    // Two rails in one scope are told apart by `name`; neither meets what
    // its caller named.
    let (reveal, hovered) = cx.component("space-rail", |cx| {
        cx.component(name, |cx| (cx.state("reveal", || Rc::new(RefCell::new(Reveal::default()))).get(cx), cx.state("hovered", || None::<usize>)))
    });
    let hovered_now = hovered.get(cx);
    let now = cx.now();
    SpaceRail {
        theme: cx.theme().clone(),
        width,
        spaces: Vec::new(),
        active: 0,
        swipe: None,
        now,
        reduced: cx.reduced_motion(),
        reveal,
        hovered,
        hovered_now,
        downloads: None,
        downloads_hover: None,
        on_pick: None,
        on_menu: None,
        on_add: None,
        claims: true,
        menu_press: MenuPress::Through,
        draft: None,
        dock_capsule: false,
    }
}

impl SpaceRail {
    /// Wrap the center space run in a frosted glass capsule pill and sculpt the
    /// flanking Downloads / `+` controls into circular glass buttons.
    pub fn dock_capsule(mut self, capsule: bool) -> Self {
        self.dock_capsule = capsule;
        self
    }
    /// The rail's colours: the frame's theme (blended while a space
    /// switch travels).
    pub fn theme(mut self, frame: &impl Themed) -> Self {
        self.theme = frame.kit_theme().clone();
        self
    }

    /// A space, with its theme's seed (its identity hue under the pointer).
    pub fn space(mut self, name: impl Into<String>, icon: SpaceIcon, seed: Seed) -> Self {
        self.spaces.push(RailSpace { name: name.into(), icon, seed });
        self
    }

    pub fn active(mut self, index: usize) -> Self {
        self.active = index;
        self
    }

    /// A swipe is showing: from `anchor`, at display progress `p`.
    pub fn swipe(mut self, swipe: Option<(usize, f32)>) -> Self {
        self.swipe = swipe;
        self
    }

    pub fn on_downloads(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.downloads = Some(Rc::new(handler));
        self
    }

    /// Observe the tray without replacing its own hover animation.
    pub fn on_downloads_hover(mut self, handler: impl Fn(&mut Act, bool) + 'static) -> Self {
        self.downloads_hover = Some(Rc::new(handler));
        self
    }

    pub fn on_pick(mut self, handler: impl Fn(&mut Act, usize) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// A secondary press on space `index`: its menu.
    pub fn on_context_menu(mut self, handler: impl Fn(&mut Act, usize, Pointer) + 'static) -> Self {
        self.on_menu = Some(Rc::new(handler));
        self
    }

    /// How a menu press on a space answers the host: by default it is
    /// left to the host.
    pub fn menu_press(mut self, answer: MenuPress) -> Self {
        self.menu_press = answer;
        self
    }

    pub fn on_add(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_add = Some(Rc::new(handler));
        self
    }

    /// A space being made: a preview chip after the spaces, in its theme's
    /// identity hue, with the active dot under it (the space you are about
    /// to be in), and every other space dimmed. It only shows: no press, no
    /// tip, not a tab.
    pub fn draft(mut self, icon: SpaceIcon, seed: Seed) -> Self {
        self.draft = Some((icon, seed));
        self
    }

    /// `false`: its presses are handled, but the host sees them as not
    /// taken, going down or coming up.
    pub fn claims(mut self, claims: bool) -> Self {
        self.claims = claims;
        self
    }

    /// How active each space is: 1 for the active one; during a swipe, the
    /// anchor `1 - |p|` and its neighbour `|p|`.
    fn activity(&self, i: usize) -> f32 {
        match self.swipe {
            Some((anchor, p)) => {
                let neighbour = if p >= 0.0 { anchor.checked_add(1) } else { anchor.checked_sub(1) }.filter(|&n| n < self.spaces.len());
                if i == anchor {
                    1.0 - p.abs()
                } else if Some(i) == neighbour {
                    p.abs()
                } else {
                    0.0
                }
            }
            None => (i == self.active) as u8 as f32,
        }
    }

    /// Where the active plate's left edge sits along the run, a plate `size`
    /// across: on the active space, or between a swipe's anchor and its
    /// neighbour by `|p|`. None when the rail shows no plate (spaces as
    /// dots, or a draft holding the active mark).
    fn plate_x(&self, layout: &RailLayout, size: f32) -> Option<f32> {
        let n = self.spaces.len();
        if n == 0 || layout.tier == RailTier::Cramped || self.draft.is_some() {
            return None;
        }
        let at = |i: usize| i.min(n - 1) as f32 * (layout.item + layout.gap) + (layout.item - size) / 2.0;
        Some(match self.swipe {
            Some((anchor, p)) => {
                let neighbour = if p >= 0.0 { anchor.checked_add(1) } else { anchor.checked_sub(1) }.filter(|&i| i < n);
                lerp(at(anchor), at(neighbour.unwrap_or(anchor)), p.abs())
            }
            None => at(self.active),
        })
    }

    /// Each entry's icon progress (1 icon, 0 dot), syncing the reveal.
    fn icon_progress(&self, tier: RailTier) -> Vec<f32> {
        let n = self.spaces.len();
        let mut r = self.reveal.borrow_mut();
        let active = (self.active < n).then_some(self.active);
        if tier != RailTier::Cramped {
            *r = Reveal { from: active, to: active, started: None, seeded: true };
            return vec![1.0; n];
        }
        let desired = self.hovered_now.filter(|&h| h < n).or(active);
        let clock = |r: &Reveal| match (r.started, self.reduced) {
            (Some(at), false) => ((self.now - at) / RAIL_MORPH).min(1.0) as f32,
            _ => 1.0,
        };
        if !r.seeded {
            *r = Reveal { from: desired, to: desired, started: None, seeded: true };
        }
        if clock(&r) >= 1.0 {
            r.from = r.to;
            r.started = None;
        }
        if desired != r.to {
            let outgoing = if clock(&r) < 0.5 { r.from } else { r.to };
            *r = Reveal { from: outgoing, to: desired, started: Some(self.now), seeded: true };
        }
        let eased = ease_out_cubic(clock(&r));
        (0..n)
            .map(|i| match (r.from == r.to, r.from == Some(i), r.to == Some(i)) {
                (true, _, to) => to as u8 as f32,
                (false, true, _) => 1.0 - eased,
                (false, _, true) => eased,
                _ => 0.0,
            })
            .collect()
    }
}

impl SpaceRail {
    /// The rail's element. It takes the view's `Cx` to keep frames coming
    /// while its reveal morphs.
    pub fn build(self, cx: &mut Cx) -> El {
        let rail = self;
        let t = &rail.theme;
        let g = glaze(t);
        let n = rail.spaces.len();
        // The draft's chip takes a place in the run like a space.
        let avail = rail_available(rail.width);
        let total_slots = n + usize::from(rail.draft.is_some());
        let layout = rail_layout(avail, total_slots);
        let (cramped_icon_slot, cramped_dot_slot) = cramped_slots(avail, total_slots);
        let reveal = rail.icon_progress(layout.tier);
        let morphing = rail.reveal.borrow().started.is_some();
        cx.animate_while(morphing);
        let primary = primary_ink(t);
        let surface_l = t.surface.l;
        let box_h = if layout.tier == RailTier::Cramped { RAIL_ITEM_FULL } else { layout.item };
        let mut run = row().key("run").width(layout.run).gap(layout.gap).align(Align::Center).justify(Justify::Center).role(Role::TabList).label("Spaces");
        // Under the marks. It shrinks with a squeezed rail, so it never
        // covers a neighbour.
        let plate_size = RAIL_PLATE.min(layout.item);
        if let Some(x) = rail.plate_x(&layout, plate_size) {
            let plate = el()
                .key("active-plate")
                .left(0.0)
                .top((box_h - plate_size) / 2.0)
                .size(plate_size, plate_size)
                .radius(RAIL_PLATE_RADIUS * plate_size / RAIL_PLATE)
                .squircle()
                .fill(g.row_selected)
                .hairline(candy_rim(t))
                .shadows([contact_shadow(g)])
                .translate(x, 0.0)
                .pass_through()
                .decorative();
            // A swipe drives it directly; a pick glides it over.
            run = run.child(if rail.swipe.is_none() { plate.animate_look(motion::SNAPPY) } else { plate });
        }
        for (i, space) in rail.spaces.iter().enumerate() {
            let activity = rail.activity(i);
            let hovered = rail.hovered_now == Some(i);
            let tint = hovered.then(|| identity_mark(space.seed, surface_l, activity));
            let (ink, alpha) = rail_ink(primary, activity, tint);
            let tip_theme = t.clone();
            let tip = space.name.clone();
            let hover = rail.hovered;
            let slot_w = if layout.tier == RailTier::Cramped {
                lerp(cramped_dot_slot, cramped_icon_slot, reveal[i])
            } else {
                layout.item
            };
            let mut entry = row()
                .key(format!("space-{i}"))
                .size(slot_w, box_h)
                .radius(6.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .fill(Paint::Clear)
                .hover(move |s| s.fill(g.row_hover))
                .cursor(Cursor::Pointer)
                .role(Role::Tab)
                .label(space.name.clone())
                .selected(i == rail.active)
                .tooltip(move || crate::tooltip(&tip_theme, tip.clone()).layer(Place::TOOLTIP))
                .on_hover(move |act, inside| {
                    hover.update(act, |h| {
                        if inside {
                            *h = Some(i);
                        } else if *h == Some(i) {
                            *h = None;
                        }
                    })
                })
                .child(rail_visual(&space.icon, layout.glyph, reveal[i], Paint::Raw(ink, alpha), ink, rail_emoji(activity, hovered)));
            if rail.draft.is_some() {
                entry = entry.opacity(RAIL_DRAFT_DIM);
            }
            if let Some(pick) = rail.on_pick.clone() {
                entry = on_down(entry.press_scale(0.94).pressed(|s| s.fill(Tok::Press)), rail.claims, Rc::new(move |act: &mut Act| pick(act, i)));
            }
            if let Some(menu) = rail.on_menu.clone() {
                entry = entry.on_context_menu(move |act, p| menu(act, i, p)).menu_press(rail.menu_press);
            }
            run = run.child(entry);
        }
        if let Some((icon, seed)) = &rail.draft {
            let tint = identity_mark(*seed, surface_l, DRAFT_PROMINENCE);
            let draft_w = if layout.tier == RailTier::Cramped { cramped_dot_slot } else { layout.item };
            let slot = row().key("space-draft").size(draft_w, box_h).align(Align::Center).justify(Justify::Center).decorative();
            let chip = if layout.tier == RailTier::Cramped {
                let dot = RAIL_DOT_SIZE.min(draft_w);
                slot.child(el().size(dot, dot).radius(dot / 2.0).fill(Paint::Raw(tint, 1.0)))
            } else {
                slot.child(
                    stack()
                        .size(layout.item, box_h)
                        .child(row().fill_width().fill_height().align(Align::Center).justify(Justify::Center).child(rail_visual(icon, layout.glyph, 1.0, Paint::Raw(tint, 1.0), tint, rail_emoji(DRAFT_PROMINENCE, false))))
                        .child(
                            row()
                                .key("dot")
                                .fill_width()
                                .fill_height()
                                .align(Align::End)
                                .justify(Justify::Center)
                                .child(el().size(RAIL_ACTIVE_DOT, RAIL_ACTIVE_DOT).radius(RAIL_ACTIVE_DOT / 2.0).fill(Paint::Raw(tint, 1.0))),
                        ),
                )
            };
            run = run.child(chip);
        }
        let claims = rail.claims;
        let capsule = rail.dock_capsule;
        let chip_shell = |key: &str, label: &str, handler: Option<Rc<dyn Fn(&mut Act)>>, content: El| -> El {
            let group = format!("kit-rail-{key}");
            let mut b = row()
                .key(key.to_string())
                .group(&group)
                .size(RAIL_ITEM_FULL, RAIL_ITEM_FULL)
                .radius(if capsule { RAIL_ITEM_FULL * 0.5 } else { 6.0 })
                .align(Align::Center)
                .justify(Justify::Center)
                .fill(if capsule { g.tile } else { Paint::Clear })
                .hover(move |s| s.fill(if capsule { g.tile_hover } else { g.row_hover }))
                .cursor(Cursor::Pointer)
                .role(Role::Button)
                .label(label.to_string())
                .child(content);
            if capsule {
                b = b.hairline(candy_rim(t)).shadows([contact_shadow(g)]);
            }
            if let Some(h) = handler {
                b = on_down(b.press_scale(0.94).pressed(|s| s.fill(Tok::Press)), claims, h);
            }
            b
        };
        // Quiet like an inactive space, brightening under the pointer.
        let chip = |key: &str, glyph: Glyph, size: f32, label: &str, handler: Option<Rc<dyn Fn(&mut Act)>>| -> El {
            let group = format!("kit-rail-{key}");
            let rest_opacity = if capsule { 0.68 } else { RAIL_INK_REST };
            let hover_opacity = if capsule { 0.96 } else { RAIL_INK_HOVER };
            let glyph_el = mark(glyph, size, Ink::Primary).opacity(rest_opacity).group_hover(&group, move |s| s.opacity(hover_opacity));
            chip_shell(key, label, handler, glyph_el)
        };
        let center = if capsule && total_slots > 0 {
            row()
                .key("capsule")
                .height(RAIL_ITEM_FULL + 2.0)
                .padding_xy(3.0, 0.0)
                .radius((RAIL_ITEM_FULL + 2.0) * 0.5)
                .fill(g.tile)
                .hairline(candy_rim(t))
                .shadows([contact_shadow(g)])
                .align(Align::Center)
                .justify(Justify::Center)
                .child(run)
        } else {
            run
        };
        let flank_min = RAIL_ITEM_FULL + RAIL_FLANK_GAP;
        let tray_hover = cx.component("space-rail", |cx| cx.state("downloads-hover", || false));
        let tray_hovered = tray_hover.get(cx);
        let left = row().key("left").grow().min_width(flank_min).justify(Justify::Start).children(rail.downloads.map(|h| {
            let rest_opacity = if capsule { 0.72 } else { RAIL_INK_REST };
            let hover_opacity = if capsule { 1.0 } else { RAIL_INK_HOVER };
            let hover_state = tray_hover.clone();
            let notify = rail.downloads_hover;
            chip_shell("downloads", "Downloads", Some(h), library_tray_icon(t, tray_hovered, rest_opacity, hover_opacity))
                .focusable()
                .native_cursor(Cursor::Pointer)
                .on_hover(move |act, over| {
                    hover_state.set(act, over);
                    if let Some(notify) = &notify {
                        notify(act, over);
                    }
                })
        }));
        let right = row().key("right").grow().min_width(flank_min).justify(Justify::End).children(rail.on_add.map(|h| chip("new-space", Glyph::Plus, 14.5, "New Space", Some(h))));
        row().key("space-rail").fill_width().height(RAIL_HEIGHT).padding_xy(RAIL_PAD, 2.0).align(Align::Center).child(left).child(center).child(right)
    }
}

/// The Library / Downloads mark: an open archive bin with a handle cut near
/// its rim and three keepsakes floating above it (a cloud, a dot and a
/// wedge), each its own layer on its own spring, seen through the bin's
/// mouth: nothing of them shows below the rim. Under the pointer they leap
/// out over a soft bloom, one after another (the cloud tipping, the wedge
/// turning once about itself, the dot popping highest) while the bin
/// settles; when the pointer leaves they drop back, and what the bounce
/// carries past the rim disappears into the bin. The springs are driven by
/// `hovered` (not `.group_hover`), so entering runs the choreography too
/// instead of snapping.
fn library_tray_icon(theme: &Theme, hovered: bool, rest_opacity: f32, hover_opacity: f32) -> El {
    use secant::vector::{Icon, Path};

    #[derive(Clone)]
    struct TrayParts {
        bin: Icon,
        cloud: Icon,
        wedge: Icon,
        dot: Icon,
    }

    thread_local! {
        static PARTS: TrayParts = {
            use super::glyphs::{LIBRARY_BIN, LIBRARY_CLOUD, LIBRARY_DOT, LIBRARY_WEDGE};
            let part = |d: &str| Icon::new([0.0, 0.0, 24.0, 24.0], vec![Path::parse(d).expect("valid tray glyph path").fill()]);
            TrayParts {
                bin: part(LIBRARY_BIN),
                cloud: part(LIBRARY_CLOUD),
                wedge: part(LIBRARY_WEDGE),
                dot: Icon::new([0.0, 0.0, 24.0, 24.0], vec![Path::circle(LIBRARY_DOT[0], LIBRARY_DOT[1], LIBRARY_DOT[2]).fill()]),
            }
        };
    }

    let parts = PARTS.with(|p| p.clone());
    let size = 18.0;
    let unit = size / 24.0;
    // The mouth: the keepsakes show only above this line, just over the rim
    // (11.4 units), and as far up and to the sides as they fly.
    let (mouth, reach) = (10.9 * unit, 8.0);
    let glow_core = if theme.dark { Paint::white(0.08) } else { Paint::Raw(theme.accent, 0.04) };
    let glow_halo = if theme.dark { Paint::white(0.58) } else { Paint::Raw(theme.accent, 0.24) };
    let lit = if hovered { hover_opacity } else { rest_opacity };
    // A keepsake turns and grows about its own middle, given in grid units.
    let keepsake = |shape: &Icon, key: &'static str, [cx, cy]: [f32; 2]| {
        icon(shape).key(key).left(reach).top(reach).size(size, size).origin(cx / 24.0, cy / 24.0).ink(Ink::Primary).decorative()
    };

    let glow = el()
        .key("tray-glow")
        .left(5.0)
        .top(2.5)
        .size(8.0, 4.5)
        .radius(2.25)
        .fill(glow_core)
        .shadow(Shadow::drop(0.0, 6.5).paint(glow_halo))
        .opacity(if hovered { 1.0 } else { 0.0 })
        .scale(if hovered { 1.15 } else { 0.65 })
        .translate(0.0, if hovered { -1.0 } else { 0.0 })
        .animate_look(Spring::new(0.32, 0.10))
        .pass_through()
        .decorative();

    let cloud = keepsake(&parts.cloud, "tray-cloud", [8.4, 6.9])
        .opacity(lit)
        .translate(if hovered { -0.6 } else { 0.0 }, if hovered { -2.0 } else { 0.0 })
        .rotate(if hovered { -9.0 } else { 0.0 })
        .scale(if hovered { 1.1 } else { 1.0 })
        .animate_look(Spring::new(0.42, 0.42));

    let wedge = keepsake(&parts.wedge, "tray-prism", [18.6, 7.8])
        .opacity(lit)
        .translate(if hovered { 0.9 } else { 0.0 }, if hovered { -1.7 } else { 0.0 })
        .rotate(if hovered { 360.0 } else { 0.0 })
        .scale(if hovered { 1.1 } else { 1.0 })
        .animate_look(Spring::new(0.50, 0.32).delay(0.03));

    let dot = keepsake(&parts.dot, "tray-dot", [14.9, 3.3])
        .opacity(if hovered { hover_opacity } else { rest_opacity * 0.68 })
        .translate(if hovered { 0.4 } else { 0.0 }, if hovered { -2.4 } else { 0.5 })
        .scale(if hovered { 1.18 } else { 0.84 })
        .animate_look(Spring::new(0.40, 0.5).delay(0.06));

    let keepsakes = stack().key("tray-mouth").left(-reach).top(-reach).size(size + 2.0 * reach, reach + mouth).clip().child(dot).child(cloud).child(wedge).pass_through().decorative();

    let bin = icon(&parts.bin)
        .key("tray-body")
        .left(0.0)
        .top(0.0)
        .size(size, size)
        .ink(Ink::Primary)
        .opacity(lit)
        .translate(0.0, if hovered { 0.45 } else { 0.0 })
        .animate_look(Spring::new(0.28, 0.12))
        .decorative();

    stack().size(size, size).child(glow).child(keepsakes).child(bin).decorative()
}

/// Act as the primary button goes down, letting the press on to the
/// sidebar, which takes focus.
/// The keyboard and assistive technology press it as a button. Claiming,
/// the press is the UI's; otherwise the host sees it as not taken.
fn on_down(el: El, claims: bool, handler: Rc<dyn Fn(&mut Act)>) -> El {
    let down = handler.clone();
    let el = el.on_pointer_down(move |act, p| {
        if p.button == Button::Primary && !p.modifiers.ctrl {
            down(act)
        }
    });
    let press = move |act: &mut Act| {
        if !act.by_pointer() {
            handler(act)
        }
    };
    if claims { el.on_press(press) } else { el.on_press_through(press) }
}

/// A space's icon at `size` points, tinted `ink` (an emoji keeps its own
/// colours), for the places that show it plainly.
pub(crate) fn space_icon_el(icon: &SpaceIcon, size: f32, ink: Paint) -> El {
    match icon {
        SpaceIcon::Glyph(g) => mark(*g, size, Ink::Primary).ink(ink),
        SpaceIcon::Phosphor(name) => match super::phosphor(name) {
            Some(shape) => secant::icon(&shape).size(size, size).ink(ink).decorative(),
            None => el().size(size, size).decorative(),
        },
        SpaceIcon::Emoji(e) => text(e.clone()).font_size(14.0).ink(ink).decorative(),
    }
}

/// An entry's dot and icon, crossfading and growing together by
/// `progress`: the mark in `paint`, an
/// emoji's wash in `wash_ink`, the emoji itself at `emoji` opacity.
fn rail_visual(icon: &SpaceIcon, glyph: f32, progress: f32, paint: Paint, wash_ink: Oklch, emoji: f32) -> El {
    let ip = progress.clamp(0.0, 1.0);
    let dot = RAIL_DOT_SIZE.min(glyph);
    let size = dot + (glyph - dot) * ip;
    let centred = |child: El| row().fill_width().fill_height().align(Align::Center).justify(Justify::Center).child(child);
    let mut layers = stack().size(glyph, glyph).decorative();
    if ip < 1.0 {
        layers = layers.child(centred(el().key("dot").size(size, size).radius(size / 2.0).fill(paint).opacity(1.0 - ip)));
    }
    if ip > 0.0 || matches!(icon, SpaceIcon::Emoji(_)) {
        let icon_el = match icon {
            // An inactive space keeps its own colours, only quieter: dimmed,
            // never desaturated. Kept mounted at
            // opacity 0 while collapsed to a dot so resizing in and out of
            // Cramped mode never reshapes the emoji text.
            SpaceIcon::Emoji(e) => {
                row()
                    .size(RAIL_GLYPH_FULL, RAIL_GLYPH_FULL)
                    .radius(RAIL_GLYPH_FULL / 2.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(Paint::Raw(wash_ink, RAIL_EMOJI_WASH_ALPHA))
                    // Set once at full size and scaled by transform: the rail's
                    // squeeze (and the dot morph) resize it every frame without
                    // reshaping or re-measuring the emoji text.
                    .scale(size / RAIL_GLYPH_FULL)
                    .child(text(e.clone()).font_size(14.0).opacity(emoji))
            }
            other => space_icon_el(other, size, paint),
        };
        layers = layers.child(centred(icon_el.key("icon").opacity(ip)));
    }
    layers
}

// --- The sheet -----------------------------

/// The sliding sheet of space columns: each column as wide as the sidebar,
/// the anchor at `-p · width` and its neighbour (the next space for
/// `p > 0`, the previous for `p < 0`) at `(±1 - p) · width`, clipped to the
/// sheet. They travel by transform, so nothing inside re-lays out or
/// springs behind the motion. Pass the progress in: a swipe's [`Swipe::display`] or a slide's
/// (`dir · (1 - eased)` for the incoming column). The neighbour is shown
/// only: it takes no presses.
pub struct SpaceSheet {
    width: f32,
    anchor: Option<El>,
    neighbour: Option<El>,
    progress: f32,
}

pub fn space_sheet(width: f32) -> SpaceSheet {
    SpaceSheet { width, anchor: None, neighbour: None, progress: 0.0 }
}

impl SpaceSheet {
    /// The column of the space the motion starts from (or the only one).
    pub fn anchor(mut self, column: impl Into<El>) -> Self {
        self.anchor = Some(column.into());
        self
    }

    /// The column of the space it travels to.
    pub fn neighbour(mut self, column: impl Into<El>) -> Self {
        self.neighbour = Some(column.into());
        self
    }

    /// How far the anchor has gone, in sheet widths (positive: toward the
    /// next space).
    pub fn progress(mut self, progress: f32) -> Self {
        self.progress = if progress.is_finite() { progress } else { 0.0 };
        self
    }
}

impl From<SpaceSheet> for El {
    fn from(s: SpaceSheet) -> El {
        let w = s.width;
        let p = s.progress;
        let mut sheet = stack().key("space-sheet").fill_width().grow().clip();
        if let Some(anchor) = s.anchor {
            sheet = sheet.child(column().key("anchor").width(w).fill_height().translate(-p * w, 0.0).child(anchor));
        }
        if let Some(neighbour) = s.neighbour {
            let x = (sign(p) - p) * w;
            sheet = sheet.child(column().key("neighbour").width(w).fill_height().translate(x, 0.0).pass_through().decorative().child(neighbour));
        }
        sheet
    }
}
