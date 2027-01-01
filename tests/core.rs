//! The runtime's contract: state identity, handler timing, layout, motion.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct Items {
    ids: Vec<u32>,
    presses: u32,
}

fn list(cx: &mut Cx) -> El {
    let items = cx.read::<Items>();
    column().fill_width().fill_height().fill(Tok::Surface).children(each(
        cx,
        items.ids.iter().copied(),
        |id| *id,
        |cx, id| {
            let hovered = cx.state("hovered", || false);
            el().height(40.0)
                .label(format!("item {id}"))
                .fill(if hovered.get(cx) { Paint::Tok(Tok::Hover) } else { Paint::Clear })
                .on_hover(move |act, over| hovered.set(act, over))
                .on_press(|act| act.update::<Items>(|items| items.presses += 1))
        },
    ))
}

fn ui_with(ids: &[u32]) -> Ui {
    let mut ui = Ui::new(theme(), list);
    ui.provide(Items { ids: ids.to_vec(), presses: 0 });
    ui.frame(300.0, 300.0, DT);
    ui
}

fn states(ui: &Ui) -> Vec<String> {
    ui.tree_json()["states"]
        .as_array()
        .unwrap()
        .iter()
        .map(|state| state["path"].as_str().unwrap().to_string())
        .collect()
}

fn fill_of(ui: &Ui, label: &str) -> Option<String> {
    ui.tree_json()["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == label)
        .and_then(|node| node["fill"].as_str().map(str::to_string))
}

#[test]
fn handlers_run_between_frames_not_during_input() {
    let mut ui = ui_with(&[1, 2, 3]);
    let (x, y) = ui.find_label("item 2").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    assert_eq!(ui.read::<Items>().presses, 0, "the handler must wait for the next frame");
    assert!(ui.animating(), "a queued handler keeps the host ticking");
    ui.frame(300.0, 300.0, DT);
    assert_eq!(ui.read::<Items>().presses, 1);
}

#[test]
fn a_press_that_ends_elsewhere_does_not_fire() {
    let mut ui = ui_with(&[1, 2, 3]);
    let (x, y) = ui.find_label("item 1").unwrap();
    let (x2, y2) = ui.find_label("item 3").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x: x2, y: y2 });
    ui.frame(300.0, 300.0, DT);
    assert_eq!(ui.read::<Items>().presses, 0);
}

#[test]
fn state_follows_its_key_not_its_position() {
    let mut ui = ui_with(&[1, 2, 3]);
    let (x, y) = ui.find_label("item 2").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(300.0, 300.0, DT);
    assert!(fill_of(&ui, "item 2").is_some());

    // Remove the first item: item 2 moves up under a stationary pointer that
    // is now over item 3. Hover leaves 2 and enters 3 by identity.
    ui.update::<Items>(|items| {
        items.ids.remove(0);
    });
    ui.frame(300.0, 300.0, DT);
    ui.frame(300.0, 300.0, DT);
    assert!(fill_of(&ui, "item 2").is_none());
    assert!(fill_of(&ui, "item 3").is_some());
    assert_eq!(states(&ui), ["2/hovered", "3/hovered"]);
}

#[test]
fn state_is_dropped_with_its_element() {
    let mut ui = ui_with(&[1, 2]);
    assert_eq!(states(&ui), ["1/hovered", "2/hovered"]);
    ui.update::<Items>(|items| items.ids.clear());
    ui.frame(300.0, 300.0, DT);
    assert!(states(&ui).is_empty());
}

#[test]
fn duplicate_keys_and_duplicate_states_are_diagnosed() {
    let ui = ui_with(&[7, 7]);
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("produced the key `7` twice"), "{problems}");

    let mut ui = Ui::new(theme(), |cx| {
        let _a = cx.state("open", || false);
        let _b = cx.state("open", || false);
        el()
    });
    ui.frame(100.0, 100.0, DT);
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("state `open` is declared twice"), "{problems}");
    assert!(problems.contains("rename one"), "a diagnostic says what to do: {problems}");
}

#[test]
fn a_key_on_the_root_is_explained_when_it_is_not_found() {
    let said = |inside: bool| {
        let mut ui = Ui::new(theme(), move |_| {
            let page = column().key("page").size(80.0, 40.0).focusable();
            if inside { column().child(page) } else { page }
        });
        ui.frame(100.0, 100.0, 0.0);
        ui.act(|act| act.focus_key("page"));
        ui.frame(100.0, 100.0, DT);
        ui.diagnostics().join(" ")
    };
    assert!(said(false).contains("always called `root`"), "{}", said(false));
    assert_eq!(said(true), "");
}

