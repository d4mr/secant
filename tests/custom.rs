//! What custom elements (an editor, a canvas, a long list) need from core:
//! text input without a field, scroll deltas, the size they were given,
//! and virtualized lists.

use secant::list::{VirtualList, virtual_list};
use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct Log(Vec<String>);

fn log(act: &mut Act, entry: impl Into<String>) {
    let entry = entry.into();
    act.update::<Log>(|l| l.0.push(entry));
}

fn take(ui: &mut Ui) -> Vec<String> {
    ui.frame(200.0, 200.0, DT);
    let out = ui.read::<Log>().0.clone();
    ui.provide(Log::default());
    out
}

#[test]
fn text_input_reaches_an_element_that_is_not_a_field() {
    let mut ui = Ui::new(theme(), |cx| {
        let value = cx.state("value", String::new);
        stack()
            .size(200.0, 200.0)
            .child(
                el().size(100.0, 100.0)
                    .offset(50.0, 50.0)
                    .fill(Tok::Raised)
                    .label("canvas")
                    .text_input_rect([10.0, 20.0, 0.0, 16.0])
                    .on_text(|act, input| {
                        match input {
                            TextInput::Commit(text) => log(act, format!("commit {text}")),
                            TextInput::Compose { text, selection } => {
                                log(act, format!("compose {text} {selection:?}"))
                            }
                        }
                        Handled::Yes
                    }),
            )
            .child(field(value).size(40.0, 20.0).label("field"))
    });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.text_input_rect(), None, "nothing focused: the host keeps its keys");
    assert_eq!(ui.input(Input::Commit { text: "x".into() }), Handled::No);
    // Pressing it focuses it (`.on_text` makes it focusable).
    ui.input(Input::PointerDown { x: 60.0, y: 60.0 });
    ui.input(Input::PointerUp { x: 60.0, y: 60.0 });
    ui.frame(200.0, 200.0, DT);
    let rect = ui.text_input_rect().expect("a text target is focused");
    assert_eq!([rect[0], rect[1], rect[3]], [60.0, 70.0, 16.0], "its own caret rect, on the surface");
    assert!(rect[2] > 0.0, "never zero wide");
    // A dead key, then the accented letter, then an input method.
    assert_eq!(ui.input(Input::Compose { text: "´".into(), selection: Some((0, 9)) }), Handled::Yes);
    assert_eq!(ui.input(Input::Commit { text: "é".into() }), Handled::Yes);
    ui.input(Input::Compose { text: "にほ".into(), selection: Some((4, 6)) });
    ui.input(Input::Commit { text: "日本".into() });
    let got = take(&mut ui);
    assert_eq!(got, ["compose ´ Some((0, 2))", "commit é", "compose にほ Some((3, 6))", "commit 日本"]);
    // A field still gets its own text.
    ui.input(Input::PointerDown { x: 5.0, y: 5.0 });
    ui.input(Input::PointerUp { x: 5.0, y: 5.0 });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::Commit { text: "abc".into() });
    assert!(take(&mut ui).is_empty());
    assert_eq!(ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "field").unwrap()["value"], "abc");
}

#[derive(Clone, Default)]
struct Wheel(f32);

fn scrolly(_: &mut Cx) -> El {
    column()
        .size(200.0, 200.0)
        .scroll()
        .label("outer")
        .child(
            el().size(200.0, 100.0)
                .fill(Tok::Raised)
                .label("self-scrolling")
                .on_scroll(|act, delta| {
                    let dy = delta.pixels_y(20.0);
                    log(act, format!("{dy} at {:.0},{:.0} {:?}", delta.local.0, delta.local.1, delta.phase));
                    act.update::<Wheel>(|w| w.0 += dy);
                    Handled::Yes
                })
                .child(el().size(50.0, 50.0).offset(10.0, 10.0).fill(Tok::Sunken)),
        )
        .child(
            el().size(200.0, 100.0).fill(Tok::Surface).label("declines").on_scroll(|act, _| {
                log(act, "declined");
                Handled::No
            }),
        )
        .child(el().size(200.0, 400.0))
}

