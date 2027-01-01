//! A scripted run without a window server: input by label, a capture of
//! the expected size, the tree, and the errors that say what to do.

use std::path::PathBuf;

use secant::prelude::*;
use secant_shell::{Script, Shell, Translucency, Window};

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark }
}

fn counter(cx: &mut Cx) -> El {
    let count = cx.state("count", || 0u32);
    let n = count.get(cx);
    column().fill_width().fill_height().padding(20.0).gap(10.0).children([
        row()
            .size(120.0, 32.0)
            .radius(8.0)
            .fill(Tok::Accent)
            .role(Role::Button)
            .label("Count")
            .on_press(move |act| count.set(act, n + 1))
            .child(text("Count")),
        text(format!("pressed {n}")),
    ])
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("secant-shell-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn a_script_clicks_by_label_and_captures_the_window_at_its_scale() {
    let (png, json) = (scratch("counter.png"), scratch("counter.json"));
    let window = Window::new("Counter").size(320.0, 200.0).translucent(Translucency::SystemBlur);
    let script = Script::new().frames(2).click("Count").frames(1).click("Count").settle().capture(&png).tree(&json);
    let outcome = Shell::new().window(window, theme(), counter).script(script).headless().run().expect("the script runs");
    assert_eq!(outcome.backend, "headless");
    assert_eq!(outcome.captures.len(), 1);
    assert_eq!((outcome.captures[0].width, outcome.captures[0].height), (640, 400), "320 x 200 points at 2x");

    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&png).unwrap()));
    let info = decoder.read_info().unwrap();
    assert_eq!((info.info().width, info.info().height), (640, 400), "the file on disk is that size too");

    let tree = std::fs::read_to_string(&json).unwrap();
    assert!(tree.contains("pressed 2"), "two clicks by label landed: {tree}");
}

#[test]
fn a_missing_label_lists_the_ones_there_are() {
    let script = Script::new().frames(1).click("Cuont");
    let problem = Shell::new().window(Window::new("Counter").size(320.0, 200.0), theme(), counter).script(script).headless().run().unwrap_err();
    assert!(problem.contains("Cuont") && problem.contains("Count"), "{problem}");
}

#[test]
fn a_shell_without_windows_says_how_to_add_one() {
    let problem = Shell::new().headless().run().unwrap_err();
    assert!(problem.contains(".window(Window::new"), "{problem}");
}

#[test]
fn views_see_the_scale_the_window_is_drawn_at() {
    fn scaled(cx: &mut Cx) -> El {
        column().child(text(format!("drawn at {}x", cx.pixel_scale())))
    }
    let json = scratch("scale.json");
    let script = Script::new().scale(1.5).frames(2).tree(&json);
    Shell::new().window(Window::new("Scale").size(200.0, 100.0), theme(), scaled).script(script).headless().run().expect("the script runs");
    let tree = std::fs::read_to_string(&json).unwrap();
    assert!(tree.contains("drawn at 1.5x"), "{tree}");
}

#[test]
fn a_panel_runs_its_hooks_each_time_it_comes_and_goes() {
    let shown = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = shown.clone();
    let hidden = std::rc::Rc::new(std::cell::Cell::new(0));
    let gone = hidden.clone();
    let window = Window::new("Palette").size(320.0, 200.0).panel().on_show(move |host| {
        count.set(count.get() + 1);
        // Asking again from inside is not another time.
        host.show();
    });
    let window = window.on_hide(move |host| {
        gone.set(gone.get() + 1);
        host.hide();
    });
    let script = Script::new().frames(1).with(|host| host.show()).frames(1).with(|host| host.hide()).with(|host| host.show()).settle();
    Shell::new().window(window, theme(), counter).script(script).headless().run().expect("the script runs");
    assert_eq!((shown.get(), hidden.get()), (2, 1));
}

#[test]
fn a_hidden_window_keeps_nothing_running() {
    let gone = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = gone.clone();
    let settings = Window::new("Settings").size(320.0, 200.0).hidden().on_hide(move |_| count.set(count.get() + 1));
    let script = Script::new().frames(1).target(1).with(|host| host.show()).frames(1).with(|host| host.hide()).target(0).with(|host| host.close()).frames(500);
    let shell = Shell::new().window(Window::new("Palette").size(320.0, 200.0).panel(), theme(), counter).window(settings, theme(), counter);
    let outcome = shell.script(script).headless().run().expect("it ends with the panel");
    assert_eq!(gone.get(), 1);
    assert!(outcome.frames < 100, "{} frames after the last window that counts", outcome.frames);
}
