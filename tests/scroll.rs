//! Clipping and scroll containers: offsets, physics, hit testing.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;
use serde_json::Value;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 300.0;
const H: f32 = 300.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone)]
struct Rows {
    count: u32,
    picked: Vec<u32>,
}

impl Default for Rows {
    fn default() -> Self {
        Rows { count: 50, picked: Vec::new() }
    }
}

/// A 200px tall list of 40px rows, and a button below it.
fn list(cx: &mut Cx) -> El {
    let rows = cx.read::<Rows>();
    column()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .child(column().key("list").height(200.0).radius(16.0).scroll().children(each(cx, 0..rows.count, |i| *i, |_, i| {
            row()
                .height(40.0)
                .label(format!("row {i}"))
                .fill(if i % 2 == 0 { Tok::Raised } else { Tok::Sunken })
                .on_press(move |act| act.update::<Rows>(|rows| rows.picked.push(i)))
                .child(text(format!("Row {i}")))
        })))
        .child(
            el().height(40.0)
                .label("below")
                .on_press(|act| act.update::<Rows>(|rows| rows.picked.push(999))),
        )
        .child(el().height(30.0).label("jump").on_press(|act| act.scroll_to("row 40")))
        .child(el().height(30.0).label("jump by path").on_press(|act| act.scroll_to("list/2")))
        .child(el().height(10.0).label("jump nowhere").on_press(|act| act.scroll_to("no such row")))
}

fn ui() -> Ui {
    let mut ui = Ui::new(theme(), list);
    ui.frame(W, H, DT);
    ui
}

fn scroll_json(ui: &Ui) -> Value {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["path"] == "root/list").unwrap()["scroll"].clone()
}

fn offset(ui: &Ui) -> f64 {
    scroll_json(ui)["offset"][1].as_f64().unwrap()
}

fn scroll(ui: &mut Ui, dy: f32, precise: bool, phase: ScrollPhase) -> Handled {
    ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy, precise, phase })
}

fn press(ui: &mut Ui, x: f32, y: f32) {
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
}

fn press_label(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("`{label}` is on screen"));
    press(ui, x, y);
}

#[test]
fn a_wheel_scrolls_by_lines_and_stops_at_the_ends() {
    let mut ui = ui();
    let json = scroll_json(&ui);
    assert_eq!(json["axis"], "y");
    assert_eq!(json["content"][1], 2000.0);
    assert_eq!(json["viewport"][1], 200.0);
    assert_eq!(json["max"], 1800.0);
    assert_eq!(offset(&ui), 0.0);

    // Three notches toward the end of the document.
    assert_eq!(scroll(&mut ui, -3.0, false, ScrollPhase::Wheel), Handled::Yes);
    ui.settle(W, H, DT, 600);
    assert_eq!(offset(&ui), 96.0);
    assert_eq!(ui.rect_of("root/list/0").unwrap()[1], -96.0, "rows move with the offset");
    assert_eq!(ui.rect_of("root/list").unwrap()[1], 0.0, "the container itself stays put");

    // A huge spin stops exactly at the end, without overshooting.
    scroll(&mut ui, -1000.0, false, ScrollPhase::Wheel);
    let mut furthest: f64 = 0.0;
    for _ in 0..600 {
        ui.frame(W, H, DT);
        furthest = furthest.max(offset(&ui));
        if !ui.animating() {
            break;
        }
    }
    assert_eq!(furthest, 1800.0);
    assert_eq!(offset(&ui), 1800.0);

    // Precise wheel deltas (no phase) apply at once, clamped.
    scroll(&mut ui, 50.0, true, ScrollPhase::Wheel);
    assert_eq!(offset(&ui), 1750.0);
    scroll(&mut ui, 5000.0, true, ScrollPhase::Wheel);
    assert_eq!(offset(&ui), 0.0);
}

#[test]
fn scrolling_repaints_without_rebuilding_or_reshaping() {
    let mut ui = ui();
    let before = ui.stats();
    scroll(&mut ui, 0.0, true, ScrollPhase::Began);
    for _ in 0..60 {
        scroll(&mut ui, -15.0, true, ScrollPhase::Changed);
        ui.frame(W, H, DT);
    }
    scroll(&mut ui, 0.0, true, ScrollPhase::Ended);
    for _ in 0..20 {
        scroll(&mut ui, -8.0, true, ScrollPhase::Momentum);
        ui.frame(W, H, DT);
    }
    scroll(&mut ui, 0.0, true, ScrollPhase::MomentumEnded);
    ui.settle(W, H, DT, 600);
    assert_eq!(offset(&ui), 1060.0);
    let after = ui.stats();
    assert!(after.frames > before.frames + 80);
    assert_eq!(after.builds, before.builds, "scrolling must not rebuild the tree");
    assert_eq!(after.shapes, before.shapes, "scrolling must not re-shape text");
}

#[test]
fn dragging_past_an_end_rubber_bands_and_springs_back() {
    let mut ui = ui();
    // Pull down at the top: the content follows the finger, resisted.
    scroll(&mut ui, 0.0, true, ScrollPhase::Began);
    scroll(&mut ui, 100.0, true, ScrollPhase::Changed);
    let pulled = offset(&ui);
    assert!(pulled < -20.0 && pulled > -100.0, "resisted overscroll: {pulled}");
    scroll(&mut ui, 100.0, true, ScrollPhase::Changed);
    let further = offset(&ui);
    assert!(further < pulled && pulled - further < -pulled, "each pull gives less: {pulled} then {further}");
    // While the finger is down nothing springs back.
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert_eq!(offset(&ui), further);
    // Coming back toward the content is not resisted twice: the overscroll
    // unwinds along the same curve.
    scroll(&mut ui, -100.0, true, ScrollPhase::Changed);
    assert!((offset(&ui) - pulled).abs() < 0.5, "{} vs {pulled}", offset(&ui));

    // Lift: the spring brings it back to exactly zero.
    scroll(&mut ui, 0.0, true, ScrollPhase::Ended);
    assert!(ui.animating());
    let frames = ui.settle(W, H, DT, 600);
    assert!(frames < 600);
    assert_eq!(offset(&ui), 0.0);

    // The same at the far end.
    scroll(&mut ui, -1800.0, true, ScrollPhase::Wheel);
    scroll(&mut ui, 0.0, true, ScrollPhase::Began);
    scroll(&mut ui, -100.0, true, ScrollPhase::Changed);
    let past = offset(&ui);
    assert!(past > 1800.0 && past < 1900.0, "{past}");
    scroll(&mut ui, 0.0, true, ScrollPhase::Ended);
    ui.settle(W, H, DT, 600);
    assert_eq!(offset(&ui), 1800.0);
}

