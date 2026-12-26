//! Scrolling with a finger, against the closed form of iOS's physics.

mod common_touch;

use common_touch::*;
use secant::motion::{self, DECELERATE, DECELERATE_FAST, decelerate, project_at, rubber_band};
use secant::gesture::SLOP;
use secant::prelude::*;

/// 100 rows of 50 in a full-screen list.
fn list(_: &mut Cx) -> El {
    column().label("list").fill_width().fill_height().fill(Tok::Surface).scroll().children((0..100).map(|i| el().fill_width().height(50.0).key(i)))
}

/// How far the list is scrolled on screen, stretched or not.
fn shown(ui: &Ui) -> f32 {
    -ui.rect_of_key("0").unwrap()[1]
}

const MAX: f32 = 5000.0 - H;

fn hand() -> Hand {
    Hand::new(list).probe(shown)
}

#[test]
fn the_list_stays_under_the_finger_point_for_point() {
    let mut hand = hand();
    hand.down(1, 200.0, 600.0);
    // Speeds up and slows down on the way.
    hand.along(&[1], 0.5, |_, t| (3.0 * (t * 20.0).sin() as f32, -(900.0 * t * t) as f32));
    let start = hand.ui.scroll_state("list").unwrap().offset;
    // What it took to be sure is not made up for, and all after it is
    // followed: 225 points less the slop of a clear vertical move.
    hand.frame();
    close(hand.last(), 225.0 - SLOP * 0.6, 0.01, "after the slop");
    assert!(start > 200.0);
    let before = hand.last();
    for step in [3.0, -7.5, 11.0, 0.25] {
        hand.by(1, 0.0, step, 1.0 / 120.0);
        hand.frame();
    }
    close(hand.last(), before - 6.75, 0.01, "each move shows in the next frame");
    // Holding still is still.
    hand.wait(0.3);
    close(hand.last(), before - 6.75, 0.01, "a resting finger");
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Finger);
}

/// Where a list thrown at 1000 points a second is, at each frame, with the
/// time since it was let go that the first of them shows.
fn thrown(hz: f64, sample: f64) -> (Vec<f32>, f64, f32) {
    let mut hand = Hand::at_rate(hz, list).probe(shown);
    hand.sample = sample;
    hand.down(1, 200.0, 700.0);
    hand.by(1, 0.0, -300.0, 0.3);
    // The frame before showed the finger where it had been a moment before
    // that frame: going on just as far behind, nothing jumps.
    let last = hand.seen.last().unwrap().0;
    let behind = (last - 100.0) - ((last - 100.0) / sample).floor() * sample;
    let first = (hand.next - hand.now - behind).max(0.0);
    hand.up(1);
    hand.seen.clear();
    hand.wait(4.0);
    (hand.seen.iter().map(|s| s.1).collect(), first, 300.0 - SLOP * 0.6)
}

#[test]
fn a_throw_follows_the_closed_form_at_any_rate() {
    for (hz, sample) in [(120.0, 1.0 / 120.0), (60.0, 1.0 / 60.0), (60.0, 1.0 / 240.0), (120.0, 1.0 / 60.0), (90.0, 1.0 / 120.0)] {
        let (coasting, first, at) = thrown(hz, sample);
        for (i, offset) in coasting.iter().enumerate() {
            let t = first + i as f64 / hz;
            let (dx, v) = decelerate(1000.0, DECELERATE, t);
            if v > 10.0 {
                close(*offset, at + dx as f32, 0.05, &format!("{hz} Hz, samples each {sample:.4}, {t:.4} s after"));
            }
        }
        // And stops where it was thrown to, but for the last 10 points a
        // second, which nobody waits for.
        let (rest, _) = decelerate(10.0, DECELERATE, 100.0);
        let end = *coasting.last().unwrap();
        close(end, at + project_at(1000.0, DECELERATE) - rest as f32, 0.6, "where it stops");
        assert_eq!(end, coasting[coasting.len() - 5], "it stopped");
    }
}