#[test]
fn siblings_sharing_a_key_are_diagnosed() {
    // Two memoized views with one key under one parent share a state.
    let mut ui = Ui::new(theme(), |cx| {
        let a = cx.memo("terminal", 1, |_, _| el().size(10.0, 10.0));
        let b = cx.memo("terminal", 2, |_, _| el().size(10.0, 10.0));
        let c = cx.memo("terminal", 3, |_, _| el().size(10.0, 10.0));
        column().child(a).child(b).child(c).child(el().key("solo")).child(el()).child(el())
    });
    ui.frame(100.0, 100.0, DT);
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("two children of `root` are both keyed `terminal`; give each its own key"), "{problems}");
    assert_eq!(problems.matches("both keyed").count(), 1, "said once; unkeyed and unique siblings are fine: {problems}");
}

#[test]
fn layout_rows_stacks_and_growth() {
    let mut ui = Ui::new(theme(), |_| {
        row()
            .fill_width()
            .fill_height()
            .padding(10.0)
            .gap(10.0)
            .child(el().width(100.0).key("side"))
            .child(
                stack()
                    .grow()
                    .key("main")
                    .child(el().key("back"))
                    .child(el().key("badge").size(20.0, 20.0).offset(5.0, 6.0)),
            )
    });
    ui.frame(400.0, 200.0, DT);
    assert_eq!(ui.rect_of("root/side"), Some([10.0, 10.0, 100.0, 180.0]));
    assert_eq!(ui.rect_of("root/main"), Some([120.0, 10.0, 270.0, 180.0]));
    assert_eq!(ui.rect_of("root/main/back"), Some([120.0, 10.0, 270.0, 180.0]));
    assert_eq!(ui.rect_of("root/main/badge"), Some([125.0, 16.0, 20.0, 20.0]));
}

#[test]
fn growing_boxes_shrink_instead_of_overflowing() {
    let mut ui = Ui::new(theme(), |_| {
        row().fill_width().child(el().width(100.0)).child(
            row().grow().key("rest").children([el().width(400.0), el().width(400.0)]),
        )
    });
    ui.frame(300.0, 100.0, DT);
    let rest = ui.rect_of("root/rest").unwrap();
    assert_eq!(rest[0] + rest[2], 300.0);
}

#[derive(Clone, Default)]
struct Slide {
    right: bool,
}

fn slider(cx: &mut Cx) -> El {
    let right = cx.read::<Slide>().right;
    row().fill_width().justify(if right { Justify::End } else { Justify::Start }).child(
        el().key("knob").size(40.0, 40.0).fill(Tok::Accent).animate(motion::SMOOTH),
    )
}

#[test]
fn springs_travel_and_land_exactly() {
    let mut ui = Ui::new(theme(), slider);
    ui.frame(240.0, 40.0, DT);
    assert_eq!(ui.rect_of("root/knob").unwrap()[0], 0.0);
    assert!(!ui.animating());

    ui.update::<Slide>(|slide| slide.right = true);
    ui.frame(240.0, 40.0, DT);
    let early = ui.rect_of("root/knob").unwrap()[0];
    assert!(early > 0.0 && early < 200.0, "one frame in, the knob is in flight: {early}");
    assert!(ui.animating());

    let frames = ui.settle(240.0, 40.0, DT, 600);
    assert!(frames < 600, "the spring must come to rest");
    assert_eq!(ui.rect_of("root/knob").unwrap()[0], 200.0);
}

#[test]
fn retargeting_mid_flight_keeps_moving_smoothly() {
    let mut ui = Ui::new(theme(), slider);
    ui.frame(240.0, 40.0, DT);
    ui.update::<Slide>(|slide| slide.right = true);
    let mut last = 0.0;
    for _ in 0..12 {
        ui.frame(240.0, 40.0, DT);
        last = ui.rect_of("root/knob").unwrap()[0];
    }
    // Turn around mid-flight. The knob carries its velocity: on the next
    // frame it has barely moved, not jumped or restarted.
    ui.update::<Slide>(|slide| slide.right = false);
    ui.frame(240.0, 40.0, DT);
    let after = ui.rect_of("root/knob").unwrap()[0];
    assert!((after - last).abs() < 12.0, "no jump on retarget: {last} -> {after}");
    assert!(after > last - 12.0 && after > 0.0);
    ui.settle(240.0, 40.0, DT, 600);
    assert_eq!(ui.rect_of("root/knob").unwrap()[0], 0.0);
}