#[test]
fn momentum_carries_on_and_bounces_once_at_an_end() {
    let mut ui = ui();
    scroll(&mut ui, 0.0, true, ScrollPhase::Began);
    for _ in 0..3 {
        scroll(&mut ui, -20.0, true, ScrollPhase::Changed);
    }
    scroll(&mut ui, 0.0, true, ScrollPhase::Ended);
    for _ in 0..5 {
        scroll(&mut ui, -30.0, true, ScrollPhase::Momentum);
    }
    assert_eq!(offset(&ui), 210.0);
    scroll(&mut ui, 0.0, true, ScrollPhase::MomentumEnded);

    // Near the end, momentum overshoots once, resisted, then the rest of it
    // is spent while the spring brings the content home.
    scroll(&mut ui, -1580.0, true, ScrollPhase::Wheel);
    assert_eq!(offset(&ui), 1790.0);
    scroll(&mut ui, 0.0, true, ScrollPhase::Began);
    scroll(&mut ui, 0.0, true, ScrollPhase::Ended);
    scroll(&mut ui, -50.0, true, ScrollPhase::Momentum);
    let overshoot = offset(&ui);
    assert!(overshoot > 1800.0 && overshoot < 1840.0, "{overshoot}");
    // A second of momentum: long enough for the spring to bring the content
    // home, after which it must not overshoot a second time.
    let mut last = overshoot;
    for _ in 0..120 {
        scroll(&mut ui, -40.0, true, ScrollPhase::Momentum);
        ui.frame(W, H, DT);
        let now = offset(&ui);
        assert!(now <= last, "spent momentum never pushes back out: {now} after {last}");
        last = now;
    }
    scroll(&mut ui, 0.0, true, ScrollPhase::MomentumEnded);
    ui.settle(W, H, DT, 600);
    assert_eq!(offset(&ui), 1800.0);
}

/// A long list closing over some frames, as a folder does, with rows after it.
#[derive(Clone)]
struct Closing {
    room: f32,
}

impl Default for Closing {
    fn default() -> Self {
        Closing { room: 2000.0 }
    }
}

fn closing(cx: &mut Cx) -> El {
    let room = cx.read::<Closing>().room;
    column().fill_width().fill_height().fill(Tok::Surface).child(
        column()
            .key("list")
            .height(200.0)
            .scroll()
            .child(el().key("folder").height(room))
            .children((0..10).map(|i| {
                row()
                    .key(format!("open {i}"))
                    .height(40.0)
                    .fill(Tok::Raised)
                    .animate(Spring::new(0.25, 0.0))
            })),
    )
}

fn painted_top(ui: &Ui, path: &str) -> f64 {
    let tree = ui.tree_json();
    let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["path"] == path).unwrap().clone();
    node["rect"][1].as_f64().unwrap()
}

#[test]
fn a_list_closing_above_never_carries_the_rows_past_their_place() {
    let mut ui = Ui::new(theme(), closing);
    ui.frame(W, H, DT);
    // Deep in the folder, its last rows and the first open tabs in sight.
    scroll(&mut ui, -1900.0, true, ScrollPhase::Wheel);
    ui.settle(W, H, DT, 600);
    let before = painted_top(&ui, "root/list/open 0");
    let mut tops = vec![before];
    for step in 1..=20 {
        ui.update::<Closing>(move |c| c.room = 2000.0 * (1.0 - step as f32 / 20.0));
        ui.frame(W, H, DT);
        tops.push(painted_top(&ui, "root/list/open 0"));
        assert!(offset(&ui) <= scroll_json(&ui)["max"].as_f64().unwrap() + 0.5, "past the end at step {step}");
    }
    for _ in 0..240 {
        ui.frame(W, H, DT);
        tops.push(painted_top(&ui, "root/list/open 0"));
    }
    let last = *tops.last().unwrap();
    let (low, high) = (before.min(last), before.max(last));
    for (frame, top) in tops.iter().enumerate() {
        assert!((low - 1.0..=high + 1.0).contains(top), "frame {frame}: {top} outside {low}..{high}\n{tops:?}");
    }
}

#[test]
fn shrinking_content_brings_the_offset_back_in_range() {
    let mut ui = ui();
    scroll(&mut ui, -1800.0, true, ScrollPhase::Wheel);
    assert_eq!(offset(&ui), 1800.0);
    ui.update::<Rows>(|rows| rows.count = 10);
    ui.settle(W, H, DT, 600);
    assert_eq!(scroll_json(&ui)["max"], 200.0);
    assert_eq!(offset(&ui), 200.0);
}

#[test]
fn hit_testing_respects_the_clip_and_the_offset() {
    let mut ui = ui();
    // Row 10 is laid out at y 400, far below the 200px viewport.
    assert_eq!(ui.find_label("row 10"), None, "a clipped row is not on screen");
    let tree = ui.tree_json();
    let row10 = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "row 10").unwrap();
    assert_eq!(row10["clipped"], true);

    // Row 5 is laid out under `below` (y 200..240) but clipped away: the
    // press reaches `below`, not the hidden row.
    press(&mut ui, 50.0, 210.0);
    assert_eq!(ui.read::<Rows>().picked, [999]);
    press(&mut ui, 50.0, 190.0);
    assert_eq!(ui.read::<Rows>().picked, [999, 4]);
    // Row 0's square corner sticks out of the list's rounded clip: a press
    // there misses it, one along its top edge reaches it.
    press(&mut ui, 1.0, 1.0);
    assert_eq!(ui.read::<Rows>().picked, [999, 4]);
    press(&mut ui, 50.0, 1.0);
    assert_eq!(ui.read::<Rows>().picked, [999, 4, 0]);

    // Scroll ten rows: row 10 is now at the top, and presses find it.
    scroll(&mut ui, -400.0, true, ScrollPhase::Wheel);
    ui.frame(W, H, DT);
    let (x, y) = ui.find_label("row 10").expect("scrolled into view");
    assert_eq!(y, 20.0);
    press(&mut ui, x, y);
    assert_eq!(ui.read::<Rows>().picked, [999, 4, 0, 10]);
    // A row half scrolled out is found by the middle of its visible part.
    scroll(&mut ui, 20.0, true, ScrollPhase::Wheel);
    ui.frame(W, H, DT);
    assert_eq!(ui.find_label("row 9").unwrap().1, 10.0);
}

