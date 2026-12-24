//! `SECANT_BENCH=pacing`: frame pacing on the display the window is on,
//! with no one at the controls.
//!
//! The window's [`bench_motion`](crate::Window::bench_motion) moves
//! something every frame (the chrome's sidebar width), the heads-up display
//! is on, and every frame is presented. The run steps through
//! [`matrix`]'s configurations, each for [`seconds`] (the first
//! [`WARMUP`] of each left out), prints a line for each to stderr, and
//! exits. `SECANT_BENCH_SECONDS` sets the time per configuration.

use secant::gpu::Pacing;

/// What drives frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    /// `-[NSView displayLinkWithTarget:selector:]`: a tick at each vsync;
    /// the frame takes a drawable itself.
    Display,
    /// `CAMetalDisplayLink`: a tick with a drawable and the time it will be
    /// shown, as early as the link judges the frame needs.
    Metal,
}

/// One configuration of the matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Config {
    pub link: Link,
    pub pacing: Pacing,
    /// The behind-window blur (a translucent layer the window server
    /// composites) or an opaque window.
    pub blur: bool,
    /// The lowest rate the clock asks the display for (Hz, at most the
    /// display's top rate, which is always the most and the preferred);
    /// None: two thirds of the top rate.
    pub min_hz: Option<u32>,
    /// The heads-up display drawn into each frame.
    pub hud: bool,
    /// The Metal layer marked opaque while the window stays translucent
    /// over its blur (the window server need not blend it).
    pub layer_opaque: bool,
    /// The Metal layer tagged sRGB (the window server color-matches it to
    /// the display) rather than untagged.
    pub srgb: bool,
}

impl Config {
    /// The default: the view's link, [`Pacing::default`], the blur,
    /// the heads-up display on.
    pub(crate) fn default_with(link: Link, pacing: Pacing) -> Config {
        Config { link, pacing, blur: true, min_hz: None, hud: true, layer_opaque: false, srgb: false }
    }
}

/// Whether the window's [`bench_motion`](crate::Window::bench_motion)
/// runs (`SECANT_BENCH_MOTION=0` turns it off: frames then come only from
/// the window's own animations, a spinner turning).
pub(crate) fn motion() -> bool {
    std::env::var("SECANT_BENCH_MOTION").as_deref() != Ok("0")
}

/// Seconds of each configuration left out while it settles.
pub(crate) const WARMUP: f64 = 0.4;

/// Whether `SECANT_BENCH=pacing` asks for the benchmark.
pub(crate) fn wanted() -> bool {
    std::env::var("SECANT_BENCH").is_ok_and(|v| v == "pacing")
}

