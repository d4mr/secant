//! Drag and drop within a surface: threshold, preview, typed targets,
//! autoscroll, sortable lists with spring displacement, cancel.

use secant::prelude::*;
use secant::{Ghost, Sorting, reorder};

const DT: f32 = 1.0 / 120.0;
const W: f32 = 300.0;
const H: f32 = 300.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Debug, PartialEq)]
struct Card(u32);

#[derive(Clone, Default)]
struct Log(Vec<String>);

fn log(act: &mut Act, entry: impl Into<String>) {
    let entry = entry.into();
    act.update::<Log>(|l| l.0.push(entry));
}

fn board(cx: &mut Cx) -> El {
    let dragging = cx.dragging::<Card>();
    stack()
        .size(W, H)
        .child(
            el().offset(150.0, 0.0)
                .size(150.0, 150.0)
                .fill(Tok::Sunken)
                .label("bin")
                .on_drag_enter::<Card>(|act| log(act, "enter"))
                .on_drag_leave::<Card>(|act| log(act, "leave"))
                .on_drag_over::<Card>(|act, p| log(act, format!("over {:.0},{:.0}", p.local.0, p.local.1)))
                .on_drop::<Card>(|act, card, p| log(act, format!("drop {} at {:.0},{:.0}", card.0, p.local.0, p.local.1))),
        )
        .child(
            el().offset(150.0, 150.0)
                .size(150.0, 150.0)
                .fill(Tok::Sunken)
                .label("wrong type")
                .on_drop::<String>(|act, _, _| log(act, "dropped a string")),
        )
        .child(
            el().offset(10.0, 10.0)
                .size(40.0, 40.0)
                .fill(Tok::Raised)
                .label(if dragging.is_some() { "card (dragging)" } else { "card" })
                .on_press(|act| log(act, "press"))
                .draggable(Card(7))
                .drag_preview(|| el().size(40.0, 40.0).fill(Paint::rgb8(255, 0, 0)).label("preview")),
        )
}

fn new(view: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(theme(), view);
    ui.frame(W, H, DT);
    ui
}

fn take(ui: &mut Ui) -> Vec<String> {
    ui.frame(W, H, DT);
    let out = ui.read::<Log>().0.clone();
    ui.provide(Log::default());
    ui.frame(W, H, DT);
    out
}

fn moves(ui: &mut Ui, path: &[(f32, f32)]) {
    for &(x, y) in path {
        ui.input(Input::PointerMove { x, y });
        ui.frame(W, H, DT);
    }
}

#[test]
fn a_small_wobble_is_still_a_press() {
    let mut ui = new(board);
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    moves(&mut ui, &[(22.0, 22.0)]);
    assert!(ui.find_label("card").is_some(), "under the threshold nothing is dragged");
    ui.input(Input::PointerUp { x: 22.0, y: 22.0 });
    assert_eq!(take(&mut ui), ["press"]);
}

#[test]
fn a_drag_carries_its_payload_to_typed_targets() {
    let mut ui = new(board);
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    moves(&mut ui, &[(30.0, 30.0)]);
    assert!(ui.find_label("card (dragging)").is_some(), "views see the drag");
    assert_eq!(ui.cursor(), Cursor::Grabbing);
    // The preview is held where it was grabbed (10, 10 into the card),
    // above everything.
    assert_eq!(ui.rect_of("root/__drag").unwrap()[..2], [20.0, 20.0]);
    moves(&mut ui, &[(200.0, 50.0), (210.0, 60.0)]);
    assert_eq!(ui.rect_of("root/__drag").unwrap()[..2], [200.0, 50.0]);
    let last = ui.scene().quads().last().unwrap().color;
    assert_eq!(last, [1.0, 0.0, 0.0, 1.0], "the preview is drawn last");
    moves(&mut ui, &[(200.0, 200.0)]);
    ui.input(Input::PointerUp { x: 200.0, y: 200.0 });
    let got = take(&mut ui);
    assert_eq!(got, ["enter", "over 50,50", "over 60,60", "leave"], "a target for another type hears nothing");
    // Again, dropped on the bin.
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    moves(&mut ui, &[(200.0, 50.0)]);
    ui.input(Input::PointerUp { x: 200.0, y: 50.0 });
    let got = take(&mut ui);
    assert_eq!(got, ["enter", "over 50,50", "drop 7 at 50,50", "leave"]);
    assert!(ui.find_label("card").is_some(), "the drag ended");
    assert!(ui.rect_of("root/__drag").is_none(), "and its preview went");
}

