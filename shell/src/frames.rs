//! Frame pacing and input latency, measured where the shell draws.
//!
//! Each frame records when it started, what it cost (the UI's frame, then
//! the present), and the vsync it is meant for. Each pointer event records
//! its timestamp; the frame that first includes events closes them out: its
//! latency is from the newest of them (the position it shows) to the vsync
//! that frame is shown at (the next one when the frame's CPU work ran past
//! its own). Without the drawable's presented time (wgpu keeps it), that
//! vsync is the first one after the frame's work ends: a lower bound. Times are seconds on the
//! system's uptime clock, the one `NSEvent.timestamp` and `CADisplayLink`
//! use.
//!
//! `SECANT_FRAME_LOG=1` prints a summary line about once a second while
//! frames run; a scripted run's [`Outcome::frames_report`] carries the
//! whole run's.
//!
//! [`Outcome::frames_report`]: crate::Outcome::frames_report

/// Pacing and latency over a run of frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameReport {
    /// The display's refresh, from the clock's frame period (0 when the
    /// clock does not say).
    pub refresh_hz: f64,
    /// Frames drawn.
    pub frames: usize,
    /// Frames per second while frames were coming (gaps of more than four
    /// periods, when nothing changed, are left out).
    pub fps: f64,
    /// Frame cost on the CPU (UI frame plus present, not counting the wait
    /// for a drawable), milliseconds.
    pub cost_p50: f64,
    pub cost_p99: f64,
    /// The UI's frame alone (handlers, views, layout, scene).
    pub ui_p50: f64,
    pub ui_p99: f64,
    /// Where a frame's cost goes, p50 of each, ms: the UI's frame, the
    /// heads-up display's, encoding the draws, presenting (the copy into
    /// the drawable and the commit), and the rest (the shell's own work:
    /// sizes, accessibility, the log).
    pub parts: [f64; 5],
    /// Waiting for a drawable (frames queued ahead of the display).
    pub acquire_p50: f64,
    pub acquire_p99: f64,
    /// The GPU's time per frame, p50 and p99, ms, where it has timestamps:
    /// its span, wall time on a GPU other apps share too.
    pub gpu: Option<(f64, f64)>,
    /// The GPU time this process used per frame drawn, ms, as the driver
    /// counts it (other apps' work excluded), and how busy the whole GPU
    /// was, percent. A span that grows while this stays flat and the GPU
    /// is busy is the machine's load, not heavier frames.
    pub own_gpu: Option<f64>,
    pub gpu_busy: Option<u32>,
    /// Frames whose CPU work ran past the vsync they were meant for.
    pub missed: usize,
    /// Frames that waited more than half a period for a drawable: every
    /// drawable was still queued for the display, so frames were going out
    /// a vsync (or more) later than they were meant to.
    pub queued: usize,
    /// Frames that showed new pointer input, and how old the newest event
    /// each showed was when it reached the screen, ms: to the time the
    /// system says the frame reaches the glass where the clock says
    /// (`to_glass`), else to the first vsync after the frame's work, a
    /// lower bound that leaves out the window server's composite.
    pub events: usize,
    pub to_glass: bool,
    /// Input events that arrived (each frame showing input closes out
    /// all of its own): with `events` at 0 and this not, events arrive but
    /// no presented frame shows them.
    pub arrived: usize,
    /// Of those, the ones whose frame changed nothing on screen.
    pub showed_nothing: usize,
    /// Clock ticks that had nothing new to show (the clock stops after a
    /// few of them in a row: an idle window does not wake every vsync).
    pub unchanged: usize,
    pub latency_p50: f64,
    pub latency_p99: f64,
    /// Where that latency goes, p50 of each stage, ms: the event's own
    /// time to its handler running, the handler to the frame that takes it
    /// in starting, that frame's CPU work, and the end of that work to the
    /// glass.
    pub stages: [f64; 4],
    /// Pointer, scroll and key events the views were handed, whether or
    /// not they reached a frame log (`arrived` counts those that did).
    pub delivered: usize,
    /// Frames with input the display gave no presented time for (dropped,
    /// or a display that does not say, as a virtual one): their latency
    /// runs to the vsync they were due at instead.
    pub dropped: usize,
    /// The slowest frames' phases, ms: handlers, views, layout, paint,
    /// present.
    pub worst: Vec<[f64; 5]>,
    /// Frames with a presented time the display showed at a fixed cadence
    /// (`locked`: on the clock's vsync grid and more than one and a half
    /// periods after the frame's work ended, as when the window server
    /// runs its two-deep 120 Hz pipeline) and the rest (`free`: shown
    /// soon after they were ready).
    pub locked: usize,
    pub free: usize,
    /// Whole seconds of frames by the same measure: at least nine in ten
    /// frames locked, at most one in ten, and the rest.
    pub seconds: ShownSeconds,
}

