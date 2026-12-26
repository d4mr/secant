//! Live values: springs that take over from a finger, a sheet that shares
//! its pull with its list, shared elements driven by hand, and fingers that
//! interrupt all of it at any moment.

mod common_touch;

use common_touch::*;
use secant::motion::{Spring, rubber_band};
use secant::prelude::*;

const FULL: f32 = 100.0;
const HALF: f32 = 500.0;

/// A sheet over a page: its top at 100, at half or gone, with a list in it.
fn sheet(cx: &mut Cx) -> El {
    let y = keep("y", cx.live("y", HALF));
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .child(el().key("dim").inset(0.0).fill(Paint::black(0.4)).bind(Prop::Opacity, y.map([H, FULL], [0.0, 1.0])))
        .child(
            column()
                .key("sheet")
                .fill_width()
                .height(H)
                .fill(Tok::Raised)
                .bind(Prop::Y, y)
                .gesture(Gesture::drag(y, PanAxis::Vertical).snap([FULL, HALF, H]).over_scroll(ScrollEdge::Before).firm())
                .child(el().fill_width().height(40.0))
                .child(column().label("rows").fill_width().height(600.0).scroll().children((0..60).map(|i| el().fill_width().height(50.0).key(i)))),
        )
}

fn top(ui: &Ui) -> f32 {
    ui.rect_of_key("sheet").unwrap()[1]
}

/// Where the first row is inside the sheet: 40 when the list is at its top.
fn first(ui: &Ui) -> f32 {
    ui.rect_of_key("0").unwrap()[1] - top(ui)
}

#[test]
fn one_pull_goes_from_the_sheet_to_its_list_and_back() {
    let mut hand = Hand::new(sheet);
    // Up from half: first the sheet to its top, then the list.
    hand.down(1, 200.0, 700.0);
    hand.by(1, 0.0, -606.0, 0.8);
    hand.frame();
    close(top(&hand.ui), FULL, 0.01, "the sheet is up");
    close(40.0 - first(&hand.ui), 200.0, 0.01, "and the rest scrolled the list");
    // The same finger back: the list first, then the sheet.
    hand.by(1, 0.0, 150.0, 0.3);
    hand.frame();
    close(top(&hand.ui), FULL, 0.01, "the sheet waits for the list");
    close(40.0 - first(&hand.ui), 50.0, 0.01, "the list goes back");
    hand.by(1, 0.0, 150.0, 0.3);
    hand.frame();
    close(top(&hand.ui), FULL + 100.0, 0.01, "then the sheet comes down");
    close(first(&hand.ui), 40.0, 0.01, "with the list at its top, not stretched");
    // And up again, still the same finger.
    hand.by(1, 0.0, -130.0, 0.3);
    hand.frame();
    close(top(&hand.ui), FULL, 0.01, "up");
    close(40.0 - first(&hand.ui), 30.0, 0.01, "and into the list");
    hand.up(1);
    hand.wait(2.0);
    close(top(&hand.ui), FULL, 0.01, "the list had the throw");
    assert!(first(&hand.ui) < 0.0);
}

#[test]
fn a_sheet_settles_where_it_is_thrown_and_dims_the_page_as_it_goes() {
    let mut hand = Hand::new(sheet).probe(top);
    let builds = hand.ui.stats().builds;
    hand.flick(1, (200.0, 540.0), (0.0, 100.0), 0.1);
    hand.wait(2.0);
    assert_eq!(hand.last(), H, "thrown away");
    kept("y").animate_to(&mut hand.ui, HALF);
    hand.wait(2.0);
    hand.seen.clear();
    hand.flick(1, (200.0, 540.0), (0.0, -100.0), 0.05);
    hand.wait(2.0);
    assert_eq!(hand.last(), FULL);
    let highest = hand.seen.iter().map(|s| s.1).fold(H, f32::min);
    assert!(highest >= FULL - 0.01, "firm: nothing shows behind it, {highest}");
    // Let go slowly it goes to the nearest.
    hand.down(1, 200.0, 120.0);
    hand.by(1, 0.0, 180.0, 0.5);
    hand.wait(0.2);
    hand.up(1);
    hand.wait(2.0);
    assert_eq!(hand.last(), FULL);
    // Pulled past its top by its handle, where no list is, it resists.
    hand.down(1, 200.0, 120.0);
    hand.by(1, 0.0, -106.0, 0.5);
    hand.frame();
    close(hand.last(), FULL - rubber_band(100.0, H), 0.01, "past its top");
    hand.cancel(1);
    hand.wait(1.0);
    assert_eq!(hand.ui.stats().builds, builds, "no view ran for any of it");
}