/// The frame in which the finger lets go shows as much movement as the
/// frames before and after it, wherever between two frames that happens.
#[test]
fn letting_go_does_not_jump_for_a_frame() {
    for phase in [0.05, 0.3, 0.5, 0.7, 0.95] {
        for lifts_late in [0.0, 0.004, 0.008] {
            let mut hand = hand();
            hand.next = hand.now + hand.dt * phase;
            hand.down(1, 200.0, 700.0);
            hand.by(1, 0.0, -360.0, 0.3);
            hand.wait(lifts_late);
            let n = hand.seen.len();
            hand.up(1);
            hand.wait(0.1);
            let steps: Vec<f32> = hand.seen.windows(2).map(|w| w[1].1 - w[0].1).collect();
            // 1200 points a second are 10 a frame. A finger that lifts a
            // frame after its last movement has shown one frame of rest.
            for (i, step) in steps.iter().enumerate().skip(n - 6).take(12) {
                let rested = lifts_late > 0.0 && (n - 2..=n).contains(&i);
                assert!(rested && (0.0..=10.3).contains(step) || (8.9..=10.3).contains(step), "phase {phase}, {lifts_late}: frame {i} of {n} moved {step} in {steps:?}");
            }
        }
    }
}

#[test]
fn past_the_end_it_stretches_as_a_scroll_view_does() {
    let mut hand = hand();
    hand.down(1, 200.0, 100.0);
    hand.by(1, 0.0, 306.0, 0.4);
    hand.frame();
    close(hand.last(), -rubber_band(300.0, H), 0.01, "pulled past the top");
    // And back into the list without a step.
    hand.by(1, 0.0, -300.0, 0.4);
    hand.frame();
    close(hand.last(), 0.0, 0.01, "back at the top");
    hand.by(1, 0.0, -50.0, 0.1);
    hand.frame();
    close(hand.last(), 50.0, 0.01, "and on into it");
    // Let go past the end after a rest: a critically damped way back that
    // starts at ten times the way to go, as `tests/scroll_curve.rs` has it.
    hand.by(1, 0.0, 250.0, 0.4);
    hand.wait(0.2);
    let from = hand.last();
    close(from, -rubber_band(200.0, H), 0.01, "pulled again");
    let left = hand.now;
    hand.up(1);
    hand.seen.clear();
    hand.wait(1.5);
    let w = std::f64::consts::TAU / 0.575;
    for (t, offset) in &hand.seen {
        // The first frame shows all of its time but the part before the
        // finger lifted.
        let t = t - left;
        let want = from as f64 * (1.0 + (w - 10.0) * t) * (-w * t).exp();
        if want.abs() > 0.5 {
            close(*offset, want as f32, 0.02, "on the way back");
        }
    }
    assert_eq!(hand.last(), 0.0);
}

/// Thrown into its end it stretches as far as a spring takes it, and the
/// speed does not change where one turns into the other.
#[test]
fn a_throw_into_the_end_takes_its_speed_along() {
    let mut peaks = Vec::new();
    for hz in [60.0, 120.0] {
        let mut hand = Hand::at_rate(hz, list).probe(shown);
        hand.flick(1, (200.0, 500.0), (0.0, -200.0), 0.4);
        hand.wait(3.0);
        let from = hand.last();
        hand.flick(1, (200.0, 100.0), (0.0, 400.0), 0.2);
        let at = from - 394.0;
        hand.seen.clear();
        hand.wait(3.0);
        // How fast it is going when it gets there.
        let mut v = 2000.0f64;
        v += 1000.0 * DECELERATE.ln() * at as f64;
        let w = std::f64::consts::TAU / 0.575;
        let peak = v / (w * std::f64::consts::E);
        let lowest = hand.seen.iter().map(|s| s.1).fold(0.0, f32::min);
        close(-lowest, peak as f32, 1.0, "how far past the end");
        assert_eq!(hand.last(), 0.0);
        let steps: Vec<f32> = hand.seen.windows(2).map(|w| w[1].1 - w[0].1).collect();
        for pair in steps.windows(2) {
            // The hardest the spring ever brakes is where it begins.
            let brakes = 2.0 * w * v / (hz * hz) * 1.02;
            assert!((pair[0] - pair[1]).abs() < brakes as f32, "a step in the speed: {pair:?} of at most {brakes}");
        }
        peaks.push(lowest);
    }
    close(peaks[0], peaks[1], 1.0, "at any rate");
}

