//! `act.after(key, seconds, handler)`: a handler runs once, on its own,
//! when the time is up, with nothing else happening. A newer one under the
//! same key takes the older one's place, so "release after 90 ms of
//! silence" is one call per scroll. The host is told when to wake for it.

use secant::prelude::*;

#[derive(Clone, Default)]
struct Log(Vec<&'static str>);

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

/// A button that, pressed, schedules `what` under `key` after `seconds`.
fn ui_with(buttons: Vec<(&'static str, &'static str, f64)>) -> Ui {
    let mut ui = Ui::new(theme(), move |_| {
        let mut row = column();
        for &(key, what, seconds) in &buttons {
            row = row.child(
                el().size(40.0, 20.0)
                    .label(what)
                    .on_press(move |act| act.after(key, seconds, move |act| act.update::<Log>(|l| l.0.push(what)))),
            );
        }
        row
    });
    ui.provide(Log::default());
    ui.frame(200.0, 200.0, 0.0);
    ui
}

fn press(ui: &mut Ui, index: usize) {
    let y = 10.0 + 20.0 * index as f32;
    ui.input(Input::PointerDown { x: 10.0, y });
    ui.input(Input::PointerUp { x: 10.0, y });
}

fn log(ui: &mut Ui) -> Vec<&'static str> {
    ui.read::<Log>().0.clone()
}

#[test]
fn a_timer_runs_once_when_its_time_is_up() {
    let mut ui = ui_with(vec![("k", "fired", 0.1)]);
    press(&mut ui, 0);
    ui.frame(200.0, 200.0, 0.0);
    assert_eq!(ui.wake_in(), Some(0.1), "the host is told to wake when it is due");
    ui.frame(200.0, 200.0, 0.06);
    assert!(log(&mut ui).is_empty(), "not before its time");
    ui.frame(200.0, 200.0, 0.05);
    assert_eq!(log(&mut ui), ["fired"]);
    for _ in 0..5 {
        ui.frame(200.0, 200.0, 0.1);
    }
    assert_eq!(log(&mut ui), ["fired"], "once");
    assert!(!ui.animating());
    assert_eq!(ui.wake_in(), None, "nothing left to wake for");
}

#[test]
fn a_newer_timer_under_the_same_key_takes_the_older_ones_place() {
    let mut ui = ui_with(vec![("k", "first", 0.1), ("k", "second", 0.1), ("other", "third", 0.12)]);
    press(&mut ui, 0);
    ui.frame(200.0, 200.0, 0.0);
    ui.frame(200.0, 200.0, 0.06);
    press(&mut ui, 1);
    press(&mut ui, 2);
    ui.frame(200.0, 200.0, 0.0);
    ui.frame(200.0, 200.0, 0.06);
    assert!(log(&mut ui).is_empty(), "the first was replaced before it was due");
    ui.frame(200.0, 200.0, 0.05);
    assert_eq!(log(&mut ui), ["second"]);
    ui.frame(200.0, 200.0, 0.02);
    assert_eq!(log(&mut ui), ["second", "third"], "another key is its own timer");
}

#[test]
fn a_timer_can_set_the_next_one() {
    #[derive(Clone, Default)]
    struct Ticks(u32);
    fn tick(act: &mut Act) {
        act.update::<Ticks>(|t| t.0 += 1);
        if act.read::<Ticks>().0 < 3 {
            act.after("tick", 0.05, tick);
        }
    }
    let mut ui = Ui::new(theme(), |_| el().size(40.0, 20.0).on_press(|act| act.after("tick", 0.05, tick)));
    ui.provide(Ticks::default());
    ui.frame(200.0, 200.0, 0.0);
    press(&mut ui, 0);
    ui.frame(200.0, 200.0, 0.0);
    for _ in 0..10 {
        ui.frame(200.0, 200.0, 0.05);
    }
    assert_eq!(ui.read::<Ticks>().0, 3);
}

#[test]
fn a_newer_shorter_timer_still_takes_the_older_ones_place() {
    let mut ui = ui_with(vec![("k", "long", 0.3), ("k", "short", 0.05)]);
    press(&mut ui, 0);
    press(&mut ui, 1);
    for _ in 0..8 {
        ui.frame(200.0, 200.0, 0.06);
    }
    assert_eq!(log(&mut ui), ["short"], "the long one was replaced, not left to run later");
}

#[test]
fn timers_due_in_one_frame_all_run_earliest_first() {
    let mut ui = ui_with(vec![("a", "later", 0.08), ("b", "sooner", 0.02), ("c", "middle", 0.05)]);
    press(&mut ui, 0);
    press(&mut ui, 1);
    press(&mut ui, 2);
    ui.frame(200.0, 200.0, 0.0);
    ui.frame(200.0, 200.0, 0.5);
    assert_eq!(log(&mut ui), ["sooner", "middle", "later"]);
}
