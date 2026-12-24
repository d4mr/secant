//! Press handlers read the modifiers held, and a press can run without
//! claiming the input for the UI (`on_press_through`).

use std::cell::RefCell;
use std::rc::Rc;

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

type Log = Rc<RefCell<Vec<String>>>;

fn mods(m: Modifiers) -> String {
    let mut s = String::new();
    for (on, name) in [(m.cmd, "cmd"), (m.ctrl, "ctrl"), (m.alt, "alt"), (m.shift, "shift")] {
        if on {
            s += name;
        }
    }
    if s.is_empty() { "none".into() } else { s }
}

/// A pressable `row` (plain or press-through), with a button inside it, and
/// a focused box whose `on_key` logs.
fn ui(log: &Log, through: bool) -> Ui {
    let log = log.clone();
    let mut ui = Ui::new(theme(), move |_| {
        let (row_log, button_log, key_log, box_log) = (log.clone(), log.clone(), log.clone(), log.clone());
        let on_row = move |act: &mut Act| row_log.borrow_mut().push(format!("row {}", mods(act.modifiers())));
        let mut r = row().key("row").size(200.0, 40.0).fill(Tok::Raised).label("row");
        r = if through { r.on_press_through(on_row) } else { r.on_press(on_row) };
        column()
            .child(r.child(
                el().key("button").size(30.0, 30.0).fill(Tok::Accent).label("button").on_press(move |act| {
                    button_log.borrow_mut().push(format!("button {}", mods(act.modifiers())))
                }),
            ))
            .child(el().key("box").size(20.0, 20.0).focusable().label("box").on_press(move |act| box_log.borrow_mut().push(format!("box {}", mods(act.modifiers())))).on_key(move |act, press| {
                key_log.borrow_mut().push(format!("key {} {}", press.key.name(), mods(act.modifiers())));
                Handled::No
            }))
    });
    ui.frame(300.0, 200.0, DT);
    ui
}

