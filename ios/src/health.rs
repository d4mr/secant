//! What to do when a frame fails on the GPU, apart from the GPU.

/// Failures this close together, in seconds, are one trouble.
const TOGETHER: f64 = 5.0;
/// Frames lost in a row before the drawing is set up anew.
const PATIENCE: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Remedy {
    /// Draw the frame again, in full.
    Redraw,
    /// Let go of the device and everything on it, and start over.
    Remake,
    /// Starting over did not help: leave the last frame up until the view's
    /// size, settings or window change, rather than fail at every tick.
    Rest,
}

/// The failures of late.
#[derive(Debug, Default)]
pub(crate) struct Trouble {
    at: Vec<f64>,
    remade: Option<f64>,
}

impl Trouble {
    pub fn note(&mut self, now: f64, lost: bool) -> Remedy {
        self.at.retain(|at| now - at < TOGETHER);
        self.at.push(now);
        if !lost && self.at.len() < PATIENCE {
            return Remedy::Redraw;
        }
        self.at.clear();
        let again = self.remade.is_some_and(|at| now - at < TOGETHER);
        self.remade = Some(now);
        if again { Remedy::Rest } else { Remedy::Remake }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_lost_frame_is_drawn_again_and_many_start_over() {
        let mut trouble = Trouble::default();
        assert_eq!(trouble.note(0.0, false), Remedy::Redraw);
        assert_eq!(trouble.note(100.0, false), Remedy::Redraw);
        assert_eq!(trouble.note(100.1, false), Remedy::Redraw);
        assert_eq!(trouble.note(100.2, false), Remedy::Remake);
        assert_eq!(trouble.note(200.0, true), Remedy::Remake, "a device that is gone, at once");
    }

    #[test]
    fn what_starting_over_does_not_cure_is_left_alone() {
        let mut trouble = Trouble::default();
        assert_eq!(trouble.note(0.0, true), Remedy::Remake);
        assert_eq!(trouble.note(1.0, true), Remedy::Rest);
        assert_eq!(trouble.note(20.0, true), Remedy::Remake, "much later it is worth another try");
    }
}
