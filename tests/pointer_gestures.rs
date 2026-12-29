//! The primary mouse button as one finger: pan, drag, long press and
//! double tap through the gesture pipeline, beside the pointer's own paths.

mod common_touch;

use common_touch::*;
use secant::gesture::{DOUBLE_TAP, LONG_PRESS};
use secant::prelude::*;

#[derive(Clone, Default)]
struct Heard(Vec<String>);

fn hear(act: &mut Act, what: impl Into<String>) {
    let what = what.into();
    act.update::<Heard>(|heard| heard.0.push(what));
}

impl Hand {
    fn heard(&mut self) -> Vec<String> {
        self.frame();
        let heard = self.ui.read::<Heard>().0.clone();
        self.ui.update::<Heard>(|heard| heard.0.clear());
        heard
    }

    fn click(&mut self, x: f32, y: f32, clicks: u8) {
        for down in [true, false] {
            self.ui.input(Input::PointerButton { x, y, button: Button::Primary, down, clicks, modifiers: Modifiers::NONE });
        }
        self.frame();
    }

    fn down_at(&mut self, x: f32, y: f32) {
        self.ui.input(Input::PointerButton { x, y, button: Button::Primary, down: true, clicks: 1, modifiers: Modifiers::NONE });
        self.frame();
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.ui.input(Input::PointerMove { x, y });
        self.frame();
    }

    fn up_at(&mut self, x: f32, y: f32) {
        self.ui.input(Input::PointerButton { x, y, button: Button::Primary, down: false, clicks: 1, modifiers: Modifiers::NONE });
        self.frame();
    }
}

fn pan_says(name: &'static str) -> impl Fn(&mut Act, &Pan) + 'static {
    move |act, pan| {
        if pan.phase != GesturePhase::Changed {
            hear(act, format!("{name} {:?}", pan.phase));
        }
    }
}

#[test]
fn a_mouse_drag_pans_and_lets_go_at_the_buttons_speed() {
    fn view(_: &mut Cx) -> El {
        stack().fill_width().fill_height().fill(Tok::Surface).gesture(Gesture::pan(PanAxis::Horizontal, pan_says("pan")))
    }
    let mut hand = Hand::new(view);
    hand.down_at(100.0, 300.0);
    for i in 1..=6 {
        hand.move_to(100.0 + 10.0 * i as f32, 300.0);
    }
    hand.up_at(160.0, 300.0);
    assert_eq!(hand.heard(), ["pan Began", "pan Ended"]);
}

#[test]
fn a_mouse_drag_moves_a_live_value_and_does_not_press_it() {
    fn view(cx: &mut Cx) -> El {
        let x = keep("x", cx.live("x", 0.0));
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .child(
                el().key("card").fill_width().fill_height().bind(Prop::X, x).gesture(Gesture::drag(x, PanAxis::Horizontal).snap([0.0, 200.0])).child(
                    el().size(200.0, 100.0).on_press(|act| hear(act, "open")),
                ),
            )
    }
    let mut hand = Hand::new(view);
    hand.down_at(100.0, 50.0);
    for i in 1..=15 {
        hand.move_to(100.0 + 10.0 * i as f32, 50.0);
    }
    assert!(hand.live("x") > 130.0, "{}", hand.live("x"));
    hand.up_at(250.0, 50.0);
    hand.wait(1.0);
    assert_eq!(hand.live("x"), 200.0, "thrown over");
    assert!(hand.heard().is_empty(), "a drag is not a press");
}

#[test]
fn a_mouse_long_press_begins_while_the_button_rests_and_follows_it() {
    fn view(_: &mut Cx) -> El {
        stack().fill_width().fill_height().fill(Tok::Surface).on_press(|act| hear(act, "tap")).gesture(Gesture::long_press(|act, pan| {
            hear(act, format!("{:?} {:.0}", pan.phase, pan.translation.1));
        }))
    }
    let mut hand = Hand::new(view);
    hand.down_at(100.0, 100.0);
    hand.wait(LONG_PRESS - 0.03);
    assert!(hand.heard().is_empty());
    hand.wait(0.04);
    assert_eq!(hand.heard(), ["Began 0"], "without waiting for it to lift");
    hand.move_to(100.0, 140.0);
    assert_eq!(hand.heard(), ["Changed 40"]);
    hand.up_at(100.0, 140.0);
    assert_eq!(hand.heard(), ["Ended 40"], "and no press");
    // Before the wait another mouse press is still a press at once.
    hand.wait(0.5);
    hand.down_at(100.0, 100.0);
    hand.wait(0.2);
    let wakes = hand.ui.wake_in().expect("something is due");
    assert!((0.25..=0.32).contains(&wakes), "{wakes}");
    hand.up_at(100.0, 100.0);
    assert_eq!(hand.heard(), ["tap"]);
}

#[test]
fn a_mouse_double_click_is_a_double_tap_and_a_press_is_not_delayed() {
    fn view(_: &mut Cx) -> El {
        stack().fill_width().fill_height().fill(Tok::Surface).on_press(|act| hear(act, "tap")).gesture(Gesture::double_tap(|act, at| hear(act, format!("double at {}", at.x))))
    }
    let mut hand = Hand::new(view);
    hand.click(50.0, 50.0, 1);
    assert_eq!(hand.heard(), ["tap"], "the first click still presses at once");
    hand.wait(0.1);
    hand.click(52.0, 50.0, 2);
    assert_eq!(hand.heard(), ["double at 52", "tap"]);
    hand.wait(1.0);
    assert!(hand.heard().is_empty());
    // Two slow clicks are two presses, not a double tap.
    hand.click(50.0, 50.0, 1);
    hand.wait(DOUBLE_TAP + 0.1);
    hand.click(50.0, 50.0, 1);
    let heard = hand.heard();
    assert_eq!(heard.iter().filter(|h| h.as_str() == "tap").count(), 2, "{heard:?}");
    assert!(!heard.iter().any(|h| h.starts_with("double")), "{heard:?}");
}

#[test]
fn a_mouse_drag_source_still_lifts_and_does_not_pan_the_gesture_around_it() {
    fn view(cx: &mut Cx) -> El {
        let dragging = cx.dragging::<u32>();
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .gesture(Gesture::pan(PanAxis::Horizontal, pan_says("pan")))
            .children([
                el().key("source").offset(10.0, 10.0).size(40.0, 40.0).fill(Tok::Raised).draggable(7u32).child(
                    text(if dragging.is_some() { "dragging" } else { "card" }),
                ),
                el().key("target").offset(150.0, 10.0).size(100.0, 100.0).fill(Tok::Sunken).on_drop::<u32>(|act, n, _| {
                    hear(act, format!("drop {n}"));
                }),
            ])
    }
    let mut hand = Hand::new(view);
    hand.down_at(20.0, 20.0);
    for i in 1..=10 {
        hand.move_to(20.0 + 10.0 * i as f32, 20.0);
    }
    assert_eq!(hand.ui.find_label("dragging").is_some(), true, "the drag source is lifted");
    hand.up_at(190.0, 20.0);
    assert_eq!(hand.heard(), ["drop 7"]);
}
