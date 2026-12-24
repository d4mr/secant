//! Incremental layout: the layout tree is kept between builds and told only
//! what changed. Every case is checked against a `Ui` that lays the same
//! tree out from scratch, and `stats().measures` shows what was skipped.

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct Rows {
    items: Vec<(u32, String)>,
    /// Row keys shown as a layer instead of in the list.
    lifted: Vec<u32>,
    /// A key given to two rows.
    duplicate: bool,
    width: f32,
}

fn rows(n: u32) -> Rows {
    Rows { items: (0..n).map(|i| (i, format!("row {i}"))).collect(), lifted: vec![], duplicate: false, width: 240.0 }
}

fn view(cx: &mut Cx) -> El {
    let rows = cx.read::<Rows>();
    let width = rows.width;
    let mut list = column().width(width).gap(2.0);
    for (i, (key, label)) in rows.items.iter().enumerate() {
        let key = if rows.duplicate && i == 1 { rows.items[0].0 } else { *key };
        let mut row = row().key(key).padding_xy(4.0, 2.0).child(text(label.clone()).wrap().grow());
        if rows.lifted.contains(&key) {
            row = row.layer(Place::Surface).left(10.0).top(10.0);
        }
        list = list.child(row);
    }
    let note = cx.state("note", String::new);
    column().child(list).child(field(note).multiline().width(width).label("note"))
}

fn ui_with(state: &Rows, note: Option<&str>) -> Ui {
    let mut ui = Ui::new(theme(), view);
    ui.provide(state.clone());
    ui.frame(400.0, 2000.0, DT);
    if let Some(note) = note {
        set_note(&mut ui, note);
    }
    ui
}

fn set_note(ui: &mut Ui, note: &str) {
    let (x, y) = ui.find_label("note").unwrap();
    ui.input(Input::PointerDown { x: x + 2.0, y: y + 2.0 });
    ui.input(Input::PointerUp { x: x + 2.0, y: y + 2.0 });
    ui.frame(400.0, 2000.0, DT);
    ui.input(Input::Commit { text: note.into() });
    ui.frame(400.0, 2000.0, DT);
}

/// Every node's path and rect.
fn rects(ui: &Ui) -> Vec<(String, [f32; 4])> {
    let tree = ui.tree_json();
    let mut out: Vec<(String, [f32; 4])> = tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let r = n["rect"].as_array().unwrap();
            (n["path"].as_str().unwrap().to_string(), std::array::from_fn(|i| r[i].as_f64().unwrap() as f32))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn same_as_fresh(ui: &Ui, state: &Rows, note: Option<&str>, what: &str) {
    let fresh = ui_with(state, note);
    let (got, want) = (rects(ui), rects(&fresh));
    assert_eq!(got.len(), want.len(), "{what}: node count");
    for (g, w) in got.iter().zip(&want) {
        assert_eq!(g.0, w.0, "{what}: paths");
        for i in 0..4 {
            assert!((g.1[i] - w.1[i]).abs() < 0.01, "{what}: `{}` at {:?}, from scratch {:?}", g.0, g.1, w.1);
        }
    }
}

#[test]
fn changing_one_text_measures_that_text_only() {
    let mut state = rows(300);
    let mut ui = ui_with(&state, None);
    let first = ui.stats().measures;
    assert!(first >= 300, "every text is measured once at first: {first}");
    state.items[150].1 = "row 150, now long enough to wrap onto a second line of the list".into();
    ui.provide(state.clone());
    ui.frame(400.0, 2000.0, DT);
    let delta = ui.stats().measures - first;
    assert!(delta > 0 && delta <= 12, "only the changed text is measured again: {delta}");
    same_as_fresh(&ui, &state, None, "one text changed");
    // A build where nothing about layout changed measures nothing.
    let before = ui.stats().measures;
    ui.provide(state.clone());
    ui.frame(400.0, 2000.0, DT);
    assert_eq!(ui.stats().measures, before);
}

#[test]
fn structure_changes_lay_out_as_from_scratch() {
    let mut state = rows(40);
    let mut ui = ui_with(&state, None);
    let step = |ui: &mut Ui, state: &Rows, what: &str| {
        ui.provide(state.clone());
        ui.frame(400.0, 2000.0, DT);
        same_as_fresh(ui, state, None, what);
        // Nodes of elements that left are gone from the kept tree.
        assert_eq!(ui.stats().layout_nodes, ui_with(state, None).stats().layout_nodes, "{what}: layout nodes");
    };
    state.items.insert(10, (1000, "inserted".into()));
    step(&mut ui, &state, "insert");
    state.items.remove(3);
    step(&mut ui, &state, "remove");
    state.items.swap(0, 30);
    step(&mut ui, &state, "reorder");
    state.items.reverse();
    step(&mut ui, &state, "reverse");
    state.lifted = vec![5];
    step(&mut ui, &state, "into a layer");
    state.lifted.clear();
    step(&mut ui, &state, "out of the layer");
    state.width = 120.0;
    step(&mut ui, &state, "narrower: texts wrap");
    state.items.truncate(2);
    step(&mut ui, &state, "most rows gone");
    state.duplicate = true;
    step(&mut ui, &state, "a duplicate key");
    // Both rows under the shared key are laid out, one under the other.
    let tree = ui.tree_json();
    let shared = format!("root/#0/{}", state.items[0].0);
    let ys: Vec<f64> = tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["path"].as_str() == Some(shared.as_str()))
        .map(|n| n["rect"][1].as_f64().unwrap())
        .collect();
    assert_eq!(ys.len(), 2, "{ys:?}");
    assert!(ys[1] > ys[0] + 5.0, "the second is below the first: {ys:?}");
    state.duplicate = false;
    step(&mut ui, &state, "the duplicate gone");
}