#[test]
fn a_finger_catches_a_moving_list_and_a_quick_flick_adds_to_it() {
    let speed = |hand: &Hand| {
        let n = hand.seen.len();
        (hand.seen[n - 1].1 - hand.seen[n - 2].1) / hand.dt as f32
    };
    let mut hand = hand();
    hand.flick(1, (200.0, 700.0), (0.0, -300.0), 0.15);
    hand.wait(0.1);
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Momentum);
    let going = speed(&hand);
    assert!(going > 1500.0, "{going}");
    hand.down(2, 200.0, 700.0);
    hand.frame();
    let held = hand.last();
    hand.wait(0.05);
    assert_eq!(hand.last(), held, "held still");
    // The same flick again, from a list already going.
    hand.by(2, 0.0, -300.0, 0.15);
    hand.up(2);
    hand.wait(0.02);
    let second = speed(&hand);
    assert!(second > 3000.0 && second < 10_000.0, "faster than one flick: {second}");

    // Held for longer, it is just a flick.
    hand.down(3, 200.0, 700.0);
    hand.wait(0.6);
    hand.by(3, 0.0, -300.0, 0.15);
    hand.up(3);
    hand.wait(0.02);
    let alone = speed(&hand);
    assert!((1800.0..=2010.0).contains(&alone), "{alone}");
    // A finger that only stops it, without moving, stops it.
    hand.down(4, 200.0, 700.0);
    hand.wait(0.05);
    let stopped = hand.last();
    hand.up(4);
    hand.wait(0.3);
    assert_eq!(hand.last(), stopped);
}

/// Caught while it is stretched it stays where it is, and stretches on
/// from there.
#[test]
fn a_finger_catches_a_list_past_its_end() {
    let mut hand = hand();
    hand.flick(1, (200.0, 100.0), (0.0, 400.0), 0.4);
    hand.wait(0.05);
    let on = hand.last();
    assert!(on < -60.0, "{on}");
    hand.down(2, 200.0, 300.0);
    hand.wait(0.2);
    let held = hand.last();
    assert!(held <= on * 0.8, "held where it was: {on} to {held}");
    hand.by(2, 0.0, 20.0, 0.1);
    hand.frame();
    let pull = motion::rubber_band_pull(-held, H);
    close(hand.last(), -rubber_band(pull + 20.0, H), 0.01, "and further");
    hand.up(2);
    hand.wait(2.0);
    assert_eq!(hand.last(), 0.0);
}

fn pager(_: &mut Cx) -> El {
    row().label("pager").fill_width().fill_height().fill(Tok::Surface).scroll().scroll_snap(Snap::Page).children((0..5).map(|i| el().size(W, H).key(i)))
}

#[test]
fn pages_turn_one_at_a_time() {
    let mut hand = Hand::new(pager).probe(|ui| ui.scroll_state("pager").unwrap().offset);
    // A hard flick turns one page, not three.
    hand.flick(1, (350.0, 400.0), (-200.0, 0.0), 0.05);
    hand.wait(2.0);
    assert_eq!(hand.last(), W);
    // Nor two, when it is flicked again on its way.
    hand.flick(1, (350.0, 400.0), (-300.0, 0.0), 0.06);
    hand.wait(2.0);
    assert_eq!(hand.last(), 2.0 * W);
    hand.flick(1, (50.0, 400.0), (300.0, 0.0), 0.06);
    hand.wait(2.0);
    assert_eq!(hand.last(), W);
    hand.seen.truncate(200);
    let over = hand.seen.iter().map(|s| s.1).fold(0.0, f32::max);
    assert!(over <= W + 0.01, "it never shows the page after: {over}");
    // A short slow drag goes back; one past the middle goes on.
    hand.down(1, 350.0, 400.0);
    hand.by(1, -120.0, 0.0, 0.5);
    hand.wait(0.2);
    hand.up(1);
    hand.wait(2.0);
    assert_eq!(hand.last(), W);
    hand.down(1, 350.0, 400.0);
    hand.by(1, -230.0, 0.0, 0.5);
    hand.wait(0.2);
    hand.up(1);
    hand.wait(2.0);
    assert_eq!(hand.last(), 2.0 * W);
    // Dragged far on and flicked back: back.
    hand.down(1, 380.0, 400.0);
    hand.by(1, -300.0, 0.0, 0.5);
    hand.by(1, 60.0, 0.0, 0.1);
    hand.up(1);
    hand.wait(2.0);
    assert_eq!(hand.last(), 2.0 * W);
}

