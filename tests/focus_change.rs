//! `on_focus_change`: focus entering and leaving an element's subtree.

use std::cell::RefCell;
use std::rc::Rc;

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Clone, Default)]
struct Shown {
    /// Hide the second button of the group.
    hide_b: bool,
}

fn button(name: &'static str, log: &Log) -> El {
    let log = log.clone();
    el().size(20.0, 20.0)
        .focusable()
        .label(name)
        .key(name)
        .on_focus_change(move |_, focused| log.borrow_mut().push(format!("{name} {focused}")))
}

/// `group` holds buttons `a` and `b`; `c` is outside it.
fn ui(log: &Log) -> Ui {
    let log = log.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let shown = cx.read::<Shown>();
        let group_log = log.clone();
        let mut group = row()
            .key("group")
            .on_focus_change(move |_, focused| group_log.borrow_mut().push(format!("group {focused}")))
            .child(button("a", &log));
        if !shown.hide_b {
            group = group.child(button("b", &log));
        }
        column().child(group).child(button("c", &log))
    });
    ui.provide(Shown::default());
    ui.frame(200.0, 100.0, DT);
    ui
}

fn tab(ui: &mut Ui, back: bool) {
    let modifiers = if back { Modifiers::SHIFT } else { Modifiers::NONE };
    ui.input(Input::KeyDown { key: Key::Tab, modifiers, repeat: false });
    ui.frame(200.0, 100.0, DT);
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn focus_entering_and_leaving_a_subtree_is_one_change_each() {
    let log: Log = Rc::default();
    let mut ui = ui(&log);
    tab(&mut ui, false);
    assert_eq!(take(&log), ["group true", "a true"], "outermost first");
    // Within the group: the group hears nothing.
    tab(&mut ui, false);
    assert_eq!(take(&log), ["a false", "b true"]);
    // Out of it: innermost first, then what focus entered.
    tab(&mut ui, false);
    assert_eq!(take(&log), ["b false", "group false", "c true"]);
    // Back in, from the other side.
    tab(&mut ui, true);
    assert_eq!(take(&log), ["c false", "group true", "b true"]);
    // A press outside every focusable element: focus goes nowhere.
    ui.input(Input::PointerDown { x: 190.0, y: 90.0 });
    ui.input(Input::PointerUp { x: 190.0, y: 90.0 });
    ui.frame(200.0, 100.0, DT);
    assert_eq!(take(&log), ["b false", "group false"]);
}

#[test]
fn the_focused_element_leaving_the_tree_is_a_change_for_what_held_it() {
    let log: Log = Rc::default();
    let mut ui = ui(&log);
    tab(&mut ui, false);
    tab(&mut ui, false);
    take(&log);
    ui.provide(Shown { hide_b: true });
    ui.frame(200.0, 100.0, DT);
    ui.frame(200.0, 100.0, DT);
    assert_eq!(take(&log), ["group false"], "b is gone; its group lost focus");
}

/// A pane that takes focus itself and holds an editor that comes and goes.
fn pane(log: &Log, pane_focusable: bool) -> Ui {
    let log = log.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let shown = cx.read::<Shown>();
        let (pane_log, key_log, outer_log) = (log.clone(), log.clone(), log.clone());
        let mut pane = row()
            .key("pane")
            .size(100.0, 40.0)
            .on_focus_change(move |_, focused| pane_log.borrow_mut().push(format!("pane {focused}")))
            .on_key(move |_, press| {
                key_log.borrow_mut().push(format!("pane key {}", press.key.name()));
                Handled::Yes
            });
        if pane_focusable {
            pane = pane.focusable();
        }
        if !shown.hide_b {
            pane = pane.child(row().key("wrap").child(button("b", &log)));
        }
        // A focusable element around the pane, further out.
        el().key("outer")
            .focusable()
            .on_focus_change(move |_, focused| outer_log.borrow_mut().push(format!("outer {focused}")))
            .child(column().child(pane))
    });
    ui.provide(Shown::default());
    ui.frame(200.0, 100.0, DT);
    ui
}

#[test]
fn focus_falls_back_to_the_nearest_focusable_ancestor() {
    let log: Log = Rc::default();
    let mut ui = pane(&log, true);
    let (x, y) = ui.find_label("b").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(200.0, 100.0, DT);
    assert_eq!(take(&log), ["outer true", "pane true", "b true"]);
    ui.provide(Shown { hide_b: true });
    ui.frame(200.0, 100.0, DT);
    ui.frame(200.0, 100.0, DT);
    assert_eq!(take(&log), Vec::<String>::new(), "focus stayed inside the pane and outer: no change for them");
    ui.input(Input::KeyDown { key: Key::Char('x'), modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 100.0, DT);
    assert_eq!(take(&log), ["pane key x"], "the pane has the keyboard");

    // Not focusable itself: the next one out takes it.
    let log: Log = Rc::default();
    let mut ui = pane(&log, false);
    let (x, y) = ui.find_label("b").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(200.0, 100.0, DT);
    take(&log);
    ui.provide(Shown { hide_b: true });
    ui.frame(200.0, 100.0, DT);
    ui.frame(200.0, 100.0, DT);
    assert_eq!(take(&log), ["pane false"], "focus left the pane for outer");
}

/// While another window has the keyboard, focus stays, the field's caret is
/// not drawn and asks for no frames, and only views that ask build again.
#[test]
fn an_inactive_window_keeps_focus_and_shows_no_caret() {
    let builds = Rc::new(RefCell::new((Vec::new(), 0)));
    let seen = builds.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let value = cx.state("value", String::new);
        let (reads, plain) = (seen.clone(), seen.clone());
        let reader = cx.memo("reader", (), move |cx, _| {
            reads.borrow_mut().0.push(cx.window_active());
            el().size(10.0, 10.0)
        });
        let other = cx.memo("other", (), move |_, _| {
            plain.borrow_mut().1 += 1;
            el().size(10.0, 10.0)
        });
        column().child(field(value).label("Name").width(200.0)).child(reader).child(other)
    });
    ui.frame(300.0, 200.0, 0.016);
    let (x, y) = ui.find_label("Name").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.settle(300.0, 200.0, 0.016, 50);
    let quads = |ui: &Ui| ui.scene().quads().count();
    let shown = quads(&ui);
    assert!(ui.wake_in().is_some(), "the caret blinks");
    ui.set_window_active(false);
    ui.settle(300.0, 200.0, 0.016, 50);
    assert_eq!(quads(&ui), shown - 1, "no caret");
    assert_eq!(ui.wake_in(), None, "and nothing to wake for");
    assert!(ui.text_input_rect().is_some(), "it still has focus");
    ui.set_window_active(false);
    assert!(!ui.animating(), "nothing new was said");
    ui.set_window_active(true);
    ui.frame(300.0, 200.0, 0.016);
    assert_eq!(quads(&ui), shown);
    let builds = builds.borrow();
    assert_eq!(builds.0, [true, false, true]);
    assert_eq!(builds.1, 1, "a view that does not ask is reused");
}
