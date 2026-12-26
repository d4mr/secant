//! The fingers on the view, apart from UIKit: which number each has with
//! Secant, how it got here, and what a gesture recognizer says of them.

use secant::{Touch, TouchClaim};

/// How a touch reaches Secant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// It landed on what Secant draws: the recognizer has it.
    Own,
    /// It landed on a view of the host's that Secant may still want it from
    /// (`Ui::shares_touch_at`): the recognizer and that view both have it.
    Shared,
    /// By a view's own touch methods: through the text view over the focused
    /// field, or landing here after the recognizer gave its other fingers up.
    View,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    /// The address of UIKit's object, which stays the same for a touch.
    object: usize,
    id: u64,
    way: Way,
}

#[derive(Debug, Default)]
pub(crate) struct Fingers {
    down: Vec<Finger>,
    last: u64,
}

impl Fingers {
    /// A finger came down. If UIKit's object stood for another, whose end
    /// never came, that one is gone; the core hears of a new number.
    pub fn begin(&mut self, object: usize, way: Way) -> u64 {
        self.last += 1;
        self.down.retain(|finger| finger.object != object);
        self.down.push(Finger { object, id: self.last, way });
        self.last
    }

    /// The number of one that is down. `None` for one that Secant never saw
    /// come down: it is not Secant's to follow.
    pub fn id(&self, object: usize) -> Option<u64> {
        self.down.iter().find(|finger| finger.object == object).map(|finger| finger.id)
    }

    /// How one that is down gets here.
    pub fn way(&self, object: usize) -> Option<Way> {
        self.down.iter().find(|finger| finger.object == object).map(|finger| finger.way)
    }

    pub fn end(&mut self, object: usize) -> Option<u64> {
        let at = self.down.iter().position(|finger| finger.object == object)?;
        Some(self.down.remove(at).id)
    }

    /// Those the recognizer has, taken away from it.
    pub fn take_recognized(&mut self) -> Vec<u64> {
        let gone = self.down.iter().filter(|finger| finger.way != Way::View).map(|finger| finger.id).collect();
        self.down.retain(|finger| finger.way == Way::View);
        gone
    }

    pub fn clear(&mut self) {
        self.down.clear();
    }

    /// Whether the recognizer has any, and whether all of those are shared.
    pub fn recognized(&self) -> (bool, bool) {
        let mut ways = self.down.iter().map(|finger| finger.way).filter(|way| *way != Way::View).peekable();
        (ways.peek().is_some(), ways.all(|way| way == Way::Shared))
    }
}

/// Several fingers' samples in the order they happened. UIKit hands over one
/// finger's after the other's; two that part are only a pinch if both move
/// at once.
pub(crate) fn in_order(mut samples: Vec<Touch>) -> Vec<Touch> {
    // Stable: a finger's own samples keep their order, its end last.
    samples.sort_by(|a, b| a.time.total_cmp(&b.time));
    samples
}

/// What the recognizer's state becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Stay,
    Begin,
    Change,
    End,
    Cancel,
    Fail,
}

/// What just happened to the recognizer's fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// They are down: one came, moved, left others, or a frame went by.
    Held { moved: bool },
    /// The last one lifted.
    Lifted,
    /// The system took the last one away.
    Taken,
}

