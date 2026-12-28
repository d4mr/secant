//! Keycaps: each mark in the middle of its key, all in one weight, and read
//! out by name.

use secant::gpu::Headless;
use secant::prelude::*;
use secant_kit::prelude::*;
use secant_kit::shortcut;

const KEYS: [&str; 24] = ["⌘", "⌥", "⌃", "⇧", "↩", "⌫", "⇥", "↑", "↓", "←", "→", ",", ".", ";", "'", "`", "-", "=", "/", "K", "F", "5", "Esc", "Space"];

fn spec(dark: bool) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.2, 0.75, 250.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } }
}

#[test]
fn a_shortcut_is_read_out_by_its_keys_names() {
    let mut ui = Ui::new(spec(true), |cx| column().align(Align::Start).child(keycaps(cx, &["⌘", ","], 20.0)).child(keycaps(cx, &["⌃".to_owned(), "Space".to_owned()], 26.0)));
    ui.frame(200.0, 80.0, 0.0);
    let tree = ui.tree_json();
    let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Command Comma").expect("read out");
    let two = ui.rect_of(node["path"].as_str().unwrap()).unwrap();
    assert_eq!((two[2], two[3]), (43.0, 20.0), "two square keys and the gap");
    assert!(ui.find_label("Control Space").is_some());
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

#[test]
fn a_shortcut_written_as_one_word_is_a_key_for_each() {
    let mut ui = Ui::new(spec(true), |cx| column().children(["⇧⌘J", "⌘,", "⌃F12", "Esc"].map(|keys| shortcut(cx, keys, 20.0))));
    ui.frame(200.0, 100.0, 0.0);
    for name in ["Shift Command J", "Command Comma", "Control F12", "Esc"] {
        assert!(ui.find_label(name).is_some(), "{name}");
    }
}

/// Where a font would put a comma low and a caret high.
#[test]
fn each_mark_is_in_the_middle_of_its_key() {
    const SIDE: f32 = 26.0;
    const SCALE: f32 = 4.0;
    let mut gpu = Headless::new().expect("a GPU");
    let mut wrong = Vec::new();
    for key in KEYS {
        let shot = |gpu: &mut Headless, key: &'static str| {
            let mut ui = Ui::new(spec(true), move |cx| row().size(80.0, SIDE + 10.0).fill(Paint::rgb8(0, 0, 0)).align(Align::Center).justify(Justify::Center).child(keycaps(cx, &[key], SIDE)));
            ui.frame(80.0, SIDE + 10.0, 0.0);
            gpu.render(ui.scene(), 80.0, SIDE + 10.0, SCALE).unwrap()
        };
        let image = shot(&mut gpu, key);
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for y in 0..image.height {
            for x in 0..image.width {
                if image.pixel(x, y)[..3].iter().all(|&c| c > 170) {
                    let at = [x as f32 / SCALE, y as f32 / SCALE];
                    for axis in 0..2 {
                        lo[axis] = lo[axis].min(at[axis]);
                        hi[axis] = hi[axis].max(at[axis] + 1.0 / SCALE);
                    }
                }
            }
        }
        let off = [(lo[0] + hi[0]) / 2.0 - 40.0, (lo[1] + hi[1]) / 2.0 - (SIDE + 10.0) / 2.0];
        println!("{key:6} {:4.1} by {:4.1}, off {:+.2} {:+.2}", hi[0] - lo[0], hi[1] - lo[1], off[0], off[1]);
        // "Space" has a descender, which hangs below any middle.
        if off[0].abs() > 0.8 || off[1].abs() > if key == "Space" { 1.8 } else { 0.8 } {
            wrong.push(key);
        }
    }
    assert!(wrong.is_empty(), "off their middle: {wrong:?}");
}

/// For looking at: `cargo test -p secant-kit --test keys -- --ignored`
/// writes `out/kit/keys.png`.
#[test]
#[ignore]
fn sheet() {
    let half = |dark: bool| {
        let mut ui = Ui::new(spec(dark), |cx| {
            let line = |cx: &Cx, h: f32| {
                let sets: [&[&str]; 9] = [&["⌘", ","], &["⌘", "Space"], &["⌃", "⌥", "⇧", "⌘", "K"], &["⌘", "↩"], &["⌘", "⌫"], &["↑", "↓"], &["⇥"], &["Esc"], &[".", ";", "'", "`", "-", "=", "/"]];
                row().gap(18.0).align(Align::Center).children(sets.map(|keys| keycaps(cx, keys, h)))
            };
            column().size(1000.0, 200.0).padding(24.0).gap(18.0).fill(Tok::Surface).children([17.0, 20.0, 26.0, 40.0].map(|h| line(cx, h)))
        });
        ui.frame(1000.0, 200.0, 0.0);
        ui
    };
    let mut gpu = Headless::new().expect("a GPU");
    let dir = std::path::Path::new("../out/kit");
    std::fs::create_dir_all(dir).unwrap();
    for dark in [true, false] {
        let image = gpu.render(half(dark).scene(), 1000.0, 200.0, 2.0).unwrap();
        image.write_png(&dir.join(if dark { "keys-dark.png" } else { "keys-light.png" })).unwrap();
    }
}
