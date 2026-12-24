//! Function, Insert and keypad keys, key-up events, and the unmodified
//! character.

use std::cell::RefCell;
use std::rc::Rc;

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

type Log = Rc<RefCell<Vec<String>>>;

/// A focused box that logs presses and releases; its parent logs releases
/// too, and takes them when `parent_takes_ups` is set.
fn focused_ui(log: &Log, parent_takes_ups: bool) -> Ui {
    let shared = log.clone();
    let mut ui = Ui::new(theme(), move |_| {
        let (down, up, outer) = (shared.clone(), shared.clone(), shared.clone());
        column()
            .on_key_up(move |_, press| {
                outer.borrow_mut().push(format!("outer up {}", press.key.name()));
                if parent_takes_ups { Handled::Yes } else { Handled::No }
            })
            .child(
                el().size(40.0, 40.0)
                    .focusable()
                    .label("box")
                    .on_key(move |_, press| {
                        down.borrow_mut().push(format!("down {} {:?} {}", press.key.name(), press.unmodified, press.repeat));
                        if matches!(press.key, Key::F(_)) { Handled::Yes } else { Handled::No }
                    })
                    .on_key_up(move |_, press| {
                        up.borrow_mut().push(format!("up {} {}", press.key.name(), press.repeat));
                        Handled::No
                    }),
            )
    });
    ui.frame(200.0, 100.0, DT);
    let (x, y) = ui.find_label("box").unwrap();
    ui.input(Input::PointerDown { x: x + 2.0, y: y + 2.0 });
    ui.input(Input::PointerUp { x: x + 2.0, y: y + 2.0 });
    ui.frame(200.0, 100.0, DT);
    log.borrow_mut().clear();
    ui
}

#[test]
fn key_ups_bubble_from_the_focus_until_handled() {
    let log: Log = Rc::default();
    let mut ui = focused_ui(&log, false);
    // F5 down is handled, so its release is the UI's whatever the handlers say.
    assert!(ui.input(Input::KeyDown { key: Key::F(5), modifiers: Modifiers::NONE, repeat: true }).yes());
    assert!(ui.input(Input::KeyUp { key: Key::F(5), modifiers: Modifiers::NONE }).yes());
    // `x` is not handled going down or up.
    assert!(!ui.input(Input::KeyDown { key: Key::Char('x'), modifiers: Modifiers::NONE, repeat: false }).yes());
    assert!(!ui.input(Input::KeyUp { key: Key::Char('x'), modifiers: Modifiers::NONE }).yes());
    assert_eq!(
        *log.borrow(),
        ["down f5 None true", "up f5 false", "outer up f5", "down x None false", "up x false", "outer up x"]
    );

    // A handler that takes the release makes it the UI's.
    let log: Log = Rc::default();
    let mut ui = focused_ui(&log, true);
    assert!(ui.input(Input::KeyUp { key: Key::Insert, modifiers: Modifiers::NONE }).yes());
    assert_eq!(*log.borrow(), ["up insert false", "outer up insert"]);
}

#[test]
fn a_full_key_press_carries_its_unmodified_character() {
    let log: Log = Rc::default();
    let mut ui = focused_ui(&log, false);
    let press = KeyPress { unmodified: Some('x'), ..KeyPress::new(Key::Char('X'), Modifiers::ALT | Modifiers::SHIFT) };
    ui.input(Input::Key(press));
    ui.input(Input::KeyDown { key: Key::Keypad('7'), modifiers: Modifiers::NONE, repeat: false });
    assert_eq!(*log.borrow(), ["down x Some('x') false", "down kp7 None false"]);
}

#[test]
fn new_keys_have_chord_names() {
    let keys = [Key::F(1), Key::F(12), Key::F(35), Key::Insert, Key::Keypad('0'), Key::Keypad('9'), Key::Keypad('.'), Key::Keypad('+'), Key::Keypad('-'), Key::Keypad('*'), Key::Keypad('/'), Key::Keypad('=')];
    for key in keys {
        for (prefix, modifiers) in [("", Modifiers::NONE), ("cmd-shift-", Modifiers::CMD | Modifiers::SHIFT)] {
            let chord = format!("{prefix}{}", key.name());
            let fired = Rc::new(RefCell::new(0));
            let f = fired.clone();
            let spec = chord.clone();
            let mut ui = Ui::new(theme(), move |_| {
                let f = f.clone();
                el().shortcut(&spec, move |_| *f.borrow_mut() += 1)
            });
            ui.frame(100.0, 100.0, DT);
            assert!(ui.diagnostics().is_empty(), "{chord}: {:?}", ui.diagnostics());
            ui.input(Input::KeyDown { key, modifiers, repeat: false });
            ui.frame(100.0, 100.0, DT);
            assert_eq!(*fired.borrow(), 1, "`{chord}` fires for {key:?}");
            // A digit chord is not its keypad key, nor the reverse.
            if let Key::Keypad(c) = key {
                ui.input(Input::KeyDown { key: Key::Char(c), modifiers, repeat: false });
                ui.frame(100.0, 100.0, DT);
                assert_eq!(*fired.borrow(), 1, "`{chord}` does not fire for {c:?}");
            }
        }
    }
    for bad in ["f0", "f36", "kpx"] {
        let spec = bad.to_string();
        let mut ui = Ui::new(theme(), move |_| el().shortcut(&spec, |_| {}));
        ui.frame(100.0, 100.0, DT);
        assert!(!ui.diagnostics().is_empty(), "`{bad}` is refused");
    }
}
