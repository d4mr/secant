//! Springs. Views state targets; the runtime animates toward them.
//!
//! A spring is advanced with the closed-form solution of the damped harmonic
//! oscillator, not by numeric integration. That makes it exact at any frame
//! rate, and because each step starts from the current value AND velocity,
//! changing the target mid-flight continues the motion instead of restarting
//! it.

/// A spring described the way designers describe one: how long it takes and
/// how much it overshoots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Natural angular frequency, rad/s.
    omega: f32,
    /// Damping ratio. 1 = critically damped (no overshoot).
    zeta: f32,
    /// Seconds to hold still after a target changes before moving.
    pub(crate) delay: f32,
}

impl Spring {
    /// `duration` is the perceptual settle time in seconds; `bounce` in
    /// 0..1 is the amount of overshoot (0 = none).
    pub const fn new(duration: f32, bounce: f32) -> Self {
        let duration = if duration < 0.01 { 0.01 } else { duration };
        let bounce = if bounce < 0.0 {
            0.0
        } else if bounce > 0.95 {
            0.95
        } else {
            bounce
        };
        Spring { omega: std::f32::consts::TAU / duration, zeta: 1.0 - bounce, delay: 0.0 }
    }

    /// The two numbers Apple's designers use: `response`, roughly how many
    /// seconds it takes to reach its target, and `damping`, where 1 arrives
    /// without overshoot, less than 1 overshoots and more than 1 lags. A
    /// sheet is (0.3, 0.8), moving something (0.4, 1.0).
    ///
    /// ```
    /// use secant::motion::Spring;
    /// assert_eq!(Spring::response(0.4, 1.0), Spring::new(0.4, 0.0));
    /// ```
    pub const fn response(response: f32, damping: f32) -> Self {
        let mut spring = Spring::new(response, 0.0);
        spring.zeta = if damping > 0.05 { if damping < 10.0 { damping } else { 10.0 } } else { 0.05 };
        spring
    }

    /// The same spring, stiff enough that something arriving at `speed`
    /// (points a second) from `distance` points away does not run past.
    pub(crate) fn no_overshoot(mut self, distance: f32, speed: f32) -> Self {
        self.zeta = 1.0;
        if distance.abs() > 1e-3 {
            self.omega = self.omega.max(speed.abs() / distance.abs());
        }
        self
    }

    /// Wait `seconds` after a target changes before moving toward it: for
    /// staged motion (a body arriving a beat after its container). A target
    /// that changes again while waiting restarts the wait. Clamped to
    /// 0..10 seconds; not a number is no delay.
    ///
    /// ```
    /// use secant::motion::{self, Spring};
    /// let late = motion::SMOOTH.delay(0.08);
    /// assert_ne!(late, motion::SMOOTH);
    /// ```
    pub const fn delay(mut self, seconds: f32) -> Self {
        self.delay = if seconds > 0.0 { if seconds < 10.0 { seconds } else { 10.0 } } else { 0.0 };
        self
    }
}

/// A motion that repeats for as long as its element is shown, driven by the
/// host clock at paint time: the view is not rebuilt for it, and
/// `ui.animating()` stays true while one is visible. For spinners,
/// indeterminate progress and pulsing badges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cycle {
    /// One full turn clockwise every `period` seconds, about the center.
    Spin { period: f32 },
    /// Opacity from 1 down to `low` and back every `period` seconds.
    Pulse { period: f32, low: f32 },
    /// Moved right from 0 to `distance` points every `period` seconds, then
    /// back to 0 at once (an indeterminate bar's sweep; clip the track).
    Sweep { period: f32, distance: f32 },
    /// A glint passing: every `period` seconds, from one of its own widths
    /// before where it is placed to `spans − 1` widths past it, easing in
    /// and out (`head = ½ − ½·cos πt`), at opacity `sin π·head` so it is
    /// gone at both ends. Placed at a clipped track's start with `spans` =
    /// (track + width) / width, it crosses the track exactly. For a
    /// page-loading line.
    Glint { period: f32, spans: f32 },
}