#[test]
fn a_drag_past_its_range_resists() {
    fn view(cx: &mut Cx) -> El {
        let x = keep("x", cx.live("x", 0.0));
        stack().fill_width().fill_height().fill(Tok::Surface).child(
            el().key("card").size(200.0, 200.0).fill(Tok::Raised).bind(Prop::X, x).gesture(Gesture::drag(x, PanAxis::Horizontal).snap([0.0, 100.0])),
        )
    }
    let mut hand = Hand::new(view);
    hand.down(1, 150.0, 100.0);
    hand.by(1, -106.0, 0.0, 0.3);
    close(hand.live("x"), -rubber_band(100.0, W), 0.01, "past its end");
    // Caught while it is out there, it does not jump.
    hand.up(1);
    hand.wait(0.03);
    let on = hand.live("x");
    assert!(on < -10.0);
    hand.down(1, 20.0, 100.0);
    hand.wait(0.02);
    let held = hand.live("x");
    hand.by(1, 4.0, 0.0, 0.02);
    let moved = hand.live("x");
    assert!((0.0..=4.0).contains(&(moved - held)), "{held} to {moved}");
    hand.up(1);
    hand.wait(2.0);
    assert!([0.0, 100.0].contains(&hand.live("x")));
}

/// The spring starts at the speed of the finger, whatever the moment.
#[test]
fn a_spring_takes_the_speed_over_without_a_step() {
    fn view(cx: &mut Cx) -> El {
        let x = keep("x", cx.live("x", 0.0)).spring(Spring::response(0.6, 1.0));
        stack().fill_width().fill_height().fill(Tok::Surface).child(
            el().key("card").size(100.0, 100.0).fill(Tok::Raised).bind(Prop::X, x).gesture(Gesture::drag(x, PanAxis::Horizontal).snap([0.0, 300.0])),
        )
    }
    for phase in [0.1, 0.35, 0.6, 0.85] {
        let mut hand = Hand::new(view).probe(|ui| ui.rect_of_key("card").unwrap()[0]);
        hand.next = hand.now + hand.dt * phase;
        hand.down(1, 20.0, 50.0);
        hand.by(1, 100.0, 0.0, 0.125);
        let n = hand.seen.len();
        hand.up(1);
        hand.wait(0.1);
        let steps: Vec<f32> = hand.seen.windows(2).map(|w| w[1].1 - w[0].1).collect();
        // 800 points a second are 6.67 a frame. The spring still speeds it
        // up or slows it, by less than this in a frame.
        let w = std::f32::consts::TAU / 0.6;
        let most = (w * w * 210.0 + 2.0 * w * 800.0) / (120.0 * 120.0);
        for i in n - 2..n + 6 {
            assert!((steps[i] - steps[i - 1]).abs() <= most + 0.02, "phase {phase}, frame {i} of {n}: {steps:?}");
        }
        close(steps[n - 1], 6.67, most, "the frame it is let go in");
    }
}

#[test]
fn a_value_changes_its_mind_at_the_speed_it_has() {
    fn view(cx: &mut Cx) -> El {
        let x = keep("x", cx.live("x", 0.0));
        el().fill(Tok::Surface).bind(Prop::X, x)
    }
    let mut hand = Hand::new(view);
    let x = kept("x");
    x.spring_to(&mut hand.ui, 300.0, 0.0);
    for _ in 0..12 {
        hand.frame();
    }
    let (at, v) = (x.get(&hand.ui), x.velocity(&hand.ui));
    assert!(v > 500.0);
    x.animate_to(&mut hand.ui, 0.0);
    hand.frame();
    let moved = x.get(&hand.ui) - at;
    assert!(moved > 0.0 && moved <= v / 120.0, "it goes on before it turns: {moved} at {v}");
    hand.wait(2.0);
    assert_eq!((x.get(&hand.ui), x.moving(&hand.ui)), (0.0, false));
    assert!(!hand.ui.animating());
    // Less motion: there at once, and what waits for it still runs.
    hand.ui.set_reduced_motion(true);
    x.spring_to(&mut hand.ui, 300.0, 0.0);
    x.then(&mut hand.ui, |act| act.update::<Arrived>(|a| a.0 += 1));
    hand.frame();
    assert_eq!(x.get(&hand.ui), 300.0);
    hand.frame();
    assert_eq!(hand.ui.read::<Arrived>().0, 1);
}

