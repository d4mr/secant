//! A scripted run in a real AppKit window, end to end: it opens on the
//! off-screen display, clicks by label, captures the window and the
//! on-screen composite at the display's scale, and exits within seconds.
//!
//! `harness = false`: AppKit only runs on the main thread, which is where
//! `main` runs. Needs `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay/ensure.sh);
//! without it the test fails and says so, rather than open a window on
//! someone's screen or pass without having run.

#[cfg(target_os = "macos")]
fn main() {
    use std::time::{Duration, Instant};

    use secant::prelude::*;
    use secant_shell::{Script, Shell, Titlebar, Translucency, Window};

    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!(
            "window test: SECANT_OFFSCREEN_DISPLAY is not set, so there is nowhere to open a window. Run\n\n  \
             export SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*\"display\":\\([0-9]*\\).*/\\1/')\n\n\
             first. (Headless runs are covered by tests/headless.rs.)"
        );
        std::process::exit(1);
    }

    fn counter(cx: &mut Cx) -> El {
        let count = cx.state("count", || 0u32);
        let n = count.get(cx);
        column().fill_width().fill_height().padding(40.0).gap(10.0).children([
            row().size(120.0, 32.0).radius(8.0).fill(Tok::Accent).role(Role::Button).label("Count").on_press(move |act| count.set(act, n + 1)).child(text("Count")),
            text(format!("pressed {n}")),
            text(format!("drawn at {}x", cx.pixel_scale())),
        ])
    }

    let dir = std::env::temp_dir().join(format!("secant-shell-window-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (alone, composite, tree) = (dir.join("alone.png"), dir.join("composite.png"), dir.join("tree.json"));
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    let window = Window::new("Window test").size(400.0, 300.0).at(40.0, 40.0).titlebar(Titlebar::Transparent).translucent(Translucency::SystemBlur);
    let script = Script::new()
        .stage()
        .timeout(Duration::from_secs(15))
        .frames(5)
        .click("Count")
        .settle()
        .capture_window(&alone)
        .capture(&composite)
        .tree(&tree);
    let started = Instant::now();
    let outcome = match Shell::new().window(window, theme, counter).script(script).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("window test: {problem}");
            std::process::exit(1);
        }
    };
    let took = started.elapsed();
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            failures.push(what);
        }
    };
    check(outcome.backend == "appkit", format!("ran on appkit (got {})", outcome.backend));
    check(outcome.captures.len() == 2, format!("two captures (got {})", outcome.captures.len()));
    for c in &outcome.captures {
        // The off-screen display is 2x.
        check((c.width, c.height) == (800, 600), format!("{} is 400 x 300 points at 2x (got {} x {})", c.path.display(), c.width, c.height));
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&c.path).unwrap()));
        let info = decoder.read_info().unwrap();
        check((info.info().width, info.info().height) == (c.width, c.height), format!("{} on disk matches", c.path.display()));
    }
    let json = std::fs::read_to_string(&tree).unwrap_or_default();
    check(json.contains("pressed 1"), "the click by label landed".into());
    check(json.contains("drawn at 2x"), "views read the window's scale".into());
    check(took < Duration::from_secs(10), format!("it finished within seconds ({took:?})"));
    if failures.is_empty() {
        println!("window test: passed in {took:?}");
    } else {
        eprintln!("window test: {} failed", failures.len());
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("window test: no windowed backend on this platform yet; tests/headless.rs covers scripted runs");
}