/// The recognizer's next state: UIKit then sorts out Secant's gestures
/// against everyone else's by the rules it has for its own.
///
/// `had` is whether Secant had the fingers, or could still use the tap, just
/// before they left. While all fingers are `shared` nothing is said of a tap:
/// it is the host's.
pub(crate) fn step(began: bool, claim: TouchClaim, had: TouchClaim, shared: bool, now: Now) -> Step {
    match (now, began) {
        (Now::Held { .. }, false) => match claim {
            TouchClaim::Taken => Step::Begin,
            // The host's view may have waited for this (an edge swipe).
            TouchClaim::Free if shared => Step::Fail,
            // On Secant's own drawing it goes on watching: another finger
            // may come, which a recognizer that failed never hears of.
            _ => Step::Stay,
        },
        (Now::Held { moved }, true) => if moved { Step::Change } else { Step::Stay },
        (Now::Lifted, true) => Step::End,
        (Now::Lifted, false) => match had {
            // A flick that began and ended within one event.
            TouchClaim::Taken => Step::End,
            TouchClaim::Undecided if !shared => Step::End,
            _ => Step::Fail,
        },
        (Now::Taken, true) => Step::Cancel,
        (Now::Taken, false) => Step::Fail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchClaim::{Free, Taken, Undecided};
    use secant::TouchPhase;

    #[test]
    fn a_finger_keeps_its_number_and_a_stranger_has_none() {
        let mut fingers = Fingers::default();
        let one = fingers.begin(0x10, Way::Own);
        let two = fingers.begin(0x20, Way::View);
        assert_eq!((fingers.id(0x10), fingers.id(0x20), fingers.id(0x30)), (Some(one), Some(two), None));
        assert_eq!(fingers.end(0x10), Some(one));
        assert_eq!(fingers.end(0x10), None);
        // UIKit uses its objects again.
        assert_ne!(fingers.begin(0x10, Way::Own), one);
    }

    #[test]
    fn what_the_recognizer_loses_is_not_the_text_views() {
        let mut fingers = Fingers::default();
        let one = fingers.begin(0x10, Way::Shared);
        let text = fingers.begin(0x20, Way::View);
        assert_eq!(fingers.recognized(), (true, true));
        fingers.begin(0x30, Way::Own);
        assert_eq!(fingers.recognized(), (true, false));
        assert_eq!(fingers.take_recognized().first(), Some(&one));
        assert_eq!(fingers.recognized().0, false);
        assert_eq!(fingers.id(0x20), Some(text));
    }

    #[test]
    fn two_fingers_samples_are_one_story() {
        let at = |id, phase, time| Touch::new(id, phase, 0.0, 0.0, time);
        let told = in_order(vec![
            at(1, TouchPhase::Moved, 1.0),
            at(1, TouchPhase::Moved, 3.0),
            at(1, TouchPhase::Ended, 3.0),
            at(2, TouchPhase::Moved, 2.0),
            at(2, TouchPhase::Moved, 3.0),
        ]);
        let story: Vec<_> = told.iter().map(|t| (t.id, t.time, t.phase)).collect();
        assert_eq!(
            story,
            [
                (1, 1.0, TouchPhase::Moved),
                (2, 2.0, TouchPhase::Moved),
                (1, 3.0, TouchPhase::Moved),
                (1, 3.0, TouchPhase::Ended),
                (2, 3.0, TouchPhase::Moved)
            ]
        );
    }

    #[test]
    fn it_begins_when_secant_is_sure_and_leaves_the_rest_to_the_host() {
        let held = Now::Held { moved: true };
        assert_eq!(step(false, Undecided, Undecided, true, held), Step::Stay);
        assert_eq!(step(false, Taken, Undecided, true, held), Step::Begin, "from now on the page has no finger");
        assert_eq!(step(true, Taken, Taken, true, held), Step::Change);
        assert_eq!(step(true, Taken, Taken, true, Now::Held { moved: false }), Step::Stay, "a frame went by");
        assert_eq!(step(true, Free, Taken, true, Now::Lifted), Step::End);
        assert_eq!(step(false, Free, Undecided, true, held), Step::Fail, "a page that waited may scroll");
        assert_eq!(step(false, Free, Free, false, held), Step::Stay, "a second finger may still come");
    }

    #[test]
    fn a_tap_is_whose_it_landed_on() {
        assert_eq!(step(false, Free, Undecided, false, Now::Lifted), Step::End);
        assert_eq!(step(false, Free, Undecided, true, Now::Lifted), Step::Fail, "the page was tapped");
        assert_eq!(step(false, Free, Free, false, Now::Lifted), Step::Fail, "nothing was");
        assert_eq!(step(false, Free, Taken, true, Now::Lifted), Step::End, "a flick within one event");
        assert_eq!(step(true, Free, Taken, false, Now::Taken), Step::Cancel);
        assert_eq!(step(false, Free, Undecided, false, Now::Taken), Step::Fail);
    }
}