#[test]
fn motion_does_not_rebuild_the_tree() {
    use std::cell::Cell;
    use std::rc::Rc;
    let builds = Rc::new(Cell::new(0));
    let counter = builds.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        counter.set(counter.get() + 1);
        slider(cx)
    });
    ui.frame(240.0, 40.0, DT);
    ui.update::<Slide>(|slide| slide.right = true);
    ui.settle(240.0, 40.0, DT, 600);
    assert_eq!(builds.get(), 2, "one build per state change, none per animation frame");
}

#[test]
fn a_cut_is_painted_in_order_as_an_erase() {
    let mut ui = Ui::new(theme(), |_| {
        stack()
            .fill_width()
            .fill_height()
            .child(el().fill(Tok::Surface))
            .child(el().size(50.0, 50.0).offset(10.0, 10.0).radius(8.0).cut())
            .child(el().size(10.0, 10.0).offset(20.0, 20.0).fill(Tok::Accent))
    });
    let scene = ui.frame(100.0, 100.0, DT);
    let quads: Vec<_> = scene.quads().collect();
    let cuts: Vec<bool> = quads.iter().map(|quad| quad.cut).collect();
    assert_eq!(cuts, [false, true, false]);
    assert_eq!(quads[1].rect, [10.0, 10.0, 50.0, 50.0]);
    assert_eq!(quads[1].color[3], 1.0);
}

#[test]
fn the_same_ink_is_a_different_color_on_each_surface() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .fill(Tok::Surface)
            .child(el().height(20.0).key("on_surface").fill(Ink::Primary))
            .child(el().fill(Tok::Accent).child(el().height(20.0).key("on_accent").fill(Ink::Primary)))
    });
    ui.frame(100.0, 100.0, DT);
    let tree = ui.tree_json();
    let fill = |path: &str| {
        let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["path"] == path).unwrap();
        Oklch::from_hex(node["fill"].as_str().unwrap()).unwrap()
    };
    assert!(fill("root/on_surface").l > 0.8, "light ink on the dark surface");
    assert!(fill("root/#1/on_accent").l < 0.4, "dark ink on the bright accent");
}

#[test]
fn changing_theme_recolors_without_touching_views() {
    let mut ui = ui_with(&[1]);
    let dark = ui.tree_json()["nodes"][0]["fill"].clone();
    ui.set_theme(ThemeSpec { appearance: Appearance::Light, ..theme() });
    ui.frame(300.0, 300.0, DT);
    let light = ui.tree_json()["nodes"][0]["fill"].clone();
    assert_ne!(dark, light);
    assert_eq!(light, ui.theme().surface.to_hex());
}

fn node<'a>(tree: &'a serde_json::Value, label: &str) -> &'a serde_json::Value {
    tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap()
}

/// A page can name itself or its video with line breaks in it.
#[test]
fn truncated_text_stays_on_one_line_whatever_it_contains() {
    let names = ["ab cd", "ab\ncd", "ab\n\n\ncd", "\r\nab cd\n", "ab\u{b}c\u{c}d", "ab\u{85}cd", "ab\u{2028}c\u{2029}d"];
    for name in names {
        let mut ui = Ui::new(theme(), move |_| {
            column()
                .width(60.0)
                .child(text("x").key("line"))
                .child(text(name).truncate().key("cut"))
                .child(text(name).fade_end(20.0).key("faded"))
                .child(rich_text(name, vec![Span::new(0..name.len()).ink(Ink::Accent)]).truncate().key("rich"))
                .child(text(name).key("whole"))
        });
        ui.frame(60.0, 400.0, DT);
        let height = |key| ui.rect_of_key(key).unwrap()[3];
        for key in ["cut", "faded", "rich"] {
            assert_eq!(height(key), height("line"), "{key} {name:?}");
        }
        if name.contains("\n\n") {
            assert!(height("whole") > height("line") * 2.0, "other text keeps its lines");
        }
    }
}

#[test]
fn text_is_measured_wrapped_and_truncated() {
    let long = "The quick brown fox jumps over the lazy dog and keeps on running";
    let mut ui = Ui::new(theme(), move |_| {
        column()
            .width(160.0)
            .align(Align::Start)
            .child(text("Short"))
            .child(text(long).wrap().label("wrapped"))
            .child(row().fill_width().child(text(long).grow().truncate().label("cut")))
    });
    ui.frame(400.0, 400.0, DT);
    let tree = ui.tree_json();

    // A single line takes its natural size.
    let short = node(&tree, "Short");
    let width = short["rect"][2].as_f64().unwrap();
    let line = short["rect"][3].as_f64().unwrap();
    assert!((20.0..60.0).contains(&width), "natural width of `Short`: {width}");
    assert!((14.0..22.0).contains(&line), "one line of 13px text: {line}");

    // Wrapped text keeps to the column and grows downward.
    let wrapped = node(&tree, "wrapped");
    assert!(wrapped["rect"][2].as_f64().unwrap() <= 160.0);
    assert!(wrapped["rect"][3].as_f64().unwrap() >= line * 3.0);
    assert_eq!(wrapped["text"], long);

    // Truncated text stays on one line inside its box and says what it shows.
    let cut = node(&tree, "cut");
    assert_eq!(cut["rect"][2].as_f64().unwrap(), 160.0);
    assert_eq!(cut["rect"][3].as_f64().unwrap(), line);
    let shown = cut["text"].as_str().unwrap();
    assert!(shown.ends_with('…') && shown.len() < long.len(), "{shown}");
    assert!(long.starts_with(shown.trim_end_matches('…').trim_end()));
    assert_eq!(cut["full_text"], long);
}

