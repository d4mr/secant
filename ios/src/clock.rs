//! When the view draws, apart from UIKit: how fast its display link asks to
//! run, and the wake it is waiting for.

/// The display link's range: lowest, highest, preferred.
///
/// Apple's for something that follows a finger is 80 to 120, preferring 120
/// ("Optimizing iPhone and iPad apps to support ProMotion displays"). In
/// Low Power Mode iOS holds every app to 60 by itself; asking for no more
/// also when the phone is hot is what it wants of an app then.
pub(crate) fn rates(save_power: bool) -> [f32; 3] {
    if save_power { [30.0, 60.0, 60.0] } else { [80.0, 120.0, 120.0] }
}

/// The one delayed wake under way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Alarm(Option<f64>);

impl Alarm {
    /// Something wants a frame at `at`. True when a wake has to be made for
    /// it (in place of the one under way): the one there is comes too late.
    pub fn wants(&mut self, at: f64) -> bool {
        if self.0.is_some_and(|due| due <= at + 1e-3) {
            return false;
        }
        self.0 = Some(at);
        true
    }

    /// It rang, or was called off.
    pub fn clear(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_earlier_wake_takes_the_place_of_a_later_one() {
        let mut alarm = Alarm::default();
        assert!(alarm.wants(10.0), "a scrollbar fades in a while");
        assert!(!alarm.wants(12.0), "what comes later is looked at then");
        assert!(!alarm.wants(10.0));
        assert!(alarm.wants(9.0), "a long press is due before it");
        assert!(!alarm.wants(9.5));
        alarm.clear();
        assert!(alarm.wants(20.0));
    }

    #[test]
    fn a_phone_that_saves_power_is_asked_for_half() {
        assert_eq!(rates(false)[2], 120.0);
        assert!(rates(true).iter().all(|rate| *rate <= 60.0));
    }
}