#[test]
fn rows_outside_the_clip_are_not_painted() {
    let ui = ui();
    let list = ui.rect_of("root/list").unwrap();
    // Five visible rows of 40 in 200; the other 45 are culled.
    let clipped: Vec<_> = ui.scene().quads().filter(|quad| quad.clip.is_some()).collect();
    assert_eq!(clipped.len(), 5);
    for quad in clipped {
        assert_eq!(quad.clip.unwrap().rect, list);
    }
    assert_eq!(ui.scene().texts().filter(|text| text.clip.is_some()).count(), 5);
}

#[test]
fn scroll_to_brings_an_element_fully_into_view() {
    let mut ui = ui();
    press_label(&mut ui, "jump");
    ui.settle(W, H, DT, 600);
    // Row 40 spans 1600..1640: just enough scroll to show its bottom edge.
    assert_eq!(offset(&ui), 1440.0);
    let row = ui.rect_of("root/list/40").unwrap();
    assert!(row[1] >= 0.0 && row[1] + row[3] <= 200.0, "{row:?}");

    // By key path, and upward: just enough to show its top edge.
    press_label(&mut ui, "jump by path");
    ui.settle(W, H, DT, 600);
    assert_eq!(offset(&ui), 80.0);

    press_label(&mut ui, "jump nowhere");
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("`act.scroll_to(\"no such row\")` found no element"), "{problems}");
}

#[test]
fn a_row_scrolls_sideways_and_leaves_vertical_scrolls_to_the_host() {
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height().child(
            row().key("strip").width(200.0).height(50.0).scroll().children(
                (0..6).map(|i| el().width(100.0).fill(Tok::Raised).key(i)),
            ),
        )
    });
    ui.frame(W, H, DT);
    let vertical = ui.input(Input::Scroll { x: 50.0, y: 25.0, dx: 0.0, dy: -40.0, precise: true, phase: ScrollPhase::Wheel });
    assert_eq!(vertical, Handled::No, "nothing here scrolls vertically: the host gets it");
    let sideways = ui.input(Input::Scroll { x: 50.0, y: 25.0, dx: -150.0, dy: 0.0, precise: true, phase: ScrollPhase::Wheel });
    assert_eq!(sideways, Handled::Yes);
    ui.frame(W, H, DT);
    assert_eq!(ui.rect_of("root/strip/2").unwrap()[0], 50.0);
}

#[test]
fn scrolling_over_nothing_or_nonsense_is_handed_back() {
    let mut ui = Ui::new(theme(), |_| {
        stack()
            .fill_width()
            .fill_height()
            .child(el().fill(Tok::Surface))
            .child(el().size(100.0, 100.0).offset(100.0, 100.0).cut().label("page"))
    });
    ui.frame(W, H, DT);
    let wheel = |x, y| Input::Scroll { x, y, dx: 0.0, dy: -3.0, precise: false, phase: ScrollPhase::Wheel };
    assert_eq!(ui.input(wheel(10.0, 10.0)), Handled::No);
    assert_eq!(ui.input(wheel(150.0, 150.0)), Handled::No);
    // Momentum for a gesture that never began anywhere.
    let stray = Input::Scroll { x: -5.0, y: 1e9, dx: 0.0, dy: 3.0, precise: true, phase: ScrollPhase::Momentum };
    assert_eq!(ui.input(stray), Handled::No);
    let nan = Input::Scroll { x: 10.0, y: 10.0, dx: f32::NAN, dy: 0.0, precise: true, phase: ScrollPhase::Changed };
    assert_eq!(ui.input(nan), Handled::No);
    assert!(ui.diagnostics().iter().any(|d| d.contains("not a finite number")), "{:?}", ui.diagnostics());

    // The pointer over Secant's own surface is Secant's; over the hole it
    // is the host's.
    assert_eq!(ui.input(Input::PointerMove { x: 10.0, y: 10.0 }), Handled::Yes);
    assert_eq!(ui.input(Input::PointerDown { x: 150.0, y: 150.0 }), Handled::No);
    ui.input(Input::PointerUp { x: 150.0, y: 150.0 });
    ui.frame(W, H, f32::NAN);
}

#[test]
fn an_unbounded_scroll_container_is_diagnosed() {
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height().child(
            column().key("feed").scroll().children((0..20).map(|i| el().height(40.0).key(i))),
        )
    });
    ui.frame(W, H, DT);
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("`.scroll()` on `root/feed` has no bounded height"), "{problems}");
    assert!(problems.contains("`.height(..)`, `.grow()` or `.fill_height()`"), "{problems}");

    // Bounded by growing, it scrolls and says nothing.
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height().child(
            column().key("feed").grow().scroll().children((0..20).map(|i| el().height(40.0).key(i))),
        )
    });
    ui.frame(W, H, DT);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    assert_eq!(ui.tree_json()["nodes"][1]["scroll"]["max"], 500.0);

    // Capped, it grows with its content to the cap, then scrolls.
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height().child(
            column().key("feed").max_height(200.0).scroll().children((0..20).map(|i| el().height(40.0).key(i))),
        )
    });
    ui.frame(W, H, DT);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    assert_eq!(ui.tree_json()["nodes"][1]["scroll"]["max"], 600.0);

    let mut ui = Ui::new(theme(), |_| stack().scroll());
    ui.frame(W, H, DT);
    assert!(ui.diagnostics().join("\n").contains("`.scroll()` on a `stack()` has no axis"));
}

/// A scrolling page with a scrolling list inside it.
fn nested(_: &mut Cx) -> El {
    column().fill_width().height(H).scroll().fill(Tok::Surface).children([
        el().height(50.0),
        column().key("inner").height(150.0).scroll().children((0..10).map(|i| row().height(40.0).label(format!("item {i}")))),
        el().height(600.0),
    ])
}

fn offset_of(ui: &Ui, path: &str) -> f64 {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["path"] == path).unwrap()["scroll"]["offset"][1].as_f64().unwrap()
}