#[test]
fn escape_cancels_a_drag() {
    let mut ui = new(board);
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    moves(&mut ui, &[(200.0, 50.0)]);
    assert_eq!(ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false }), Handled::Yes);
    ui.input(Input::PointerUp { x: 200.0, y: 50.0 });
    assert_eq!(take(&mut ui), ["enter", "over 50,50", "leave"]);
}

#[derive(Clone, Default)]
struct Items(Vec<String>);

fn list(cx: &mut Cx) -> El {
    let items = cx.read::<Items>().0.clone();
    let shown = reorder(&items, cx.sorting("items"));
    let rows = each(cx, shown, |s| s.clone(), |_, s| {
        el().height(20.0).fill_width().fill(Tok::Raised).label(s).animate(motion::SNAPPY).child(el().size(5.0, 5.0))
    });
    column()
        .size(100.0, 100.0)
        .scroll()
        .sortable("items")
        .children(rows)
        .on_reorder(|act, from, to| {
            log(act, format!("reorder {from} {to}"));
            act.update::<Items>(|i| {
                let moved = i.0.remove(from);
                i.0.insert(to, moved);
            })
        })
}

#[test]
fn a_sortable_list_reorders_with_springs() {
    let mut ui = Ui::new(theme(), list);
    ui.provide(Items((0..10).map(|i| format!("item {i}")).collect()));
    ui.frame(W, H, DT);
    // Grab item 0 at its middle and drag it down past items 1 and 2.
    ui.input(Input::PointerDown { x: 50.0, y: 10.0 });
    moves(&mut ui, &[(50.0, 20.0), (50.0, 40.0), (50.0, 65.0)]);
    let dragged = ui.rect_of("root/item 0").unwrap();
    assert_eq!(dragged[1], 55.0, "the dragged item follows the pointer");
    assert_eq!(ui.rect_of("root/item 0/#0").unwrap()[1], 55.0, "and its contents with it");
    // The others moved up out of its way, with springs (not instantly).
    let item1 = ui.rect_of("root/item 1").unwrap()[1];
    assert!(item1 < 20.0 && item1 > 0.0, "item 1 is on its way up: {item1}");
    for _ in 0..60 {
        ui.input(Input::PointerMove { x: 50.0, y: 65.0 });
        ui.frame(W, H, DT);
    }
    assert_eq!(ui.rect_of("root/item 1").unwrap()[1], 0.0);
    assert_eq!(ui.rect_of("root/item 2").unwrap()[1], 20.0);
    ui.input(Input::PointerUp { x: 50.0, y: 65.0 });
    assert_eq!(take(&mut ui), ["reorder 0 2"], "its middle passed item 2's middle, not item 3's");
    assert_eq!(ui.read::<Items>().0[..3], ["item 1", "item 2", "item 0"]);
    // Released, it springs into its slot from where it was.
    let y = ui.rect_of("root/item 0").unwrap()[1];
    assert!(y > 41.0 && y < 55.0, "springing home from where it was dropped: {y}");
    ui.settle(W, H, DT, 600);
    assert_eq!(ui.rect_of("root/item 0").unwrap()[1], 40.0);
    // Dragged away and back: no reorder.
    ui.input(Input::PointerDown { x: 50.0, y: 50.0 });
    moves(&mut ui, &[(50.0, 80.0), (50.0, 50.0)]);
    ui.input(Input::PointerUp { x: 50.0, y: 50.0 });
    assert!(take(&mut ui).is_empty());
}

