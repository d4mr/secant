//! The small parts: what rests flat, what floats, and how they behave.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;
use secant::serde_json;
use secant_kit::prelude::*;

const DT: f32 = 1.0 / 60.0;
const W: f32 = 500.0;
const H: f32 = 500.0;

fn spec(dark: bool) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 275.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } }
}

fn find(ui: &Ui, label: &str) -> Option<serde_json::Value> {
    ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).cloned()
}

fn node(ui: &Ui, label: &str) -> serde_json::Value {
    find(ui, label).unwrap_or_else(|| panic!("no node labelled {label}"))
}

fn rect(ui: &Ui, label: &str) -> [f32; 4] {
    let path = node(ui, label)["path"].as_str().unwrap().to_string();
    ui.rect_of(&path).unwrap()
}

fn center(ui: &Ui, label: &str) -> (f32, f32) {
    let r = rect(ui, label);
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

fn opacity(n: &serde_json::Value) -> f64 {
    n.get("opacity").and_then(|o| o.as_f64()).unwrap_or(1.0)
}

/// How visible a tab's close button is: its holder's opacity.
fn close_shown(ui: &Ui, title: &str) -> f64 {
    let path = node(ui, &format!("Close {title}"))["path"].as_str().unwrap().to_string();
    let holder = path.rsplit_once('/').unwrap().0.to_string();
    let tree = ui.tree_json();
    opacity(tree["nodes"].as_array().unwrap().iter().find(|n| n["path"] == holder.as_str()).expect("the close button's holder"))
}

#[test]
fn icon_buttons_are_clear_at_rest_and_wash_under_the_pointer() {
    for dark in [true, false] {
        let mut ui = Ui::new(spec(dark), |cx| row().padding(20.0).child(icon_button(cx, "+", "New Tab").on_press(|_| {})));
        ui.frame(W, H, DT);
        let rest = node(&ui, "New Tab");
        assert_eq!(rest["role"], "button");
        assert!(rest.get("shadows").is_none(), "an icon button rests flat");
        let at = center(&ui, "New Tab");
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.settle(W, H, DT, 60);
        assert_ne!(node(&ui, "New Tab")["fill"], rest["fill"], "hover washes it");
    }
}

#[test]
fn a_tab_shows_its_close_button_only_while_hovered_or_selected() {
    let closed = Rc::new(Cell::new(0));
    let count = closed.clone();
    let mut ui = Ui::new(spec(true), move |cx| {
        let count = count.clone();
        column().padding(20.0).width(260.0).children([
            El::from(tab_item(cx, "Release notes").on_close(move |_| count.set(count.get() + 1))),
            El::from(tab_item(cx, "Oklab").selected(true).on_close(|_| {})),
        ])
    });
    ui.frame(W, H, DT);
    ui.settle(W, H, DT, 60);
    assert!(close_shown(&ui, "Release notes") < 0.01, "hidden at rest");
    let builds = ui.stats().builds;
    assert!(close_shown(&ui, "Oklab") > 0.99, "the selected tab always shows it");
    let at = center(&ui, "Release notes");
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.settle(W, H, DT, 60);
    assert!(close_shown(&ui, "Release notes") > 0.99, "hovering the tab reveals it");
    assert_eq!(ui.stats().builds, builds, "a hover group, not a state: hovering rebuilds nothing");
    let x = center(&ui, "Close Release notes");
    ui.input(Input::PointerMove { x: x.0, y: x.1 });
    ui.input(Input::PointerDown { x: x.0, y: x.1 });
    ui.input(Input::PointerUp { x: x.0, y: x.1 });
    ui.frame(W, H, DT);
    assert_eq!(closed.get(), 1, "pressing it closes the tab");
    ui.input(Input::PointerMove { x: 450.0, y: 450.0 });
    ui.settle(W, H, DT, 60);
    assert!(close_shown(&ui, "Release notes") < 0.01, "and it hides again when the pointer leaves");
}

#[test]
fn menus_float_with_items_shortcuts_and_separators() {
    let copied = Rc::new(Cell::new(false));
    let flag = copied.clone();
    let mut ui = Ui::new(spec(true), move |cx| {
        let flag = flag.clone();
        stack().padding(20.0).child(menu(cx).item("Copy", Some("\u{2318}C"), move |_| flag.set(true)).separator().item("Paste", Some("\u{2318}V"), |_| {}))
    });
    ui.frame(W, H, DT);
    let tree = ui.tree_json();
    let nodes = tree["nodes"].as_array().unwrap();
    let list = nodes.iter().find(|n| n["role"] == "menu").expect("the menu surface");
    assert_eq!(nodes.iter().filter(|n| n["role"] == "menuitem").count(), 2, "its items are menu items");
    assert!(list.get("shadows").is_some(), "a menu floats above its surface");
    assert!(nodes.iter().any(|n| n["role"] == "separator"), "separators are separators");
    assert!(nodes.iter().any(|n| n["text"] == "\u{2318}C"), "shortcut hints show");
    let at = center(&ui, "Copy");
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.input(Input::PointerDown { x: at.0, y: at.1 });
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(W, H, DT);
    assert!(copied.get(), "an item does its thing");
}

#[test]
fn a_progress_bar_fills_its_fraction_of_the_track() {
    let mut ui = Ui::new(spec(false), |cx| column().padding(20.0).width(300.0).child(progress(cx, "Downloading", 0.4)));
    ui.frame(W, H, DT);
    ui.settle(W, H, DT, 120);
    let track = rect(&ui, "Downloading");
    assert_eq!(node(&ui, "Downloading")["role"], "progressbar");
    let done = ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("done"))).cloned().unwrap();
    let done = ui.rect_of(done["path"].as_str().unwrap()).unwrap();
    assert!((done[2] / track[2] - 0.4).abs() < 0.01, "40% of {} is not {}", track[2], done[2]);
}

