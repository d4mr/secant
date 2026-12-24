//! Typed handles for elements (`cx.target`, `.target(..)`): focusing,
//! scrolling to and selecting in an element without naming it by string.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn frame(ui: &mut Ui) {
    ui.frame(300.0, 200.0, DT);
}

fn press(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("no `{label}` in {}", ui.tree_json()));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    frame(ui);
}

fn focused(ui: &Ui) -> Option<String> {
    ui.tree_json()["focused"].as_str().map(str::to_string)
}

/// A handle the test can hold: the view puts its target here.
type Held = Rc<Cell<Option<Target>>>;

#[derive(Clone, Default)]
struct Title(String);

/// A field whose label follows a model, and a button that focuses it by
/// handle.
fn search(held: Held) -> impl Fn(&mut Cx) -> El {
    move |cx| {
        let query = cx.state("query", || "hello world".to_string());
        let input = cx.target("input");
        held.set(Some(input));
        let title = cx.read::<Title>().0.clone();
        column()
            .child(el().key("wrapper").child(field(query).key("field").label(title).target(input)))
            .child(text("Search").label("Search").on_press(move |act| input.focus(act)))
            .child(text("Pick").label("Pick").on_press(move |act| input.select(act, 6, 11)))
    }
}

#[test]
fn a_handler_focuses_the_element_carrying_its_target() {
    let held = Held::default();
    let mut ui = Ui::new(theme(), search(held.clone()));
    ui.provide(Title("Address".into()));
    frame(&mut ui);
    assert_eq!(focused(&ui), None);
    press(&mut ui, "Search");
    frame(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/wrapper/field"));
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

/// What a string cannot promise: the label changes and the handle still
/// names the element.
#[test]
fn a_target_outlives_its_elements_label() {
    let held = Held::default();
    let mut ui = Ui::new(theme(), search(held.clone()));
    ui.provide(Title("Address".into()));
    frame(&mut ui);
    ui.provide(Title("Adresse".into()));
    frame(&mut ui);
    press(&mut ui, "Search");
    frame(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/wrapper/field"));
}

#[test]
fn a_target_selects_in_its_field() {
    let held = Held::default();
    let mut ui = Ui::new(theme(), search(held.clone()));
    frame(&mut ui);
    press(&mut ui, "Pick");
    frame(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/wrapper/field"));
    // Typing replaces what was selected.
    ui.input(Input::Commit { text: "there".into() });
    frame(&mut ui);
    let tree = ui.tree_json().to_string();
    assert!(tree.contains("hello there"), "{tree}");
}

#[test]
fn the_host_reaches_a_target_too() {
    let held = Held::default();
    let mut ui = Ui::new(theme(), search(held.clone()));
    frame(&mut ui);
    let input = held.get().expect("the view declared it");
    let rect = ui.rect_of_target(input).expect("an element carries it");
    assert_eq!(Some(rect), ui.rect_of("root/wrapper/field"));
    let (x, y) = ui.find(input).unwrap();
    assert!(x > rect[0] && x < rect[0] + rect[2] && y > rect[1] && y < rect[1] + rect[3]);
    input.focus(&mut ui);
    assert!(ui.animating(), "a request asks for a frame");
    frame(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/wrapper/field"));
}

#[test]
fn a_target_scrolls_its_element_into_view() {
    let held = Held::default();
    let h = held.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let far = cx.target("far");
        h.set(Some(far));
        let rows = (0..60).map(|i| {
            let row = text(format!("row {i}")).key(i).height(20.0);
            if i == 50 { row.target(far) } else { row }
        });
        column()
            .child(text("Go").label("Go").height(20.0).on_press(move |act| far.scroll_to(act)))
            .child(column().key("list").height(100.0).scroll().children(rows))
    });
    frame(&mut ui);
    let far = held.get().unwrap();
    let list = ui.rect_of("root/list").unwrap();
    let within = |ui: &Ui| {
        let row = ui.rect_of_target(far).unwrap();
        row[1] >= list[1] - 0.5 && row[1] + row[3] <= list[1] + list[3] + 0.5
    };
    assert!(!within(&ui), "row 50 starts out of view");
    press(&mut ui, "Go");
    ui.settle(300.0, 200.0, DT, 600);
    assert!(within(&ui), "row at {:?}, list at {list:?}", ui.rect_of_target(far));
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

/// A view scrolls to what it just placed with `cx.scroll_to_target`.
#[test]
fn a_view_scrolls_to_a_target_it_just_placed() {
    #[derive(Clone, Default)]
    struct Shown(bool);
    let held = Held::default();
    let h = held.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let last = cx.target("last");
        h.set(Some(last));
        if cx.read::<Shown>().0 {
            cx.scroll_to_target(last);
        }
        let rows = (0..40).map(|i| {
            let row = text(format!("row {i}")).key(i).height(20.0);
            if i == 39 { row.target(last) } else { row }
        });
        column().key("list").height(100.0).scroll().children(rows)
    });
    frame(&mut ui);
    ui.provide(Shown(true));
    ui.settle(300.0, 200.0, DT, 600);
    let (row, list) = (ui.rect_of_target(held.get().unwrap()).unwrap(), ui.rect_of("root").unwrap());
    assert!(row[1] + row[3] <= list[1] + list[3] + 0.5, "row at {row:?}, list at {list:?}");
}

#[test]
fn a_target_no_element_carries_is_reported_by_its_name() {
    let mut ui = Ui::new(theme(), |cx| {
        let lost = cx.scope("panel", |cx| {
            let lost = cx.target("lost");
            text("Find").label("Find").on_press(move |act| lost.focus(act))
        });
        column().child(lost)
    });
    frame(&mut ui);
    press(&mut ui, "Find");
    frame(&mut ui);
    let said = ui.diagnostics().join("\n");
    assert!(said.contains("panel/target:lost") && said.contains(".target(..)"), "{said}");
}

#[test]
fn a_target_that_cannot_take_focus_is_reported() {
    let mut ui = Ui::new(theme(), |cx| {
        let plain = cx.target("plain");
        column().child(text("plain").key("plain").target(plain)).child(text("Go").label("Go").on_press(move |act| plain.focus(act)))
    });
    frame(&mut ui);
    press(&mut ui, "Go");
    frame(&mut ui);
    let said = ui.diagnostics().join("\n");
    assert!(said.contains("root/plain") && said.contains("not focusable"), "{said}");
}

/// A target and a state may share a name; two targets may not.
#[test]
fn target_names_are_their_own() {
    let mut ui = Ui::new(theme(), |cx| {
        let query = cx.state("query", String::new);
        let input = cx.target("query");
        field(query).target(input)
    });
    frame(&mut ui);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    let mut ui = Ui::new(theme(), |cx| {
        let (a, b) = (cx.target("same"), cx.target("same"));
        assert_eq!(a, b, "one name in one scope is one target");
        el()
    });
    frame(&mut ui);
    assert!(ui.diagnostics().iter().any(|d| d.contains("declared twice")), "{:?}", ui.diagnostics());
}

/// A target under a memoized view that was reused still answers: the kept
/// nodes carry it.
#[test]
fn a_target_inside_a_reused_memo_still_answers() {
    let mut ui = Ui::new(theme(), |cx| {
        let bumps = cx.state("bumps", || 0u32);
        let n = bumps.get(cx);
        let inner = cx.target("inner");
        let memo = cx.memo("panel", inner, |_, inner| column().child(el().key("deep").size(40.0, 20.0).focusable().target(*inner)));
        column()
            .child(memo)
            .child(text(format!("bump {n}")).label("bump").on_press(move |act| bumps.update(act, |n| *n += 1)))
            .child(text("Go").label("Go").on_press(move |act| inner.focus(act)))
    });
    frame(&mut ui);
    press(&mut ui, "bump");
    press(&mut ui, "bump");
    assert!(ui.stats().memo_reuses >= 2);
    press(&mut ui, "Go");
    frame(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/panel/deep"));
}
