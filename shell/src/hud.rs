//! The heads-up display: frame rate against the display's refresh, a
//! rolling graph of frame intervals, CPU cost, the wait for a drawable, GPU
//! time and input latency, over the window's top-right corner.
//!
//! It is a `Ui` of its own, drawn over the window's scene by a renderer of
//! its own ([`Surface::present_with`](secant::gpu::Surface::present_with)):
//! it takes no input, so the pointer goes through it, and the window's view
//! never sees it. Its numbers change four times a second (only the digits
//! are shaped again); its graph changes with every frame. It draws only on
//! frames the window presents anyway, so it never makes a frame of its own.
//!
//! `SECANT_HUD=1` shows it from the start; Command-Shift-F shows or hides it.

use secant::color::Oklch;
use secant::prelude::*;

use crate::frames::{Bar, HUD_FRAMES, HudStats};

/// The graph's height for 33.3 ms (two 60 Hz periods), in points.
const GRAPH_H: f32 = 56.0;
const GRAPH_MS: f32 = 1000.0 / 30.0;

/// Whether `SECANT_HUD` asks for it from the start.
pub(crate) fn wanted() -> bool {
    std::env::var("SECANT_HUD").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// The numbers, as text: changed four times a second, not every frame.
#[derive(Clone, Debug, Default, PartialEq)]
struct Lines {
    fps: String,
    refresh: String,
    rows: Vec<String>,
}

/// The graph's bars.
#[derive(Clone, Debug, Default, PartialEq)]
struct Graph(Vec<(f32, Bar)>);

pub(crate) struct Hud {
    ui: Ui,
    lines_at: Option<std::time::Instant>,
}

fn paint(hex: &str, alpha: f32) -> Paint {
    Paint::Raw(Oklch::from_hex(hex).expect("a valid color"), alpha)
}

fn view(cx: &mut Cx) -> El {
    let lines = cx.read::<Lines>();
    let graph = cx.read::<Graph>();
    let ink = paint("#f2f2f2", 1.0);
    let dim = paint("#a8a8b0", 1.0);
    let at = |ms: f32| GRAPH_H - (ms / GRAPH_MS).min(1.0) * GRAPH_H;
    let guide = |ms: f32| el().size(HUD_FRAMES as f32, 1.0).offset(0.0, at(ms)).fill(paint("#ffffff", 0.22));
    // Always HUD_FRAMES bars (the ones not yet measured faint and flat):
    // the same primitives every frame, so a frame that changes only the
    // graph and the numbers is drawn again only there.
    let missing = HUD_FRAMES.saturating_sub(graph.0.len());
    let shown = &graph.0[graph.0.len().saturating_sub(HUD_FRAMES)..];
    let bars = (0..HUD_FRAMES).map(|i| {
        let (ms, color) = match i.checked_sub(missing).map(|k| shown[k]) {
            None => (0.0, paint("#ffffff", 0.06)),
            Some((ms, Bar::OnTime)) => (ms, paint("#4cd07d", 0.9)),
            Some((ms, Bar::Waited)) => (ms, paint("#f0b440", 0.95)),
            Some((ms, Bar::Late)) => (ms, paint("#f05a5a", 0.95)),
        };
        let top = at(ms.max(0.5));
        el().size(1.0, GRAPH_H - top).offset(i as f32, top).fill(color)
    });
    let plot = stack()
        .size(HUD_FRAMES as f32, GRAPH_H)
        .fill(paint("#000000", 0.35))
        .child(guide(1000.0 / 120.0))
        .child(guide(1000.0 / 60.0))
        .children(bars);
    let big = row()
        .gap(6.0)
        .child(text(lines.fps.clone()).font(Font::Mono).font_size(26.0).weight(600.0).ink(ink))
        .child(text(lines.refresh.clone()).font(Font::Mono).font_size(11.0).ink(dim));
    let rows = lines.rows.iter().map(|row| text(row.clone()).font(Font::Mono).font_size(10.5).ink(ink));
    let panel = column()
        .padding(8.0)
        .gap(5.0)
        .radius(8.0)
        .fill(paint("#0c0c10", 0.94))
        .child(big)
        .child(plot)
        .children(rows);
    column().fill_width().fill_height().padding(10.0).child(row().fill_width().child(el().grow()).child(panel))
}

impl Hud {
    pub(crate) fn new() -> Hud {
        Hud { ui: Ui::new(ThemeSpec { seed: Seed::new(0.2, 0.02, 270.0), appearance: Appearance::Dark }, view), lines_at: None }
    }

    /// Lay the display out over a window `w` x `h` points with `stats`,
    /// and return its scene.
    pub(crate) fn frame(&mut self, stats: &HudStats, w: f32, h: f32, scale: f32) -> &secant::scene::Scene {
        if self.lines_at.is_none_or(|at| at.elapsed().as_secs_f32() >= 0.25) {
            self.lines_at = Some(std::time::Instant::now());
            self.ui.provide(lines(stats));
        }
        self.ui.provide(Graph(stats.bars.clone()));
        self.ui.set_pixel_scale(scale);
        self.ui.frame(w, h, 0.0);
        self.ui.scene()
    }

    /// The display's own work so far (for its cost test).
    #[cfg(test)]
    pub(crate) fn work(&self) -> secant::Stats {
        self.ui.stats()
    }
}

fn lines(s: &HudStats) -> Lines {
    let pair = |p: Option<(f64, f64)>| p.map_or("  n/a".to_string(), |(a, b)| format!("{a:5.2} {b:5.2}"));
    Lines {
        fps: format!("{:3.0}", s.fps),
        refresh: format!("fps of {:.0} Hz", s.refresh_hz),
        rows: vec![
            "            p50   p99 ms".to_string(),
            format!("cpu       {:5.2} {:5.2}", s.cost_p50, s.cost_p99),
            format!("gpu       {}", pair(s.gpu)),
            format!(
                "own gpu   {}  busy {}",
                s.own_gpu.map_or("  n/a".to_string(), |ms| format!("{ms:5.2}")),
                s.gpu_busy.map_or("n/a".to_string(), |b| format!("{b}%"))
            ),
            format!("drawable        {:5.2}", s.acquire_p99),
            match s.latency {
                Some(_) => format!("input     {}", pair(s.latency)),
                None => format!("input      none ({} events)", s.arrived),
            },
            // Where the input's time goes: to its handler, to the frame,
            // the frame, to the glass.
            match s.latency {
                Some(_) => format!("  {:.1} {:.1} {:.1} {:.1}", s.stages[0], s.stages[1], s.stages[2], s.stages[3]),
                None => String::new(),
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(seed: f32) -> HudStats {
        HudStats {
            fps: 118.0 + seed as f64,
            refresh_hz: 120.0,
            cost_p50: 0.4,
            cost_p99: 1.2 + seed as f64,
            acquire_p99: 0.3,
            gpu: Some((1.1, 2.4)),
            latency: Some((12.0, 16.0)),
            stages: [1.0, 4.0, 1.5, 9.0],
            arrived: 0,
            own_gpu: Some(0.9 + seed as f64 * 0.01),
            gpu_busy: Some(40),
            bars: (0..HUD_FRAMES)
                .map(|i| {
                    let kind = match (i + seed as usize) % 37 {
                        0 => Bar::Late,
                        1 => Bar::Waited,
                        _ => Bar::OnTime,
                    };
                    (8.3 + ((i as f32 + seed) * 0.7).sin() * 2.0, kind)
                })
                .collect(),
        }
    }

    #[test]
    fn the_display_shows_our_own_gpu_time_and_how_busy_the_gpu_is() {
        let rows = lines(&HudStats { own_gpu: Some(1.234), gpu_busy: Some(62), ..stats(0.0) }).rows;
        assert!(rows.iter().any(|r| r.contains("own gpu") && r.contains("1.23") && r.contains("busy 62%")), "{rows:?}");
        let rows = lines(&HudStats { own_gpu: None, gpu_busy: None, ..stats(0.0) }).rows;
        assert!(rows.iter().any(|r| r.contains("own gpu") && r.contains("n/a")), "{rows:?}");
    }

    /// The display costs a small, flat amount a frame: the same with any
    /// numbers in it, and well under a millisecond with a full graph.
    ///
    /// Measured as work, so a loaded machine cannot fail it: between the
    /// quarter-second updates of its numbers a frame shapes no text, and
    /// the time is this thread's CPU time (time spent
    /// waiting for a core, which a load average of 30 made most of a wall
    /// clock's reading, is not counted).
    #[test]
    fn the_display_costs_a_small_flat_amount_a_frame() {
        fn cpu_ms() -> f64 {
            let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: a valid out-pointer for this thread's CPU clock.
            unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
            t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6
        }
        let mut hud = Hud::new();
        for i in 0..20 {
            hud.frame(&stats(i as f32), 1280.0, 820.0, 2.0);
        }
        let mut costs = Vec::new();
        let mut prims = Vec::new();
        let (mut quiet, mut quiet_text, mut quiet_measures) = (0, 0, 0);
        for i in 20..140 {
            let (before, updates) = (hud.work(), hud.lines_at);
            let started = cpu_ms();
            let scene = hud.frame(&stats(i as f32), 1280.0, 820.0, 2.0);
            prims.push(scene.prims.len());
            costs.push(cpu_ms() - started);
            let after = hud.work();
            if hud.lines_at == updates {
                quiet += 1;
                quiet_text += after.shapes - before.shapes;
                quiet_measures += after.measures - before.measures;
            }
        }
        assert!(quiet > 0, "some frames between updates");
        assert_eq!(quiet_text, 0, "no text shaped between updates of the numbers");
        assert_eq!(quiet_measures, 0, "no text measured again between updates of the numbers ({quiet} frames)");
        costs.sort_by(f64::total_cmp);
        let p50 = costs[costs.len() / 2];
        let budget = if cfg!(debug_assertions) { 6.0 } else { 0.6 };
        assert!(p50 < budget, "the display's frame p50 {p50:.3} ms of CPU");
        assert!(prims.iter().all(|&n| n == prims[0]), "a flat scene whatever the numbers: {prims:?}");
        assert!(prims[0] < HUD_FRAMES + 40, "a quad a bar and a few more: {}", prims[0]);
    }

    /// Its numbers change four times a second, not with every frame: they
    /// stay readable, and their text is shaped again only then.
    #[test]
    fn numbers_change_four_times_a_second() {
        let mut hud = Hud::new();
        hud.frame(&stats(0.0), 800.0, 600.0, 2.0);
        hud.frame(&stats(5.0), 800.0, 600.0, 2.0);
        assert_eq!(hud.ui.read::<Lines>().fps, "118", "held until a quarter second has passed");
        std::thread::sleep(std::time::Duration::from_millis(260));
        hud.frame(&stats(5.0), 800.0, 600.0, 2.0);
        assert_eq!(hud.ui.read::<Lines>().fps, "123");
    }

    /// The bars sit at the right edge, newest last, colored by how each
    /// frame went, and their heights follow the intervals.
    #[test]
    fn bars_show_each_frames_interval_and_how_it_went() {
        let mut hud = Hud::new();
        let mut s = stats(0.0);
        s.bars = vec![(1000.0 / 120.0, Bar::OnTime), (1000.0 / 60.0, Bar::Waited), (40.0, Bar::Late)];
        let scene = hud.frame(&s, 800.0, 600.0, 2.0).clone();
        let mut bars: Vec<_> = scene.quads().filter(|q| q.rect[2] == 1.0).map(|q| (q.rect, q.color)).collect();
        bars.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
        assert_eq!(bars.len(), HUD_FRAMES, "a bar for every frame the graph holds, measured or not");
        let bars = &bars[HUD_FRAMES - 3..];
        // The same primitives with fewer measured: only their places and
        // colors change.
        s.bars.truncate(1);
        assert_eq!(hud.frame(&s, 800.0, 600.0, 2.0).prims.len(), scene.prims.len());
        let h: Vec<f32> = bars.iter().map(|b| b.0[3]).collect();
        assert!((h[0] - GRAPH_H / 4.0).abs() < 0.6 && (h[1] - GRAPH_H / 2.0).abs() < 0.6, "{h:?}");
        assert!((h[2] - GRAPH_H).abs() < 0.01, "a long frame is cut at the top: {h:?}");
        assert!(bars[1].0[0] - bars[0].0[0] == 1.0 && bars[2].0[0] - bars[1].0[0] == 1.0);
        assert!(bars[0].1 != bars[1].1 && bars[1].1 != bars[2].1, "three colors");
        let panel = scene.quads().map(|q| q.rect[0] + q.rect[2]).fold(0.0f32, f32::max);
        assert!(panel > 780.0 && panel <= 790.0, "top-right, inside a 10 pt margin: {panel}");
    }
}
