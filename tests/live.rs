//! What live values do to an element's box and look, read from the scene.

use std::cell::Cell;

use secant::prelude::*;
use secant::scene::{Prim, Quad};

const DT: f32 = 1.0 / 120.0;

thread_local!(static AT: Cell<Option<Live>> = const { Cell::new(None) });

fn declare(cx: &mut Cx) -> Live {
    let at = cx.live("at", 0.0);
    AT.set(Some(at));
    at
}

fn ui(root: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.5, 265.0), appearance: Appearance::Dark }, root);
    for _ in 0..3 {
        ui.frame(400.0, 400.0, DT);
    }
    ui
}

fn set(ui: &mut Ui, value: f32) {
    AT.get().unwrap().set(ui, value);
    ui.frame(400.0, 400.0, DT);
}

/// The quad drawn for the element keyed `box`: the last one.
fn quad(ui: &Ui) -> Quad {
    ui.scene().prims.iter().rev().find_map(|p| if let Prim::Quad(quad) = p { Some(quad.clone()) } else { None }).expect("a quad")
}

fn near(a: &[f32], b: &[f32], by: f32) {
    assert!(a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by), "{a:?} is not {b:?}");
}

#[test]
fn a_number_moves_every_part_of_a_look() {
    let mut ui = ui(|cx| {
        let at = declare(cx);
        stack().fill_width().fill_height().fill(Tok::Surface).child(
            el().key("box")
                .size(100.0, 50.0)
                .fill(Paint::rgb8(255, 0, 0))
                .bind(Prop::Width, at.map([0.0, 1.0], [100.0, 200.0]))
                .bind(Prop::Height, at.map([0.0, 1.0], [50.0, 80.0]))
                .bind(Prop::Radius, at.map([0.0, 1.0], [0.0, 20.0]))
                .bind(Prop::X, at.map([0.0, 1.0], [0.0, 30.0]))
                .bind(Prop::Opacity, at.map([0.0, 1.0], [1.0, 0.5]))
                .bind_fill(at, Paint::rgb8(255, 0, 0), Paint::rgb8(0, 0, 255)),
        )
    });
    let builds = ui.stats().builds;
    let start = quad(&ui);
    near(&start.rect, &[0.0, 0.0, 100.0, 50.0], 1e-3);
    near(&start.color, &[1.0, 0.0, 0.0, 1.0], 0.004);
    set(&mut ui, 1.0);
    let end = quad(&ui);
    near(&end.rect[2..], &[200.0, 80.0], 1e-3);
    near(&end.radii, &[20.0; 4], 1e-3);
    near(&ui.rect_of_key("box").unwrap(), &[30.0, 0.0, 200.0, 80.0], 1e-3);
    // Premultiplied, at half.
    near(&end.color, &[0.0, 0.0, 0.5, 0.5], 0.004);
    set(&mut ui, 0.5);
    let half = quad(&ui);
    // Between the two in Oklab: a purple, not the grey-brown of a mix in
    // sRGB. No spring: it is there in the frame it was set for.
    let [r, _, b, a] = half.color;
    assert!((a - 0.75).abs() < 0.01 && r > 0.35 * a && b > 0.5 * a, "{:?}", half.color);
    near(&half.rect[2..], &[150.0, 65.0], 1e-3);
    assert_eq!(ui.stats().builds, builds);
}

#[test]
fn a_backdrop_blurs_as_much_as_the_number_says() {
    let mut ui = ui(|cx| {
        let at = declare(cx);
        stack().fill_width().fill_height().fill(Tok::Surface).child(
            el().key("box").size(100.0, 50.0).fill(Paint::white(0.1)).border(1.0, Paint::white(0.2)).shadow(Shadow::drop(2.0, 6.0)).backdrop(Backdrop::blur(10.0)).bind(Prop::Blur, at.map([0.0, 1.0], [10.0, 30.0])),
        )
    });
    let sigma = |ui: &Ui| quad(ui).backdrop.expect("a backdrop").sigma;
    let start = sigma(&ui);
    set(&mut ui, 1.0);
    let ratio = sigma(&ui) / start;
    assert!((ratio - 3.0).abs() < 0.01, "{ratio}");
}

#[test]
fn ink_goes_between_two_colors() {
    let mut ui = ui(|cx| {
        let at = declare(cx);
        stack().fill_width().fill_height().fill(Tok::Surface).child(text("Title").key("title").bind_ink(at, Paint::rgb8(255, 255, 255), Paint::rgb8(255, 0, 0)))
    });
    let ink = |ui: &Ui| ui.scene().prims.iter().find_map(|p| if let Prim::Text(text) = p { Some(text.color) } else { None }).expect("a text");
    near(&ink(&ui), &[1.0; 4], 0.004);
    set(&mut ui, 1.0);
    near(&ink(&ui), &[1.0, 0.0, 0.0, 1.0], 0.004);
}