#[derive(Clone, Default)]
struct Arrived(u32);

/// A view that asks what a value means runs when that changes, and only
/// then.
#[test]
fn a_view_that_selects_from_a_value_runs_when_the_answer_changes() {
    fn hint(cx: &mut Cx) -> El {
        let x = kept("x");
        let far = x.select(cx, |x| x > 100.0);
        text(if far { "Release" } else { "Pull" }).key("hint")
    }
    fn view(cx: &mut Cx) -> El {
        let x = keep("x", cx.live("x", 0.0));
        column().fill_width().fill_height().fill(Tok::Surface).gesture(Gesture::drag(x, PanAxis::Horizontal)).child(cx.scope("hint", hint))
    }
    let mut hand = Hand::new(view);
    let builds = hand.ui.stats().builds;
    hand.down(1, 50.0, 100.0);
    hand.by(1, 100.0, 0.0, 0.3);
    hand.frame();
    assert_eq!(hand.ui.stats().builds, builds);
    hand.by(1, 50.0, 0.0, 0.1);
    hand.frame();
    assert_eq!(hand.ui.stats().builds, builds + 1);
    assert!(hand.ui.tree_json().to_string().contains("Release"));
    hand.by(1, -100.0, 0.0, 0.1);
    hand.frame();
    assert_eq!(hand.ui.stats().builds, builds + 2);
}

/// A thumbnail in a list, and the page it opens into.
fn gallery(cx: &mut Cx) -> El {
    let open = keep("open", cx.live("open", 0.0));
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .child(
            column().label("grid").fill_width().fill_height().scroll().child(el().height(300.0)).child(
                row().padding_xy(20.0, 0.0).child(el().key("thumb")
                    .size(100.0, 100.0)
                    .radius(20.0)
                    .fill(Tok::Raised)
                    .hero("photo")
                    .on_press(move |act| open.animate_to(act, 1.0))),
            ).child(el().fill_width().height(3000.0)),
        )
        .child(
            el().key("photo")
                .fill_width()
                .height(300.0)
                .fill(Tok::Accent)
                .hero_to("photo", open)
                .gesture(Gesture::drag(open, PanAxis::Vertical).over(-400.0).snap([0.0, 1.0]))
                .child(el().key("inside").size(40.0, 30.0)),
        )
}

fn is_at(hand: &Hand, key: &str, want: [f32; 4], what: &str) {
    let got = hand.ui.rect_of_key(key).unwrap();
    for i in 0..4 {
        assert!((got[i] - want[i]).abs() < 0.1, "{what}: {got:?} is not {want:?}");
    }
}

#[test]
fn a_shared_element_is_wherever_the_number_says() {
    let mut hand = Hand::new(gallery);
    let open = kept("open");
    let (small, large) = ([20.0, 300.0, 100.0, 100.0], [0.0, 0.0, W, 300.0]);
    is_at(&hand, "thumb", small, "the source");
    // At 0 the page is not there for a finger.
    hand.tap(200.0, 100.0);
    assert_eq!(hand.live("open"), 0.0);
    let builds = hand.ui.stats().builds;
    for t in [0.001, 0.25, 0.5, 0.75, 1.0, 0.4, 0.1] {
        open.set(&mut hand.ui, t);
        hand.frame();
        let want: [f32; 4] = std::array::from_fn(|i| small[i] + (large[i] - small[i]) * t);
        is_at(&hand, "photo", want, &format!("at {t}"));
        // What is in it goes along, scaled with its width.
        let scale = want[2] / W;
        is_at(&hand, "inside", [want[0], want[1], 40.0 * scale, 30.0 * scale], "inside");
    }
    // The source moves under it, scrolled: it still comes from there.
    open.set(&mut hand.ui, 0.0);
    hand.flick(1, (300.0, 600.0), (0.0, -106.0), 0.5);
    hand.wait(3.0);
    let thumb = hand.ui.rect_of_key("thumb").unwrap();
    assert!(thumb[1] < 250.0);
    open.set(&mut hand.ui, 0.001);
    hand.frame();
    let got = hand.ui.rect_of_key("photo").unwrap();
    assert!((0..4).all(|i| (got[i] - thumb[i]).abs() < 1.0), "{got:?} starts at {thumb:?}");
    assert_eq!(hand.ui.stats().builds, builds);
}

