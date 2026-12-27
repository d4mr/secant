//! A hidden window beside a panel, on its display clock: not there until its
//! remote asks for it, then up with what its `on_show` hook made of it and
//! never empty, away when asked and again when closed, with its state kept.
//!
//! `harness = false`: AppKit runs on the main thread. A live run: only with
//! `SECANT_LIVE=1`, and on `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay). What
//! only an app in front has (the Dock icon, the menu, whose turn it is after)
//! a scripted run never has.

#[cfg(target_os = "macos")]
fn main() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use secant::prelude::*;
    use secant_shell::{AppearanceMode, Remote, Script, Shell, Titlebar, Window};

    if std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
        println!("hidden: skipped (a live run; set SECANT_LIVE=1 to run it)");
        return;
    }
    if secant_shell::screen_locked() {
        println!("hidden: skipped ({})", secant_shell::SCREEN_LOCKED);
        return;
    }
    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("hidden: SECANT_OFFSCREEN_DISPLAY is not set; run tools/vdisplay/ensure.sh and export it.");
        std::process::exit(1);
    }

    #[derive(Clone, Default)]
    struct Shown(u32);

    const TIMES: u32 = 10;
    let width = |shown: u32| 40.0 + 30.0 * shown as f32;
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    let remote = Remote::new();
    let (runs, hidden) = (Rc::new(Cell::new(0u32)), Rc::new(Cell::new(0u32)));
    let (counted, gone) = (runs.clone(), hidden.clone());
    let settings = Window::new("Settings")
        .size(560.0, 320.0)
        .hidden()
        .titlebar(Titlebar::Transparent)
        .traffic_lights_centered(19.0, 26.0)
        .appearance(AppearanceMode::Dark)
        .remote(&remote)
        .setup(|ui| ui.provide(Shown::default()))
        .on_show(|host| host.ui().update::<Shown>(|shown| shown.0 += 1))
        .on_hide(move |_| gone.set(gone.get() + 1));
    let view = move |cx: &mut Cx| {
        counted.set(counted.get() + 1);
        let shown = cx.read::<Shown>().0;
        let bar = row().size(width(shown), 40.0).fill(Oklch::new(0.9, 0.0, 0.0)).label(format!("Shown {shown}"));
        column().fill_width().fill_height().padding(40.0).child(bar)
    };
    let panel = Window::new("Panel").size(300.0, 200.0).panel().appearance(AppearanceMode::Dark);

    let dir = std::env::temp_dir().join(format!("secant-hidden-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let shot = |i: u32| dir.join(format!("{i}.png"));
    let away = Rc::new(Cell::new(0u32));
    // Not there before it is asked for: not a view run.
    let early = Rc::new(Cell::new(u32::MAX));
    let (first, seen) = (early.clone(), runs.clone());
    let mut script = Script::new().live().timeout(Duration::from_secs(40)).frames(30).with(move |_| first.set(seen.get())).target(1);
    for i in 1..=TIMES {
        let (asks, again, hides) = (remote.clone(), remote.clone(), remote.clone());
        let (before, after, start) = (runs.clone(), runs.clone(), Rc::new(Cell::new(0u32)));
        let (from, total) = (start.clone(), away.clone());
        script = script
            .with(move |_| asks.show())
            .frames(12)
            // Up already: it only comes to the front.
            .with(move |_| again.show())
            .frames(4)
            .move_over(format!("Shown {i}"), 0.0, 0.0)
            .capture(shot(i))
            .with(move |_| hides.hide())
            .frames(6)
            .with(move |host| {
                from.set(before.get());
                host.ui().waker().wake();
            })
            .frames(6)
            .with(move |_| total.set(total.get() + after.get() - start.get()));
    }
    // The system lays its title bar out again for a change of appearance.
    let up = remote.clone();
    script = script.with(move |_| up.show()).frames(12).with(|host| host.set_appearance(AppearanceMode::Light)).frames(30);
    let outcome = Shell::new().window(panel, theme, |_| el()).window(settings, theme, view).script(script).run();
    let lights = match outcome {
        Ok(outcome) => outcome.traffic_lights,
        Err(problem) => {
            eprintln!("hidden: {problem}");
            std::process::exit(1);
        }
    };
    let mut failures = 0;
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        failures += !ok as u32;
    };
    let seen = |i: u32| -> f32 {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(shot(i)).expect("captured")));
        let mut reader = decoder.read_info().expect("a PNG");
        let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut pixels).expect("a frame");
        let line = info.line_size;
        let across = pixels[120 * line..121 * line].chunks_exact(info.color_type.samples());
        across.filter(|p| p[..3].iter().all(|&c| c > 180)).count() as f32 / 2.0
    };
    let wrong: Vec<(u32, f32)> = (1..=TIMES).map(|i| (i, seen(i))).filter(|&(i, w)| (w - width(i)).abs() > 2.0).collect();
    check(early.get() == 0, format!("views run before it was asked for: {}", early.get()));
    check(wrong.is_empty(), format!("times with something else on screen, and the bar's width there: {wrong:?}"));
    check(lights.len() == 3 && lights.iter().all(|&(_, y)| (y - 26.0).abs() <= 0.5), format!("its buttons are where they were, light after dark: {lights:?}"));
    check(hidden.get() == TIMES, format!("told it had gone {} times of {TIMES}", hidden.get()));
    check(away.get() == 0, format!("views run while away: {}", away.get()));
    if wrong.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        println!("     see {}", dir.display());
    }
    if failures > 0 {
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