/// Seconds per configuration (`SECANT_BENCH_SECONDS`, default 1.8: the
/// whole matrix in about twenty seconds).
pub(crate) fn seconds() -> f64 {
    std::env::var("SECANT_BENCH_SECONDS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > WARMUP).unwrap_or(1.8)
}

/// The configurations to run: [`matrix`], or those `SECANT_BENCH_ONLY`
/// names by number (`SECANT_BENCH_ONLY=1,7`).
pub(crate) fn chosen() -> Vec<Config> {
    let all = matrix();
    let Ok(only) = std::env::var("SECANT_BENCH_ONLY") else { return all };
    let picked: Vec<Config> = only.split(',').filter_map(|n| n.trim().parse::<usize>().ok()).filter_map(|n| all.get(n.wrapping_sub(1)).copied()).collect();
    if picked.is_empty() { all } else { picked }
}

/// The configurations, the default first; each of the others changes
/// one thing from it (the last, two), to find what keeps the display from
/// locking to its fixed two-deep cadence (each line counts the frames and
/// seconds that locked): the rate range the clock asks for, the clock
/// itself, the blur, the heads-up display, the layer's opacity and color
/// space, and presenting synced with the transaction.
pub(crate) fn matrix() -> Vec<Config> {
    let base = Config::default_with(Link::Display, Pacing::default());
    vec![
        base,
        Config { min_hz: Some(10), ..base },
        Config { min_hz: Some(120), ..base },
        Config { min_hz: Some(60), ..base },
        Config { blur: false, ..base },
        Config { link: Link::Metal, ..base },
        Config { hud: false, ..base },
        Config { layer_opaque: true, ..base },
        Config { srgb: true, ..base },
        Config { pacing: Pacing { display_sync: true, transaction: true, ..base.pacing }, ..base },
    ]
}

impl Config {
    pub(crate) fn name(&self) -> String {
        let p = &self.pacing;
        format!(
            "{:<13} {} drawables {} {} {} {}{} {}{}{}{}",
            match self.link {
                Link::Display => "CADisplayLink",
                Link::Metal => "CAMetalLink",
            },
            p.drawables,
            if p.acquire_late { "late " } else { "early" },
            if p.display_sync { "sync  " } else { "nosync" },
            if p.at_target { "at-target" } else { "immediate" },
            if p.transaction { "transaction " } else { "" },
            if self.blur { "blur" } else { "opaque" },
            self.min_hz.map_or("rate default".to_string(), |hz| format!("rate {hz}-max")),
            if self.hud { "" } else { " no-hud" },
            if self.layer_opaque { " layer-opaque" } else { "" },
            if self.srgb { " srgb" } else { "" },
        )
    }
}

/// How an app's window paces its frames: `SECANT_PACING` (comma-separated:
/// `metal` or `display`, `2` or `3` drawables, `late`, `target`, `sync` or
/// `nosync`, `tx` for presenting with the transaction, `min=N` for the
/// lowest rate the clock asks for), else the default.
///
/// The default is the view's `CADisplayLink` ticking each vsync and
/// [`Pacing::default`]: three drawables, no display sync, each frame
/// presented as soon as the GPU is done (`display,3,nosync`). On a
/// ProMotion panel under the window blur, a real drag measures 14 to 16 ms
/// from the event to the glass, where a `CAMetalDisplayLink` with two
/// synced drawables measures about 40: every synced configuration measures 31 to 41 ms from a frame's end to the glass,
/// this one 7 to 8. Some seconds the panel locks to a fixed cadence that
/// shows each frame two periods after its vsync (about 23 ms); the frame
/// log counts them.
pub(crate) fn choice(metal: bool) -> Config {
    let asked = std::env::var("SECANT_PACING").unwrap_or_default();
    parse(&asked, metal)
}

fn parse(asked: &str, metal: bool) -> Config {
    let mut min_hz = None;
    let mut link = Link::Display;
    let mut pacing = Pacing::default();
    // Words change the default: `2` alone is the default with two
    // drawables; `sync` puts the display's sync back.
    for word in asked.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        match word {
            "metal" if metal => link = Link::Metal,
            "metal" | "display" => link = Link::Display,
            "2" => pacing.drawables = 2,
            "3" => pacing.drawables = 3,
            "late" => pacing.acquire_late = true,
            "target" => pacing.at_target = true,
            "nosync" => pacing.display_sync = false,
            "sync" => pacing.display_sync = true,
            "tx" => pacing.transaction = true,
            other if other.strip_prefix("min=").and_then(|n| n.parse::<u32>().ok()).is_some() => {
                min_hz = other.strip_prefix("min=").and_then(|n| n.parse().ok());
            }
            other => eprintln!("secant: SECANT_PACING: no setting {other:?} (metal, display, 2, 3, late, target, sync, nosync, tx, min=N)"),
        }
    }
    pacing.handed = link == Link::Metal;
    Config { min_hz, ..Config::default_with(link, pacing) }
}

/// From 0 to 1 and back each second.
pub(crate) fn phase(seconds: f64) -> f32 {
    let t = seconds.rem_euclid(1.0) * 2.0;
    (if t <= 1.0 { t } else { 2.0 - t }) as f32
}