#[test]
fn a_shared_element_can_be_turned_around_by_hand_at_any_time() {
    let mut hand = Hand::new(gallery).probe(|ui| ui.rect_of_key("photo").unwrap()[2]);
    hand.tap(60.0, 350.0);
    hand.seen.clear();
    hand.wait(0.08);
    let on_its_way = hand.live("open");
    assert!((0.05..0.98).contains(&on_its_way), "{on_its_way}");
    // Catch it on the way: it stays where it is, and goes with the finger.
    let [x, y, w, h] = hand.ui.rect_of_key("photo").unwrap();
    hand.down(2, x + w / 2.0, y + h / 2.0);
    hand.wait(0.1);
    close(hand.live("open"), on_its_way, 0.03, "caught");
    let held = hand.live("open");
    hand.by(2, 0.0, 80.0, 0.4);
    close(hand.live("open"), held - 0.2, 0.002, "80 of 400 points back");
    hand.up(2);
    hand.wait(1.0);
    let end = hand.live("open");
    assert!([0.0, 1.0].contains(&end), "{end}");
    // Never more than the throw could move it in a frame.
    for pair in hand.seen.windows(2) {
        assert!((pair[1].1 - pair[0].1).abs() < 40.0, "it jumped: {pair:?}");
    }
}

/// xorshift: the same traces every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.roll()
    }
}

/// A sheet with a list of rows that swipe, over a page of pages: everything
/// here can want the same finger.
fn everything(cx: &mut Cx) -> El {
    let y = keep("y", cx.live("y", HALF));
    let back = keep("back", cx.live("back", 0.0));
    let xs: Vec<Live> = (0..12).map(|i| keep(format!("x{i}"), cx.live(&format!("x{i}"), 0.0))).collect();
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .gesture(Gesture::edge_drag(ScreenEdge::Left, back).snap([0.0, W]))
        .child(row().label("pager").fill_width().fill_height().scroll().scroll_snap(Snap::Page).children((0..4).map(|p| {
            column().key(format!("p{p}")).size(W, H).scroll().children((0..30).map(|i| el().fill_width().height(70.0).key(i).on_press(|_| {})))
        })))
        .child(
            column()
                .key("sheet")
                .fill_width()
                .height(H)
                .fill(Tok::Raised)
                .bind(Prop::Y, y)
                .gesture(Gesture::drag(y, PanAxis::Vertical).snap([FULL, HALF, H - 60.0]).over_scroll(ScrollEdge::Before))
                .child(el().fill_width().height(40.0))
                .child(column().label("rows").fill_width().height(600.0).scroll().children(xs.into_iter().enumerate().map(|(i, x)| {
                    el().fill_width().height(90.0).key(format!("row{i}")).bind(Prop::X, x).gesture(
                        Gesture::drag(x, PanAxis::Horizontal).snap([-160.0, 0.0]).group("rows"),
                    )
                }))),
        )
}

fn places(ui: &Ui) -> Vec<f32> {
    let live = |name: &str| kept(name).get(ui);
    let mut out = vec![live("y"), live("back"), ui.rect_of_key("p0").unwrap()[0], ui.rect_of_key("row0").unwrap()[1] - live("y")];
    out.extend((0..12).map(|i| live(&format!("x{i}"))));
    out
}

