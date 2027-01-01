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
            script = script.capture_with_margin(shot("caught"), MARGIN).frames(120).capture_with_margin(shot("settled"), MARGIN);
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
    // A capture's pixels, red, green and blue, by points from its top-left.
    let pixels = |name: &str| {
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(shot(name)).expect("captured")));
        let mut reader = decoder.read_info().expect("a PNG");
        let mut bytes = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut bytes).expect("a frame");
        let scale = info.width as f64 / (480.0 + 2.0 * MARGIN);
        let at = move |x: i64, y: i64| -> [f32; 3] {
            let from = y as usize * info.line_size + x as usize * info.color_type.samples();
            [0, 1, 2].map(|i| bytes[from + i] as f32)
        };
        (at, scale, info.height as i64)
    };
    // Home's left side: how much greener and bluer its dashes are than what
    // is beside them. It is `away` points left of the window.
    let line = |name: &str, away: f64| -> [f32; 2] {
        let (at, scale, height) = pixels(name);
        let x = ((MARGIN - away) * scale) as i64 - 2;
        [1, 2].map(|part| {
            let mut over: Vec<f32> = (0..height).map(|y| at(x, y)[part] - at(x - 12, y)[part]).collect();
            over.sort_by(f32::total_cmp);
            over[over.len() * 4 / 5]
        })
    };
    let (held, caught, gone) = (line("held", 150.0), line("caught", 0.0), line("left", 150.0));
    for (ok, what) in [
        (held[0] > 12.0, format!("home's side is drawn while held: {held:?} levels of green and blue")),
        ((held[1] - held[0]).abs() < 4.0, "and is grey".into()),
        (caught[1] - caught[0] > 20.0, format!("it lights up when it catches: {caught:?}")),
        (gone[0].abs() < 3.0, format!("it is gone once let go: {gone:?}")),
    ] {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        failures += !ok as u32;
    }
    // Where home's side and top cross, 90 points above the window: a plus,
    // all of one color, with nothing in its corners.
    let (at, scale, _) = pixels("settled");
    let (wide, arm) = ((1.5 * scale).round() as i64, (2.5 * scale).round() as i64);
    let (x, y) = ((MARGIN * scale) as i64 - wide, ((MARGIN - 90.0) * scale) as i64 - wide);
    let ground = at(x - 12, y - 12)[1];
    let mut wrong = Vec::new();
    for dy in -arm - 1..=wide + arm {
        for dx in -arm - 1..=wide + arm {
            let (over, down) = ((0..wide).contains(&dx), (0..wide).contains(&dy));
            let reaches = |d: i64| (-arm..wide + arm).contains(&d);
            let plus = over && reaches(dy) || down && reaches(dx);
            let seen = at(x + dx, y + dy)[1] - ground;
            if (seen - if plus { at(x, y)[1] - ground } else { 0.0 }).abs() > 3.0 {
                wrong.push((dx, dy, seen));
            }
        }
    }
    let ok = wrong.is_empty() && at(x, y)[1] - ground > 12.0;
    println!("{} the lines cross in an even plus; not of it: {wrong:?}", if ok { "ok  " } else { "FAIL" });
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
