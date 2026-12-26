//! A window with a home, moved by hand in a real window: it stays under the
//! hand, takes the last points home by itself, goes home when told, and says
//! where it was left. (The distances are tested in `src/home.rs`.)
//!
//! `harness = false`: AppKit runs on the main thread. A live run: only with
//! `SECANT_LIVE=1`, and on `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay).

#[cfg(target_os = "macos")]
fn main() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use secant::prelude::*;
    use secant_shell::{AppearanceMode, Remote, Script, Shell, Translucency, Window};

    if std::env::var("SECANT_LIVE").as_deref() != Ok("1") {
        println!("homing: skipped (a live run; set SECANT_LIVE=1 to run it)");
        return;
    }
    if secant_shell::screen_locked() {
        println!("homing: skipped ({})", secant_shell::SCREEN_LOCKED);
        return;
    }
    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("homing: SECANT_OFFSCREEN_DISPLAY is not set; run tools/vdisplay/ensure.sh and export it.");
        std::process::exit(1);
    }
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    let remote = Remote::new();
    let left: Rc<RefCell<Vec<(f64, f64)>>> = Rc::default();
    let told = left.clone();
    let window = Window::new("Homing")
        .size(480.0, 300.0)
        .panel()
        .homing()
        .translucent(Translucency::SystemBlur)
        .appearance(AppearanceMode::Dark)
        .remote(&remote)
        .on_moved(move |_, away| told.borrow_mut().push(away));
    let view = |_: &mut Cx| {
        let bar = row().fill_width().height(56.0).padding(12.0).window_drag().label("Bar");
        let rest = el().fill_width().grow().label("Rest").on_press(|_| {});
        column().fill_width().fill_height().child(bar).child(rest)
    };
    const MARGIN: f64 = 220.0;
    // By how far each move is, and how far from home it should end.
    let moves = [
        ("a pull too short to free it", "Bar", (14.0, 0.0), Some((0.0, 0.0))),
        ("away", "Bar", (150.0, 90.0), Some((150.0, 90.0))),
        ("back over home: caught across, not down", "Bar", (-143.0, 0.0), Some((0.0, 90.0))),
        ("up, past home", "Bar", (0.0, -150.0), Some((0.0, -60.0))),
        ("by what does not move it", "Rest", (60.0, 60.0), None),
    ];
    let dir = std::env::temp_dir().join(format!("secant-homing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let shot = |name: &str| dir.join(format!("{name}.png"));
    let mut script = Script::new().live().timeout(Duration::from_secs(60)).frames(20).with(move |_| remote.show()).frames(20);
    for (_, by, (dx, dy), _) in moves {
        // Held a while first, for the guides to have come in.
        script = script.drag_and_hold(by, dx, dy, 0.3).frames(25);
        if (dx, dy) == (150.0, 90.0) {
            script = script.capture_with_margin(shot("held"), MARGIN);
        } else if (dx, dy) == (-143.0, 0.0) {
            script = script.capture_with_margin(shot("caught"), MARGIN);
        }
        script = script.release().frames(50);
        if (dx, dy) == (150.0, 90.0) {
            script = script.capture_with_margin(shot("left"), MARGIN);
        }
    }
    script = script.with(|host| host.go_home()).frames(40);
    if let Err(problem) = Shell::new().window(window, theme, view).script(script).run() {
        eprintln!("homing: {problem}");
        std::process::exit(1);
    }
    let mut wanted: Vec<_> = moves.iter().filter_map(|m| m.3.map(|away| (m.0, away))).collect();
    wanted.push(("sent home", (0.0, 0.0)));
    let left = left.borrow();
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0;
    let mut failures = (left.len() != wanted.len()) as u32;
    println!("{} times left somewhere, {} expected", left.len(), wanted.len());
    for (i, (what, away)) in wanted.iter().enumerate() {
        let ok = left.get(i).is_some_and(|&at| near(at, *away));
        println!("{} {what}: {:?}, expected {away:?}", if ok { "ok  " } else { "FAIL" }, left.get(i));
        failures += !ok as u32;
    }
    // Home's left side, 150 points left of where it is held, above and below
    // the window: how much lighter its dashes are than what is around them.
    let line = |name: &str| -> f32 {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(shot(name)).expect("captured")));
        let mut reader = decoder.read_info().expect("a PNG");
        let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut pixels).expect("a frame");
        let (across, scale) = (info.color_type.samples(), info.width as f64 / (480.0 + 2.0 * MARGIN));
        let column = |x: f64| -> Vec<f32> {
            let x = (x * scale) as usize;
            (0..info.height as usize).map(|y| pixels[y * info.line_size + x * across + 1] as f32).collect()
        };
        let (on, beside) = (column(MARGIN - 150.0 - 1.0), column(MARGIN - 150.0 - 8.0));
        let mut over: Vec<f32> = on.iter().zip(&beside).map(|(on, beside)| on - beside).collect();
        over.sort_by(f32::total_cmp);
        over[over.len() * 4 / 5]
    };
    let (held, gone) = (line("held"), line("left"));
    let ok = held > 20.0 && gone.abs() < 3.0;
    println!("{} home's side is drawn while held ({held:+.0} levels) and not after ({gone:+.0})", if ok { "ok  " } else { "FAIL" });
    failures += !ok as u32;
    if failures == 0 && std::env::var_os("SECANT_KEEP_SHOTS").is_none() {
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
