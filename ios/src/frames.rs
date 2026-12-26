//! What frames cost and how long input takes to show, measured in the app.
//!
//! The same stages as the shell's frame log (`shell/src/frames.rs`): the
//! time from a touch's own timestamp to the frame that shows it reaching the
//! glass, and where a frame's time goes on the way.

use std::collections::VecDeque;

/// Samples kept: about 17 seconds at 120 Hz.
const KEPT: usize = 2048;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sample {
    /// Seconds since the last tick, both frames drawn while something moved.
    pub interval: Option<f64>,
    pub ui: f64,
    pub acquire: f64,
    pub encode: f64,
    pub submit: f64,
    /// The whole tick on the main thread.
    pub total: f64,
    pub gpu: Option<f64>,
}

/// Frames and inputs while [`measure`](crate::SecantView::measure) is on.
#[derive(Default)]
pub(crate) struct Log {
    samples: VecDeque<Sample>,
    /// The oldest input the next presented frame answers.
    waiting: Option<f64>,
    /// Presents under way: their number and the input each answers.
    sent: VecDeque<(u64, f64)>,
    /// Presents under way: their number and the time each was made for.
    due: VecDeque<(u64, f64)>,
    late: u64,
    skipped: u64,
    latencies: VecDeque<f64>,
    /// From an input's timestamp to its handler.
    delivery: VecDeque<f64>,
    ticks: u64,
    presented: u64,
    dropped: u64,
}

fn push<T>(ring: &mut VecDeque<T>, value: T) {
    if ring.len() == KEPT {
        ring.pop_front();
    }
    ring.push_back(value);
}

impl Log {
    /// An input stamped `at` reached its handler at `now`.
    pub fn input(&mut self, at: f64, now: f64) {
        push(&mut self.delivery, now - at);
        self.waiting = Some(self.waiting.map_or(at, |first| first.min(at)));
    }

    pub fn tick(&mut self) {
        self.ticks += 1;
    }

    /// The GPU was behind, and a tick made no frame.
    pub fn skip(&mut self) {
        self.skipped += 1;
    }

    /// A frame was presented as number `frame`, to be seen at `target`.
    pub fn frame(&mut self, sample: Sample, frame: u64, target: f64) {
        push(&mut self.samples, sample);
        push(&mut self.due, (frame, target));
        self.presented += 1;
        if let Some(at) = self.waiting.take() {
            push(&mut self.sent, (frame, at));
        }
    }

    /// Presents that reached the glass (at 0: never shown).
    pub fn shown(&mut self, presented: &[(u64, f64)]) {
        for &(frame, at) in presented {
            while let Some((sent, target)) = self.due.pop_front_if(|(sent, _)| *sent <= frame) {
                // Half a frame at 120 Hz: the two clocks are not the same.
                self.late += (sent == frame && at > target + 1.0 / 240.0) as u64;
            }
            if at <= 0.0 {
                self.dropped += 1;
                continue;
            }
            while let Some(&(sent, input)) = self.sent.front().filter(|&&(sent, _)| sent <= frame) {
                self.sent.pop_front();
                // An earlier frame that never showed: this one shows its input.
                let _ = sent;
                push(&mut self.latencies, at - input);
            }
        }
    }

    pub fn report(&self) -> Report {
        let of = |f: fn(&Sample) -> Option<f64>| Percentiles::of(self.samples.iter().filter_map(f).collect());
        Report {
            ticks: self.ticks,
            frames: self.presented,
            dropped: self.dropped,
            late: self.late,
            skipped: self.skipped,
            interval: of(|s| s.interval),
            ui: of(|s| Some(s.ui)),
            acquire: of(|s| Some(s.acquire)),
            encode: of(|s| Some(s.encode)),
            submit: of(|s| Some(s.submit)),
            total: of(|s| Some(s.total)),
            gpu: of(|s| s.gpu),
            delivery: Percentiles::of(self.delivery.iter().copied().collect()),
            input_to_glass: Percentiles::of(self.latencies.iter().copied().collect()),
        }
    }
}

/// The middle, the tail and the worst of some times, milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Percentiles {
    pub count: usize,
    pub p50: f64,
    pub p99: f64,
    pub worst: f64,
}

impl Percentiles {
    /// Of times in seconds.
    fn of(mut seconds: Vec<f64>) -> Percentiles {
        seconds.sort_by(f64::total_cmp);
        let Some(&worst) = seconds.last() else { return Percentiles::default() };
        let at = |p: f64| seconds[((seconds.len() - 1) as f64 * p).round() as usize] * 1000.0;
        Percentiles { count: seconds.len(), p50: at(0.5), p99: at(0.99), worst: worst * 1000.0 }
    }
}

/// What was measured since [`measure`](crate::SecantView::measure) began.
/// Times are on the main thread but for `gpu`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub ticks: u64,
    pub frames: u64,
    /// Presents the system never showed.
    pub dropped: u64,
    /// Presents seen later than the refresh they were made for.
    pub late: u64,
    /// Ticks that made no frame because the GPU had two under way.
    pub skipped: u64,
    /// Between ticks while something moved.
    pub interval: Percentiles,
    /// Building, laying out and painting the scene.
    pub ui: Percentiles,
    /// Waiting for a drawable.
    pub acquire: Percentiles,
    pub encode: Percentiles,
    pub submit: Percentiles,
    /// The whole tick.
    pub total: Percentiles,
    pub gpu: Percentiles,
    /// From a touch's timestamp to its handler.
    pub delivery: Percentiles,
    /// From a touch's timestamp to its frame on the glass. Empty where the
    /// system does not say when a frame was shown.
    pub input_to_glass: Percentiles,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ticks {} frames {} dropped {} late {} skipped {}", self.ticks, self.frames, self.dropped, self.late, self.skipped)?;
        for (name, p) in [
            ("interval", self.interval),
            ("ui", self.ui),
            ("acquire", self.acquire),
            ("encode", self.encode),
            ("submit", self.submit),
            ("total", self.total),
            ("gpu", self.gpu),
            ("delivery", self.delivery),
            ("input-to-glass", self.input_to_glass),
        ] {
            write!(f, " | {name} p50 {:.2} p99 {:.2} max {:.2} ms (n={})", p.p50, p.p99, p.worst, p.count)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_frames_input_is_shown_by_the_next() {
        let mut log = Log::default();
        log.input(1.000, 1.002);
        log.input(1.004, 1.005);
        log.frame(Sample::default(), 1, 1.016);
        log.input(1.010, 1.011);
        log.frame(Sample::default(), 2, 1.024);
        log.skip();
        log.shown(&[(1, 0.0), (2, 1.030)]);
        let report = log.report();
        assert_eq!((report.dropped, report.input_to_glass.count), (1, 2));
        assert_eq!((report.late, report.skipped), (1, 1), "the second was made for 1.024");
        assert!((report.input_to_glass.worst - 30.0).abs() < 1e-6, "counted from the oldest input it answers");
        assert!((report.input_to_glass.p50 - 30.0).abs() < 1e-6 || (report.input_to_glass.p50 - 20.0).abs() < 1e-6);
        assert_eq!(report.delivery.count, 3);
    }

    #[test]
    fn nothing_measured_is_nothing() {
        assert_eq!(Log::default().report(), Report::default());
    }
}