#[test]
fn a_scroll_the_inner_container_cannot_follow_goes_to_the_one_around_it() {
    let mut ui = Ui::new(theme(), nested);
    ui.frame(W, H, DT);
    let over_inner = |ui: &mut Ui, dy: f32, phase: ScrollPhase| {
        ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy, precise: true, phase });
        ui.frame(W, H, DT);
    };
    // Down: the list first, to its end (400 - 150).
    over_inner(&mut ui, -100.0, ScrollPhase::Began);
    over_inner(&mut ui, -300.0, ScrollPhase::Changed);
    over_inner(&mut ui, 0.0, ScrollPhase::Ended);
    ui.settle(W, H, DT, 400);
    assert_eq!((offset_of(&ui, "root/inner"), offset_of(&ui, "root")), (250.0, 0.0), "a gesture stays with the list, bouncing");
    // A new gesture at the list's end moves the page.
    over_inner(&mut ui, -40.0, ScrollPhase::Began);
    over_inner(&mut ui, -20.0, ScrollPhase::Changed);
    over_inner(&mut ui, 0.0, ScrollPhase::Ended);
    ui.settle(W, H, DT, 400);
    assert_eq!((offset_of(&ui, "root/inner"), offset_of(&ui, "root")), (250.0, 60.0));
    // Back up: the list can, so it does (its top is still under the pointer).
    over_inner(&mut ui, 30.0, ScrollPhase::Began);
    over_inner(&mut ui, 0.0, ScrollPhase::Ended);
    ui.settle(W, H, DT, 400);
    assert_eq!((offset_of(&ui, "root/inner"), offset_of(&ui, "root")), (220.0, 60.0));

    // Wheel ticks chain too.
    let mut ui = Ui::new(theme(), nested);
    ui.frame(W, H, DT);
    let wheel = |ui: &mut Ui, lines: f32| {
        ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy: lines, precise: false, phase: ScrollPhase::Wheel });
        ui.settle(W, H, DT, 400);
    };
    wheel(&mut ui, 1.0);
    assert_eq!((offset_of(&ui, "root/inner"), offset_of(&ui, "root")), (0.0, 0.0), "up at both tops: nothing moves");
    // A finger pulling down at both tops: the list rubber-bands.
    let handled = ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy: 40.0, precise: true, phase: ScrollPhase::Began });
    ui.frame(W, H, DT);
    assert_eq!(handled, Handled::Yes);
    assert!(offset_of(&ui, "root/inner") < 0.0 && offset_of(&ui, "root") == 0.0, "the list bounces, not the page");
    ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy: 0.0, precise: true, phase: ScrollPhase::Ended });
    ui.settle(W, H, DT, 400);
    wheel(&mut ui, -10.0);
    assert_eq!(offset_of(&ui, "root/inner"), 250.0);
    assert_eq!(offset_of(&ui, "root"), 0.0);
    wheel(&mut ui, -1.0);
    assert_eq!((offset_of(&ui, "root/inner"), offset_of(&ui, "root")), (250.0, 32.0), "one line of page");

    // Ticks faster than the glide: the list is headed for its end, so the
    // next tick goes to the page rather than being lost.
    let mut ui = Ui::new(theme(), nested);
    ui.frame(W, H, DT);
    for lines in [-10.0, -1.0] {
        ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy: lines, precise: false, phase: ScrollPhase::Wheel });
        ui.frame(W, H, DT);
    }
    ui.settle(W, H, DT, 400);
    assert_eq!((offset_of(&ui, "root/inner"), offset_of(&ui, "root")), (250.0, 32.0));
}

fn list_offset(ui: &Ui) -> f64 {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/list"))).unwrap()["scroll"]["offset"][1].as_f64().unwrap()
}

/// A handler around a vertical list that lets a gesture's start pass (a
/// space swipe arming) hears it, and is offered each move before the list:
/// a sideways gesture is its, an up-and-down one stays the list's.
#[test]
fn a_handler_around_a_list_is_offered_the_gesture_it_let_start() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let heard = Rc::new(RefCell::new(Vec::<(ScrollPhase, f32)>::new()));
    let log = heard.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let log = log.clone();
        column().fill_width().fill_height().on_scroll(move |_, d| {
            log.borrow_mut().push((d.phase, d.dx));
            // Takes moves that go sideways; lets everything else pass.
            if d.phase == ScrollPhase::Changed && d.dx.abs() > d.dy.abs() { Handled::Yes } else { Handled::No }
        })
        .child(list(cx))
    });
    ui.frame(W, H, DT);
    let send = |ui: &mut Ui, dx: f32, dy: f32, phase: ScrollPhase| {
        let h = ui.input(Input::Scroll { x: 50.0, y: 100.0, dx, dy, precise: true, phase });
        ui.frame(W, H, DT);
        h
    };
    // Sideways: the list takes the start, the handler hears it and then
    // takes the first move and the rest.
    send(&mut ui, 0.0, 0.0, ScrollPhase::Began);
    assert_eq!(heard.borrow().first().map(|h| h.0), Some(ScrollPhase::Began), "the handler hears the start: {:?}", heard.borrow());
    send(&mut ui, -12.0, 1.0, ScrollPhase::Changed);
    send(&mut ui, -5.0, -9.0, ScrollPhase::Changed);
    send(&mut ui, 0.0, 0.0, ScrollPhase::Ended);
    assert_eq!(heard.borrow().iter().filter(|h| h.0 == ScrollPhase::Changed).count(), 2, "it takes the sideways gesture and keeps it: {:?}", heard.borrow());
    assert_eq!(list_offset(&ui), 0.0, "and the list did not move");
    // Up and down: offered each move, it lets them pass, and the list
    // scrolls.
    heard.borrow_mut().clear();
    send(&mut ui, 0.0, 0.0, ScrollPhase::Began);
    send(&mut ui, 0.0, -30.0, ScrollPhase::Changed);
    send(&mut ui, 0.0, -30.0, ScrollPhase::Changed);
    send(&mut ui, 0.0, 0.0, ScrollPhase::Ended);
    assert!(list_offset(&ui) > 40.0, "the list scrolled: {}", list_offset(&ui));
    assert_eq!(heard.borrow().iter().filter(|h| h.0 == ScrollPhase::Changed).count(), 2, "offered each move: {:?}", heard.borrow());
}