#[test]
fn text_ink_follows_the_surface_and_paints_after_its_box() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .fill(Tok::Surface)
            .child(text("on surface"))
            .child(el().fill(Tok::Accent).child(text("on accent")))
    });
    let scene = ui.frame(200.0, 200.0, DT).clone();
    let tree = ui.tree_json();
    let ink = |label: &str| Oklch::from_hex(node(&tree, label)["ink"].as_str().unwrap()).unwrap();
    assert!(ink("on surface").l > 0.8);
    assert!(ink("on accent").l < 0.4);

    // Text is a primitive of its own, drawn after the fill it sits on.
    use secant::scene::Prim;
    let kinds: Vec<&str> = scene
        .prims
        .iter()
        .map(|prim| match prim {
            Prim::Quad(_) => "quad",
            Prim::Text(_) => "text",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["quad", "text", "quad", "text"]);
    let glyphs: usize = scene.texts().map(|t| t.shaped.runs.iter().map(|r| r.glyphs.len()).sum::<usize>()).sum();
    assert_eq!(glyphs, "on surface".len() + "on accent".len());
}

#[test]
fn a_text_label_is_its_content() {
    let mut ui = Ui::new(theme(), |_| el().child(text("Reload")));
    ui.frame(100.0, 100.0, DT);
    assert!(ui.find_label("Reload").is_some());
}

#[test]
fn hosts_can_ask_whether_a_point_takes_a_press() {
    // Rows are 40 tall from the top; below the third is bare surface.
    let ui = ui_with(&[1, 2, 3]);
    assert!(ui.pressable_at(150.0, 20.0));
    assert!(ui.pressable_at(150.0, 100.0));
    assert!(!ui.pressable_at(150.0, 200.0), "bare surface takes no press");
    assert!(!ui.pressable_at(-5.0, 20.0), "outside the surface");
}

#[test]
fn an_edge_mask_can_animate_away_without_changing_layout_or_input() {
    #[derive(Clone, Default)]
    struct Showing(bool);
    let mut ui = Ui::new(theme(), |cx| {
        let strength = if cx.read::<Showing>().0 { 1.0 } else { 0.0 };
        column().fill_width().fill_height()
            .opacity_mask(OpacityMask::right(30.0, 40.0).strength(strength))
            .animate_look(motion::SNAPPY)
            .child(el().key("row").fill_width().height(30.0).fill(Tok::Raised).on_press(|act| act.update::<Showing>(|s| s.0 = !s.0)))
    });
    let mask = |ui: &Ui| ui.scene().prims.iter().find_map(|p| match p {
        secant::scene::Prim::Layer(layer) => layer.mask,
        _ => None,
    });
    ui.provide(Showing(false));
    ui.frame(100.0, 50.0, DT);
    assert!(mask(&ui).is_none());
    ui.update::<Showing>(|s| s.0 = true);
    for _ in 0..5 { ui.frame(100.0, 50.0, DT); }
    let partial = mask(&ui).unwrap();
    assert!(partial.strength > 0.0 && partial.strength < 1.0);
    ui.settle(100.0, 50.0, DT, 240);
    let full = mask(&ui).unwrap();
    assert_eq!(full.strength, 1.0);
    let [a, b, c] = full.ramp;
    assert!((a * 50.0 + c - 0.5).abs() < 0.001);
    assert_eq!(b, 0.0);
    assert_eq!(ui.rect_of_key("row"), Some([0.0, 0.0, 100.0, 30.0]));
    // A mask is paint only. A control near the faded edge can still act.
    ui.input(Input::PointerDown { x: 95.0, y: 10.0 });
    ui.input(Input::PointerUp { x: 95.0, y: 10.0 });
    ui.settle(100.0, 50.0, DT, 240);
    assert!(mask(&ui).is_none());
    assert!(!ui.scene().prims.iter().any(|p| matches!(p, secant::scene::Prim::Layer(_))));
}
