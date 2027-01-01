//! A panel in a real window on its display clock: out of sight until its
//! remote asks for it, then up at once with what its `on_show` hook made of
//! it (the first time too), gone when asked, and idle while away.
//!
//! `harness = false`: AppKit runs on the main thread. A live run: only with
//! `SECANT_LIVE=1`, and on `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay).

#[cfg(target_os = "macos")]
fn main() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use secant::prelude::*;
    use secant_shell::{AppearanceMode, Remote, Script, Shell, Translucency, Window};

    if std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
        println!("panel: skipped (a live run; set SECANT_LIVE=1 to run it)");
        return;
    }
    if secant_shell::screen_locked() {
        println!("panel: skipped ({})", secant_shell::SCREEN_LOCKED);
        return;
    }
    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("panel: SECANT_OFFSCREEN_DISPLAY is not set; run tools/vdisplay/ensure.sh and export it.");
        std::process::exit(1);
    }

    #[derive(Clone, Default)]
    struct Shown(u32);

    const TIMES: u32 = 20;
    let width = |shown: u32| 40.0 + 20.0 * shown as f32;
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    let remote = Remote::new();
    // Each view run is a frame drawn, or nearly: none may run while away.
    let runs = Rc::new(Cell::new(0u32));
    let counted = runs.clone();
    let panel = Window::new("Panel")
        .size(560.0, 320.0)
        .panel()
        .translucent(Translucency::SystemBlur)
        .appearance(AppearanceMode::Dark)
        .remote(&remote)
        .setup(|ui| ui.provide(Shown::default()))
        .on_show(|host| host.ui().update::<Shown>(|shown| shown.0 += 1));
    let view = move |cx: &mut Cx| {
        counted.set(counted.get() + 1);
        let shown = cx.read::<Shown>().0;
        // Another width each time: what is on screen must be this summons's.
        let bar = row().size(width(shown), 40.0).fill(Oklch::new(0.9, 0.0, 0.0)).label(format!("Shown {shown}"));
        column().fill_width().fill_height().padding(40.0).child(bar)
    };

    let dir = std::env::temp_dir().join(format!("secant-panel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let shot = |i: u32| dir.join(format!("{i}.png"));
    let away = Rc::new(Cell::new((0u32, 0u32)));
    let mut script = Script::new().live().timeout(Duration::from_secs(40)).frames(30);
    for i in 1..=TIMES {
        let (asks, hides) = (remote.clone(), remote.clone());
        let (before, after, seen, seen_after) = (runs.clone(), runs.clone(), away.clone(), away.clone());
        script = script
            .with(move |_| asks.toggle())
            .frames(12)
            // By its label: the hook ran before the frame was drawn. And by
            // its pixels: a frame can be drawn, presented and never seen.
            .move_over(format!("Shown {i}"), 0.0, 0.0)
            .capture(shot(i))
            .with(move |_| hides.toggle())
            .frames(6)
            .with(move |host| {
                seen.set((before.get(), seen.get().1));
                // Work arriving while it is away must not start the clock.
                host.ui().waker().wake();
            })
            .frames(6)
            .with(move |_| seen_after.set((seen_after.get().0, seen_after.get().1 + after.get() - seen_after.get().0)));
    }
    let outcome = match Shell::new().window(panel, theme, view).script(script).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("panel: {problem}");
            std::process::exit(1);
        }
    };
    let Some(report) = outcome.frames_report else {
        eprintln!("panel: no frame report");
        std::process::exit(1);
    };
    println!("panel: {report}");
    let mut failures = 0;
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        failures += !ok as u32;
    };
    check(report.arrived >= TIMES as usize, format!("{} summons and moves, each asked of the frame log", report.arrived));
    // The bar's width on screen, in points: light on a dark panel.
    let seen = |i: u32| -> f32 {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(shot(i)).expect("captured")));
        let mut reader = decoder.read_info().expect("a PNG");
        let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut pixels).expect("a frame");
        // The line through its middle, at the capture's two pixels a point.
        let line = info.line_size;
        let across = pixels[120 * line..121 * line].chunks_exact(info.color_type.samples());
        across.filter(|p| p[..3].iter().all(|&c| c > 180)).count() as f32 / 2.0
    };
    let wrong: Vec<(u32, f32)> = (1..=TIMES).map(|i| (i, seen(i))).filter(|&(i, w)| (w - width(i)).abs() > 2.0).collect();
    check(wrong.is_empty(), format!("summons with something else on screen, and the bar's width there: {wrong:?}"));
    if wrong.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        println!("     see {}", dir.display());
    }
    check(away.get().1 == 0, format!("views run while away: {}", away.get().1));
    // A frame not presented in the same breath is a blank or stale panel.
    check(report.showed_nothing == 0, format!("summons that did not present at once: {}", report.showed_nothing));
    // Asked to handed over for display. The rest of the way depends on the
    // display, and a virtual one does not say when it shows a frame.
    let drawn = report.stages[0] + report.stages[1] + report.stages[2];
    check(drawn < 8.0, format!("asked to drawn p50 {drawn:.1} ms, under 8 ms"));
    check(report.acquire_p99 < 4.0, format!("waiting for a drawable p99 {:.2} ms under 4 ms", report.acquire_p99));
    if failures > 0 {
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