/// Page Up and Page Down move the scroll area a viewport less a line, Home
/// and End go to its ends: the one around what has focus, or else the one
/// under the pointer. At an end, or over no scroll area, or with a
/// modifier, the key is handed back.
#[test]
fn page_keys_page_through_a_scroll_area_and_home_and_end_reach_its_ends() {
    let mut ui = ui();
    let key = |ui: &mut Ui, key: Key, modifiers: Modifiers| {
        let handled = ui.input(Input::KeyDown { key, modifiers, repeat: false });
        for _ in 0..240 {
            ui.frame(W, H, DT);
        }
        handled
    };
    let none = Modifiers::NONE;
    ui.input(Input::PointerMove { x: 50.0, y: 300.0 });
    assert_eq!(key(&mut ui, Key::PageDown, none), Handled::No, "over no scroll area");
    ui.input(Input::PointerMove { x: 50.0, y: 100.0 });
    assert_eq!(key(&mut ui, Key::PageDown, none), Handled::Yes);
    assert!((offset(&ui) - 168.0).abs() < 0.5, "a viewport less a line: {}", offset(&ui));
    key(&mut ui, Key::PageDown, none);
    assert!((offset(&ui) - 336.0).abs() < 0.5, "{}", offset(&ui));
    key(&mut ui, Key::PageUp, none);
    assert!((offset(&ui) - 168.0).abs() < 0.5, "{}", offset(&ui));
    let cmd = Modifiers { cmd: true, ..none };
    assert_eq!(key(&mut ui, Key::End, cmd), Handled::No, "a modifier is not a page key");
    assert_eq!(key(&mut ui, Key::End, none), Handled::Yes);
    assert!((offset(&ui) - 1800.0).abs() < 0.5, "the end: {}", offset(&ui));
    assert_eq!(key(&mut ui, Key::PageDown, none), Handled::No, "already at the end");

    // Focus inside a scroll area wins over where the pointer is; a scroll
    // area that cannot move that way (a sideways strip, or one whose rows
    // all fit) passes the key to the one around it.
    let mut ui = Ui::new(theme(), |_| {
        let strip = row().key("strip").height(40.0).scroll().children((0..10).map(|i| el().size(120.0, 40.0).fill(Tok::Raised).label(format!("tile {i}"))));
        let inner = column().key("inner").height(80.0).scroll().children((0..2).map(|i| el().height(40.0).fill(Tok::Sunken).label(format!("fits {i}")).focusable()));
        let rows = (0..50).map(|i| el().height(40.0).fill(Tok::Raised).label(format!("row {i}")));
        column()
            .fill_width()
            .fill_height()
            .child(column().key("list").height(200.0).scroll().child(strip).child(inner).children(rows))
            .child(el().height(80.0).fill(Tok::Sunken).label("below"))
    });
    ui.frame(W, H, DT);
    ui.input(Input::PointerMove { x: 50.0, y: 20.0 });
    assert_eq!(key(&mut ui, Key::PageDown, none), Handled::Yes);
    assert!((offset(&ui) - 168.0).abs() < 0.5, "the list, not the strip under the pointer: {}", offset(&ui));
    key(&mut ui, Key::Home, none);
    press_label(&mut ui, "fits 1");
    ui.input(Input::PointerMove { x: 50.0, y: 250.0 });
    assert_eq!(key(&mut ui, Key::End, none), Handled::Yes);
    assert!((offset(&ui) - 1920.0).abs() < 0.5, "the list around the focused row's: {}", offset(&ui));
    assert_eq!(key(&mut ui, Key::Home, none), Handled::Yes);
    assert!(offset(&ui).abs() < 0.5, "the start: {}", offset(&ui));

    // Focus in no scroll area leaves the key to the one under the pointer.
    let mut ui = Ui::new(theme(), |_| {
        let rows = (0..50).map(|i| el().height(40.0).fill(Tok::Raised).label(format!("row {i}")));
        column()
            .fill_width()
            .fill_height()
            .child(el().key("start").height(20.0).label("start").focusable())
            .child(column().key("list").height(200.0).scroll().children(rows))
    });
    ui.frame(W, H, DT);
    assert!(ui.focus_key("start"));
    assert_eq!(key(&mut ui, Key::PageDown, none), Handled::No, "the pointer is on nothing");
    ui.input(Input::PointerMove { x: 50.0, y: 100.0 });
    assert_eq!(key(&mut ui, Key::PageDown, none), Handled::Yes);
    assert!((offset(&ui) - 168.0).abs() < 0.5, "{}", offset(&ui));
}

/// A page names its scroll area (`page_keys`): the page keys and the arrows
/// move that one from anywhere in the page, its own sidebar's rows and the
/// stand-in beside it too, unless a field uses the key. Beside the page, and
/// in a page that fits, they are handed back.
#[test]
fn page_keys_and_arrows_move_the_scroll_area_a_page_names() {
    let view = |rows: usize| {
        move |cx: &mut Cx| {
            let draft = cx.state("draft", || "one\ntwo".to_string());
            let stop = |key: &'static str| el().key(key).height(20.0).label(key).focusable();
            let rail = column().key("rail").width(80.0).height(60.0).scroll().child(stop("tab")).children((0..9).map(|_| el().height(20.0)));
            let list = column().key("list").height(200.0).grow().scroll().child(stop("inside")).children((0..rows).map(|_| el().height(40.0)));
            let page = row().key("page").fill_width().page_keys("list").child(rail).child(list);
            column()
                .fill_width()
                .fill_height()
                .child(stop("beside"))
                .child(stop("stand-in").page_keys("page"))
                .child(page)
                .child(field(draft).key("text").multiline().height(40.0).page_keys("list"))
        }
    };
    let offset = |ui: &Ui| ui.scroll_state("list").unwrap().offset;
    let key = |ui: &mut Ui, key: Key| {
        let handled = ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false });
        for _ in 0..240 {
            ui.frame(W, H, DT);
        }
        handled
    };
    let mut ui = Ui::new(theme(), view(50));
    ui.frame(W, H, DT);
    for from in ["tab", "inside", "stand-in"] {
        assert!(ui.focus_key(from));
        assert_eq!(key(&mut ui, Key::Down), Handled::Yes, "{from}");
        let line = offset(&ui);
        assert!(line > 10.0 && line < 60.0, "a line: {line}");
        assert_eq!(key(&mut ui, Key::PageDown), Handled::Yes);
        assert!(offset(&ui) > line + 100.0);
        assert_eq!(key(&mut ui, Key::End), Handled::Yes);
        assert!((offset(&ui) - 1820.0).abs() < 0.5, "{}", offset(&ui));
        assert_eq!(key(&mut ui, Key::Down), Handled::No, "at the end");
        assert_eq!(key(&mut ui, Key::PageUp), Handled::Yes);
        assert_eq!(key(&mut ui, Key::Up), Handled::Yes);
        assert_eq!(key(&mut ui, Key::Home), Handled::Yes);
        assert!(offset(&ui).abs() < 0.5);
        assert_eq!(key(&mut ui, Key::Up), Handled::No, "at the start");
        assert_eq!(ui.focused_key(), Some(from), "focus stays");
    }
    assert!(ui.focus_key("text"));
    assert_eq!(key(&mut ui, Key::Down), Handled::Yes, "the caret's");
    assert!(offset(&ui).abs() < 0.5);
    assert!(ui.focus_key("beside"));
    for press in [Key::Down, Key::PageDown] {
        assert_eq!(key(&mut ui, press), Handled::No, "beside the page");
    }
    let mut fits = Ui::new(theme(), view(2));
    fits.frame(W, H, DT);
    assert!(fits.focus_key("tab"));
    assert_eq!(key(&mut fits, Key::Down), Handled::No);
}