#[test]
fn scroll_deltas_reach_elements_that_scroll_themselves() {
    let mut ui = Ui::new(theme(), scrolly);
    ui.frame(200.0, 200.0, DT);
    let offset = |ui: &Ui| ui.tree_json()["nodes"][0]["scroll"]["offset"][1].as_f64().unwrap();
    // A wheel notch over a child of the self-scroller: it gets lines as
    // pixels, with the point local to it; the outer container does not move.
    assert_eq!(
        ui.input(Input::Scroll { x: 30.0, y: 30.0, dx: 0.0, dy: -1.0, precise: false, phase: ScrollPhase::Wheel }),
        Handled::Yes
    );
    ui.settle(200.0, 200.0, DT, 60);
    assert_eq!(offset(&ui), 0.0);
    assert_eq!(take(&mut ui), ["-20 at 30,30 Wheel"]);
    // A trackpad gesture that starts on it stays with it as the pointer
    // leaves it.
    ui.input(Input::Scroll { x: 30.0, y: 90.0, dx: 0.0, dy: -5.0, precise: true, phase: ScrollPhase::Began });
    ui.input(Input::Scroll { x: 30.0, y: 150.0, dx: 0.0, dy: -5.0, precise: true, phase: ScrollPhase::Changed });
    ui.input(Input::Scroll { x: 30.0, y: 150.0, dx: 0.0, dy: 0.0, precise: true, phase: ScrollPhase::Ended });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(take(&mut ui), ["-5 at 30,90 Began", "-5 at 30,150 Changed", "0 at 30,150 Ended"]);
    assert_eq!(ui.read::<Wheel>().0, -30.0);
    assert_eq!(offset(&ui), 0.0);
    // One that declines passes the scroll on to the container around it.
    ui.input(Input::Scroll { x: 30.0, y: 150.0, dx: 0.0, dy: -40.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(take(&mut ui), ["declined"]);
    assert_eq!(offset(&ui), 40.0);
    // Hostile deltas are dropped before any handler.
    assert_eq!(
        ui.input(Input::Scroll { x: 30.0, y: 30.0, dx: 0.0, dy: f32::NAN, precise: true, phase: ScrollPhase::Wheel }),
        Handled::No
    );
}

#[derive(Clone, Default)]
struct Width(f32);

#[test]
fn a_view_learns_the_size_it_was_given_in_the_same_frame() {
    let mut ui = Ui::new(theme(), |cx| {
        let width = cx.read::<Width>().0;
        row().size(width, 100.0).child(cx.scope("panel", |cx| {
            let (w, h) = cx.size().unwrap_or((0.0, 0.0));
            let label = format!("{w}x{h}");
            column().fill_width().fill_height().child(text(label.clone()).label(label))
        }))
    });
    ui.provide(Width(300.0));
    ui.frame(400.0, 300.0, DT);
    assert!(ui.find_label("300x100").is_some(), "the first frame already knows: {}", ui.tree_json());
    ui.provide(Width(120.0));
    ui.frame(400.0, 300.0, DT);
    assert!(ui.find_label("120x100").is_some());
    // The root view's size is the surface.
    let mut root = Ui::new(theme(), |cx| {
        let (w, h) = cx.size().unwrap_or((0.0, 0.0));
        text(format!("{w}x{h}"))
    });
    root.frame(321.0, 123.0, DT);
    assert!(root.find_label("321x123").is_some());
    let builds = root.stats().builds;
    root.frame(321.0, 123.0, DT);
    assert_eq!(root.stats().builds, builds, "no size change, no build");
}

fn rows_built(ui: &Ui) -> Vec<usize> {
    let tree = ui.tree_json();
    let mut out: Vec<usize> = tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["label"].as_str()?.strip_prefix("row ")?.parse().ok())
        .collect();
    out.sort();
    out
}

#[derive(Clone, Default)]
struct Rows {
    keys: Vec<u64>,
    tall: Vec<u64>,
}

fn list(cx: &mut Cx) -> El {
    let rows = cx.read::<Rows>();
    let heights = rows.clone();
    let keys = rows.clone();
    let spec = VirtualList::variable(rows.keys.len(), move |i| if heights.tall.contains(&heights.keys[i]) { 60.0 } else { 20.0 })
        .key(move |i| keys.keys[i])
        .overscan(40.0);
    column().size(200.0, 200.0).child(
        virtual_list(cx, "list", spec, move |_, i| {
            let key = rows.keys[i];
            el().fill(Tok::Raised).label(format!("row {key}"))
        })
        .fill_width()
        .fill_height(),
    )
}

#[test]
fn a_virtual_list_builds_only_rows_in_view() {
    let mut ui = Ui::new(theme(), list);
    ui.provide(Rows { keys: (0..100_000).collect(), tall: vec![] });
    ui.frame(200.0, 200.0, DT);
    // 200 tall, 20 per row, 40 of overscan below: rows 0..12.
    assert_eq!(rows_built(&ui), (0..12).collect::<Vec<_>>());
    assert_eq!(ui.rect_of("root/list/5").unwrap(), [0.0, 100.0, 200.0, 20.0]);
    let tree = ui.tree_json();
    assert_eq!(tree["nodes"][1]["scroll"]["content"][1].as_f64().unwrap(), 2_000_000.0, "the whole list's height");
    // Scrolling within the built rows moves them without a build.
    let builds = ui.stats().builds;
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -10.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.stats().builds, builds);
    assert_eq!(ui.rect_of("root/list/5").unwrap()[1], 90.0);
    // Far enough builds the rows now in range, in the same frame.
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -990.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(rows_built(&ui), (48..62).collect::<Vec<_>>(), "1000..1200 plus 40 above and below");
    assert_eq!(ui.rect_of("root/list/50").unwrap()[1], 0.0);
    // To the end.
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -1e7, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(*rows_built(&ui).last().unwrap(), 99_999);
    assert_eq!(ui.rect_of("root/list/99999").unwrap()[1], 180.0);
}