impl Cycle {
    fn period(&self) -> f32 {
        let p = match *self {
            Cycle::Spin { period } | Cycle::Pulse { period, .. } | Cycle::Sweep { period, .. } | Cycle::Glint { period, .. } => period,
        };
        if p.is_finite() && p > 0.01 { p } else { 1.0 }
    }

    /// Where in its cycle this is at host time `now`, 0..1.
    pub(crate) fn phase(&self, now: f64) -> f32 {
        let period = self.period() as f64;
        let now = if now.is_finite() { now } else { 0.0 };
        (now.rem_euclid(period) / period) as f32
    }

    /// `(radians, opacity, dx)` at host time `now`, for an element `width`
    /// points wide.
    pub(crate) fn sample(&self, now: f64, width: f32) -> (f32, f32, f32) {
        let t = self.phase(now);
        match *self {
            Cycle::Spin { .. } => (t * std::f32::consts::TAU, 1.0, 0.0),
            Cycle::Pulse { low, .. } => {
                let low = if low.is_finite() { low.clamp(0.0, 1.0) } else { 0.5 };
                let wave = 0.5 + 0.5 * (t * std::f32::consts::TAU).cos();
                (0.0, low + (1.0 - low) * wave, 0.0)
            }
            Cycle::Sweep { distance, .. } => (0.0, 1.0, if distance.is_finite() { t * distance } else { 0.0 }),
            Cycle::Glint { spans, .. } => {
                let head = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
                let opacity = (std::f32::consts::PI * head).sin().max(0.0);
                let dx = (head * spans - 1.0) * width;
                (0.0, opacity, if dx.is_finite() { dx } else { 0.0 })
            }
        }
    }
}

/// Quick and exact: hover states, selection.
pub const SNAPPY: Spring = Spring::new(0.22, 0.0);
/// How a hover, focus or press look fades when it ends (it appears at
/// once): smooth and without overshoot, so the highlight glides off cleanly
/// instead of snapping away.
pub const STATE_OUT: Spring = Spring::new(0.24, 0.0);
/// No transition: lands in the next frame. For a highlight that follows
/// the pointer or the keys (a selected result), paired with
/// [`STATE_OUT`] for the one it leaves.
pub const INSTANT: Spring = Spring::new(0.01, 0.0);
/// Layout changes and surfaces moving.
pub const SMOOTH: Spring = Spring::new(0.38, 0.0);
/// Things that arrive: popovers, cards.
pub const BOUNCY: Spring = Spring::new(0.45, 0.22);

/// One animated scalar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sprung {
    pub value: f32,
    pub velocity: f32,
}

impl Sprung {
    /// At rest at `value`.
    pub fn at(value: f32) -> Self {
        Sprung { value, velocity: 0.0 }
    }

    /// Advance by `dt` seconds toward `target`. Returns true while still
    /// moving. `rest` is the distance below which the value snaps home.
    pub fn step(&mut self, target: f32, spring: Spring, dt: f32, rest: f32) -> bool {
        let x0 = self.value - target;
        let v0 = self.velocity;
        // Closer than a number this large can say is home: it would go on
        // for ever, and its frames with it.
        let rest = rest.max(target.abs() * 8.0 * f32::EPSILON);
        if x0.abs() < rest && v0.abs() < rest * 10.0 {
            *self = Sprung::at(target);
            return false;
        }
        let (w, z) = (spring.omega, spring.zeta);
        let (x, v) = if z < 0.999 {
            let wd = w * (1.0 - z * z).sqrt();
            let decay = (-z * w * dt).exp();
            let b = (v0 + z * w * x0) / wd;
            let (sin, cos) = (wd * dt).sin_cos();
            let x = decay * (x0 * cos + b * sin);
            let v = decay * ((b * wd - z * w * x0) * cos - (x0 * wd + z * w * b) * sin);
            (x, v)
        } else if z > 1.001 {
            let root = w * (z * z - 1.0).sqrt();
            let (slow, fast) = (root - z * w, -root - z * w);
            let a = (v0 - fast * x0) / (slow - fast);
            let b = x0 - a;
            let (es, ef) = ((slow * dt).exp(), (fast * dt).exp());
            (a * es + b * ef, a * slow * es + b * fast * ef)
        } else {
            let decay = (-w * dt).exp();
            let b = v0 + w * x0;
            (decay * (x0 + b * dt), decay * (v0 - w * b * dt))
        };
        self.value = target + x;
        self.velocity = v;
        true
    }
}