fn press(ui: &mut Ui, label: &str, dx: f32, modifiers: Modifiers) -> (Handled, Handled) {
    let (x, y) = ui.find_label(label).unwrap();
    let (x, y) = (x + dx, y);
    let down = ui.input(Input::PointerButton { x, y, button: Button::Primary, down: true, clicks: 1, modifiers });
    let up = ui.input(Input::PointerButton { x, y, button: Button::Primary, down: false, clicks: 1, modifiers });
    (down, up)
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn press_handlers_read_the_modifiers_of_their_input() {
    let log: Log = Rc::default();
    let mut ui = ui(&log, false);
    press(&mut ui, "row", 60.0, Modifiers::CMD);
    // Another input before the handler ran: it keeps its own modifiers.
    ui.input(Input::PointerMove { x: 1.0, y: 1.0 });
    ui.frame(300.0, 200.0, DT);
    press(&mut ui, "button", 0.0, Modifiers::SHIFT | Modifiers::ALT);
    ui.frame(300.0, 200.0, DT);
    let (x, y) = ui.find_label("row").unwrap();
    ui.input(Input::PointerDown { x: x + 60.0, y });
    ui.input(Input::PointerUp { x: x + 60.0, y });
    ui.frame(300.0, 200.0, DT);
    assert_eq!(take(&log), ["row cmd", "button altshift", "row none"]);

    // A key handler sees its key's modifiers, even with a press queued
    // under others.
    press(&mut ui, "box", 0.0, Modifiers::CMD);
    ui.input(Input::KeyDown { key: Key::Char('k'), modifiers: Modifiers::CTRL, repeat: false });
    ui.frame(300.0, 200.0, DT);
    assert_eq!(take(&log), ["box cmd", "key k ctrl"]);
}

#[test]
fn a_press_through_runs_but_leaves_the_input_to_the_host() {
    let log: Log = Rc::default();
    let mut plain = ui(&log, false);
    assert_eq!(press(&mut plain, "row", 60.0, Modifiers::NONE), (Handled::Yes, Handled::Yes));
    plain.frame(300.0, 200.0, DT);
    assert_eq!(take(&log), ["row none"]);

    let mut through = ui(&log, true);
    assert_eq!(press(&mut through, "row", 60.0, Modifiers::NONE), (Handled::No, Handled::No), "not claimed");
    through.frame(300.0, 200.0, DT);
    assert_eq!(take(&log), ["row none"], "but it ran");
    // A press of its own inside it is claimed as usual.
    assert_eq!(press(&mut through, "button", 0.0, Modifiers::NONE), (Handled::Yes, Handled::Yes));
    through.frame(300.0, 200.0, DT);
    assert_eq!(take(&log), ["button none"]);
    // Hovering it is not claimed either.
    let (x, y) = through.find_label("row").unwrap();
    assert_eq!(through.input(Input::PointerMove { x: x + 60.0, y }), Handled::No);
}

/// What is in the element counts, and so does its bare part; what is drawn
/// over it does not, nor anything while a modal layer is up.
#[test]
fn a_point_is_on_an_element_unless_something_is_over_it() {
    let ui = |modal: bool| {
        let mut ui = Ui::new(theme(), move |_| {
            let under = el().key("under").size(300.0, 160.0).fill(Tok::Raised);
            let page = column().key("page").left(100.0).top(0.0).size(200.0, 160.0).child(el().key("plain").size(200.0, 40.0).fill(Tok::Raised));
            let card = el().key("card").left(200.0).top(0.0).size(100.0, 80.0).fill(Tok::Accent);
            let sheet = el().key("sheet").left(0.0).top(100.0).size(20.0, 20.0).fill(Tok::Accent).modal().label("sheet");
            stack().size(300.0, 160.0).child(under).child(page).child(card).children(modal.then_some(sheet))
        });
        ui.frame(300.0, 160.0, DT);
        ui
    };
    let alone = ui(false);
    assert!(alone.key_is_at("page", 120.0, 20.0));
    assert!(alone.key_is_at("page", 120.0, 120.0), "its bare part, over what is under it");
    assert!(!alone.key_is_at("page", 250.0, 20.0), "the card over it");
    assert!(!alone.key_is_at("page", 50.0, 20.0), "beside it");
    assert!(!alone.key_is_at("nothing", 120.0, 20.0));
    assert!(!ui(true).key_is_at("page", 120.0, 20.0), "a modal layer takes every press");
}

/// "The host may use this press" and "a control was pressed" are two facts:
/// a press-through row answers no to the first and yes to the second, and
/// the bare part of a pressable region answers no to both.
#[test]
fn a_press_through_control_is_still_a_control() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .size(200.0, 160.0)
            .child(
                column()
                    .key("region")
                    .size(200.0, 100.0)
                    .role(Role::Group)
                    .on_press_through(|_| {})
                    .child(el().key("row").size(200.0, 40.0).fill(Tok::Raised).role(Role::Tab).label("row").on_press_through(|_| {})),
            )
            .child(el().key("button").size(200.0, 30.0).fill(Tok::Accent).label("button").on_press(|_| {}))
    });
    ui.frame(200.0, 160.0, DT);
    let mut down = |x: f32, y: f32| {
        let handled = ui.input(Input::PointerDown { x, y });
        let control = ui.press_on_control();
        ui.input(Input::PointerUp { x, y });
        assert!(!ui.press_on_control(), "no press is held any more");
        (handled.yes(), control)
    };
    assert_eq!(down(20.0, 20.0), (false, true), "the row leaves the event to the host and is a control");
    assert_eq!(down(20.0, 80.0), (false, false), "the region's bare part");
    assert_eq!(down(20.0, 115.0), (true, true), "a button");
    assert_eq!(down(20.0, 150.0), (false, false), "nothing at all");
}

