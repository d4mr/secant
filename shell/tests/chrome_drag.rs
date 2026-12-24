//! The kit's browser chrome in a real window, its split divider dragged
//! through the window system's own events while the window runs on its
//! display clock, as an app does: what a drag costs a frame and how long
//! the divider takes to follow. Reports, and fails past the thresholds
//! below.
//!
//! With `SECANT_BENCH=pacing` it runs the pacing benchmark on the chrome
//! instead (the divider sweeping by itself, one line per configuration).
//!
//! `harness = false`: AppKit runs on the main thread. A live run: only with
//! `SECANT_LIVE=1`, and on `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay).

#[cfg(target_os = "macos")]
#[path = "../../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

#[cfg(target_os = "macos")]
fn main() {
    use std::time::Duration;

    use secant::prelude::*;
    use secant_kit::chrome::PALETTES;
    use secant_kit::host_band;
    use secant_shell::{Script, Shell, Titlebar, Translucency, Window};

    if std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
        println!("chrome drag: skipped (a live run; set SECANT_LIVE=1 to run it)");
        return;
    }
    if secant_shell::screen_locked() {
        println!("chrome drag: skipped ({})", secant_shell::SCREEN_LOCKED);
        return;
    }
    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("chrome drag: SECANT_OFFSCREEN_DISPLAY is not set; run tools/vdisplay/ensure.sh and export it.");
        std::process::exit(1);
    }
    let spec = PALETTES[0].spec(Appearance::Dark);
    let window = Window::new("Chrome drag")
        .size(view::W as f64, view::H as f64)
        .at(20.0, 20.0)
        .titlebar(Titlebar::Transparent)
        .traffic_lights_centered(secant_kit::chrome::TRAFFIC_LIGHTS_X as f64, secant_kit::chrome::CONTROL_AXIS as f64)
        .translucent(Translucency::SystemBlur)
        .host_band(host_band)
        .setup(|ui| ui.provide(view::Browser::default()))
        .bench_motion(|ui, phase| ui.update::<view::Browser>(|b| b.split = 0.3 + 0.45 * phase));
    if std::env::var("SECANT_BENCH").as_deref() == Ok("pacing") {
        let script = Script::new().live().timeout(Duration::from_secs(90)).frames(1_000_000);
        if let Err(problem) = Shell::new().window(window, spec, view::browser).script(script).run() {
            eprintln!("chrome drag bench: {problem}");
            std::process::exit(1);
        }
        return;
    }
    // Still, then the divider dragged right and back, then still again.
    let script = Script::new()
        .live()
        .timeout(Duration::from_secs(30))
        .frames(30)
        .drag("Resize split", 260.0, 0.0, 1.5)
        .drag("Resize split", -260.0, 0.0, 1.5)
        .frames(30);
    let outcome = match Shell::new().window(window, spec, view::browser).script(script).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("chrome drag: {problem}");
            std::process::exit(1);
        }
    };
    let Some(report) = outcome.frames_report else {
        eprintln!("chrome drag: no frame report");
        std::process::exit(1);
    };
    println!("chrome drag: {report}");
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
    check(report.events as f64 > report.refresh_hz, format!("the drag reached the screen in {} frames", report.events));
    if !cfg!(debug_assertions) {
        check(report.fps >= 0.9 * report.refresh_hz, format!("frames keep up with the display: {:.1} fps at {:.0} Hz", report.fps, report.refresh_hz));
        // A frame of the drag costs the CPU well under a 120 Hz period.
        check(report.cost_p50 < 2.0, format!("a drag frame's cost p50 {:.2} ms under 2 ms", report.cost_p50));
        // (On a machine others share: a p99 has room for them.)
        check(report.cost_p99 < 5.0, format!("a drag frame's cost p99 {:.2} ms under 5 ms", report.cost_p99));
        // The event's own wait for a frame and the frame itself: the part
        // of the latency that is Secant's, not the display's.
        let ours = report.stages[0] + report.stages[1] + report.stages[2];
        check(ours <= period, format!("event to the end of its frame p50 {ours:.1} ms within a period ({period:.1} ms)"));
    }
    if !failures.is_empty() {
        eprintln!("chrome drag: {} failed", failures.len());
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