/// A finger let it go without speed, or a tap sent it: no overshoot.
pub const SETTLE: Spring = Spring::response(0.3, 1.0);
/// A finger threw it. It may pass its place by a hair, which is felt more
/// than seen: 1.3 points for one thrown at 1000 a second from 200 away.
pub const THROW: Spring = Spring::response(0.3, 0.85);

/// How much of its speed something thrown keeps each millisecond: a scroll
/// view's normal rate (`UIScrollView.DecelerationRate.normal`).
pub const DECELERATE: f64 = 0.998;
/// The quick rate, for pages and carousels (`DecelerationRate.fast`).
pub const DECELERATE_FAST: f64 = 0.99;

/// Slower than this, points a second, something thrown has stopped.
pub(crate) const STOPPED: f64 = 10.0;
/// How what went past an end comes back to it: as `UIScrollView` does.
pub(crate) const RETURN: Spring = Spring::new(0.575, 0.0);

/// Something thrown at `velocity` (points a second), `seconds` later: how
/// far it has come and how fast it still goes. `v(t) = v0·d^(1000t)`, and
/// the distance is its integral, so any number of steps adds up to one.
pub fn decelerate(velocity: f64, rate: f64, seconds: f64) -> (f64, f64) {
    let k = 1000.0 * rate.clamp(1e-6, 0.999_999).ln();
    let left = (k * seconds.max(0.0)).exp();
    (velocity * (left - 1.0) / k, velocity * left)
}

/// How far something let go at `velocity` (points a second) travels before
/// it stops, at [`DECELERATE`]: add it to where it is, and choose where to
/// settle from there instead of from where the finger left.
///
/// ```
/// use secant::motion::project;
/// assert!((project(1000.0) - 499.5).abs() < 0.1);
/// ```
pub fn project(velocity: f32) -> f32 {
    project_at(velocity, DECELERATE)
}

/// [`project`] at another rate.
pub fn project_at(velocity: f32, rate: f64) -> f32 {
    (-(velocity as f64) / (1000.0 * rate.clamp(1e-6, 0.999_999).ln())) as f32
}

/// How stiff a rubber band is: the share of a small pull that shows.
const RUBBER: f32 = 0.55;

/// How far something shows past its end when pulled `past` it, in a view
/// `size` long: a little over half at first, less and less further out, and
/// never more than `size`. `UIScrollView`'s curve. Works both ways.
pub fn rubber_band(past: f32, size: f32) -> f32 {
    if !(past.is_finite() && size > 0.0) {
        return 0.0;
    }
    let over = past.abs();
    ((1.0 - 1.0 / (over * RUBBER / size + 1.0)) * size).copysign(past)
}

/// The pull that shows as `shown` past the end: [`rubber_band`] undone.
pub fn rubber_band_pull(shown: f32, size: f32) -> f32 {
    if !(shown.is_finite() && size > 0.0) {
        return 0.0;
    }
    let share = (shown.abs() / size).min(0.999);
    (size / RUBBER * (1.0 / (1.0 - share) - 1.0)).copysign(shown)
}