/// A 200pt viewport over ten 40pt rows: it scrolls 200.
fn feed() -> El {
    column().key("feed").height(200.0).scroll().children((0..10).map(|i| el().key(i.to_string()).height(40.0)))
}

fn wheel(ui: &mut Ui, dy: f32) {
    scroll(ui, dy, true, ScrollPhase::Wheel);
    ui.frame(W, H, DT);
}

/// A page that left the tree comes back where it was, in its first frame,
/// and no further than it scrolls now. What moves it after that is the user.
#[test]
fn a_scroll_container_starts_where_it_is_told() {
    let mut ui = Ui::new(theme(), |cx: &mut Cx| {
        let from = cx.state("from", || Some(120.0f32)).get(cx);
        let set = cx.state("from", || None::<f32>);
        column()
            .fill_width()
            .on_key(move |act, press| {
                set.set(act, match press.key {
                    Key::Char('g') => None,
                    Key::Char('b') => Some(140.0),
                    _ => Some(5000.0),
                });
                Handled::Yes
            })
            .children(from.map(|from| feed().fill_width().scroll_from(from)))
    });
    let at = |ui: &Ui| ui.scroll_state("feed").map(|state| state.offset);
    let press = |ui: &mut Ui, key: char| {
        ui.input(Input::KeyDown { key: Key::Char(key), modifiers: Modifiers::NONE, repeat: false });
        ui.frame(W, H, DT);
    };
    ui.frame(W, H, DT);
    assert_eq!(at(&ui), Some(120.0));
    wheel(&mut ui, -30.0);
    assert_eq!(at(&ui), Some(150.0));
    press(&mut ui, 'b');
    assert_eq!(at(&ui), Some(150.0), "it is there already");
    press(&mut ui, 'g');
    assert_eq!(at(&ui), None);
    press(&mut ui, 'b');
    assert_eq!(at(&ui), Some(140.0));
    press(&mut ui, 'g');
    press(&mut ui, 'e');
    assert_eq!(at(&ui), Some(200.0), "its end");
}

#[test]
fn a_view_reads_where_its_scroll_container_is() {
    let seen = Rc::new(Cell::new(None));
    let edges = Rc::new(Cell::new(None));
    let (s, e) = (seen.clone(), edges.clone());
    let mut ui = Ui::new(theme(), move |cx: &mut Cx| {
        s.set(cx.scroll_state("feed"));
        e.set(cx.scroll_edges("feed"));
        assert_eq!(cx.scroll_state("no such scroller"), None);
        column().fill_width().fill_height().child(feed())
    });
    // Known in the first frame: the view is built again once it is laid out.
    ui.frame(W, H, DT);
    assert_eq!(seen.get(), Some(ScrollState { offset: 0.0, max: 200.0 }));
    assert_eq!(edges.get(), Some(ScrollEdges { before: false, after: true }));

    wheel(&mut ui, -80.0);
    assert_eq!(seen.get(), Some(ScrollState { offset: 80.0, max: 200.0 }));
    assert_eq!(edges.get(), Some(ScrollEdges { before: true, after: true }));
    assert_eq!(ui.scroll_state("feed"), seen.get(), "the host reads the same");

    wheel(&mut ui, -1000.0);
    assert_eq!(seen.get(), Some(ScrollState { offset: 200.0, max: 200.0 }));
    assert_eq!(edges.get(), Some(ScrollEdges { before: true, after: false }));

    wheel(&mut ui, 1000.0);
    assert_eq!(seen.get(), Some(ScrollState { offset: 0.0, max: 200.0 }));
    assert_eq!(edges.get(), Some(ScrollEdges { before: false, after: true }));
    assert_eq!(ui.scroll_state("no such scroller"), None);
}

#[test]
fn scroll_indicators_follow_both_edges_without_rebuilding_the_list() {
    let builds = Rc::new(Cell::new(0));
    let counted = builds.clone();
    let mut ui = Ui::new(theme(), move |_| {
        counted.set(counted.get() + 1);
        column().fill_width().fill_height().child(feed())
            .child(el().size(17.0, 1.0).fill(Tok::Raised).scroll_indicator("feed", ScrollEdge::Before))
            .child(el().size(19.0, 1.0).fill(Tok::Raised).scroll_indicator("feed", ScrollEdge::After))
    });
    let indicators = |ui: &Ui| ui.scene().prims.iter().filter_map(|p| match p {
        secant::scene::Prim::Quad(q) if q.rect[3] == 1.0 => Some(q.rect[2] as i32),
        _ => None,
    }).collect::<Vec<_>>();
    ui.frame(W, H, DT);
    let initial = builds.get();
    assert_eq!(indicators(&ui), vec![19]);
    wheel(&mut ui, -50.0);
    assert_eq!(indicators(&ui), vec![17, 19]);
    wheel(&mut ui, -500.0);
    assert_eq!(indicators(&ui), vec![17]);
    wheel(&mut ui, 500.0);
    assert_eq!(indicators(&ui), vec![19]);
    assert_eq!(initial, builds.get());
}

#[test]
fn reading_the_edges_builds_only_when_one_flips() {
    let builds = Rc::new(Cell::new(0));
    let counted = builds.clone();
    let mut ui = Ui::new(theme(), move |cx: &mut Cx| {
        counted.set(counted.get() + 1);
        let _ = cx.scroll_edges("feed");
        column().fill_width().fill_height().child(feed())
    });
    ui.frame(W, H, DT);
    let mut expect = builds.get();

    wheel(&mut ui, -50.0);
    expect += 1;
    assert_eq!(builds.get(), expect, "the top edge appeared");
    wheel(&mut ui, -50.0);
    wheel(&mut ui, -50.0);
    assert_eq!(builds.get(), expect, "between the ends nothing flips");
    wheel(&mut ui, -1000.0);
    expect += 1;
    assert_eq!(builds.get(), expect, "the bottom edge went");
    wheel(&mut ui, -10.0);
    assert_eq!(builds.get(), expect, "already at the end");
}

#[test]
fn a_rubber_band_reads_as_the_end() {
    let builds = Rc::new(Cell::new(0));
    let counted = builds.clone();
    let mut ui = Ui::new(theme(), move |cx: &mut Cx| {
        counted.set(counted.get() + 1);
        let _ = cx.scroll_edges("feed");
        column().fill_width().fill_height().child(feed())
    });
    ui.frame(W, H, DT);
    let before = builds.get();

    // Pull down past the top with a finger.
    scroll(&mut ui, 60.0, true, ScrollPhase::Began);
    ui.frame(W, H, DT);
    let raw = ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["path"] == "root/feed").unwrap()["scroll"]["offset"][1]
        .as_f64()
        .unwrap();
    assert!(raw < 0.0, "really past the top: {raw}");
    assert_eq!(ui.scroll_state("feed"), Some(ScrollState { offset: 0.0, max: 200.0 }));
    assert_eq!(builds.get(), before, "overscroll flips nothing");
}