/// Seconds of presented frames by how the display showed them (see
/// [`FrameReport::locked`]); seconds with fewer than 20 such frames are
/// left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShownSeconds {
    pub locked: usize,
    pub mixed: usize,
    pub free: usize,
}

/// Whether a frame reached the glass at the display's fixed cadence:
/// exactly on the clock's vsync grid (`target` and `period` from the
/// clock) and more than one and a half periods after its work ended.
pub(crate) fn locked(end: f64, target: f64, glass: f64, period: f64) -> bool {
    if period <= 0.0 {
        return false;
    }
    let grid = (glass - target) / period;
    (grid - grid.round()).abs() < 0.1 && glass - end > 1.5 * period
}

impl std::fmt::Display for FrameReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:.0} fps of {:.0} Hz over {} frames ({} missed, {} waited for a drawable); cost p50 {:.2} ms p99 {:.2} ms \
             (p50 ui {:.2} hud {:.2} encode {:.2} present {:.2} rest {:.2}; ui p99 {:.2}, acquire p99 {:.2}, gpu {}, own gpu {} ms/frame, gpu busy {}); \
             input to {} p50 {:.1} ms p99 {:.1} ms (event to handler {:.1}, to frame {:.1}, frame {:.1}, to glass {:.1}) over {} frames with input \
             ({} input events of {} delivered, {} showed nothing, {} with no presented time); \
             locked {} of {} frames shown, seconds {} locked {} mixed {} free",
            self.fps,
            self.refresh_hz,
            self.frames,
            self.missed,
            self.queued,
            self.cost_p50,
            self.cost_p99,
            self.parts[0],
            self.parts[1],
            self.parts[2],
            self.parts[3],
            self.parts[4],
            self.ui_p99,
            self.acquire_p99,
            self.gpu.map_or("n/a".to_string(), |(p50, p99)| format!("p50 {p50:.2} p99 {p99:.2}")),
            self.own_gpu.map_or("n/a".to_string(), |ms| format!("{ms:.2}")),
            self.gpu_busy.map_or("n/a".to_string(), |busy| format!("{busy}%")),
            if self.to_glass { "glass" } else { "vsync" },
            self.latency_p50,
            self.latency_p99,
            self.stages[0],
            self.stages[1],
            self.stages[2],
            self.stages[3],
            self.events,
            self.arrived,
            self.delivered,
            self.showed_nothing,
            self.dropped,
            self.locked,
            self.locked + self.free,
            self.seconds.locked,
            self.seconds.mixed,
            self.seconds.free,
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    start: f64,
    cost: f64,
    ui: f64,
    acquire: f64,
    missed: bool,
    queued: bool,
    /// GPU time of a recent frame, ms.
    gpu: Option<f64>,
    phases: [f64; 5],
    /// See [`FrameReport::parts`].
    parts: [f64; 5],
}

/// One window's log.
#[derive(Default)]
pub(crate) struct FrameLog {
    samples: Vec<Sample>,
    latencies: Vec<f64>,
    /// Each latency's stages (see [`FrameReport::stages`]), ms.
    stages: Vec<[f64; 4]>,
    /// Events no frame has included yet: their own time and when their
    /// handler ran.
    pending: Vec<(f64, f64)>,
    /// Frames presented with input, waiting for the time they reached the
    /// glass: the present's number, and the newest event's time, its
    /// handler's, and the frame's start and end.
    awaiting: Vec<Awaiting>,
    /// `SECANT_FRAME_TRACE`: a line per presented frame, for working out
    /// where frames land against the display's vsyncs.
    trace: Option<&'static std::sync::Mutex<std::io::BufWriter<std::fs::File>>>,
    dropped: usize,
    printed_dropped: usize,
    /// Frames shown locked and free (see [`FrameReport::locked`]), all
    /// told and as of the last printed line; the second being counted
    /// (its number on the uptime clock, locked and all frames in it) and
    /// the seconds done.
    shown: (usize, usize),
    printed_shown: (usize, usize),
    second: Option<(i64, usize, usize)>,
    seconds: ShownSeconds,
    printed_seconds: ShownSeconds,
    printed_delivered: usize,
    period: f64,
    printed: usize,
    /// Latencies already printed.
    printed_latencies: usize,
    printed_at: f64,
    print: bool,
    /// Whose log this is, on each printed line.
    name: String,
    /// Keep only recent frames (an app's window, not a scripted run's).
    rolling: bool,
    /// The last frame's target was its presentation time.
    to_glass: bool,
    /// Input events that arrived, and those whose frame showed nothing,
    /// in all and as of the last printed line.
    arrived: usize,
    showed_nothing: usize,
    printed_arrived: (usize, usize),
    unchanged: usize,
    /// The GPU's load when the log started and at the last line, and the
    /// frames drawn by then; and the last line's figures, for the HUD.
    load_first: Option<(crate::gpu_load::GpuLoad, usize)>,
    load_last: Option<(crate::gpu_load::GpuLoad, usize)>,
    load_shown: (Option<f64>, Option<u32>),
    /// Frames drawn, all told.
    drawn: usize,
}