#[test]
fn dragging_near_a_scroll_edge_scrolls() {
    let mut ui = Ui::new(theme(), list);
    ui.provide(Items((0..10).map(|i| format!("item {i}")).collect()));
    ui.frame(W, H, DT);
    ui.input(Input::PointerDown { x: 50.0, y: 10.0 });
    moves(&mut ui, &[(50.0, 30.0), (50.0, 97.0)]);
    let offset = |ui: &Ui| {
        let tree = ui.tree_json();
        tree["nodes"][0]["scroll"]["offset"][1].as_f64().unwrap()
    };
    let before = offset(&ui);
    for _ in 0..30 {
        ui.frame(W, H, DT);
    }
    let after = offset(&ui);
    assert!(after > before + 20.0, "{before} -> {after}");
    // Away from the edge it stops.
    moves(&mut ui, &[(50.0, 50.0)]);
    let still = offset(&ui);
    for _ in 0..10 {
        ui.frame(W, H, DT);
    }
    assert_eq!(offset(&ui), still);
    // The drop lands where it was shown, deep in the list.
    ui.input(Input::PointerUp { x: 50.0, y: 50.0 });
    let got = take(&mut ui);
    assert!(got.len() == 1 && got[0].starts_with("reorder 0 "), "{got:?}");
    assert!(!got[0].ends_with(" 2"), "{got:?}");
}

#[test]
fn reorder_is_a_plain_helper() {
    assert_eq!(reorder(&[1, 2, 3, 4], Some(Sorting { from: 3, to: 0 })), [4, 1, 2, 3]);
    assert_eq!(reorder(&[1, 2], Some(Sorting { from: 9, to: 0 })), [1, 2], "out of range does nothing");
    assert_eq!(reorder(&[1, 2], Some(Sorting { from: 0, to: 99 })), [2, 1]);
}

/// Twelve 40-point tiles in a 4-wide wrapping row: a grid.
fn grid(cx: &mut Cx) -> El {
    let items = cx.read::<Items>().0.clone();
    let shown = reorder(&items, cx.sorting("grid"));
    let tiles = each(cx, shown, |s| s.clone(), |_, s| el().size(40.0, 40.0).fill(Tok::Raised).label(s).animate(motion::SNAPPY));
    row().width(160.0).wrap().sortable("grid").children(tiles).on_reorder(|act, from, to| {
        log(act, format!("reorder {from} {to}"));
        act.update::<Items>(|i| {
            let moved = i.0.remove(from);
            i.0.insert(to, moved);
        })
    })
}

/// A wrapping sortable row sorts in reading order: a tile dragged down a
/// line and to the side follows the pointer both ways and lands at the
/// slot under it.
#[test]
fn a_wrapping_sortable_row_is_a_grid() {
    let mut ui = Ui::new(theme(), grid);
    ui.provide(Items((0..12).map(|i| format!("t{i}")).collect()));
    ui.frame(W, H, DT);
    assert_eq!(ui.rect_of("root/t5").unwrap()[..2], [40.0, 40.0], "four to a line");
    // Grab t0 at its middle and carry its middle just past the middle of
    // the second line's third slot.
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    moves(&mut ui, &[(30.0, 30.0), (70.0, 50.0), (110.0, 60.0)]);
    assert_eq!(ui.rect_of("root/t0").unwrap()[..2], [90.0, 40.0], "it follows the pointer in x and y");
    for _ in 0..60 {
        ui.input(Input::PointerMove { x: 110.0, y: 60.0 });
        ui.frame(W, H, DT);
    }
    assert_eq!(ui.rect_of("root/t4").unwrap()[..2], [120.0, 0.0], "t4 moved up a line to make room");
    ui.input(Input::PointerUp { x: 110.0, y: 60.0 });
    assert_eq!(take(&mut ui), ["reorder 0 6"], "dropped on the second line's third slot");
    assert_eq!(ui.read::<Items>().0[..7], ["t1", "t2", "t3", "t4", "t5", "t6", "t0"]);
}

#[derive(Clone, Default)]
struct Wide(bool);