fn carousel(_: &mut Cx) -> El {
    let cards = [120.0, 300.0, 200.0, 260.0, 180.0, 300.0, 300.0, 300.0];
    row().label("cards").fill_width().height(200.0).gap(10.0).fill(Tok::Surface).scroll().scroll_fast().scroll_snap(Snap::Children).children(
        cards.into_iter().enumerate().map(|(i, w)| el().size(w, 180.0).key(i)),
    )
}

#[test]
fn a_carousel_stops_with_a_card_at_its_start() {
    let mut hand = Hand::new(carousel).probe(|ui| ui.scroll_state("cards").unwrap().offset);
    let starts = [0.0, 130.0, 440.0, 650.0, 920.0, 1110.0];
    for (by, seconds) in [(-60.0, 0.1), (-200.0, 0.1), (-90.0, 0.4), (150.0, 0.1), (-20.0, 0.05)] {
        hand.flick(1, (300.0, 100.0), (by, 0.0), seconds);
        let v = -by / seconds as f32;
        let left = hand.offset("cards");
        hand.wait(2.0);
        let end = hand.last();
        assert!(starts.contains(&end), "{end} is no card's start");
        let wanted = left + project_at(v, DECELERATE_FAST);
        let nearest = starts.iter().copied().min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs())).unwrap();
        close(end, nearest, 0.01, "the card nearest to where it was thrown");
    }
}

/// A list in a page that scrolls too.
fn nested(_: &mut Cx) -> El {
    column().label("page").fill_width().fill_height().fill(Tok::Surface).scroll().children([
        el().fill_width().height(100.0),
        column().key("inner").fill_width().height(300.0).scroll().children((0..20).map(|i| el().fill_width().height(50.0).key(i))),
        el().fill_width().height(2000.0),
    ])
}

#[test]
fn an_inner_list_hands_its_pull_and_its_speed_to_the_page() {
    let mut hand = Hand::new(nested);
    // To the inner list's end, 700 on, and past it under one finger.
    for id in 1..=2 {
        hand.down(id, 200.0, 390.0);
        hand.by(id, 0.0, -356.0, 0.5);
        hand.wait(0.2);
        hand.up(id);
    }
    close(hand.offset("inner"), 700.0, 0.01, "scrolled to its end");
    close(hand.offset("page"), 0.0, 0.01, "the page has not moved");
    hand.down(3, 200.0, 300.0);
    hand.by(3, 0.0, -56.0, 0.2);
    close(hand.offset("page"), 50.0, 0.01, "the page took the pull over");
    // Back down: the page first gives back nothing it could not: the inner
    // list has the finger again at once.
    hand.by(3, 0.0, 30.0, 0.2);
    close(hand.offset("inner"), 670.0, 0.01, "the inner list goes back");
    close(hand.offset("page"), 50.0, 0.01, "and the page stays");
    hand.wait(0.2);
    hand.up(3);
    // Thrown from well before its end: it runs into it after the finger is
    // gone, and the speed it has there goes on in the page.
    for id in 4..=5 {
        hand.flick(id, (200.0, 60.0), (0.0, 180.0), 0.3);
        hand.wait(3.0);
    }
    let (inner, page) = (hand.offset("inner"), hand.offset("page"));
    assert!(inner < 300.0, "{inner}");
    hand.down(6, 200.0, 280.0);
    hand.by(6, 0.0, -150.0, 0.1);
    hand.up(6);
    close(hand.offset("page"), page, 0.01, "the finger was the inner list's");
    let left = 700.0 - hand.offset("inner");
    hand.wait(4.0);
    close(hand.offset("inner"), 700.0, 0.01, "at its end");
    // Together they went as far as the throw goes.
    let went = left + hand.offset("page") - page;
    close(went, project_at(1500.0, DECELERATE), 12.0, "the whole throw");
}

