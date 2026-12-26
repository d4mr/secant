//! Who gets the finger: taps, pans, scroll areas and the rest of the
//! gestures, as traces with real timestamps.

mod common_touch;

use common_touch::*;
use secant::gesture::{DOUBLE_TAP, LONG_PRESS, SLOP};
use secant::prelude::*;

/// What handlers were told, in order.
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
}

fn says(name: &'static str) -> impl Fn(&mut Act) + 'static {
    move |act| hear(act, name)
}

fn pan_says(name: &'static str) -> impl Fn(&mut Act, &Pan) + 'static {
    move |act, pan| {
        if pan.phase != GesturePhase::Changed {
            hear(act, format!("{name} {:?}", pan.phase));
        }
    }
}

fn button(_: &mut Cx) -> El {
    stack().fill_width().fill_height().fill(Tok::Surface).child(el().key("go").size(100.0, 44.0).fill(Tok::Raised).pressed(|e| e.fill(Tok::Accent)).label("Go").on_press(says("go")))
}

#[test]
fn a_finger_beside_a_small_control_presses_it() {
    let mut hand = Hand::new(|_| {
        let small = |at: f32, name: &'static str| el().left(at).top(100.0).size(20.0, 20.0).fill(Tok::Raised).label(name).on_press(says(name));
        stack().fill_width().fill_height().fill(Tok::Surface).role(Role::Group).on_press(says("page"))
            .children([small(100.0, "one"), small(140.0, "two")])
            // Something larger right under a third one.
            .child(el().left(0.0).top(300.0).size(400.0, 60.0).fill(Tok::Raised).label("row").on_press(says("row")).child(small(100.0, "three").top(320.0)))
            // And one that lies under a card.
            .child(small(100.0, "four").top(500.0)).child(el().left(90.0).top(490.0).size(40.0, 40.0).fill(Tok::Raised))
    });
    for (x, y, says) in [
        (110.0, 110.0, "one"), (110.0, 131.0, "one"), (89.0, 110.0, "one"),
        // Between the two the nearer one, and too far away none.
        (128.0, 110.0, "one"), (132.0, 110.0, "two"), (110.0, 134.0, "page"),
        (110.0, 350.0, "row"), (110.0, 510.0, "page"),
    ] {
        hand.tap(x, y);
        assert_eq!(hand.heard(), [says], "at {x}, {y}");
    }
}

#[test]
fn a_tap_presses_and_a_cancelled_touch_does_not() {
    let mut hand = Hand::new(button);
    hand.tap(20.0, 20.0);
    assert_eq!(hand.heard(), ["go"]);
    hand.down(1, 20.0, 20.0);
    hand.wait(0.03);
    hand.cancel(1);
    assert!(hand.heard().is_empty());
    // Off it and back on, as a button does; and off it for good.
    hand.down(1, 20.0, 20.0);
    hand.by(1, 0.0, 200.0, 0.2);
    hand.by(1, 0.0, -200.0, 0.2);
    hand.up(1);
    assert_eq!(hand.heard(), ["go"]);
    hand.down(1, 20.0, 20.0);
    hand.by(1, 0.0, 200.0, 0.2);
    hand.up(1);
    assert!(hand.heard().is_empty());
}

fn rows(_: &mut Cx) -> El {
    column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children((0..60).map(|i| {
        el().fill_width().height(50.0).key(i).fill(Tok::Raised).pressed(|e| e.fill(Tok::Accent)).on_press(move |act| hear(act, format!("row {i}")))
    }))
}

/// The color an element is painted in.
fn fill(hand: &Hand, key: &str) -> String {
    let tree = hand.ui.tree_json();
    let nodes = tree["nodes"].as_array().unwrap();
    let node = nodes.iter().find(|n| n["path"].as_str().unwrap().ends_with(&format!("/{key}"))).unwrap();
    node["fill"].to_string()
}

#[test]
fn a_flick_over_rows_presses_none_and_a_tap_shows_its_press() {
    let mut hand = Hand::new(rows);
    hand.flick(1, (200.0, 500.0), (0.0, -200.0), 0.15);
    assert!(hand.heard().is_empty());
    hand.wait(3.0);
    // Out and back is no tap either: the finger was scrolling.
    hand.down(1, 200.0, 500.0);
    hand.by(1, 0.0, -100.0, 0.2);
    hand.by(1, 0.0, 100.0, 0.2);
    hand.up(1);
    assert!(hand.heard().is_empty());
    hand.wait(3.0);
    // Nor is stopping a list on its way, or holding it there.
    hand.flick(1, (200.0, 700.0), (0.0, -300.0), 0.15);
    hand.wait(0.1);
    hand.tap(200.0, 400.0);
    assert!(hand.heard().is_empty());
    hand.wait(3.0);
    hand.tap(200.0, 400.0);
    assert_eq!(hand.heard().len(), 1, "but the next one, on a list at rest");
    // A finger that trembles taps.
    hand.down(1, 200.0, 500.0);
    hand.along(&[1], 0.12, |_, t| ((t * 90.0).sin() as f32 * 3.0, (t * 70.0).cos() as f32 * 3.0));
    hand.up(1);
    assert_eq!(hand.heard().len(), 1);
}

#[test]
fn a_press_in_a_list_shows_only_when_the_finger_stays() {
    let mut hand = Hand::new(rows);
    let idle = fill(&hand, "2");
    hand.down(1, 200.0, 125.0);
    hand.wait(0.04);
    assert_eq!(fill(&hand, "2"), idle, "it may be a flick yet");
    hand.wait(0.05);
    let pressed = fill(&hand, "2");
    assert_ne!(pressed, idle);
    assert_eq!(fill(&hand, "3"), idle);
    hand.by(1, 0.0, -30.0, 0.05);
    hand.frame();
    assert_eq!(fill(&hand, "2"), idle, "it scrolls now");
    hand.up(1);
    hand.ui.scroll_to_top();
    hand.wait(3.0);
    // A quick tap shows for a moment after the finger is gone.
    hand.down(1, 200.0, 125.0);
    hand.wait(0.02);
    hand.up(1);
    hand.frame();
    assert_eq!(fill(&hand, "2"), pressed);
    hand.wait(0.2);
    assert_eq!(fill(&hand, "2"), idle);
    // Outside a list it shows with the first frame.
    let mut hand = Hand::new(button);
    let idle = fill(&hand, "go");
    hand.down(1, 20.0, 20.0);
    hand.frame();
    assert_ne!(fill(&hand, "go"), idle);
}

/// A field takes the focus when the finger lifts, never from a scroll that
/// starts on it.
fn form(cx: &mut Cx) -> El {
    let name = cx.state("name", String::new);
    column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children([
        field(name).key("name").fill_width().height(60.0),
        el().fill_width().height(3000.0),
    ])
}

#[test]
fn a_scroll_that_starts_on_a_field_does_not_focus_it() {
    let mut hand = Hand::new(form);
    let focused = |hand: &Hand| hand.ui.tree_json()["focused"].clone();
    hand.flick(1, (200.0, 30.0), (0.0, 80.0), 0.2);
    hand.wait(2.0);
    assert!(focused(&hand).is_null(), "{}", focused(&hand));
    hand.down(1, 200.0, 30.0);
    hand.wait(0.1);
    assert!(focused(&hand).is_null(), "not before it lifts");
    hand.up(1);
    hand.frame();
    assert!(!focused(&hand).is_null());
}

/// A card that is swiped sideways, in a list, with a button on it.
fn cards(cx: &mut Cx) -> El {
    let x = keep("x", cx.live("x", 0.0));
    column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children([
        el().key("card").fill_width().height(200.0).bind(Prop::X, x).gesture(Gesture::drag(x, PanAxis::Horizontal).snap([-200.0, 0.0, 200.0])).child(
            el().size(200.0, 100.0).label("open").on_press(says("open")),
        ),
        el().fill_width().height(3000.0),
    ])
}

#[test]
fn the_axis_a_finger_shows_first_decides_between_a_row_and_its_list() {
    let mut hand = Hand::new(cards);
    // Sideways, but not quite: the card.
    hand.down(1, 100.0, 50.0);
    hand.by(1, 100.0, 30.0, 0.2);
    assert_eq!((hand.live("x") > 80.0, hand.offset("list")), (true, 0.0));
    // Once it has the finger, up and down do nothing.
    hand.by(1, 0.0, -200.0, 0.2);
    assert_eq!(hand.offset("list"), 0.0);
    hand.up(1);
    hand.wait(1.0);
    assert_eq!(hand.live("x"), 0.0, "let go still, less than half way");
    // Up, but not quite: the list, and the card stays.
    hand.down(1, 100.0, 150.0);
    hand.by(1, 30.0, -100.0, 0.2);
    assert_eq!(hand.live("x"), 0.0);
    assert!(hand.offset("list") > 80.0);
    hand.up(1);
    hand.wait(3.0);
    hand.ui.scroll_to_top();
    hand.wait(2.0);
    assert!(hand.heard().is_empty());
    // The button on the card, beside all of this, is never lost.
    for tremble in [0.0, 4.0, -5.0] {
        hand.down(1, 100.0, 50.0);
        hand.by(1, tremble, -tremble, 0.08);
        hand.up(1);
        assert_eq!(hand.heard(), ["open"], "{tremble}");
        hand.wait(0.5);
    }
}

/// The first direction does not lock a finger out: one that starts across
/// an axis nobody wants, and then turns, still pans.
#[test]
fn a_finger_that_turns_is_not_locked_out() {
    fn view(cx: &mut Cx) -> El {
        let x = keep("x", cx.live("x", 0.0));
        stack().fill_width().fill_height().fill(Tok::Surface).bind(Prop::X, x).gesture(Gesture::drag(x, PanAxis::Horizontal))
    }
    let mut hand = Hand::new(view);
    hand.down(1, 100.0, 300.0);
    hand.by(1, 0.0, 150.0, 0.3);
    assert_eq!(hand.live("x"), 0.0);
    hand.by(1, 100.0, 0.0, 0.3);
    assert!(hand.live("x") > 100.0 - 2.0 * SLOP - 5.0, "{}", hand.live("x"));
}

#[test]
fn the_inner_of_two_wins_unless_the_outer_has_priority() {
    fn nest(outer: i32) -> impl Fn(&mut Cx) -> El {
        move |_| {
            stack()
                .fill_width()
                .fill_height()
                .fill(Tok::Surface)
                .gesture(Gesture::pan(PanAxis::Horizontal, pan_says("outer")).priority(outer))
                .child(el().size(300.0, 300.0).gesture(Gesture::pan(PanAxis::Horizontal, pan_says("inner"))))
        }
    }
    for (priority, who) in [(0, "inner"), (1, "outer"), (-1, "inner")] {
        let mut hand = Hand::new(nest(priority));
        hand.flick(1, (100.0, 100.0), (60.0, 0.0), 0.1);
        assert_eq!(hand.heard(), [format!("{who} Began"), format!("{who} Ended")], "{priority}");
        hand.down(1, 100.0, 100.0);
        hand.by(1, 60.0, 0.0, 0.1);
        hand.cancel(1);
        assert_eq!(hand.heard(), [format!("{who} Began"), format!("{who} Cancelled")]);
    }
}

/// `when` leaves the finger to whoever is next.
#[test]
fn a_pan_that_is_not_allowed_leaves_the_finger_to_the_next() {
    fn view(_: &mut Cx) -> El {
        stack().fill_width().fill_height().fill(Tok::Surface).gesture(Gesture::pan(PanAxis::Horizontal, pan_says("outer"))).child(
            el().size(300.0, 300.0).gesture(Gesture::pan(PanAxis::Horizontal, pan_says("right only")).when(|_, pan| pan.translation.0 > 0.0)),
        )
    }
    let mut hand = Hand::new(view);
    hand.flick(1, (100.0, 100.0), (60.0, 0.0), 0.1);
    assert_eq!(hand.heard(), ["right only Began", "right only Ended"]);
    hand.flick(1, (200.0, 100.0), (-60.0, 0.0), 0.1);
    assert_eq!(hand.heard(), ["outer Began", "outer Ended"]);
}

/// Going back from the screen's edge wins over a pager under it, and a
/// touch at the edge that does not come in is as any other.
#[test]
fn an_edge_pan_wins_over_what_is_under_it_and_leaves_the_rest_alone() {
    fn view(cx: &mut Cx) -> El {
        let back = keep("back", cx.live("back", 0.0));
        stack().fill_width().fill_height().fill(Tok::Surface).gesture(Gesture::edge_drag(ScreenEdge::Left, back).range(0.0, W).snap([0.0, W])).child(
            row().label("pager").fill_width().fill_height().scroll().scroll_snap(Snap::Page).children((0..3).map(|i| {
                el().size(W, H).key(i).on_press(move |act| hear(act, format!("page {i}")))
            })),
        )
    }
    let mut hand = Hand::new(view);
    hand.flick(1, (300.0, 100.0), (-200.0, 0.0), 0.1);
    hand.wait(1.0);
    assert_eq!(hand.offset("pager"), W);
    // Both could move now.
    hand.down(1, 5.0, 300.0);
    hand.by(1, 150.0, 0.0, 0.2);
    hand.frame();
    assert!(hand.live("back") > 130.0, "{}", hand.live("back"));
    assert_eq!(hand.offset("pager"), W);
    hand.up(1);
    hand.wait(1.0);
    assert_eq!(hand.live("back"), W, "thrown over");
    hand.ui.update::<Heard>(|_| {});
    kept("back").set(&mut hand.ui, 0.0);
    // Further in, the pager.
    hand.down(1, 40.0, 300.0);
    hand.by(1, 150.0, 0.0, 0.2);
    assert_eq!(hand.live("back"), 0.0);
    assert!(hand.offset("pager") < W - 100.0);
    hand.cancel(1);
    hand.wait(1.0);
    hand.heard();
    // A tap at the edge is a tap.
    hand.tap(5.0, 300.0);
    assert_eq!(hand.heard().len(), 1);
}

#[test]
fn a_long_press_begins_while_the_finger_rests_and_then_follows_it() {
    fn view(_: &mut Cx) -> El {
        column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children([
            el().fill_width().height(100.0).on_press(says("tap")).gesture(Gesture::long_press(|act, pan| {
                hear(act, format!("{:?} {:.0}", pan.phase, pan.translation.1));
            })),
            el().height(3000.0),
        ])
    }
    let mut hand = Hand::new(view);
    hand.down(1, 100.0, 50.0);
    hand.wait(LONG_PRESS - 0.03);
    assert!(hand.heard().is_empty());
    hand.wait(0.04);
    assert_eq!(hand.heard(), ["Began 0"], "without waiting for it to lift");
    // From here on it is this one's finger, not the list's.
    hand.by(1, 0.0, 40.0, 1.0 / 120.0);
    assert_eq!(hand.heard(), ["Changed 40"]);
    assert_eq!(hand.offset("list"), 0.0);
    hand.up(1);
    assert_eq!(hand.heard(), ["Ended 40"], "and no tap");
    // One that moves off before is a scroll, one that lifts a tap.
    hand.down(1, 100.0, 50.0);
    hand.wait(0.3);
    hand.by(1, 0.0, -30.0, 0.1);
    hand.wait(1.0);
    hand.up(1);
    assert!(hand.heard().is_empty());
    hand.ui.scroll_to_top();
    hand.wait(1.0);
    hand.down(1, 100.0, 50.0);
    hand.wait(0.3);
    hand.up(1);
    assert_eq!(hand.heard(), ["tap"]);
    // The host sleeps until it is due, not longer.
    hand.down(1, 100.0, 50.0);
    hand.wait(0.2);
    let wakes = hand.ui.wake_in().expect("something is due");
    assert!((0.25..=0.32).contains(&wakes), "{wakes}");
}

#[test]
fn two_taps_are_a_double_tap_and_one_is_a_tap_a_little_later() {
    fn view(_: &mut Cx) -> El {
        stack().fill_width().fill_height().fill(Tok::Surface).on_press(says("tap")).gesture(Gesture::double_tap(|act, at| hear(act, format!("double at {}", at.x))))
    }
    let mut hand = Hand::new(view);
    hand.tap(50.0, 50.0);
    hand.wait(0.1);
    hand.tap(52.0, 50.0);
    assert_eq!(hand.heard(), ["double at 52"]);
    hand.wait(1.0);
    assert!(hand.heard().is_empty());
    hand.tap(50.0, 50.0);
    assert!(hand.heard().is_empty(), "it waits for another");
    hand.wait(DOUBLE_TAP);
    assert_eq!(hand.heard(), ["tap"]);
    // Two slow ones are two.
    for _ in 0..2 {
        hand.tap(50.0, 50.0);
        hand.wait(0.5);
    }
    assert_eq!(hand.heard(), ["tap", "tap"]);
}

/// A photo: two fingers move, scale and let go together.
#[test]
fn a_pinch_and_a_pan_run_together() {
    fn view(cx: &mut Cx) -> El {
        let (x, scale) = (keep("x", cx.live("x", 0.0)), keep("scale", cx.live("scale", 1.0)));
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .gesture(Gesture::pan(PanAxis::Both, move |act, pan| x.set(act, pan.translation.0)).together())
            .gesture(Gesture::pinch(move |act, pinch| match pinch.phase {
                GesturePhase::Ended => scale.spring_to(act, 1.0, pinch.velocity),
                _ => scale.set(act, pinch.scale),
            }).together())
    }
    let mut hand = Hand::new(view);
    hand.down(1, 100.0, 300.0);
    hand.down(2, 200.0, 300.0);
    // Apart to twice the distance, the middle moving 50 right.
    hand.along(&[1, 2], 0.2, |id, t| ((if id == 2 { 500.0 * t } else { 0.0 }) as f32, 0.0));
    let scale = hand.live("scale");
    assert!((1.85..=2.0).contains(&scale), "{scale}");
    close(hand.live("x"), 50.0 - SLOP, 0.5, "the middle moved, less the slop");
    // One finger lifts: the pan goes on without a jump.
    let x = hand.live("x");
    hand.up(1);
    hand.by(2, 20.0, 0.0, 0.1);
    close(hand.live("x"), x + 20.0, 0.01, "with the other");
    hand.up(2);
    hand.wait(2.0);
    close(hand.live("scale"), 1.0, 1e-3, "back");
}

/// Two places far apart are two gestures at the same time.
#[test]
fn two_fingers_in_two_places_do_two_things() {
    fn view(cx: &mut Cx) -> El {
        let live = [keep("a", cx.live("a", 0.0)), keep("b", cx.live("b", 0.0))];
        row().fill_width().fill_height().fill(Tok::Surface).children(live.map(|v| {
            el().size(200.0, H).gesture(Gesture::drag(v, PanAxis::Vertical))
        }))
    }
    let mut hand = Hand::new(view);
    hand.down(1, 100.0, 300.0);
    hand.down(2, 300.0, 300.0);
    hand.along(&[1, 2], 0.2, |id, t| (0.0, (if id == 1 { 500.0 * t } else { -300.0 * t }) as f32));
    close(hand.live("a"), 94.0, 0.01, "one");
    close(hand.live("b"), -54.0, 0.01, "the other");
}

/// A row held for a moment is lifted and carried to its new place.
#[test]
fn a_long_press_picks_up_a_row_to_sort_it() {
    fn view(cx: &mut Cx) -> El {
        let order = cx.state("order", || (0..8).collect::<Vec<u32>>());
        let items = order.get(cx);
        column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children([
            column().key("items").fill_width().sortable("rows").children(items.iter().map(|i| {
                let i = *i;
                el().fill_width().height(50.0).key(i).on_press(move |act| hear(act, format!("row {i}")))
            })).on_reorder(move |act, from, to| {
                order.update(act, |items| {
                    let item = items.remove(from);
                    items.insert(to, item);
                });
                hear(act, format!("{from} to {to}"));
            }),
            el().fill_width().height(2000.0),
        ])
    }
    let mut hand = Hand::new(view);
    // At once: the list scrolls.
    hand.down(1, 100.0, 125.0);
    hand.by(1, 0.0, -60.0, 0.2);
    hand.wait(0.2);
    hand.up(1);
    assert!(hand.offset("list") > 40.0);
    hand.ui.scroll_to_top();
    hand.wait(2.0);
    assert!(hand.heard().is_empty());
    // After a rest: the row goes with the finger, point for point.
    hand.down(1, 100.0, 125.0);
    hand.wait(LONG_PRESS + 0.05);
    let row = hand.ui.rect_of_key("2").unwrap()[1];
    hand.by(1, 0.0, 110.0, 0.3);
    hand.wait(0.3);
    close(hand.ui.rect_of_key("2").unwrap()[1], row + 110.0, 0.6, "under the finger");
    assert_eq!(hand.offset("list"), 0.0);
    hand.up(1);
    hand.wait(1.0);
    let sorted = hand.heard();
    // As the mouse does it, without the wait.
    let mut mouse = Hand::new(view);
    mouse.ui.input(Input::PointerDown { x: 100.0, y: 125.0 });
    for i in 1..=40 {
        mouse.ui.input(Input::PointerMove { x: 100.0, y: 125.0 + 2.75 * i as f32 });
        mouse.frame();
    }
    mouse.wait(0.3);
    mouse.ui.input(Input::PointerUp { x: 100.0, y: 235.0 });
    mouse.wait(1.0);
    assert_eq!(mouse.heard(), sorted);
    assert_eq!(sorted, ["2 to 4"]);
    // And a tap is still a tap.
    hand.tap(100.0, 25.0);
    assert_eq!(hand.heard(), ["row 0"]);
}

/// Rows that open: one at a time, and a touch elsewhere closes it.
#[test]
fn only_one_row_of_a_group_is_open() {
    fn view(cx: &mut Cx) -> El {
        let lives: Vec<Live> = (0..4).map(|i| keep(format!("row{i}"), cx.live(&format!("row{i}"), 0.0))).collect();
        column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children(
            lives
                .into_iter()
                .enumerate()
                .map(|(i, x)| {
                    el().fill_width().height(60.0).key(i).bind(Prop::X, x).gesture(
                        Gesture::drag(x, PanAxis::Horizontal)
                            .snap([0.0, -160.0])
                            .snap_dragged(-W)
                            .group("rows")
                            .on_snap(move |act, to| hear(act, format!("{i} snaps {to}")))
                            .on_rest(move |act, to| hear(act, format!("{i} rests {to}"))),
                    )
                })
                .chain([el().fill_width().height(3000.0)]),
        )
    }
    let mut hand = Hand::new(view);
    hand.flick(1, (300.0, 30.0), (-60.0, 0.0), 0.06);
    hand.wait(1.0);
    assert_eq!(hand.live("row0"), -160.0, "a flick opens it and does not delete it");
    assert_eq!(hand.heard(), ["0 snaps -160", "0 rests -160"]);
    hand.flick(1, (300.0, 90.0), (-60.0, 0.0), 0.06);
    hand.wait(1.0);
    assert_eq!((hand.live("row0"), hand.live("row1")), (0.0, -160.0), "the other closes the first");
    hand.down(1, 200.0, 500.0);
    hand.wait(0.8);
    hand.up(1);
    assert_eq!(hand.live("row1"), 0.0, "a touch elsewhere closes it");
    // Swiped quickly a little past the buttons: they stay open.
    hand.heard();
    hand.flick(1, (380.0, 30.0), (-190.0, 0.0), 0.2);
    hand.wait(1.0);
    assert_eq!(hand.heard(), ["0 snaps -160", "0 rests -160"], "past the buttons is not all the way");
    hand.down(1, 200.0, 500.0);
    hand.wait(0.8);
    hand.up(1);
    // Dragged all the way it goes all the way.
    hand.heard();
    hand.down(1, 380.0, 30.0);
    hand.by(1, -350.0, 0.0, 0.5);
    hand.wait(0.2);
    hand.up(1);
    hand.wait(1.0);
    assert_eq!(hand.live("row0"), -W);
    assert_eq!(hand.heard(), ["0 snaps -400", "0 rests -400"]);
}

/// A slider in a list: sideways is the slider's, up and down the list's.
#[test]
fn a_control_that_follows_the_pointer_gets_the_finger_too() {
    fn view(_: &mut Cx) -> El {
        column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children([
            el().fill_width().height(60.0).capture().on_pointer_move(|act, at| hear(act, format!("{:.0}", at.local.0))),
            el().fill_width().height(3000.0),
        ])
    }
    let mut hand = Hand::new(view);
    hand.down(1, 100.0, 30.0);
    hand.by(1, 50.0, 0.0, 0.1);
    assert_eq!(hand.heard().last().map(String::as_str), Some("150"));
    hand.up(1);
    hand.heard();
    hand.down(1, 100.0, 30.0);
    hand.by(1, 0.0, -50.0, 0.1);
    hand.frame();
    assert!(hand.heard().is_empty());
    assert!(hand.offset("list") > 40.0);
}