/// A ghost is built as a view: it reads the drag's source (its box and
/// where it was taken) and state, is built again when they change, and
/// follows the pointer across only as far as it says (`follow_x`), from
/// the source's own left edge.
#[test]
fn a_ghost_is_a_view_that_follows_across_as_far_as_it_says() {
    let mut ui = new(|_| {
        stack().size(W, H).child(
            el().key("the-row").offset(20.0, 30.0).size(100.0, 20.0).fill(Tok::Raised).label("row").draggable(Card(1)).drag_ghost(|cx| {
                let source = cx.drag_source().expect("the drag's source");
                assert!(source.path.ends_with("/the-row"), "its path names it: {}", source.path);
                let wide = cx.read::<Wide>().0;
                let label = format!("ghost {:.0},{:.0} {:.0}x{:.0} took {:.0},{:.0}", source.rect[0], source.rect[1], source.rect[2], source.rect[3], source.grab.0, source.grab.1);
                Ghost::new(el().size(if wide { 60.0 } else { 100.0 }, 20.0).fill(Tok::Accent).label(label)).follow_x(if wide { 0.5 } else { 0.0 })
            }),
        )
    });
    let ghost = |ui: &Ui| {
        let tree = ui.tree_json();
        let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"].as_str().is_some_and(|l| l.starts_with("ghost"))).cloned().expect("the ghost");
        (n["label"].as_str().unwrap().to_string(), ui.rect_of(n["path"].as_str().unwrap()).unwrap())
    };
    ui.input(Input::PointerMove { x: 30.0, y: 40.0 });
    ui.input(Input::PointerDown { x: 30.0, y: 40.0 });
    moves(&mut ui, &[(40.0, 60.0), (90.0, 120.0)]);
    let (label, at) = ghost(&ui);
    assert_eq!(label, "ghost 20,30 100x20 took 10,10");
    assert_eq!([at[0], at[1]], [20.0, 110.0], "held at the source's left, the pointer's height");
    // State it read changed: built again, now half way across.
    ui.update::<Wide>(|w| w.0 = true);
    ui.frame(W, H, DT);
    let (_, at) = ghost(&ui);
    assert_eq!([at[0], at[1], at[2]], [20.0 + 0.5 * (80.0 - 20.0), 110.0, 60.0], "half way across to where the pointer holds it");
    ui.input(Input::PointerUp { x: 90.0, y: 120.0 });
    ui.frame(W, H, DT);
}

/// A strip with a lane for cards (x 0..100, 56 points of reach), a card in
/// it, and a page beside it that takes cards.
fn lane_board(cx: &mut Cx) -> El {
    let off = cx.drag_off_lane();
    stack()
        .size(W, H)
        .child(el().left(0.0).top(0.0).size(100.0, 1.0).pass_through().drag_lane::<Card>(56.0))
        .child(el().left(0.0).top(100.0).size(100.0, 20.0).fill(Tok::Raised).label("card").draggable(Card(1)))
        .child(el().left(0.0).top(200.0).size(100.0, 20.0).label("row").on_drag_over::<Card>(|act, p| log(act, format!("row {:.1}", p.x))))
        .child(el().left(150.0).top(0.0).size(150.0, H).label("page").on_drag_over::<Card>(|act, _| log(act, "page")))
        .child(el().left(0.0).top(280.0).size(10.0, 10.0).label(if off { "off" } else { "on" }))
}

/// A drag begun in a lane finds its targets with the pointer held in the
/// lane across, up to its reach past the edge; past it the drag is free
/// (the page takes it) until the pointer comes back inside the edge.
#[test]
fn a_lane_holds_a_drag_until_it_goes_past_its_reach() {
    let mut ui = new(lane_board);
    ui.input(Input::PointerMove { x: 50.0, y: 110.0 });
    ui.input(Input::PointerDown { x: 50.0, y: 110.0 });
    moves(&mut ui, &[(50.0, 150.0), (140.0, 210.0)]);
    let log = take(&mut ui);
    assert!(log.iter().any(|l| l == "row 99.5"), "held in the lane, at its edge: {log:?}");
    assert!(!log.iter().any(|l| l == "page"), "{log:?}");
    assert!(ui.find_label("on").is_some());
    moves(&mut ui, &[(170.0, 210.0)]);
    let log = take(&mut ui);
    assert!(log.iter().any(|l| l == "page"), "past its reach, free: {log:?}");
    assert!(ui.find_label("off").is_some());
    // Back short of the reach but outside the edge: still free.
    moves(&mut ui, &[(120.0, 210.0)]);
    let log = take(&mut ui);
    assert!(!log.iter().any(|l| l.starts_with("row")), "{log:?}");
    assert!(ui.find_label("off").is_some());
    moves(&mut ui, &[(90.0, 210.0)]);
    let log = take(&mut ui);
    assert!(log.iter().any(|l| l == "row 90.0"), "inside the edge, held again: {log:?}");
    assert!(ui.find_label("on").is_some());
    ui.input(Input::PointerUp { x: 90.0, y: 210.0 });
    ui.frame(W, H, DT);
}