#[test]
fn compression_keeps_edge_clicks_and_returns_even_after_a_quick_tap() {
    let clicks = Rc::new(std::cell::Cell::new(0));
    let seen = clicks.clone();
    let mut ui = Ui::new(theme(), move |_| {
        let seen = seen.clone();
        column().child(el().size(200.0, 32.0).fill(Tok::Raised).press_scale(0.96).on_press(move |_| seen.set(seen.get() + 1)))
    });
    let scale = |ui: &Ui| ui.scene().quads().last().unwrap().xf.0[0];
    let frame = |ui: &mut Ui| { ui.frame(240.0, 80.0, DT); };
    let (x, y) = (1.0, 15.0);
    frame(&mut ui);
    ui.input(Input::PointerDown { x, y });
    for _ in 0..3 {
        frame(&mut ui);
        assert_eq!(scale(&ui), 0.96, "the left edge stays pressed");
    }
    assert!(!ui.animating(), "a steady hold needs no frames");
    ui.input(Input::PointerUp { x, y });
    ui.frame(240.0, 80.0, 0.9);
    assert_eq!(clicks.get(), 1);
    assert!((0.96..1.0).contains(&scale(&ui)), "idle time does not skip the return");
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    frame(&mut ui);
    assert_eq!(clicks.get(), 2);
    assert!(scale(&ui) < 0.98, "even a tap between frames registers");
    ui.settle(240.0, 80.0, DT, 30);
    assert_eq!(scale(&ui), 1.0);

    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerMove { x: 220.0, y });
    ui.settle(240.0, 80.0, DT, 30);
    assert_eq!(scale(&ui), 1.0);
    ui.input(Input::PointerMove { x, y });
    frame(&mut ui);
    assert_eq!(scale(&ui), 0.96);
    ui.input(Input::PointerUp { x: 220.0, y });
    frame(&mut ui);
    assert_eq!(clicks.get(), 2, "releasing outside still cancels");
}

#[test]
fn down_only_buttons_light_independently_and_respect_reduced_motion() {
    let mut ui = Ui::new(theme(), |_| {
        row()
            .size(180.0, 40.0)
            .fill(Tok::Raised)
            .press_scale(0.98)
            .on_press(|_| panic!("outer press"))
            .child(el().size(30.0, 30.0).fill(Tok::Accent).pressed(|s| s.fill(Tok::Press)).press_scale(0.94)
                .on_press_down(|_| {}).on_press(|_| panic!("a down taker must not fire on release")))
    });
    let (x, y) = (15.0, 15.0);
    for reduced in [false, true] {
        ui.set_reduced_motion(reduced);
        ui.settle(200.0, 80.0, DT, 30);
        let rest = ui.scene().quads().last().unwrap().color;
        assert_eq!(ui.input(Input::PointerDown { x, y }), Handled::Yes);
        ui.frame(200.0, 80.0, DT);
        let mut quads = ui.scene().quads();
        assert_eq!(quads.next().unwrap().xf.0[0], 1.0);
        let button = quads.last().unwrap();
        assert_ne!(button.color, rest);
        assert_eq!(button.xf.0[0], if reduced { 1.0 } else { 0.94 });
        assert_eq!(ui.input(Input::PointerUp { x, y }), Handled::No);
        ui.frame(200.0, 80.0, DT);
        assert_eq!(ui.scene().quads().last().unwrap().color, rest);
    }
}

#[test]
fn a_local_well_tracks_its_children_and_ignores_the_rest_of_the_panel() {
    let mut ui = Ui::new(theme(), |_| {
        column().size(200.0, 200.0).on_press_through(|_| {})
            .child(row().size(140.0, 32.0).local_states().fill(Tok::Raised)
                .hover(|s| s.fill(Tok::Hover)).focused(|s| s.fill(Tok::Accent))
                .child(el().key("inner").size(32.0, 32.0).focusable().focus_ring(false)))
            .child(el().key("sibling").size(140.0, 32.0).focusable().focus_ring(false))
            .child(el().size(140.0, 32.0).disabled(true).fill(Tok::Raised)
                .hover(|s| s.fill(Tok::Hover)).pressed(|s| s.fill(Tok::Press)))
    });
    let colors = |ui: &Ui| ui.scene().quads().map(|q| q.color).collect::<Vec<_>>();
    ui.frame(200.0, 200.0, DT);
    let rest = colors(&ui);
    assert!(ui.focus_key("sibling"));
    for y in [150.0, 80.0] {
        ui.input(Input::PointerMove { x: 15.0, y });
        ui.frame(200.0, 200.0, DT);
        assert_eq!(colors(&ui), rest);
    }
    for x in [15.0, 100.0] {
        ui.input(Input::PointerMove { x, y: 12.0 });
        ui.frame(200.0, 200.0, DT);
        assert_ne!(colors(&ui)[0], rest[0]);
    }
    ui.input(Input::PointerLeave);
    assert!(ui.focus_key("inner"));
    ui.frame(200.0, 200.0, DT);
    assert_ne!(colors(&ui)[0], rest[0]);
}
