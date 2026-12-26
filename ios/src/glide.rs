//! What a trackpad's scroll does after the fingers leave it. UIKit reports
//! the scroll and its speed at the end, and nothing after: its own scroll
//! views slow down by themselves, so this does the same for Secant's.

use secant::motion::{DECELERATE, decelerate};

/// Points a second below which it stands still, as `UIScrollView` stops.
const STOPPED: f64 = 10.0;

pub(crate) struct Glide {
    pub at: (f32, f32),
    velocity: [f64; 2],
    last: f64,
}

impl Glide {
    /// From the speed the content had at `now`, if it had any.
    pub fn new(at: (f32, f32), velocity: (f64, f64), now: f64) -> Option<Glide> {
        let fast = velocity.0.hypot(velocity.1) > STOPPED && velocity.0.is_finite() && velocity.1.is_finite();
        fast.then_some(Glide { at, velocity: [velocity.0, velocity.1], last: now })
    }

    /// How far the content goes until `now`, and whether it goes on.
    pub fn step(&mut self, now: f64) -> ((f32, f32), bool) {
        let dt = (now - self.last).max(0.0);
        self.last = self.last.max(now);
        let [x, y] = self.velocity.map(|v| decelerate(v, DECELERATE, dt));
        self.velocity = [x.1, y.1];
        ((x.0 as f32, y.0 as f32), x.1.hypot(y.1) > STOPPED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_as_far_as_a_scroll_view_whatever_the_frames() {
        // UIScrollView's normal rate loses 0.2% a millisecond: from 1000
        // points a second that is v / (1000 * -ln 0.998) = 499.5 points.
        let whole = 1000.0 / (-(0.998f64.ln()) * 1000.0);
        for hz in [30.0, 60.0, 120.0] {
            let mut glide = Glide::new((0.0, 0.0), (0.0, -1000.0), 5.0).expect("fast enough");
            let (mut now, mut gone, mut going) = (5.0, 0.0f64, true);
            while going {
                now += 1.0 / hz;
                let ((dx, dy), on) = glide.step(now);
                assert_eq!(dx, 0.0);
                gone += dy as f64;
                going = on;
            }
            assert!(gone < 0.0 && whole + gone < 10.0 / 2.0 + 0.1, "at {hz} Hz it went {gone}, of {whole}");
        }
        assert!(Glide::new((0.0, 0.0), (3.0, 4.0), 0.0).is_none());
        assert!(Glide::new((0.0, 0.0), (f64::NAN, 4000.0), 0.0).is_none());
    }
}