#[test]
fn a_virtual_list_keeps_its_top_row_in_place() {
    let mut ui = Ui::new(theme(), list);
    ui.provide(Rows { keys: (0..1000).collect(), tall: vec![] });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -405.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    let row20 = ui.rect_of("root/list/20").unwrap()[1];
    assert_eq!(row20, -5.0);
    // Rows above grow, and rows are inserted above: row 20 stays put.
    ui.update::<Rows>(|r| {
        r.tall = vec![1, 2, 3];
        for k in 0..5 {
            r.keys.insert(0, 5000 + k);
        }
    });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.rect_of("root/list/20").unwrap()[1], -5.0, "anchored");
    // Removing rows above too.
    ui.update::<Rows>(|r| {
        r.keys.drain(0..10);
    });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.rect_of("root/list/20").unwrap()[1], -5.0);
    // At the very top, inserting above shows the new rows.
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: 1e6, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    ui.update::<Rows>(|r| r.keys.insert(0, 7777));
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.rect_of("root/list/7777").unwrap()[1], 0.0);
}

#[test]
fn an_empty_or_hostile_virtual_list_is_fine() {
    let mut ui = Ui::new(theme(), |cx| {
        let spec = VirtualList::variable(3, |i| [f32::NAN, -10.0, f32::INFINITY][i]).overscan(f32::NAN);
        let empty = VirtualList::uniform(0, 20.0);
        column()
            .size(200.0, 200.0)
            .child(virtual_list(cx, "odd", spec, |_, i| text(format!("{i}"))).height(100.0))
            .child(virtual_list(cx, "empty", empty, |_, i| text(format!("{i}"))).height(100.0))
    });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -100.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(200.0, 200.0, DT);
    ui.frame(200.0, 200.0, DT);
}