/// The spinner turns from the clock without the view being rebuilt: half
/// a turn later, the dot at the top is a faint one.
#[test]
fn a_spinner_turns_from_the_clock_without_rebuilding() {
    let mut ui = Ui::new(spec(true), |cx| row().padding(20.0).child(spinner(cx)));
    ui.frame(W, H, 0.0);
    let r = rect(&ui, "Loading");
    // The top dot's center, at 2x.
    let (x, y) = (((r[0] + r[2] / 2.0) * 2.0) as u32, ((r[1] + 2.0) * 2.0) as u32);
    let top = |ui: &Ui| secant::gpu::snapshot(ui.scene(), W, H, 2.0).expect("a GPU").pixel(x, y)[3];
    let lead = top(&ui);
    let builds = ui.stats().builds;
    ui.frame(W, H, secant_kit::SPINNER_PERIOD / 2.0);
    let half = top(&ui);
    assert!(ui.animating(), "a visible spinner keeps frames coming");
    assert_eq!(ui.stats().builds, builds, "turning rebuilt the view");
    assert!(lead as f32 > half as f32 * 2.0, "the bright dot left the top: {lead} then {half}");
}

#[test]
fn badges_tooltips_and_toasts_carry_their_words() {
    for dark in [true, false] {
        let mut ui = Ui::new(spec(dark), |cx| {
            column().padding(20.0).gap(10.0).children([
                badge(cx, "3"),
                tooltip(cx, "Reload this page"),
                toast(cx, "Downloaded", Some("report.pdf")),
                panel(cx, Material::Regular).label("Pane"),
            ])
        });
        ui.frame(W, H, DT);
        for label in ["3", "Reload this page", "Downloaded"] {
            assert!(find(&ui, label).is_some(), "{label} is findable");
        }
        assert_eq!(node(&ui, "Reload this page")["role"], "tooltip");
        assert_eq!(node(&ui, "Downloaded")["role"], "status", "a toast is read out when idle");
        assert!(node(&ui, "3").get("shadows").is_none(), "a badge sits in its surface");
        let shadows = |label: &str| node(&ui, label).get("shadows").and_then(|s| s.as_u64()).unwrap_or(0);
        assert!(shadows("Downloaded") > shadows("Pane"), "a toast floats: more shadow than the same glass resting in place");
    }
}

#[test]
fn a_scrollbar_thumb_widens_under_the_pointer() {
    let mut ui = Ui::new(spec(true), |cx| row().height(300.0).padding(20.0).child(scroll_thumb(cx, 0.3, 0.5)));
    ui.frame(W, H, DT);
    let rest = rect(&ui, "Scroll position");
    // The row's 300 less its padding (2 x 20) and the track's (2 x 2).
    assert!((rest[3] / 256.0 - 0.3).abs() < 0.01, "the thumb is the visible fraction of the track: {rest:?}");
    let at = center(&ui, "Scroll position");
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.settle(W, H, DT, 60);
    let thumb = node(&ui, "Scroll position");
    let sx = thumb["transform"][0].as_f64().unwrap_or(1.0);
    assert!(sx > 1.2, "it widens under the pointer: {thumb}");
}