/// How fast the content moves for a finger moving at 1, `past` the end.
pub(crate) fn rubber_band_slope(past: f32, size: f32) -> f32 {
    let d = past.abs() * RUBBER / size.max(1e-3) + 1.0;
    RUBBER / (d * d)
}

/// Fixed-timestep stepping fed by the host clock: for motion that must be
/// identical at any refresh rate, such as an explicit Euler settle whose
/// path depends on its step. Each frame, hand it the frame's `dt` (or the
/// host's clock with [`FixedStep::advance_to`]) and run the returned number
/// of steps of exactly `step` seconds. The sequence of states is the same
/// at 60, 120 or 144 Hz, and under jitter; only which frame shows which
/// step differs.
///
/// Time is accumulated in whole nanoseconds, so no rounding drifts in.
///
/// ```
/// use secant::motion::FixedStep;
/// let mut clock = FixedStep::new(0.016);
/// let (mut x, mut v) = (1.0f32, 0.0f32);
/// for _ in 0..120 {
///     clock.run(1.0 / 120.0, |dt| {
///         v += (-16.0 * 16.0 * x - 2.0 * 16.0 * v) * dt;
///         x += v * dt;
///     });
/// }
/// assert_eq!(clock.steps(), 62);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedStep {
    step_ns: u64,
    acc_ns: u64,
    max_steps: u32,
    last: Option<f64>,
    steps: u64,
}

impl FixedStep {
    /// Steps of `step` seconds (at least one microsecond).
    pub fn new(step: f64) -> Self {
        let step_ns = if step.is_finite() { (step * 1e9).round().max(1e3) as u64 } else { 16_000_000 };
        FixedStep { step_ns, acc_ns: 0, max_steps: u32::MAX, last: None, steps: 0 }
    }

    /// Run at most `n` steps per frame; time beyond that is dropped, as a
    /// cap on a long stall.
    pub fn max_steps(mut self, n: u32) -> Self {
        self.max_steps = n.max(1);
        self
    }

    /// The step, seconds, as the `f32` handed to each step.
    pub fn step(&self) -> f32 {
        (self.step_ns as f64 / 1e9) as f32
    }

    /// Steps taken so far.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Add `dt` seconds; returns how many steps are now due.
    pub fn advance(&mut self, dt: f64) -> u32 {
        let dt_ns = if dt.is_finite() && dt > 0.0 { (dt * 1e9).round().min(u64::MAX as f64 / 4.0) as u64 } else { 0 };
        self.acc_ns = self.acc_ns.saturating_add(dt_ns);
        let due = self.acc_ns / self.step_ns;
        let run = due.min(self.max_steps as u64);
        self.acc_ns = if run < due { 0 } else { self.acc_ns - run * self.step_ns };
        self.steps += run;
        run as u32
    }

    /// Advance to the host clock `now` (seconds); the first call only sets
    /// the epoch. Returns how many steps are due.
    pub fn advance_to(&mut self, now: f64) -> u32 {
        let dt = match self.last {
            Some(last) if now > last => now - last,
            Some(_) => 0.0,
            None => 0.0,
        };
        if now.is_finite() {
            self.last = Some(self.last.map_or(now, |last| last.max(now)));
        }
        self.advance(dt)
    }

    /// Add `dt` seconds and call `step` once per step that is due, with the
    /// step's length. Returns the number of steps run.
    pub fn run(&mut self, dt: f64, mut step: impl FnMut(f32)) -> u32 {
        let n = self.advance(dt);
        let h = self.step();
        for _ in 0..n {
            step(h);
        }
        n
    }

    /// How far into the next step the clock is, 0..1, for drawing between
    /// two states.
    pub fn alpha(&self) -> f32 {
        (self.acc_ns as f64 / self.step_ns as f64) as f32
    }

    /// Drop any partial step (when the motion starts or stops).
    pub fn reset(&mut self) {
        self.acc_ns = 0;
        self.last = None;
    }
}