/// A memoized reader that is skipped keeps its read: a later flip still
/// builds it.
#[test]
fn a_memoized_reader_still_hears_about_its_edges() {
    #[derive(Clone, Default)]
    struct Other(u32);
    let edges = Rc::new(Cell::new(None));
    let runs = Rc::new(Cell::new(0));
    let (e, r) = (edges.clone(), runs.clone());
    let mut ui = Ui::new(theme(), move |cx: &mut Cx| {
        let _ = cx.read::<Other>();
        let (e, r) = (e.clone(), r.clone());
        let hairline = cx.memo("hairline", (), move |cx, _| {
            r.set(r.get() + 1);
            e.set(cx.scroll_edges("feed"));
            el().size(10.0, 1.0)
        });
        column().fill_width().fill_height().child(hairline).child(feed())
    });
    ui.frame(W, H, DT);
    let settled = runs.get();

    // Another build, which skips the memo.
    ui.update::<Other>(|other| other.0 += 1);
    ui.frame(W, H, DT);
    assert_eq!(runs.get(), settled, "skipped");

    wheel(&mut ui, -50.0);
    assert_eq!(runs.get(), settled + 1, "the flip reached it");
    assert_eq!(edges.get(), Some(ScrollEdges { before: true, after: true }));
}

/// A scroll area shows a scrollbar while its content moves and for a moment
/// after, then fades it and stops asking for frames: a thumb at its edge
/// as long as the viewport is of the content (never shorter than 24), as
/// far along as the offset is.
#[test]
fn a_scrollbar_shows_while_scrolling_and_fades_after() {
    let mut ui = ui();
    let thumbs = |ui: &Ui| ui.scene().quads().filter(|q| q.rect[2] == 3.0 && q.color[3] > 0.0).map(|q| (q.rect, q.color[3])).collect::<Vec<_>>();
    for _ in 0..10 {
        ui.frame(W, H, DT);
    }
    assert!(thumbs(&ui).is_empty(), "none before anything moved");
    ui.input(Input::PointerMove { x: 50.0, y: 100.0 });
    ui.input(Input::KeyDown { key: Key::PageDown, modifiers: Modifiers::NONE, repeat: false });
    for _ in 0..60 {
        ui.frame(W, H, DT);
    }
    let shown = thumbs(&ui);
    assert_eq!(shown.len(), 1, "one thumb: {shown:?}");
    let (rect, _) = shown[0];
    let along = 168.0 / 1800.0 * (196.0 - 24.0);
    assert!((rect[0] - 295.0).abs() < 0.01 && (rect[3] - 24.0).abs() < 0.01, "at the right edge, 24 long: {rect:?}");
    assert!((rect[1] - (2.0 + along)).abs() < 0.5, "as far along as the offset: {rect:?}");
    // Over the list's rows.
    let quads: Vec<_> = ui.scene().quads().map(|q| q.rect).collect();
    let thumb = quads.iter().position(|r| *r == rect).unwrap();
    let last_row = quads.iter().rposition(|r| r[3] == 40.0).unwrap();
    assert!(last_row < thumb, "drawn after the rows: {last_row} {thumb}");
    // Still for a while (the glide settles, then 0.8 s shown, 0.25 s fading).
    let mut faded_at = None;
    let mut still_and_shown = 0;
    for i in 0..360 {
        let before = offset(&ui);
        ui.frame(W, H, DT);
        if faded_at.is_none() && thumbs(&ui).is_empty() {
            faded_at = Some(i);
        }
        if faded_at.is_none() && offset(&ui) == before {
            still_and_shown += 1;
            assert!(ui.wake_in().is_some(), "frames asked for while it shows, to fade it");
        }
    }
    assert!(still_and_shown > 60, "it shows on after the content stops: {still_and_shown} frames");
    let faded_at = faded_at.expect("faded") as f32 * DT;
    assert!(faded_at > 0.8 && faded_at < 2.0, "shown a moment, then faded: {faded_at:.2} s");
    assert!(ui.wake_in().is_none(), "and no more frames asked for");
}

/// A scrollbar that holds still before it fades asks for one frame, when the
/// fade starts, however late the host is, and then for every frame of it.
#[test]
fn a_scrollbar_holds_without_frames_until_it_fades() {
    let mut ui = ui();
    let alpha = |ui: &Ui| ui.scene().quads().find(|q| q.rect[2] == 3.0 && q.color[3] > 0.0).map(|q| q.color[3]);
    ui.frame(W, H, DT);
    ui.input(Input::PointerMove { x: 150.0, y: 100.0 });
    ui.input(Input::Scroll { x: 150.0, y: 100.0, dx: 0.0, dy: -120.0, precise: false, phase: ScrollPhase::Wheel });
    ui.frame(W, H, DT);
    while ui.wake_in() == Some(0.0) {
        ui.frame(W, H, DT);
    }
    let shown = alpha(&ui).expect("shown once the glide is done");
    let wait = ui.wake_in().expect("the fade is still to come");
    assert!(wait > 0.7 && wait <= 0.8, "one wake, when the fade starts: {wait}");
    ui.frame(W, H, wait + 0.1);
    assert_eq!(alpha(&ui), Some(shown), "a late host starts the fade from its start");
    let mut fading = 0;
    while ui.wake_in() == Some(0.0) {
        ui.frame(W, H, DT);
        fading += 1;
    }
    assert!((28..=32).contains(&fading), "a quarter of a second of fade: {fading} frames");
    assert_eq!((alpha(&ui), ui.wake_in()), (None, None));
}