/// Fingers down, moving, resting, lifting, cancelled and doubled at random
/// moments, for minutes of it. Nothing may jump, get stuck or build.
#[test]
fn nothing_jumps_or_sticks_whenever_it_is_interrupted() {
    for seed in 1..=60u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let hz = [60.0, 90.0, 120.0][seed as usize % 3];
        let mut hand = Hand::at_rate(hz, everything);
        hand.next = hand.now + hand.dt * dice.within(0.02, 1.0);
        let builds = hand.ui.stats().builds;
        // What each number did in the frame before, and how far fingers went.
        let mut before = places(&hand.ui);
        let mut steps = vec![0.0f32; before.len()];
        let (mut a, mut b) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64));
        let mut trail = Vec::new();
        for turn in 0..400 {
            let mut went = 0.0f32;
            let mut events = Vec::new();
            for _ in 0..2 {
                for (id, speed) in [(1, &mut a), (2, &mut b)] {
                    let r = dice.roll();
                    match hand.at.get(&id).copied() {
                        None if r < if id == 1 { 0.06 } else { 0.01 } => {
                            let (x, y) = (dice.within(2.0, 398.0) as f32, dice.within(60.0, 780.0) as f32);
                            *speed = (0.0, 0.0);
                            hand.down(id, x, y);
                            events.push(format!("{id} down {x:.0},{y:.0}"));
                        }
                        Some(_) if r < 0.03 => {
                            hand.up(id);
                            events.push(format!("{id} up"));
                        }
                        Some(_) if r < 0.035 => {
                            hand.cancel(id);
                            events.push(format!("{id} cancelled"));
                        }
                        Some((x, y)) => {
                            // Speeds up, slows down and turns, as a hand can.
                            let k = 0.85;
                            speed.0 = speed.0 * k + dice.within(-350.0, 350.0);
                            speed.1 = speed.1 * k + dice.within(-600.0, 600.0);
                            let (dx, dy) = ((speed.0 * hand.dt / 2.0) as f32, (speed.1 * hand.dt / 2.0) as f32);
                            went += dx.abs().max(dy.abs());
                            hand.to(id, (x + dx).clamp(0.0, W), (y + dy).clamp(0.0, H));
                        }
                        None => {}
                    }
                }
                hand.now += hand.dt / 2.5;
            }
            hand.now = hand.next;
            hand.frame();
            let after = places(&hand.ui);
            for (i, (was, is)) in before.iter().zip(&after).enumerate() {
                let step = is - was;
                assert!(is.is_finite());
                // As far as a finger went, or as it was going anyway, and a
                // little for what springs and throws add in a frame: a throw
                // goes by the finger's last 50 milliseconds. A press takes
                // back what was pulled for nothing.
                let most = (steps[i].abs() * 1.1).max(went * 1.05) + 0.36 * 45.0 * (120.0 / hz as f32).powi(2) + 3.0;
                trail.push(format!("{turn}: {events:?} went {went:.1}, {i} moved {step:.1} after {:.1}", steps[i]));
                assert!(step.abs() <= most, "seed {seed} at {hz} Hz: number {i} jumped {step} (at most {most})\n{}", trail[trail.len().saturating_sub(100)..].iter().filter(|l| l.contains(&format!(", {i} moved"))).cloned().collect::<Vec<_>>().join("\n"));
                steps[i] = step;
            }
            before = after;
        }
        for id in [1, 2] {
            if hand.at.contains_key(&id) {
                hand.up(id);
            }
        }
        hand.wait(6.0);
        // Everything found a place to rest, and asks for no more frames.
        let end = places(&hand.ui);
        let rests = |v: f32, at: &[f32]| at.iter().any(|p| (p - v).abs() < 0.11);
        assert!(rests(end[0], &[FULL, HALF, H - 60.0]), "seed {seed}: the sheet hangs at {}", end[0]);
        assert!(rests(end[1], &[0.0, W]), "seed {seed}: the back swipe hangs at {}", end[1]);
        assert!(rests(end[2], &[0.0, -W, -2.0 * W, -3.0 * W]), "seed {seed}: the pager hangs at {}", end[2]);
        assert!((40.0 - 480.0 - 0.1..=40.1).contains(&end[3]), "seed {seed}: the list hangs at {}", end[3]);
        let open = end[4..].iter().filter(|x| !rests(**x, &[0.0])).count();
        assert!(end[4..].iter().all(|x| rests(*x, &[-160.0, 0.0])) && open <= 1, "seed {seed}: rows hang at {:?}", &end[4..]);
        assert!(!hand.ui.animating(), "seed {seed}: it never comes to rest");
        assert_eq!(hand.ui.stats().builds, builds, "seed {seed}: a view ran");
    }
}
