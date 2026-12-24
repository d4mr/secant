//! The default pacing (the view's display link, three drawables, no
//! display sync) in real windows on their display clocks, through what an
//! app's windows go through: idle, a resize, a second window, and being
//! covered by it. Each must keep frames cheap (no wait for a drawable that
//! a covered window never gives back), stop the clock when idle, draw at
//! the new size, and show what changed while covered once uncovered.
//!
//! `harness = false`: AppKit runs on the main thread. A live run: only with
//! `SECANT_LIVE=1`, and on `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay).

#[cfg(target_os = "macos")]
#[path = "../../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

#[cfg(target_os = "macos")]
fn main() {
    use std::time::{Duration, Instant};

    use secant::prelude::*;
    use secant_kit::chrome::PALETTES;
    use secant_kit::host_band;
    use secant_shell::{Script, Shell, Titlebar, Translucency, Window};

    if std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
        println!("pacing default: skipped (a live run; set SECANT_LIVE=1 to run it)");
        return;
    }
    if secant_shell::screen_locked() {
        println!("pacing default: skipped ({})", secant_shell::SCREEN_LOCKED);
        return;
    }
    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("pacing default: SECANT_OFFSCREEN_DISPLAY is not set; run tools/vdisplay/ensure.sh and export it.");
        std::process::exit(1);
    }
    if std::env::var("SECANT_PACING").is_ok_and(|p| !p.is_empty()) {
        eprintln!("pacing default: SECANT_PACING is set; this test is of the default.");
        std::process::exit(1);
    }

    fn counter(cx: &mut Cx) -> El {
        let count = cx.state("count", || 0u32);
        let n = count.get(cx);
        column().fill_width().fill_height().padding(40.0).gap(10.0).children([
            row().size(120.0, 32.0).radius(8.0).fill(Tok::Accent).role(Role::Button).label("Count").on_press(move |act| count.set(act, n + 1)).child(text("Count")),
            text(format!("pressed {n}")),
        ])
    }

    let dir = std::env::temp_dir().join(format!("secant-pacing-default-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (resized, covered_before, uncovered, other) = (dir.join("resized.png"), dir.join("before.png"), dir.join("uncovered.png"), dir.join("other.png"));
    let spec = PALETTES[0].spec(Appearance::Dark);
    let chrome = Window::new("Pacing default")
        .size(view::W as f64, view::H as f64)
        .at(20.0, 20.0)
        .titlebar(Titlebar::Transparent)
        .translucent(Translucency::SystemBlur)
        .host_band(host_band)
        .setup(|ui| ui.provide(view::Browser::default()));
    let second = Window::new("Second window").size(400.0, 300.0).at(60.0, 60.0).titlebar(Titlebar::Transparent).translucent(Translucency::SystemBlur);
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    let (w, h) = (900.0, 600.0);
    let script = Script::new()
        .live()
        .timeout(Duration::from_secs(40))
        .target(0)
        .place(0.0, 0.0)
        // Idle: the clock should stop.
        .frames(90)
        .drag("Resize split", 200.0, 0.0, 0.8)
        // A resize, then a drag at the new size.
        .resize(w, h)
        .frames(10)
        .drag("Resize split", -150.0, 0.0, 0.8)
        .settle()
        .capture_window(&resized)
        // The second window draws too, then covers the first.
        .target(1)
        .click("Count")
        .settle()
        .capture_window(&other)
        .resize(w + 40.0, h + 40.0)
        .frames(5)
        .target(0)
        .settle()
        .capture_window(&covered_before)
        .target(1)
        .place(0.0, 0.0)
        .frames(10)
        // Covered: a drag the first window must take without stalling.
        .target(0)
        .drag("Resize split", 180.0, 0.0, 0.8)
        .frames(30)
        // Uncovered: what changed is on screen.
        .target(1)
        .place(1.0, 1.0)
        .frames(10)
        .target(0)
        .drag("Resize split", -40.0, 0.0, 0.4)
        .settle()
        .capture_window(&uncovered)
        .frames(90);
    let started = Instant::now();
    let outcome = match Shell::new().window(chrome, spec, view::browser).window(second, theme, counter).script(script).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("pacing default: {problem}");
            std::process::exit(1);
        }
    };
    let took = started.elapsed();
    let Some(report) = outcome.frames_report.clone() else {
        eprintln!("pacing default: no frame report");
        std::process::exit(1);
    };
    println!("pacing default: {report}");
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            failures.push(what);
        }
    };
    let pixels = |path: &std::path::Path| -> Option<(u32, u32, Vec<u8>)> {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
        let mut reader = decoder.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        buf.truncate(info.buffer_size());
        Some((info.width, info.height, buf))
    };
    check(took < Duration::from_secs(30), format!("nothing stalled: the run took {took:?}"));
    check(report.events > 0, format!("the drags reached the screen in {} frames", report.events));
    // A covered window that never got a drawable back would wait up to a
    // second for one, frame after frame.
    check(report.acquire_p99 < 4.0, format!("waiting for a drawable p99 {:.2} ms under 4 ms", report.acquire_p99));
    check(report.queued <= 3, format!("frames that waited for a drawable: {} (at most 3)", report.queued));
    // Idle twice for 90 ticks, and settles: the clock stops after 60 ticks
    // with nothing to show, rather than run through all of it.
    check(report.unchanged < 400, format!("{} ticks with nothing to show (the clock stops when idle)", report.unchanged));
    let scale = match pixels(&resized) {
        Some((pw, ph, _)) => {
            let scale = pw as f64 / w;
            check((ph as f64 - h * scale).abs() < 1.0, format!("drawn at the new size: {pw} x {ph} for {w} x {h} points"));
            scale
        }
        None => {
            check(false, "the resized window was captured".into());
            2.0
        }
    };
    check(scale >= 1.0, format!("a scale ({scale})"));
    match pixels(&other) {
        Some((_, _, px)) => check(px.chunks(4).any(|p| p[3] > 0 && p[..3].iter().any(|&c| c > 40)), "the second window drew".into()),
        None => check(false, "the second window was captured".into()),
    }
    match (pixels(&covered_before), pixels(&uncovered)) {
        (Some((aw, ah, a)), Some((bw, bh, b))) => {
            check((aw, ah) == (bw, bh), format!("same size before and after ({aw} x {ah}, {bw} x {bh})"));
            let differ = a.iter().zip(&b).filter(|(x, y)| x.abs_diff(**y) > 24).count();
            check(differ > 1000, format!("the drag made while covered is on screen once uncovered ({differ} channels changed)"));
        }
        _ => check(false, "the first window was captured before and after".into()),
    }
    if failures.is_empty() {
        println!("pacing default: passed in {took:?}");
    } else {
        eprintln!("pacing default: {} failed", failures.len());
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