/// A presented frame waiting for the time it reached the glass.
struct Awaiting {
    frame: u64,
    /// The newest input it showed: its own time and its handler's.
    input: Option<(f64, f64)>,
    start: f64,
    end: f64,
    /// The vsync it was due at, and whether that is the link's own
    /// presentation time.
    shown: f64,
    presentation: bool,
    target: f64,
}

/// What the heads-up display shows: the last [`HUD_FRAMES`] frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HudStats {
    pub fps: f64,
    pub refresh_hz: f64,
    pub cost_p50: f64,
    pub cost_p99: f64,
    pub acquire_p99: f64,
    /// None where the GPU has no timestamps.
    pub gpu: Option<(f64, f64)>,
    pub latency: Option<(f64, f64)>,
    /// Where the latency goes ([`FrameReport::stages`]).
    pub stages: [f64; 4],
    /// Input events that have arrived since the window opened.
    pub arrived: usize,
    /// This process's GPU time per frame, ms, and the whole GPU's busy
    /// percent, as of the last second.
    pub own_gpu: Option<f64>,
    pub gpu_busy: Option<u32>,
    /// Interval to the frame before, ms, and how the frame went.
    pub bars: Vec<(f32, Bar)>,
}

/// How a frame went, for its bar's color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Bar {
    #[default]
    OnTime,
    /// It waited for a drawable.
    Waited,
    /// Its work ran past its vsync.
    Late,
}

/// Frames the heads-up display covers: two seconds at 120 Hz.
pub(crate) const HUD_FRAMES: usize = 240;

/// What a frame did, for [`FrameLog::frame`].
pub(crate) struct FrameSample {
    /// When the frame started.
    pub start: f64,
    /// When its CPU work ended (after the present was queued).
    pub end: f64,
    /// The vsync it is meant for, and the display's period, when the clock
    /// says.
    pub target: Option<(f64, f64)>,
    /// `target` is when the system says the frame reaches the glass (a
    /// `CAMetalDisplayLink`'s presentation time, the window server's
    /// composite included), not the vsync the frame's work is due by.
    pub presentation: bool,
    pub ui: secant::FrameTimes,
    /// The heads-up display's own frame, seconds.
    pub hud: f64,
    pub present: Option<secant::gpu::PresentTiming>,
}

/// This process's GPU time per frame drawn between two readings, ms, and
/// the GPU's busy percent at the second.
fn load_between(from: Option<(crate::gpu_load::GpuLoad, usize)>, to: Option<(crate::gpu_load::GpuLoad, usize)>) -> (Option<f64>, Option<u32>) {
    let Some((to, drawn_to)) = to else { return (None, None) };
    let own = from.and_then(|(from, drawn_from)| {
        let frames = drawn_to.checked_sub(drawn_from).filter(|&n| n > 0)?;
        Some(to.own_ns.saturating_sub(from.own_ns) as f64 / 1e6 / frames as f64)
    });
    (own, to.busy)
}

/// Input events handed to any window's view, all told (see
/// [`FrameReport::delivered`]).
static DELIVERED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A view was handed an input event: counted before anything else can
/// lose it.
pub(crate) fn delivered() {
    DELIVERED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn delivered_so_far() -> usize {
    DELIVERED.load(std::sync::atomic::Ordering::Relaxed)
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn percentile(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * p).round() as usize]
}