/// Two fingers on one list move it by their mean and neither makes it jump
/// when it comes or goes.
#[test]
fn more_fingers_do_not_make_it_jump() {
    let mut hand = hand();
    hand.down(1, 200.0, 600.0);
    hand.by(1, 0.0, -106.0, 0.2);
    hand.frame();
    close(hand.last(), 100.0, 0.01, "one finger");
    hand.down(2, 100.0, 300.0);
    hand.frame();
    close(hand.last(), 100.0, 0.01, "a second one lands");
    hand.along(&[1, 2], 0.2, |_, t| (0.0, -(250.0 * t) as f32));
    hand.frame();
    close(hand.last(), 150.0, 0.01, "both");
    hand.up(1);
    hand.frame();
    close(hand.last(), 150.0, 0.01, "one leaves");
    hand.by(2, 0.0, -50.0, 0.1);
    hand.frame();
    close(hand.last(), 200.0, 0.01, "the other goes on");
}

#[test]
fn what_moves_a_list_can_be_told_apart() {
    let mut hand = hand();
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Still);
    hand.down(1, 200.0, 400.0);
    hand.by(1, 0.0, -100.0, 0.1);
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Finger);
    hand.up(1);
    hand.wait(0.05);
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Momentum);
    hand.wait(4.0);
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Still);
    assert!(hand.ui.scroll_to_top());
    hand.wait(0.05);
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Asked);
    hand.wait(2.0);
    assert_eq!((hand.last(), hand.ui.scroll_motion("list")), (0.0, ScrollMotion::Still));
    assert!(!hand.ui.scroll_to_top(), "it is there");
    hand.flick(1, (200.0, 100.0), (0.0, 300.0), 0.5);
    hand.wait(0.05);
    assert_eq!(hand.ui.scroll_motion("list"), ScrollMotion::Returning);
}

/// A finger on a list that the app is scrolling takes it over.
#[test]
fn a_finger_stops_what_the_app_started() {
    let mut hand = hand();
    hand.flick(1, (200.0, 700.0), (0.0, -500.0), 0.2);
    hand.wait(4.0);
    hand.ui.scroll_to_top();
    hand.wait(0.1);
    hand.down(2, 200.0, 400.0);
    hand.frame();
    let held = hand.last();
    assert!(held > 100.0, "caught on the way");
    hand.wait(0.5);
    assert_eq!(hand.last(), held);
    hand.by(2, 0.0, -30.0, 0.2);
    hand.frame();
    close(hand.last(), held + 30.0, 0.01, "and moves it from there, all the way");
    hand.wait(0.2);
    hand.up(2);
    hand.wait(1.0);
    close(hand.last(), held + 30.0, 0.01, "nothing takes it back up");
    assert!(MAX > hand.last());
}

#[test]
fn no_view_runs_for_a_scroll() {
    let mut hand = hand();
    let builds = hand.ui.stats().builds;
    let frames = hand.ui.stats().frames;
    hand.flick(1, (200.0, 700.0), (0.0, -500.0), 0.3);
    hand.wait(3.0);
    assert!(hand.ui.stats().frames > frames + 300);
    assert_eq!(hand.ui.stats().builds, builds);
    // And once it rests no frame is asked for.
    hand.wait(1.5);
    assert!(!hand.ui.animating());
}
