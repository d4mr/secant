//! Moving a window by hand when it has a home: where it would be if nobody
//! had moved it. It holds on there, each way by itself, so that putting it
//! back is as easy as moving it was. The distances are in points.

/// A window this near its home takes the last of the way by itself.
const CATCH: f64 = 12.0;
/// And stays until it is pulled this far: more, so that it does not shake
/// loose at the edge of the catch.
const HOLD: f64 = 20.0;
/// The guides are full up to here, and gone from [`FAR`] on.
const NEAR: f64 = 100.0;
const FAR: f64 = 300.0;
/// A press that moves less than this is a click.
const SLACK: f64 = 3.0;

/// Across and down, in points, y down.
pub(crate) type Pair = (f64, f64);

/// A window in hand.
pub(crate) struct Move {
    pressed: Pair,
    /// From the window's top-left to where it is held.
    grip: Pair,
    home: Pair,
    held: [bool; 2],
    begun: bool,
}

/// Where a window in hand goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moved {
    /// Its top-left.
    pub at: Pair,
    /// How far that is from home.
    pub away: Pair,
    /// How strongly to show the guides at home's sides, and at its top.
    pub guides: [f64; 2],
    /// Which way it came home just now.
    pub caught: [bool; 2],
}

impl Move {
    /// The pointer went down at `pointer` on a window whose top-left is `at`.
    pub fn new(pointer: Pair, at: Pair, home: Pair) -> Move {
        let home_at = |a: f64, b: f64| (a - b).abs() < 0.5;
        Move {
            pressed: pointer,
            grip: (pointer.0 - at.0, pointer.1 - at.1),
            home,
            held: [home_at(at.0, home.0), home_at(at.1, home.1)],
            begun: false,
        }
    }

    /// Whether it has moved at all, or only been pressed.
    pub fn begun(&self) -> bool {
        self.begun
    }

    /// The pointer is at `pointer`; home is `home`, another on another
    /// screen. `None` while this may still be a click.
    pub fn to(&mut self, pointer: Pair, home: Pair) -> Option<Moved> {
        if !self.begun {
            if (pointer.0 - self.pressed.0).hypot(pointer.1 - self.pressed.1) < SLACK {
                return None;
            }
            self.begun = true;
        }
        if home != self.home {
            (self.home, self.held) = (home, [false; 2]);
        }
        let mut caught = [false; 2];
        let mut way = |i: usize, away: f64| {
            let holds = away.abs() <= if self.held[i] { HOLD } else { CATCH };
            caught[i] = holds && !self.held[i];
            self.held[i] = holds;
            if holds { 0.0 } else { away }
        };
        let away = (way(0, pointer.0 - self.grip.0 - home.0), way(1, pointer.1 - self.grip.1 - home.1));
        let shown = |away: f64| ((FAR - away.abs()) / (FAR - NEAR)).clamp(0.0, 1.0);
        Some(Moved { at: (home.0 + away.0, home.1 + away.1), away, guides: [shown(away.0), shown(away.1)], caught })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Pair = (400.0, 200.0);

    fn held_at_home() -> Move {
        Move::new((500.0, 220.0), HOME, HOME)
    }

    #[test]
    fn a_click_moves_nothing() {
        let mut hand = held_at_home();
        assert_eq!(hand.to((501.0, 221.0), HOME), None);
        assert!(!hand.begun());
    }

    #[test]
    fn it_lets_go_further_out_than_it_catches() {
        let mut hand = held_at_home();
        assert_eq!(hand.to((519.0, 220.0), HOME).unwrap().at, HOME, "pulled, not yet free");
        assert_eq!(hand.to((521.0, 220.0), HOME).unwrap().at, (421.0, 200.0), "free, and under the pointer");
        assert_eq!(hand.to((515.0, 220.0), HOME).unwrap().at, (415.0, 200.0), "inside the hold, but it is free");
        let home = hand.to((511.0, 220.0), HOME).unwrap();
        assert_eq!((home.at, home.caught), (HOME, [true, false]));
        assert_eq!(hand.to((510.0, 220.0), HOME).unwrap().caught, [false; 2], "caught once");
    }

    #[test]
    fn each_way_is_held_by_itself() {
        let mut hand = held_at_home();
        let moved = hand.to((505.0, 420.0), HOME).unwrap();
        assert_eq!((moved.at, moved.away), ((400.0, 400.0), (0.0, 200.0)));
        assert_eq!(moved.guides, [1.0, 0.5], "the sides are near, the top halfway gone");
    }

    #[test]
    fn a_guide_is_gone_far_from_home() {
        let mut hand = held_at_home();
        assert_eq!(hand.to((900.0, 220.0), HOME).unwrap().guides, [0.0, 1.0]);
    }

    #[test]
    fn another_screen_has_another_home() {
        let mut hand = held_at_home();
        let there = (2400.0, 200.0);
        let moved = hand.to((2400.0, 220.0), there).unwrap();
        assert_eq!((moved.at, moved.caught), ((2300.0, 200.0), [false, true]));
    }
}