/// The summary line for a configuration (`n` of `of`).
pub(crate) fn line(n: usize, of: usize, config: &Config, report: &crate::FrameReport) -> String {
    format!(
        "secant bench pacing {n:>2}/{of}  {}:  fps {:.0}/{:.0}  waited {}/{}  late {}  acquire p50 {:.2} p99 {:.2}  gpu {}  cpu p99 {:.2}  \
         to {} p50 {:.1} p99 {:.1} ms (frame {:.1}, to glass {:.1}), {} with no presented time  \
         locked {}/{} frames, seconds {} locked {} mixed {} free  own gpu {} ms/frame  gpu busy {}",
        config.name(),
        report.fps,
        report.refresh_hz,
        report.queued,
        report.frames,
        report.missed,
        report.acquire_p50,
        report.acquire_p99,
        report.gpu.map_or("n/a".to_string(), |(a, b)| format!("p50 {a:.2} p99 {b:.2}")),
        report.cost_p99,
        if report.to_glass { "glass" } else { "vsync" },
        report.latency_p50,
        report.latency_p99,
        report.stages[2],
        report.stages[3],
        report.dropped,
        report.locked,
        report.locked + report.free,
        report.seconds.locked,
        report.seconds.mixed,
        report.seconds.free,
        report.own_gpu.map_or("n/a".to_string(), |ms| format!("{ms:.2}")),
        report.gpu_busy.map_or("n/a".to_string(), |busy| format!("{busy}%")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default first, each other changing one setting from it (the
    /// last, two), every setting asked about covered, no
    /// configuration twice, about twenty seconds in all.
    #[test]
    fn the_matrix_changes_one_thing_at_a_time_from_the_default() {
        let all = matrix();
        let first = parse("", true);
        assert_eq!(all[0], first);
        let changes = |c: &Config| {
            [
                c.link != first.link,
                c.pacing.drawables != first.pacing.drawables,
                c.pacing.display_sync != first.pacing.display_sync,
                c.pacing.acquire_late != first.pacing.acquire_late,
                c.pacing.at_target != first.pacing.at_target,
                c.pacing.transaction != first.pacing.transaction,
                c.blur != first.blur,
                c.min_hz != first.min_hz,
                c.hud != first.hud,
                c.layer_opaque != first.layer_opaque,
                c.srgb != first.srgb,
            ]
            .into_iter()
            .filter(|&d| d)
            .count()
        };
        for c in &all[1..all.len() - 1] {
            assert_eq!(changes(c), 1, "{}", c.name());
        }
        let last = all.last().unwrap();
        assert!(changes(last) == 2 && last.pacing.display_sync && last.pacing.transaction, "{}", last.name());
        for hz in [10, 60, 120] {
            assert!(all.iter().any(|c| c.min_hz == Some(hz)), "rate {hz}");
        }
        assert!(all.iter().any(|c| c.link == Link::Metal));
        assert!(all.iter().any(|c| !c.blur));
        assert!(all.iter().any(|c| !c.hud));
        assert!(all.iter().any(|c| c.layer_opaque));
        assert!(all.iter().any(|c| c.srgb));
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| b != a), "{} twice", a.name());
        }
        let total = all.len() as f64 * seconds();
        assert!((15.0..=30.0).contains(&total), "{total} s");
    }

    #[test]
    fn the_default_is_the_view_link_with_three_unsynced_drawables() {
        for metal in [true, false] {
            let c = parse("", metal);
            assert_eq!(c, Config::default_with(Link::Display, Pacing::default()));
            assert_eq!((c.pacing.drawables, c.pacing.display_sync, c.pacing.at_target, c.pacing.acquire_late, c.min_hz), (3, false, false, false, None));
            assert_eq!(parse("display,3,nosync", metal), c, "the default, spelled out");
        }
        assert!(parse("display,2,nosync,tx", true).pacing.transaction);
        let c = parse("display,2,late", true);
        assert_eq!((c.link, c.pacing.drawables, c.pacing.acquire_late, c.pacing.display_sync), (Link::Display, 2, true, false));
        assert!(parse("2,sync", true).pacing.display_sync);
        assert_eq!(parse("min=120", true).min_hz, Some(120));
        assert_eq!(parse("min=x", true).min_hz, None);
        assert_eq!(parse("metal,3", false).link, Link::Display, "no metal link to ask for");
        let c = parse("metal,2,sync", true);
        assert_eq!((c.link, c.pacing), (Link::Metal, Pacing { drawables: 2, display_sync: true, handed: true, ..Pacing::default() }));
    }

    #[test]
    fn the_motion_goes_there_and_back_each_second() {
        assert_eq!(phase(0.0), 0.0);
        assert!((phase(0.25) - 0.5).abs() < 1e-6);
        assert!((phase(0.5) - 1.0).abs() < 1e-6);
        assert!((phase(0.75) - 0.5).abs() < 1e-6);
        assert!(phase(1.0).abs() < 1e-6);
    }
}
