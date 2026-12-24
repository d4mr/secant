//! The kit's browser chrome in a real AppKit window on the off-screen
//! display, driven as a user would: presses go through the same decision a
//! real mouse-down does (move the window, or reach the UI).
//!
//! - The split divider drags the split and never moves the window.
//! - The top bar's bare space and the sidebar's strip by the traffic lights
//!   move the window; its buttons and the address do not.
//!
//! `harness = false` (AppKit runs on the main thread). Needs
//! `SECANT_OFFSCREEN_DISPLAY`; without it the test fails and says so.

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

    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("chrome window test: SECANT_OFFSCREEN_DISPLAY is not set (tools/vdisplay/ensure.sh), so there is nowhere to open a window.");
        std::process::exit(1);
    }
    let spec = PALETTES[0].spec(Appearance::Dark);

    // Where things are, from the same view laid out headless at the same size.
    let mut probe = Ui::new(spec, view::browser);
    probe.provide(view::Browser::default());
    probe.frame(view::W, view::H, 0.0);
    probe.frame(view::W, view::H, 1.0 / 60.0);
    let divider = probe.find_label("Resize split").expect("the divider");
    let back = probe.find_label("Back").expect("Back");
    let bar = probe.rect_of(&probe.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Navigation").unwrap()["path"].as_str().unwrap().to_string()).unwrap();
    // Bare top bar: between Reload and the address pill.
    let bare_bar = (bar[0] + 130.0, bar[1] + bar[3] / 2.0);
    let strip = (160.0, 14.0);

    let dir = std::env::temp_dir().join(format!("secant-chrome-window-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (before, after) = (dir.join("before.json"), dir.join("after.json"));
    let window = Window::new("Chrome window test")
        .size(view::W as f64, view::H as f64)
        .at(20.0, 20.0)
        .titlebar(Titlebar::Transparent)
        .traffic_lights_centered(secant_kit::chrome::TRAFFIC_LIGHTS_X as f64, secant_kit::chrome::CONTROL_AXIS as f64)
        .translucent(Translucency::SystemBlur)
        .host_band(host_band)
        .setup(|ui| ui.provide(view::Browser::default()));
    let script = Script::new()
        .stage()
        .timeout(Duration::from_secs(20))
        .frames(5)
        .tree(&before)
        .capture_window(dir.join("window.png"))
        // Drag the divider 120 points left.
        .press_at(divider.0, divider.1)
        .frames(1)
        .move_to(divider.0 - 60.0, divider.1)
        .frames(1)
        .move_to(divider.0 - 120.0, divider.1)
        .frames(1)
        .release()
        .settle()
        .tree(&after)
        // These move the window.
        .press_at(bare_bar.0, bare_bar.1)
        .release()
        .press_at(strip.0, strip.1)
        .release()
        // These do not.
        .press_at(back.0, back.1)
        .release()
        .frames(2);
    let outcome = match Shell::new().window(window, spec, view::browser).script(script).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("chrome window test: {problem}");
            std::process::exit(1);
        }
    };
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            failures.push(what);
        }
    };
    let divider_x = |path: &std::path::Path| -> f64 {
        let json: secant::serde_json::Value = secant::serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_default()).unwrap_or_default();
        json["nodes"].as_array().and_then(|n| n.iter().find(|n| n["label"] == "Resize split")).map_or(f64::NAN, |n| n["rect"][0].as_f64().unwrap())
    };
    let (x0, x1) = (divider_x(&before), divider_x(&after));
    check(outcome.backend == "appkit", format!("ran on appkit (got {})", outcome.backend));
    check(x0 - x1 > 100.0, format!("dragging the divider moved the split ({x0} -> {x1})"));
    check(
        outcome.window_moves == vec![bare_bar, strip],
        format!("only the top bar's bare space and the sidebar's strip move the window (got {:?})", outcome.window_moves),
    );
    // The system's buttons sit on the line the toolbar and the sidebar's
    // controls are centred on.
    let axis = secant_kit::chrome::CONTROL_AXIS;
    check(
        outcome.traffic_lights.len() == 3 && outcome.traffic_lights.iter().all(|&(_, y)| (y - axis).abs() <= 0.5),
        format!("the traffic lights are centred on the control axis {axis} (got {:?})", outcome.traffic_lights),
    );
    let toggle = probe.find_label("Toggle Sidebar").expect("the sidebar toggle");
    check((toggle.1 - axis).abs() <= 0.5 && (back.1 - axis).abs() <= 0.5, format!("so are the toggle ({toggle:?}) and Back ({back:?})"));
    check(
        outcome.traffic_lights.last().is_some_and(|&(x, _)| x + 7.0 < toggle.0 - 14.0),
        format!("the toggle clears the zoom button ({:?}, toggle at {toggle:?})", outcome.traffic_lights),
    );
    if let Ok(keep) = std::env::var("SECANT_CHROME_WINDOW_PNG") {
        let _ = std::fs::copy(dir.join("window.png"), keep);
    }
    if failures.is_empty() {
        println!("chrome window test: passed");
    } else {
        eprintln!("chrome window test: {} failed", failures.len());
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("chrome window test: no windowed backend on this platform yet");
}