#[test]
fn a_field_is_measured_again_when_its_value_changes() {
    let state = rows(3);
    let mut ui = ui_with(&state, None);
    let height = |ui: &Ui| ui.rect_of("root/#1").unwrap()[3];
    let empty = height(&ui);
    set_note(&mut ui, "one\ntwo\nthree");
    assert!(height(&ui) > empty * 2.0, "the field grew: {} -> {}", empty, height(&ui));
    same_as_fresh(&ui, &state, Some("one\ntwo\nthree"), "field value");
}

#[test]
fn a_resize_lays_out_again() {
    let state = Rows { width: 0.0, ..rows(5) };
    let mut ui = Ui::new(theme(), |cx| {
        let rows = cx.read::<Rows>();
        column().fill_width().children(rows.items.iter().map(|(k, l)| text(format!("{l} with words that wrap")).wrap().key(*k)))
    });
    ui.provide(state);
    ui.frame(400.0, 300.0, DT);
    let wide = ui.rect_of("root/0").unwrap();
    ui.frame(90.0, 300.0, DT);
    let narrow = ui.rect_of("root/0").unwrap();
    assert_eq!(narrow[2], 90.0);
    assert!(narrow[3] > wide[3], "it wraps at the new width: {wide:?} -> {narrow:?}");
}

/// A panel as wide as its texts, beside a spacer that grows, with a box in
/// it that moves every frame: the texts did not change, so they are not
/// measured again, though the panel around them is laid out again.
#[test]
fn a_moving_sibling_measures_no_unchanged_text() {
    #[derive(Clone, Default)]
    struct Moved(f32);
    let view = |cx: &mut Cx| {
        let at = cx.read::<Moved>().0;
        let panel = column()
            .max_width(200.0)
            .padding(8.0)
            .gap(5.0)
            .child(row().gap(6.0).child(text("118").font_size(26.0)).child(text("fps of 120 Hz").font_size(11.0)))
            .child(stack().size(120.0, 56.0).child(el().size(1.0, 10.0).offset(at, 56.0 - at / 4.0)))
            .children((0..6).map(|i| text(format!("row {i}       1.25  2.50"))))
            .child(text("a longer line that wraps at the panel's widest").wrap());
        // And a text too long for the window, wrapped where the row ends.
        let long = "a line long enough to wrap across the whole window ".repeat(12);
        column().fill_width().fill_height().padding(10.0).child(row().fill_width().child(el().grow()).child(panel)).child(row().child(text(long).wrap()))
    };
    let mut ui = Ui::new(theme(), view);
    ui.provide(Moved(0.0));
    ui.set_pixel_scale(2.0);
    ui.frame(1280.0, 820.0, DT);
    let before = ui.stats().measures;
    for i in 1..10 {
        ui.provide(Moved(i as f32 * 3.0));
        ui.frame(1280.0, 820.0, DT);
    }
    assert_eq!(ui.stats().measures - before, 0, "no text measured again");
    let mut fresh = Ui::new(theme(), view);
    fresh.provide(Moved(27.0));
    fresh.set_pixel_scale(2.0);
    fresh.frame(1280.0, 820.0, DT);
    assert_eq!(rects(&ui), rects(&fresh), "laid out as from scratch");
}