/// The pointer over a scroll area's scrollbar strip shows the scrollbar
/// and keeps it shown, asking for no frames to do so; leaving lets it fade.
/// Its thumb drags the content, a press on the track beside the thumb
/// pages toward the press, and neither reaches the rows under the strip.
#[test]
fn a_scrollbar_shows_under_the_pointer_drags_and_pages() {
    let mut ui = ui();
    let thumb = |ui: &Ui| ui.scene().quads().find(|q| q.rect[2] == 3.0 && q.color[3] > 0.0).map(|q| q.rect);
    let settle = |ui: &mut Ui| {
        for _ in 0..240 {
            ui.frame(W, H, DT);
        }
    };
    settle(&mut ui);
    assert_eq!(thumb(&ui), None);
    ui.input(Input::PointerMove { x: 295.0, y: 100.0 });
    settle(&mut ui);
    assert!(thumb(&ui).is_some(), "shown while the pointer is over its strip");
    assert!(ui.wake_in().is_none(), "kept shown without frames");
    ui.input(Input::PointerMove { x: 150.0, y: 100.0 });
    ui.frame(W, H, DT);
    assert!(ui.wake_in().is_some(), "fading once the pointer leaves");
    settle(&mut ui);
    assert_eq!(thumb(&ui), None, "faded");

    // Take the thumb by its middle and drag it half its room down.
    ui.input(Input::PointerMove { x: 295.0, y: 14.0 });
    ui.frame(W, H, DT);
    assert_eq!(ui.input(Input::PointerDown { x: 295.0, y: 14.0 }), Handled::Yes);
    ui.input(Input::PointerMove { x: 295.0, y: 14.0 + 86.0 });
    ui.frame(W, H, DT);
    assert!((offset(&ui) - 900.0).abs() < 1.0, "half the room is half the content: {}", offset(&ui));
    ui.input(Input::PointerMove { x: 10.0, y: 400.0 });
    ui.frame(W, H, DT);
    assert!((offset(&ui) - 1800.0).abs() < 1.0, "held past the end, the end: {}", offset(&ui));
    assert_eq!(ui.input(Input::PointerUp { x: 10.0, y: 400.0 }), Handled::Yes);
    ui.input(Input::PointerMove { x: 295.0, y: 100.0 });
    ui.input(Input::PointerMove { x: 295.0, y: 20.0 });
    ui.frame(W, H, DT);
    // The thumb is at the bottom now: a press above it pages up.
    assert_eq!(ui.input(Input::PointerDown { x: 295.0, y: 20.0 }), Handled::Yes);
    ui.input(Input::PointerUp { x: 295.0, y: 20.0 });
    settle(&mut ui);
    assert!((offset(&ui) - (1800.0 - 168.0)).abs() < 0.5, "a page toward the press: {}", offset(&ui));
    assert!(ui.read::<Rows>().picked.is_empty(), "no row was pressed: {:?}", ui.read::<Rows>().picked);
}

#[test]
fn shared_scroll_window_rides_overscan_and_refills_before_paint() {
    let builds = Rc::new(Cell::new(0));
    let window = Rc::new(Cell::new((0.0, 0.0)));
    let (n, seen) = (builds.clone(), window.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        n.set(n.get() + 1);
        let range = cx.scroll_window("feed", 80.0);
        seen.set((range.start, range.end));
        stack().fill_width().fill_height().child(column().key("feed").fill_height().fill_width().scroll().child(el().height(2000.0)))
    });
    ui.frame(W, H, DT);
    assert_eq!(window.get(), (0.0, H + 80.0));
    let start = builds.get();
    wheel(&mut ui, -35.0);
    assert_eq!(builds.get(), start);
    wheel(&mut ui, -900.0);
    assert_eq!(window.get(), (855.0, 935.0 + H + 80.0));
    wheel(&mut ui, 25.0);
    assert_eq!(builds.get(), start + 1);
    ui.frame(W, H + 100.0, DT);
    assert_eq!(window.get(), (830.0, 910.0 + H + 180.0));
    wheel(&mut ui, 900.0);
    assert_eq!(window.get(), (0.0, 10.0 + H + 80.0));
}

/// A row that moves out of sight in a list asks for no frame of its own, but
/// moves on, and is there soon; one in sight asks for every frame.
#[test]
fn rows_out_of_sight_move_without_frames() {
    #[derive(Clone, Copy, Default)]
    struct Lit(usize);
    let mut ui = Ui::new(theme(), |cx| {
        let lit = cx.read::<Lit>().0;
        column().key("list").fill_width().height(200.0).scroll().children((1..40usize).map(|i| {
            row().key(format!("row {i}")).height(40.0).fill(Tok::Raised).translate(if lit == i { 100.0 } else { 0.0 }, 0.0).animate(Spring::new(0.4, 0.0))
        }))
    });
    ui.frame(W, H, DT);
    let light = |ui: &mut Ui, row: usize| {
        ui.provide(Lit(row));
        let mut frames = 0;
        loop {
            ui.frame(W, H, DT);
            frames += 1;
            if ui.wake_in() != Some(0.0) {
                return frames;
            }
        }
    };
    let seen = light(&mut ui, 1);
    assert!(seen > 20, "in sight, it is drawn all the way: {seen}, {:?}", ui.wake_in());
    light(&mut ui, 0);
    assert_eq!(light(&mut ui, 30), 1, "out of sight, one frame for the change");
    for wakes in 1.. {
        let Some(wait) = ui.wake_in() else { break };
        assert!(wait > 0.1 && wakes < 5, "wake {wakes} in {wait} s");
        ui.frame(W, H, wait);
    }
}

/// A list that scrolls under a still pointer changes what is hovered, while
/// it moves and where it comes to rest, though nothing is rebuilt for it.
#[test]
fn what_scrolls_under_a_still_pointer_is_hovered() {
    let over: Rc<Cell<Option<usize>>> = Rc::default();
    let told = over.clone();
    let mut ui = Ui::new(theme(), move |_| {
        column().key("list").fill_width().height(200.0).scroll().children((0..40usize).map(|i| {
            let told = told.clone();
            row().key(i).height(40.0).on_hover(move |_, on| {
                if on {
                    told.set(Some(i));
                } else if told.get() == Some(i) {
                    told.set(None);
                }
            })
        }))
    });
    let settle = |ui: &mut Ui| {
        for _ in 0..600 {
            ui.frame(W, H, DT);
        }
    };
    settle(&mut ui);
    ui.input(Input::PointerMove { x: 50.0, y: 100.0 });
    settle(&mut ui);
    assert_eq!(over.get(), Some(2));
    // A wheel's step glides there; a trackpad's is there at once.
    for (precise, dy, row) in [(false, -3.0, None), (true, -80.0, None), (true, 4000.0, Some(2))] {
        ui.input(Input::Scroll { x: 50.0, y: 100.0, dx: 0.0, dy, precise, phase: ScrollPhase::Wheel });
        settle(&mut ui);
        if let Some(row) = row {
            assert_eq!(over.get(), Some(row));
        } else {
            assert!(over.get() > Some(2), "{:?}", over.get());
        }
        // The same row a pointer that moves a hair finds.
        let still = over.get();
        ui.input(Input::PointerMove { x: 50.5, y: 100.0 });
        settle(&mut ui);
        assert_eq!(over.get(), still);
    }
}