#[test]
fn a_deliberate_pull_releases_the_lane_and_a_smaller_return_recaptures_it() {
    let mut ui = new(|cx| {
        let off = cx.drag_off_lane();
        stack().size(W, H)
            .child(el().left(0.).top(0.).size(200., 1.).drag_lane::<Card>(16.).lane_breakout(36., 14.))
            .child(el().left(0.).top(100.).size(200., 20.).draggable(Card(1)))
            .child(el().size(1., 1.).label(if off { "off" } else { "on" }))
    });
    ui.input(Input::PointerDown { x: 50., y: 110. });
    for (x, label) in [(70., "on"), (88., "off"), (77., "off"), (63., "on")] {
        moves(&mut ui, &[(x, 150.)]);
        assert!(ui.find_label(label).is_some(), "x={x}");
    }
}

/// A ghost kept `within` a band never leaves it, however far the pointer
/// goes; an infinite extent holds nothing on that axis.
#[test]
fn a_ghost_within_a_band_stays_in_it() {
    let mut ui = new(|_| {
        stack().size(W, H).child(
            el().left(20.0).top(100.0).size(100.0, 20.0).fill(Tok::Raised).label("row").draggable(Card(1)).drag_ghost(|_| {
                Ghost::new(el().size(100.0, 20.0).fill(Tok::Accent).label("ghost")).within([f32::NEG_INFINITY, 50.0, f32::INFINITY, 150.0])
            }),
        )
    });
    let ghost = |ui: &Ui| {
        let tree = ui.tree_json();
        let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"].as_str() == Some("ghost")).cloned().expect("the ghost");
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()
    };
    ui.input(Input::PointerMove { x: 30.0, y: 110.0 });
    ui.input(Input::PointerDown { x: 30.0, y: 110.0 });
    moves(&mut ui, &[(30.0, 90.0), (30.0, 10.0)]);
    assert_eq!(ghost(&ui)[1], 50.0, "held at the band's top");
    moves(&mut ui, &[(250.0, 290.0)]);
    let at = ghost(&ui);
    assert_eq!(at[1] + at[3], 200.0, "held at the band's bottom");
    assert_eq!(at[0], 240.0, "free across");
    ui.input(Input::PointerUp { x: 250.0, y: 290.0 });
    ui.frame(W, H, DT);
}

/// An infinite-reach lane never lets a drag go off-lane, and a finite
/// `within` band clamps narrower ghosts to its edges and centres an
/// oversized ghost symmetrically.
#[test]
fn an_infinite_lane_and_finite_within_keep_a_ghost_in_its_strip() {
    let mut ui = new(|cx| {
        let off = cx.drag_off_lane();
        stack()
            .size(W, H)
            .child(el().left(10.0).top(0.0).size(100.0, 1.0).pass_through().drag_lane::<Card>(f32::INFINITY))
            .child(
                el().left(20.0).top(100.0).size(40.0, 20.0).fill(Tok::Raised).label("tile").draggable(Card(1)).drag_ghost(|_| {
                    Ghost::new(el().size(40.0, 20.0).fill(Tok::Accent).label("ghost")).within([10.0, 50.0, 100.0, 150.0])
                }),
            )
            .child(
                el().left(10.0).top(140.0).size(100.0, 20.0).fill(Tok::Raised).label("wide").draggable(Card(2)).drag_ghost(|_| {
                    Ghost::new(el().size(104.0, 20.0).translate(-2.0, 0.0).fill(Tok::Accent).label("wide-ghost")).within([10.0, 50.0, 100.0, 150.0])
                }),
            )
            .child(el().left(0.0).top(280.0).size(10.0, 10.0).label(if off { "off" } else { "on" }))
    });
    let ghost = |ui: &Ui, label: &str| {
        let tree = ui.tree_json();
        let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"].as_str() == Some(label)).cloned().expect("the ghost");
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()
    };
    ui.input(Input::PointerMove { x: 40.0, y: 110.0 });
    ui.input(Input::PointerDown { x: 40.0, y: 110.0 });
    moves(&mut ui, &[(40.0, 130.0), (290.0, 130.0)]);
    let at = ghost(&ui, "ghost");
    assert_eq!(at[0] + at[2], 110.0, "clamped to the strip's right edge");
    assert!(ui.find_label("on").is_some(), "infinite reach stays on-lane");
    moves(&mut ui, &[(-50.0, 130.0)]);
    assert_eq!(ghost(&ui, "ghost")[0], 10.0, "clamped to the strip's left edge");
    ui.input(Input::PointerUp { x: -50.0, y: 130.0 });
    ui.frame(W, H, DT);
    // An oversized lifted row centres symmetrically inside the strip.
    ui.input(Input::PointerMove { x: 50.0, y: 150.0 });
    ui.input(Input::PointerDown { x: 50.0, y: 150.0 });
    moves(&mut ui, &[(50.0, 170.0), (250.0, 170.0)]);
    let at = ghost(&ui, "wide-ghost");
    assert_eq!(at[0], 8.0, "centred symmetrically: 2pt overhang on the left");
    assert_eq!(at[0] + at[2], 112.0, "centred symmetrically: 2pt overhang on the right");
    ui.input(Input::PointerUp { x: 250.0, y: 170.0 });
    ui.frame(W, H, DT);
}