impl FrameLog {
    pub(crate) fn new(print: bool, name: &str) -> FrameLog {
        let load = crate::gpu_load::sample().map(|l| (l, 0));
        // One line per presented frame: number, newest input's time and its
        // handler's (0 without input), the frame's start and end, the vsync
        // the clock said it was for, and when it reached the glass (0:
        // never), seconds on the uptime clock.
        // One file for the run, shared by every log (a benchmark starts a
        // log per configuration): made once, never truncated again.
        static TRACE: std::sync::OnceLock<Option<std::sync::Mutex<std::io::BufWriter<std::fs::File>>>> = std::sync::OnceLock::new();
        let trace = TRACE
            .get_or_init(|| {
                let path = std::env::var_os("SECANT_FRAME_TRACE")?;
                std::fs::File::create(path).ok().map(|f| std::sync::Mutex::new(std::io::BufWriter::new(f)))
            })
            .as_ref();
        // Each log's frames follow a line naming it (a benchmark's
        // configurations each start one).
        if let Some(mut trace) = trace.and_then(|t| t.lock().ok()) {
            use std::io::Write;
            let _ = writeln!(trace, "# {name}");
        }
        FrameLog { print, name: name.to_string(), load_first: load, load_last: load, trace, ..FrameLog::default() }
    }

    /// A log for an app's window, which runs for hours: it keeps only
    /// recent frames.
    pub(crate) fn rolling(print: bool, name: &str) -> FrameLog {
        FrameLog { rolling: true, ..FrameLog::new(print, name) }
    }

