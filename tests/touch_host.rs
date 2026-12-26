//! What a host with views and a gesture system of its own asks about a
//! touch: whose it is, who shares it, what a tap on the status bar does, and
//! where exactly its views go.

mod common_touch;

use common_touch::{Hand, close, keep};
use secant::TouchClaim;
use secant::prelude::*;

/// A page of the host's in a card that swipes away, in an app with an edge
/// swipe, a button over the page and a menu that may be open.
fn browser(cx: &mut Cx) -> El {
    let card = keep("card", cx.live("card", 0.0));
    let back = keep("back", cx.live("back", 0.0));
    let page = el().fill_width().grow().cut().report("page");
    let card = column()
        .size(400.0, 600.0)
        .gesture(Gesture::drag(card, PanAxis::Vertical).range(0.0, 400.0).snap([0.0, 400.0]))
        .child(page)
        .child(el().size(100.0, 40.0).fill(Tok::Raised).on_press(|_| {}));
    stack()
        .fill_width()
        .fill_height()
        .gesture(Gesture::edge_drag(ScreenEdge::Left, back).range(0.0, 400.0).snap([0.0, 400.0]))
        .child(card)
}

#[test]
fn a_page_in_a_card_that_swipes_shares_its_touches() {
    let hand = Hand::new(browser);
    let ui = &hand.ui;
    assert!(ui.takes_touch_at(200.0, 300.0) && ui.shares_touch_at(200.0, 300.0), "the card may want it, and the page");
    assert!(ui.takes_touch_at(50.0, 580.0) && !ui.shares_touch_at(50.0, 580.0), "a button is not the page's");
    assert!(!ui.takes_touch_at(200.0, 700.0) && !ui.shares_touch_at(200.0, 700.0), "nothing of Secant's");
    assert!(ui.starts_edge_gesture_at(5.0, 700.0) && ui.shares_touch_at(5.0, 700.0), "only the edge");
    assert!(!ui.starts_edge_gesture_at(200.0, 300.0));
    assert_eq!(ui.gesture_edges(), [false, false, false, true]);
}

#[test]
fn a_shared_finger_is_undecided_until_it_moves_the_card() {
    let mut hand = Hand::new(browser);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Free);
    hand.down(1, 200.0, 300.0);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Undecided);
    // Across the card: still the page's to scroll.
    hand.by(1, 40.0, 0.0, 0.1);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Undecided);
    hand.cancel(1);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Free, "the page scrolled, and the system took the finger");

    hand.down(2, 200.0, 300.0);
    hand.by(2, 0.0, 40.0, 0.1);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Taken);
    assert!(hand.live("card") > 20.0);
    hand.up(2);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Free);
    // On its way home it is there to be caught, not for the page.
    hand.frame();
    assert!(!hand.ui.shares_touch_at(200.0, 300.0));
    hand.wait(2.0);
    assert!(hand.ui.shares_touch_at(200.0, 300.0));
}

#[test]
fn a_finger_at_the_edge_that_goes_down_the_page_is_let_go() {
    let mut hand = Hand::new(browser);
    hand.down(1, 6.0, 700.0);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Undecided);
    hand.by(1, 2.0, -40.0, 0.1);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Free, "the page may scroll now");
    hand.by(1, 100.0, 0.0, 0.1);
    assert_eq!(hand.live("back"), 0.0, "and it is not a swipe back any more");
    hand.up(1);

    hand.down(2, 6.0, 700.0);
    hand.by(2, 40.0, 5.0, 0.1);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Taken);
}

#[test]
fn a_page_in_a_list_is_shared_while_the_list_rests() {
    let mut hand = Hand::new(|_| {
        column().key("list").fill_width().fill_height().scroll().child(el().size(400.0, 500.0).cut().report("video")).child(el().size(400.0, 2000.0).fill(Tok::Raised))
    });
    assert!(hand.ui.shares_touch_at(200.0, 200.0));
    hand.down(1, 200.0, 200.0);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Undecided);
    hand.by(1, 0.0, -60.0, 0.05);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Taken);
    hand.up(1);
    hand.frame();
    assert!(!hand.ui.shares_touch_at(200.0, 100.0), "a finger on a moving list stops it");
}

#[test]
fn a_long_press_takes_a_resting_finger_between_two_inputs() {
    let mut hand = Hand::new(|_| el().fill_width().fill_height().cut().gesture(Gesture::long_press(|_, _| {})));
    hand.down(1, 200.0, 200.0);
    hand.wait(0.3);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Undecided);
    hand.wait(0.4);
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Taken);
}

#[test]
fn losing_the_window_undoes_what_fingers_were_doing() {
    let mut hand = Hand::new(browser);
    hand.down(1, 200.0, 300.0);
    hand.by(1, 0.0, 150.0, 0.2);
    assert!(hand.live("card") > 100.0);
    hand.ui.cancel_touches();
    assert_eq!(hand.ui.touch_claim(), TouchClaim::Free);
    hand.wait(2.0);
    close(hand.live("card"), 0.0, 0.01, "it went back to where it was");
    hand.ui.cancel_touches();
}

#[test]
fn a_status_bar_tap_is_secants_only_when_something_would_move() {
    let mut hand = Hand::new(|_| {
        stack().fill_width().fill_height().child(column().key("list").fill_width().fill_height().scroll().child(el().size(400.0, 4000.0).fill(Tok::Raised)))
    });
    assert!(!hand.ui.can_scroll_to_top(), "it is there");
    hand.flick(1, (200.0, 600.0), (0.0, -300.0), 0.1);
    hand.wait(3.0);
    assert!(hand.offset("list") > 300.0 && hand.ui.can_scroll_to_top());
    assert!(hand.ui.scroll_to_top());
    hand.wait(3.0);
    close(hand.offset("list"), 0.0, 0.5, "back at the top");
    assert!(!hand.ui.can_scroll_to_top());
}

#[test]
fn a_report_says_the_box_before_its_transform_and_what_cuts_it() {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.5, 265.0), appearance: Appearance::Dark }, |_| {
        stack()
            .fill_width()
            .fill_height()
            .child(el().size(200.0, 100.0).offset(100.0, 50.0).scale(0.5).radii([10.0, 20.0, 0.0, 4.0]).cut().report("small"))
            .child(
                el().size(100.0, 100.0)
                    .offset(20.0, 300.0)
                    .radius(30.0)
                    .clip()
                    .child(stack().size(100.0, 300.0).child(el().size(100.0, 300.0).cut().report("card")).child(el().size(10.0, 10.0).offset(45.0, 45.0).cut().report("dot"))),
            )
    });
    ui.frame(400.0, 800.0, 0.01);
    let report = |name: &str| ui.reports().iter().find(|r| r.name == name).unwrap().clone();
    let small = report("small");
    assert_eq!(small.layout, [100.0, 50.0, 200.0, 100.0]);
    assert_eq!(small.rect, [150.0, 75.0, 100.0, 50.0]);
    assert_eq!(small.transform.bounds(small.layout), small.rect);
    assert_eq!(small.radii, [10.0, 20.0, 0.0, 4.0]);
    assert_eq!(small.clip, None);
    let card = report("card");
    let clip = card.clip.expect("the card around it is shorter, and round");
    assert_eq!(clip.bounds(), [20.0, 300.0, 100.0, 100.0]);
    assert!(clip.contains(70.0, 350.0) && !clip.contains(21.0, 301.0));
    assert_eq!(report("dot").clip, None, "nothing of it is cut");
}