/// A drop that asks for it keeps the ghost: it springs onto the element
/// marked to take it and goes once there; one let go of nowhere springs
/// back onto its source.
#[test]
fn a_ghost_lands_where_the_drop_marks_and_a_cancelled_one_flies_home() {
    #[derive(Clone, Default)]
    struct Dropped(bool);
    let mut ui = new(|cx| {
        let dropped = cx.read::<Dropped>().0;
        let landing = cx.drag_landing().is_some();
        stack()
            .size(W, H)
            .child(el().left(20.0).top(20.0).size(100.0, 20.0).fill(Tok::Raised).label("row").draggable(Card(1)).drag_ghost(|_| Ghost::new(el().size(100.0, 20.0).fill(Tok::Accent).label("ghost"))))
            .child(el().left(150.0).top(150.0).size(150.0, 150.0).label("bin").on_drop::<Card>(|act, _, _| {
                act.land_ghost();
                act.update::<Dropped>(|d| d.0 = true);
            }))
            .children(dropped.then(|| {
                let mark = el().left(160.0).top(260.0).size(100.0, 20.0).label("landed");
                if landing { mark.ghost_lands_here() } else { mark }
            }))
    });
    let ghost = |ui: &Ui| {
        let tree = ui.tree_json();
        let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"].as_str() == Some("ghost")).cloned()?;
        ui.rect_of(n["path"].as_str().unwrap())
    };
    ui.input(Input::PointerMove { x: 30.0, y: 30.0 });
    ui.input(Input::PointerDown { x: 30.0, y: 30.0 });
    moves(&mut ui, &[(60.0, 60.0), (200.0, 200.0)]);
    ui.input(Input::PointerUp { x: 200.0, y: 200.0 });
    ui.frame(W, H, DT);
    let first = ghost(&ui).expect("it stays to land");
    assert!((first[0] - 190.0).abs() < 1.0 && (first[1] - 190.0).abs() < 1.0, "from where it was let go: {first:?}");
    let mut last = first;
    for _ in 0..240 {
        match ghost(&ui) {
            Some(at) => last = at,
            None => break,
        }
        ui.frame(W, H, DT);
    }
    assert!(ghost(&ui).is_none(), "and goes once there");
    assert!((last[0] - 160.0).abs() < 0.5 && (last[1] - 260.0).abs() < 0.5, "on the mark: {last:?}");

    // Cancelled: back onto the row.
    ui.input(Input::PointerMove { x: 30.0, y: 30.0 });
    ui.input(Input::PointerDown { x: 30.0, y: 30.0 });
    moves(&mut ui, &[(60.0, 60.0), (100.0, 120.0)]);
    ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(W, H, DT);
    let mut last = ghost(&ui).expect("it flies home");
    for _ in 0..240 {
        match ghost(&ui) {
            Some(at) => last = at,
            None => break,
        }
        ui.frame(W, H, DT);
    }
    assert!(ghost(&ui).is_none());
    assert!((last[0] - 20.0).abs() < 0.5 && (last[1] - 20.0).abs() < 0.5, "home: {last:?}");
}