    /// The last [`HUD_FRAMES`] frames, for the heads-up display.
    pub(crate) fn hud(&self) -> HudStats {
        let from = self.samples.len().saturating_sub(HUD_FRAMES);
        let recent = &self.samples[from..];
        let lat_from = self.latencies.len().saturating_sub(HUD_FRAMES);
        let report = Self::summarize(recent, &self.latencies[lat_from..], &self.stages[lat_from.min(self.stages.len())..], self.period);
        let bars = recent
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let before = if i > 0 { recent[i - 1].start } else if from > 0 { self.samples[from - 1].start } else { s.start };
                let kind = if s.missed {
                    Bar::Late
                } else if s.queued {
                    Bar::Waited
                } else {
                    Bar::OnTime
                };
                (((s.start - before) * 1000.0) as f32, kind)
            })
            .collect();
        HudStats {
            fps: report.fps,
            refresh_hz: report.refresh_hz,
            cost_p50: report.cost_p50,
            cost_p99: report.cost_p99,
            acquire_p99: report.acquire_p99,
            gpu: report.gpu,
            latency: (report.events > 0).then_some((report.latency_p50, report.latency_p99)),
            stages: report.stages,
            arrived: self.arrived,
            own_gpu: self.load_shown.0,
            gpu_busy: self.load_shown.1,
            bars,
        }
    }

    /// Whether `SECANT_FRAME_LOG` asks for a log.
    pub(crate) fn wanted() -> bool {
        std::env::var("SECANT_FRAME_LOG").is_ok_and(|v| !v.is_empty() && v != "0")
    }

    /// Input arrived (a pointer, scroll, key or text event, or a step of a
    /// live resize), stamped `at`, its handler running at `handled`.
    pub(crate) fn event(&mut self, at: f64, handled: f64) {
        self.pending.push((at, handled));
        self.arrived += 1;
    }

    /// Presents that reached the glass ([`secant::gpu::Surface::take_presented`]):
    /// the frames with input among them close out their latency.
    pub(crate) fn presented(&mut self, done: &[(u64, f64)]) {
        for &(frame, at) in done {
            let Some(i) = self.awaiting.iter().position(|a| a.frame == frame) else { continue };
            let Awaiting { input, start, end, shown, presentation, target, .. } = self.awaiting.remove(i);
            if at > 0.0 {
                self.count_shown(locked(end, target, at, self.period), at);
            }
            if let Some(mut trace) = self.trace.and_then(|t| t.lock().ok()) {
                use std::io::Write;
                let (stamp, handled) = input.unwrap_or((0.0, 0.0));
                let _ = writeln!(trace, "{frame} {stamp:.6} {handled:.6} {start:.6} {end:.6} {target:.6} {at:.6}");
            }
            let Some((stamp, handled)) = input else { continue };
            // No presented time (a frame dropped, or a display that does
            // not report one, as a virtual display): the vsync it was due.
            let glass = if at > 0.0 { at } else { shown };
            self.to_glass = at > 0.0 || presentation;
            if at <= 0.0 {
                self.dropped += 1;
            }
            self.latencies.push((glass - stamp) * 1000.0);
            self.stages.push([(handled - stamp) * 1000.0, (start - handled) * 1000.0, (end - start) * 1000.0, (glass - end) * 1000.0]);
        }
        // A present whose handler never came (the layer went away) does not
        // wait forever.
        if self.awaiting.len() > 64 {
            let drop = self.awaiting.len() - 64;
            self.awaiting.drain(..drop);
        }
    }

    /// A frame shown at `at`, locked or not: counted, and its second.
    fn count_shown(&mut self, locked: bool, at: f64) {
        if locked {
            self.shown.0 += 1;
        } else {
            self.shown.1 += 1;
        }
        let second = at.floor() as i64;
        match &mut self.second {
            Some((s, l, n)) if *s == second => {
                *l += usize::from(locked);
                *n += 1;
            }
            current => {
                if let Some((_, l, n)) = current.take() {
                    self.seconds = Self::add_second(self.seconds, l, n);
                }
                *current = Some((second, usize::from(locked), 1));
            }
        }
    }

    fn add_second(mut seconds: ShownSeconds, locked: usize, all: usize) -> ShownSeconds {
        if all < 20 {
            return seconds;
        }
        if locked * 10 >= all * 9 {
            seconds.locked += 1;
        } else if locked * 10 <= all {
            seconds.free += 1;
        } else {
            seconds.mixed += 1;
        }
        seconds
    }

    /// The seconds done and the one being counted.
    fn seconds_so_far(&self) -> ShownSeconds {
        match self.second {
            Some((_, l, n)) => Self::add_second(self.seconds, l, n),
            None => self.seconds,
        }
    }

    /// A frame that changed nothing on screen: the events it took in
    /// showed nothing, so they have no latency to measure.
    pub(crate) fn unchanged(&mut self) {
        self.showed_nothing += self.pending.len();
        self.unchanged += 1;
        self.pending.clear();
    }

    pub(crate) fn frame(&mut self, f: FrameSample) {
        let present = f.present.unwrap_or_default();
        let (target, period) = match f.target {
            Some((target, period)) if period > 0.0 => (target, period),
            // No clock to say: the next vsync of a 60 Hz display.
            _ => (f.start + 1.0 / 60.0, if self.period > 0.0 { self.period } else { 1.0 / 60.0 }),
        };
        self.period = period;
        // Work that ends after the vsync it was meant for is shown at a
        // later one.
        let late = ((f.end - target) / period).ceil().max(0.0);
        let shown = target + late * period;
        // What the frame shows is the newest pointer position it took in:
        // how old that is when it reaches the screen is the lag the hand
        // feels. Older events in the same frame were drawn over.
        let input = self.pending.drain(..).reduce(|a, b| if b.0 >= a.0 { b } else { a });
        if present.frame > 0 {
            // Measured when the display says the frame was shown.
            self.awaiting.push(Awaiting { frame: present.frame, input, start: f.start, end: f.end, shown, presentation: f.presentation, target });
        } else if let Some((stamp, handled)) = input {
            {
                self.to_glass = f.presentation;
                self.latencies.push((shown - stamp) * 1000.0);
                self.stages.push([(handled - stamp) * 1000.0, (f.start - handled) * 1000.0, (f.end - f.start) * 1000.0, (shown - f.end) * 1000.0]);
            }
        }
        let ui = ms(f.ui.total);
        let present_ms = ms(present.acquire + present.encode + present.submit);
        self.samples.push(Sample {
            start: f.start,
            cost: (f.end - f.start) * 1000.0 - ms(present.acquire),
            ui,
            acquire: ms(present.acquire),
            missed: late > 0.0,
            queued: present.acquire.as_secs_f64() > period / 2.0,
            gpu: present.gpu.map(ms),
            phases: [ms(f.ui.handlers), ms(f.ui.view), ms(f.ui.layout), ms(f.ui.paint), present_ms],
            parts: {
                let (encode, submit) = (ms(present.encode), ms(present.submit));
                let hud = f.hud * 1000.0;
                let cost = (f.end - f.start) * 1000.0 - ms(present.acquire);
                [ui, hud, encode, submit, (cost - ui - hud - encode - submit).max(0.0)]
            },
        });
        self.drawn += 1;
        if self.rolling && self.samples.len() > 4 * HUD_FRAMES {
            let drop = self.samples.len() - HUD_FRAMES;
            self.samples.drain(..drop);
            self.printed = self.printed.saturating_sub(drop);
            let drop = self.latencies.len().saturating_sub(HUD_FRAMES);
            self.latencies.drain(..drop);
            self.stages.drain(..drop.min(self.stages.len()));
            self.printed_latencies = self.printed_latencies.saturating_sub(drop);
        }
        if f.end - self.printed_at >= 1.0 {
            let mut report = Self::summarize(&self.samples[self.printed..], &self.latencies[self.printed_latencies..], &self.stages[self.printed_latencies.min(self.stages.len())..], self.period);
            report.to_glass = self.to_glass;
            let now = crate::gpu_load::sample().map(|l| (l, self.drawn));
            (report.own_gpu, report.gpu_busy) = load_between(self.load_last, now);
            self.load_shown = (report.own_gpu, report.gpu_busy);
            self.load_last = now;
            report.arrived = self.arrived - self.printed_arrived.0;
            report.showed_nothing = self.showed_nothing - self.printed_arrived.1;
            self.printed_arrived = (self.arrived, self.showed_nothing);
            let delivered = delivered_so_far();
            report.delivered = delivered - self.printed_delivered.min(delivered);
            self.printed_delivered = delivered;
            report.dropped = self.dropped - self.printed_dropped;
            self.printed_dropped = self.dropped;
            (report.locked, report.free) = (self.shown.0 - self.printed_shown.0, self.shown.1 - self.printed_shown.1);
            self.printed_shown = self.shown;
            report.seconds = ShownSeconds {
                locked: self.seconds.locked - self.printed_seconds.locked,
                mixed: self.seconds.mixed - self.printed_seconds.mixed,
                free: self.seconds.free - self.printed_seconds.free,
            };
            self.printed_seconds = self.seconds;
            if self.print && report.frames > 1 {
                eprintln!("secant frames [{}]: {report}", self.name);
            }
            self.printed = self.samples.len();
            self.printed_latencies = self.latencies.len();
            self.printed_at = f.end;
            if let Some(mut trace) = self.trace.and_then(|t| t.lock().ok()) {
                use std::io::Write;
                let _ = trace.flush();
            }
        }
    }

    /// The whole run so far.
    pub(crate) fn report(&self) -> FrameReport {
        let (own_gpu, gpu_busy) = load_between(self.load_first, crate::gpu_load::sample().map(|l| (l, self.drawn)));
        FrameReport {
            to_glass: self.to_glass,
            arrived: self.arrived,
            showed_nothing: self.showed_nothing,
            unchanged: self.unchanged,
            delivered: delivered_so_far(),
            dropped: self.dropped,
            locked: self.shown.0,
            free: self.shown.1,
            seconds: self.seconds_so_far(),
            own_gpu,
            gpu_busy,
            ..Self::summarize(&self.samples, &self.latencies, &self.stages, self.period)
        }
    }

    fn summarize(samples: &[Sample], latencies: &[f64], stages: &[[f64; 4]], period: f64) -> FrameReport {
        let mut report = FrameReport { refresh_hz: if period > 0.0 { 1.0 / period } else { 0.0 }, frames: samples.len(), ..Default::default() };
        if samples.is_empty() {
            return report;
        }
        // Frames per second over the stretches where frames kept coming.
        let (mut busy, mut intervals) = (0.0, 0usize);
        for pair in samples.windows(2) {
            let gap = pair[1].start - pair[0].start;
            if period <= 0.0 || gap <= 4.0 * period {
                busy += gap;
                intervals += 1;
            }
        }
        report.fps = if busy > 0.0 { intervals as f64 / busy } else { 0.0 };
        let mut cost: Vec<f64> = samples.iter().map(|s| s.cost).collect();
        let mut ui: Vec<f64> = samples.iter().map(|s| s.ui).collect();
        let mut acquire: Vec<f64> = samples.iter().map(|s| s.acquire).collect();
        report.cost_p50 = percentile(&mut cost, 0.5);
        report.cost_p99 = percentile(&mut cost, 0.99);
        report.ui_p50 = percentile(&mut ui, 0.5);
        report.ui_p99 = percentile(&mut ui, 0.99);
        for (k, part) in report.parts.iter_mut().enumerate() {
            let mut values: Vec<f64> = samples.iter().map(|s| s.parts[k]).collect();
            *part = percentile(&mut values, 0.5);
        }
        report.acquire_p50 = percentile(&mut acquire, 0.5);
        report.acquire_p99 = percentile(&mut acquire, 0.99);
        let mut gpu: Vec<f64> = samples.iter().filter_map(|s| s.gpu).collect();
        report.gpu = (!gpu.is_empty()).then(|| (percentile(&mut gpu, 0.5), percentile(&mut gpu, 0.99)));
        report.missed = samples.iter().filter(|s| s.missed).count();
        report.queued = samples.iter().filter(|s| s.queued).count();
        let mut latency = latencies.to_vec();
        report.events = latency.len();
        report.latency_p50 = percentile(&mut latency, 0.5);
        report.latency_p99 = percentile(&mut latency, 0.99);
        for (k, stage) in report.stages.iter_mut().enumerate() {
            let mut values: Vec<f64> = stages.iter().map(|s| s[k]).collect();
            *stage = percentile(&mut values, 0.5);
        }
        let mut worst: Vec<&Sample> = samples.iter().collect();
        worst.sort_by(|a, b| b.cost.total_cmp(&a.cost));
        report.worst = worst.iter().take(3).map(|s| s.phases).collect();
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(start: f64, cost: f64, period: f64) -> FrameSample {
        FrameSample { start, end: start + cost, target: Some((start + period, period)), presentation: false, ui: Default::default(), hud: 0.0, present: None }
    }

    fn frame_at(start: f64, end: f64, period: f64) -> FrameSample {
        FrameSample { end, ..frame(start, 0.0, period) }
    }

    #[test]
    fn our_gpu_time_is_shared_out_over_the_frames_drawn_between_readings() {
        use crate::gpu_load::GpuLoad;
        let at = |ms: u64, busy: u32, drawn: usize| Some((GpuLoad { own_ns: ms * 1_000_000, busy: Some(busy) }, drawn));
        // 240 ms of GPU over 120 frames: 2 ms a frame; busy as of the second.
        assert_eq!(load_between(at(1000, 10, 30), at(1240, 70, 150)), (Some(2.0), Some(70)));
        // No frames between, or no first reading: no time per frame.
        assert_eq!(load_between(at(1000, 10, 30), at(1240, 70, 30)), (None, Some(70)));
        assert_eq!(load_between(None, at(1240, 70, 30)), (None, Some(70)));
        assert_eq!(load_between(at(1000, 10, 30), None), (None, None));
        // The line carries both.
        let line = FrameReport { own_gpu: Some(1.5), gpu_busy: Some(62), ..Default::default() }.to_string();
        assert!(line.contains("own gpu 1.50 ms/frame, gpu busy 62%"), "{line}");
    }

    #[test]
    fn a_log_reads_the_gpus_load_every_second_printing_or_not() {
        let p = 1.0 / 120.0;
        let mut log = FrameLog::rolling(false, "test");
        for i in 0..300 {
            log.frame(frame(i as f64 * p, 0.001, p));
        }
        if crate::gpu_load::sample().is_some() {
            assert!(log.hud().gpu_busy.is_some(), "{:?}", log.load_shown);
        }
    }

    #[test]
    fn latency_runs_from_the_event_to_the_vsync_its_frame_is_shown_at() {
        let p = 1.0 / 120.0;
        let mut log = FrameLog::new(false, "test");
        log.event(0.0, 0.001);
        log.frame(frame(0.002, 0.001, p)); // in time: shown at 0.002 + p
        log.event(0.010, 0.010);
        log.frame(frame(0.010, p + 0.001, p)); // ran past its vsync: one later
        let report = log.report();
        assert_eq!(report.events, 2);
        assert_eq!(report.missed, 1);
        let mut l = log.latencies.clone();
        l.sort_by(f64::total_cmp);
        assert!((l[0] - (0.002 + p) * 1000.0).abs() < 1e-6, "{l:?}");
        assert!((l[1] - 2.0 * p * 1000.0).abs() < 1e-6, "{l:?}");
        assert!((report.refresh_hz - 120.0).abs() < 1e-6);
    }

    #[test]
    fn latency_to_the_glass_waits_for_the_present_and_splits_into_stages() {
        let p = 1.0 / 120.0;
        let mut log = FrameLog::new(false, "test");
        let presented = |frame| FrameSample {
            present: Some(secant::gpu::PresentTiming { frame, ..Default::default() }),
            ..frame_at(0.020, 0.023, p)
        };
        // Event at 10 ms, handled at 12, its frame 20 to 23 ms, on the
        // glass at 45; an older event in the same frame is drawn over.
        log.event(0.005, 0.006);
        log.event(0.010, 0.012);
        log.frame(presented(7));
        assert!(log.latencies.is_empty(), "nothing until the frame is shown");
        // A frame the display never showed, and one presented unknown.
        log.event(0.030, 0.031);
        log.frame(presented(8));
        log.presented(&[(7, 0.045), (8, 0.0), (99, 0.05)]);
        let report = log.report();
        assert_eq!((report.events, report.dropped), (2, 1));
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        // The dropped one runs to its due vsync (20 ms + p): 0.03 to 0.0283.
        assert!(close(log.latencies[0], 35.0), "{:?}", log.latencies);
        assert!(close(log.latencies[1], (0.020 + p - 0.030) * 1000.0), "{:?}", log.latencies);
        let [a, b, c, d] = log.stages[0];
        assert!(close(a, 2.0) && close(b, 8.0) && close(c, 3.0) && close(d, 22.0), "{:?}", log.stages);
        // The last presented time says whether the line runs to the glass.
        log.event(0.040, 0.041);
        log.frame(presented(9));
        log.presented(&[(9, 0.06)]);
        let report = log.report();
        assert!(report.to_glass);
        // And the line says so.
        let line = report.to_string();
        assert!(line.contains("input to glass p50 20.0 ms p99 35.0 ms (event to handler 1.0,"), "{line}");
        assert!(line.contains("1 with no presented time"), "{line}");
    }

    /// A frame shown on the vsync grid well after its work is locked; one
    /// shown soon after it was ready, or off the grid, is free; whole
    /// seconds are counted by the share of each.
    #[test]
    fn frames_shown_at_a_fixed_cadence_count_as_locked_by_frame_and_by_second() {
        let p = 1.0 / 120.0;
        assert!(locked(0.002, 0.008, 0.008 + 2.0 * p, p), "two periods after its vsync");
        assert!(!locked(0.002, 0.008, 0.008, p), "on the grid, but shown as soon as it was ready");
        assert!(!locked(0.002, 0.008, 0.008 + 1.75 * p, p), "off the grid");
        assert!(!locked(0.002, 0.008, 0.008 + 2.0 * p, 0.0), "no period, no grid");
        let mut log = FrameLog::new(false, "test");
        let mut n = 0;
        // Second 100 locked, 101 free, 102 half and half, 103 too short,
        // 104 free and still being counted.
        for (second, count, every_locked) in [(100.0, 60, 1), (101.0, 60, 0), (102.0, 60, 2), (103.0, 5, 1), (104.0, 30, 0)] {
            for i in 0..count {
                n += 1;
                let start = second + 0.1 + i as f64 * p;
                log.frame(FrameSample { present: Some(secant::gpu::PresentTiming { frame: n, ..Default::default() }), ..frame_at(start, start + 0.002, p) });
                let is_locked = every_locked == 1 || (every_locked == 2 && i % 2 == 0);
                let glass = if is_locked { start + 3.0 * p } else { start + 0.009 };
                log.presented(&[(n, glass)]);
            }
        }
        let report = log.report();
        assert_eq!((report.locked, report.free), (60 + 30 + 5, 60 + 30 + 30));
        assert_eq!(report.seconds, ShownSeconds { locked: 1, mixed: 1, free: 2 });
        let line = report.to_string();
        assert!(line.contains("locked 95 of 215 frames shown, seconds 1 locked 1 mixed 2 free"), "{line}");
    }

    #[test]
    fn events_handed_to_a_view_count_whether_or_not_a_log_takes_them() {
        let before = delivered_so_far();
        delivered();
        delivered();
        assert!(delivered_so_far() >= before + 2);
        let line = FrameReport { arrived: 0, delivered: 5, ..Default::default() }.to_string();
        assert!(line.contains("(0 input events of 5 delivered"), "{line}");
    }

    #[test]
    fn a_frames_cost_splits_into_its_parts() {
        let p = 1.0 / 120.0;
        let mut log = FrameLog::new(false, "test");
        let ui = secant::FrameTimes { total: std::time::Duration::from_micros(700), ..Default::default() };
        let present = secant::gpu::PresentTiming {
            acquire: std::time::Duration::from_micros(2000),
            encode: std::time::Duration::from_micros(400),
            submit: std::time::Duration::from_micros(300),
            ..Default::default()
        };
        // 5 ms all told: 2 waiting for a drawable, 0.7 UI, 0.5 HUD, 0.4
        // encoding, 0.3 presenting, 1.1 the rest.
        log.frame(FrameSample { ui, hud: 0.0005, present: Some(present), ..frame(0.0, 0.005, p) });
        let r = log.report();
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(close(r.cost_p50, 3.0), "{r:?}");
        let [u, h, e, s, rest] = r.parts;
        assert!(close(u, 0.7) && close(h, 0.5) && close(e, 0.4) && close(s, 0.3) && close(rest, 1.1), "{:?}", r.parts);
        assert!(r.to_string().contains("(p50 ui 0.70 hud 0.50 encode 0.40 present 0.30 rest 1.10;"), "{r}");
    }

    #[test]
    fn idle_gaps_do_not_count_against_the_frame_rate() {
        let p = 1.0 / 120.0;
        let mut log = FrameLog::new(false, "test");
        for i in 0..10 {
            log.frame(frame(i as f64 * p, 0.001, p));
        }
        for i in 0..10 {
            log.frame(frame(5.0 + i as f64 * p, 0.001, p));
        }
        let fps = log.report().fps;
        assert!((fps - 120.0).abs() < 0.5, "{fps}");
    }
}
