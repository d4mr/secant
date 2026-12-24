//! Frame pacing and input latency in a real window, measured: a live
//! script drags a sidebar's edge for a second through the window system's
//! own events, while the window runs on its display clock, as an app does.
//! Reports frames per second against the display's refresh, the frame cost
//! (CPU) and the time from each pointer event to the vsync whose frame
//! shows it, and fails past the thresholds below.
//!
//! With `SECANT_BENCH=pacing` it runs the pacing benchmark instead (on
//! the off-screen display): the sidebar sweeps by itself through every
//! configuration, one line each, and the run ends when the last is done.
//!
//! `harness = false`: AppKit runs on the main thread. Needs
//! `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay/ensure.sh). Thresholds are in
//! display periods, so they hold on a 60 Hz virtual display and a 120 Hz
//! panel alike. Pacing, latency and cost are checked in release builds; a
//! debug build only reports them.

#[cfg(target_os = "macos")]
fn main() {
    use std::time::Duration;

    use secant::prelude::*;
    use secant_shell::{Script, Shell, Titlebar, Translucency, Window};

    // A live run drives a real window on the window system's own clock: an
    // opt-in, never part of a plain `cargo test`.
    if std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
        println!("frame pacing: skipped (a live run; set SECANT_LIVE=1 to run it)");
        return;
    }
    if secant_shell::screen_locked() {
        println!("frame pacing: skipped ({})", secant_shell::SCREEN_LOCKED);
        return;
    }
    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("frame pacing: SECANT_OFFSCREEN_DISPLAY is not set; run tools/vdisplay/ensure.sh and export it.");
        std::process::exit(1);
    }

    /// The benchmark's sidebar width, when it runs.
    #[derive(Clone, Default)]
    struct Sweep(Option<f32>);

    /// A browser-like window: a sidebar of tabs whose trailing edge resizes
    /// it, and a page of text that reflows with it.
    fn chrome(cx: &mut Cx) -> El {
        let width = cx.state("width", || 240.0f32);
        let held = cx.state("held", || false);
        let w = cx.read::<Sweep>().0.unwrap_or_else(|| width.get(cx));
        let tabs = column().width(w).fill_height().padding(10.0).gap(4.0).children((0..30).map(|i| {
            row().height(28.0).fill_width().radius(6.0).fill(if i == 3 { Tok::Raised } else { Tok::Surface }).padding(6.0).child(
                text(format!("Tab {i}: a page with a title long enough to be cut short")).truncate(),
            )
        }));
        let edge = el()
            .label("Resize sidebar")
            .width(12.0)
            .fill_height()
            .cursor(Cursor::ResizeColumn)
            .capture()
            .on_pointer_down(move |act, _| held.set(act, true))
            .on_pointer_up(move |act, _| held.set(act, false))
            .on_pointer_move(move |act, p| {
                if held.get(act) {
                    width.set(act, p.x.round().clamp(160.0, 520.0));
                }
            });
        let page = column().fill_width().fill_height().padding(24.0).gap(10.0).fill(Tok::Raised).radius(10.0).children(
            (0..12).map(|i| text(format!("Paragraph {i}. Text that wraps as the page narrows and widens with the sidebar, line after line of it.")).wrap()),
        );
        row().fill_width().fill_height().child(tabs).child(edge).child(page)
    }

    let window = Window::new("Frame pacing").size(1000.0, 700.0).at(40.0, 40.0).titlebar(Titlebar::Transparent).translucent(Translucency::SystemBlur);
    if std::env::var("SECANT_BENCH").as_deref() == Ok("pacing") {
        let window = window.bench_motion(|ui, phase| ui.provide(Sweep(Some(160.0 + 360.0 * phase))));
        let spec = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
        let script = Script::new().live().timeout(Duration::from_secs(90)).frames(1_000_000);
        match Shell::new().window(window, spec, chrome).script(script).run() {
            Ok(outcome) => println!("frame pacing bench: done after {} script frames", outcome.frames),
            Err(problem) => {
                eprintln!("frame pacing bench: {problem}");
                std::process::exit(1);
            }
        }
        return;
    }
    // The drag, then a resize by steps (each drawn at once, as a live
    // resize is, while the display clock holds its own drawables), then
    // stillness long enough for the clock to stop.
    let mut script = Script::new().live().timeout(Duration::from_secs(30)).frames(30).drag("Resize sidebar", 240.0, 0.0, 1.5).frames(10);
    for i in 1..=20 {
        script = script.resize(1000.0 - 5.0 * i as f64, 700.0).frames(1);
    }
    script = script.frames(400);
    // With the heads-up display on, a picture of the window after the drag.
    if let Ok(path) = std::env::var("FRAME_PACING_SHOT") {
        script = script.capture_window(path);
    }
    // A second window animating all the while, as an app with a terminal or
    // a spinner open beside it: the two share the main thread and the
    // window server, and neither may hold the other up.
    fn busy(cx: &mut Cx) -> El {
        cx.request_frame();
        let turn = (cx.now() * 2.0).fract() as f32;
        stack().fill_width().fill_height().fill(Tok::Raised).child(el().size(80.0, 80.0).offset(40.0 + 300.0 * turn, 60.0).radius(40.0).fill(Tok::Accent))
    }
    let second = Window::new("Busy").size(500.0, 300.0).at(1060.0, 40.0).titlebar(Titlebar::Transparent).translucent(Translucency::SystemBlur);
    let spec = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    let outcome = match Shell::new().window(window, spec, chrome).window(second, spec, busy).script(script).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("frame pacing: {problem}");
            std::process::exit(1);
        }
    };
    let Some(report) = outcome.frames_report else {
        eprintln!("frame pacing: no frame report");
        std::process::exit(1);
    };
    println!("frame pacing: {report}");
    for w in &report.worst {
        println!("  slow frame: handlers {:.2} views {:.2} layout {:.2} paint {:.2} present {:.2} ms", w[0], w[1], w[2], w[3], w[4]);
    }
    let period = if report.refresh_hz > 0.0 { 1000.0 / report.refresh_hz } else { 1000.0 / 60.0 };
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            failures.push(what);
        }
    };
    // At least a third of the drag's vsyncs (other windows on a shared
    // off-screen display can cover this one, and a covered window does not
    // present).
    check(report.events as f64 > 0.5 * report.refresh_hz, format!("the drag's events reached the screen in {} frames", report.events));
    // Frames that show nothing new are not presented: the still frames
    // before and after the drag cost no drawable.
    // (and the 20 resize steps).
    check(report.frames <= report.events + 26, format!("{} frames presented for {} with input and 20 resize steps", report.frames, report.events));
    if cfg!(debug_assertions) {
        // An unoptimized build is too slow to hold a display's pace; it
        // only reports it.
        if !failures.is_empty() {
            eprintln!("frame pacing: {} failed", failures.len());
            std::process::exit(1);
        }
        println!("(pacing, latency and cost are checked in release builds)");
        return;
    }
    check(report.fps >= 0.9 * report.refresh_hz, format!("frames keep up with the display: {:.1} fps at {:.0} Hz", report.fps, report.refresh_hz));
    // The script hands its events to the view between frames, at any
    // point in a period; the display link's next tick draws them for the
    // vsync after it. So what a frame shows is half a period to a period
    // old when that frame starts, and a period more on screen; a frame
    // queued behind another adds a period.
    // Measured to the glass (a CAMetalDisplayLink says when its frame is
    // shown): two periods more, the window server compositing the
    // translucent window and the display scanning it out.
    let extra = if report.to_glass { 2.0 } else { 0.0 };
    check(
        report.latency_p50 <= (2.0 + extra) * period,
        format!("input to {} p50 {:.1} ms within {} periods", if report.to_glass { "glass" } else { "vsync" }, report.latency_p50, 2.0 + extra),
    );
    check(report.latency_p99 <= (3.0 + extra) * period, format!("input p99 {:.1} ms within {} periods", report.latency_p99, 3.0 + extra));
    // Every drawable still queued for the display means frames go out a
    // vsync (or more) behind; one may wait now and then, a stretch may not.
    check(report.queued <= 2, format!("frames that waited for a drawable: {} (at most 2)", report.queued));
    // GPU time from timestamp queries (every Apple GPU has them).
    check(report.gpu.is_some(), format!("GPU time per frame measured: {:?}", report.gpu));
    check(report.cost_p99 < 4.0, format!("frame cost p99 {:.2} ms under 4 ms", report.cost_p99));
    // An idle window's clock stops after a second of nothing to show (60
    // ticks at 60 Hz): the half second before the drag and the stillness
    // after it, not the 200 more of three seconds of stillness.
    check(report.unchanged < 140, format!("{} ticks with nothing to show (the clock stops when idle)", report.unchanged));
    if !failures.is_empty() {
        eprintln!("frame pacing: {} failed", failures.len());
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