/// Something out of sight is not in the way either.
#[test]
fn what_a_number_hides_takes_no_touch() {
    #[derive(Clone, Default)]
    struct Got(Vec<&'static str>);
    let mut ui = ui(|cx| {
        let at = declare(cx);
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .on_press(|act| act.update::<Got>(|got| got.0.push("page")))
            .child(el().key("box").inset(0.0).fill(Tok::Raised).bind(Prop::Opacity, at).child(el().size(200.0, 200.0).on_press(|act| act.update::<Got>(|got| got.0.push("over")))))
    });
    for at in [0.0, 0.5, 0.0] {
        set(&mut ui, at);
        ui.input(Input::Touch(Touch::new(1, TouchPhase::Began, 50.0, 50.0, 1.0)));
        ui.input(Input::Touch(Touch::new(1, TouchPhase::Ended, 50.0, 50.0, 1.05)));
        ui.frame(400.0, 400.0, DT);
        // And the mouse agrees.
        ui.input(Input::PointerDown { x: 50.0, y: 50.0 });
        ui.input(Input::PointerUp { x: 50.0, y: 50.0 });
        ui.frame(400.0, 400.0, DT);
    }
    assert_eq!(ui.read::<Got>().0, ["page", "page", "over", "over", "page", "page"]);
}

/// Nor does Tab go there, nor does a screen reader read it.
#[test]
fn what_a_number_hides_is_not_there_for_the_keyboard_or_a_screen_reader() {
    let mut ui = ui(|cx| {
        let at = declare(cx);
        column().fill_width().fill_height().fill(Tok::Surface).child(el().size(50.0, 50.0).key("page").label("page").focusable()).child(
            column().bind(Prop::Opacity, at).child(el().size(50.0, 50.0).role(Role::Button).label("over").focusable()),
        )
    });
    let mut bridge = secant::a11y::Bridge::default();
    let mut tabs = |ui: &mut Ui| {
        let read = format!("{:?}", bridge.full(ui)).contains("over");
        assert!(ui.focus_key("page"));
        ui.input(Input::Key(KeyPress::new(Key::Tab, Modifiers::NONE)));
        ui.frame(400.0, 400.0, DT);
        let on = ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["focused"] == true).unwrap()["label"].as_str().unwrap().to_string();
        (read, on)
    };
    assert_eq!(tabs(&mut ui), (false, "page".to_string()));
    set(&mut ui, 1.0);
    assert_eq!(tabs(&mut ui), (true, "over".to_string()));
}

/// A title that shrinks as its list goes up.
#[test]
fn a_look_can_follow_a_list() {
    let mut ui = ui(|_| {
        column()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .child(el().key("title").size(100.0, 40.0).fill(Tok::Raised).bind(Prop::Height, Driver::scroll("list").map([0.0, 60.0], [40.0, 20.0])))
            .child(column().label("list").fill_width().height(300.0).scroll().child(el().fill_width().height(2000.0)))
    });
    let builds = ui.stats().builds;
    ui.input(Input::Scroll { x: 50.0, y: 200.0, dx: 0.0, dy: -30.0, precise: true, phase: ScrollPhase::Began });
    ui.frame(400.0, 400.0, DT);
    near(&ui.rect_of_key("title").unwrap()[2..], &[100.0, 30.0], 0.01);
    assert_eq!(ui.stats().builds, builds);
}

/// One spring for where it is, another for how it looks.
#[test]
fn movement_and_paint_can_go_by_springs_of_their_own() {
    let mut ui = ui(|cx| {
        let on = cx.state("on", || false);
        let far = on.get(cx);
        stack().fill_width().fill_height().fill(Tok::Surface).on_press(move |act| on.set(act, true)).child(
            el().key("box")
                .size(50.0, 50.0)
                .fill(Tok::Raised)
                .translate(if far { 200.0 } else { 0.0 }, 0.0)
                .opacity(if far { 0.2 } else { 1.0 })
                .animate(Spring::response(0.8, 1.0))
                .animate_paint(Spring::response(0.1, 1.0)),
        )
    });
    ui.input(Input::PointerDown { x: 300.0, y: 300.0 });
    ui.input(Input::PointerUp { x: 300.0, y: 300.0 });
    for _ in 0..18 {
        ui.frame(400.0, 400.0, DT);
    }
    let moved = ui.rect_of_key("box").unwrap()[0] / 200.0;
    let faded = (1.0 - quad(&ui).color[3]) / 0.8;
    assert!((0.1..0.6).contains(&moved), "still on its way: {moved}");
    assert!(faded > 0.97, "faded already: {faded}");
}
