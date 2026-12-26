//! The pointer model: buttons, clicks, modifiers, bubbling and stop,
//! presses outside, release anywhere, capture, hover groups, occlusion,
//! reported rects and hit testing through transforms and clips.

use std::cell::RefCell;
use std::rc::Rc;

use secant::prelude::*;
use secant::{Button, Pointer, Report};

const DT: f32 = 1.0 / 120.0;
const W: f32 = 300.0;
const H: f32 = 200.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct Log(Vec<String>);

fn log(act: &mut Act, entry: String) {
    act.update::<Log>(|l| l.0.push(entry));
}

fn ui(view: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(theme(), view);
    ui.frame(W, H, DT);
    ui
}

fn entries(ui: &mut Ui) -> Vec<String> {
    ui.frame(W, H, DT);
    let out = ui.read::<Log>().0.clone();
    ui.provide(Log::default());
    ui.frame(W, H, DT);
    out
}

fn button(ui: &mut Ui, x: f32, y: f32, button: Button, down: bool, clicks: u8, modifiers: Modifiers) {
    ui.input(Input::PointerButton { x, y, button, down, clicks, modifiers });
}

fn click(ui: &mut Ui, x: f32, y: f32, b: Button, clicks: u8, modifiers: Modifiers) {
    button(ui, x, y, b, true, clicks, modifiers);
    button(ui, x, y, b, false, clicks, modifiers);
}

fn describe(name: &'static str) -> impl Fn(&mut Act, Pointer) + 'static {
    move |act, p| log(act, format!("{name} {:?} x{} {:.0},{:.0}{}", p.button, p.clicks, p.local.0, p.local.1, if p.modifiers.shift { " shift" } else { "" }))
}

fn card(_: &mut Cx) -> El {
    stack()
        .size(W, H)
        .child(
            el().offset(10.0, 10.0)
                .size(200.0, 100.0)
                .fill(Tok::Raised)
                .label("card")
                .on_pointer_down(describe("card down"))
                .on_click(describe("card click"))
                .on_context_menu(describe("card menu"))
                .child(
                    el().size(50.0, 30.0)
                        .fill(Tok::Sunken)
                        .label("inner")
                        .on_pointer_down(describe("inner down"))
                        .on_pointer_up(describe("inner up"))
                        .on_click(|act, p| {
                            log(act, format!("inner click {:?}", p.button));
                            if p.clicks == 2 {
                                act.stop();
                            }
                        })
                        .on_press(|act| log(act, "inner press".into())),
                ),
        )
}

#[test]
fn buttons_clicks_and_modifiers_reach_handlers_and_bubble() {
    let mut ui = ui(card);
    click(&mut ui, 20.0, 20.0, Button::Primary, 1, Modifiers::SHIFT);
    assert_eq!(
        entries(&mut ui),
        [
            "inner down Primary x1 10,10 shift",
            "card down Primary x1 10,10 shift",
            "inner up Primary x1 10,10 shift",
            "inner click Primary",
            "card click Primary x1 10,10 shift",
            "inner press",
        ]
    );
    // A double click's second click stops at the inner element.
    click(&mut ui, 20.0, 20.0, Button::Primary, 2, Modifiers::NONE);
    let got = entries(&mut ui);
    assert!(got.contains(&"inner click Primary".to_string()));
    assert!(!got.iter().any(|e| e.starts_with("card click")), "stopped: {got:?}");
    // The middle button clicks, but does not press.
    click(&mut ui, 150.0, 80.0, Button::Middle, 1, Modifiers::NONE);
    assert_eq!(entries(&mut ui), ["card down Middle x1 140,70", "card click Middle x1 140,70"]);
}

#[test]
fn the_secondary_button_or_control_click_opens_a_menu_and_does_not_press() {
    let mut ui = ui(card);
    click(&mut ui, 20.0, 20.0, Button::Secondary, 1, Modifiers::NONE);
    let got = entries(&mut ui);
    assert!(got.contains(&"card menu Secondary x1 10,10".to_string()), "{got:?}");
    assert!(!got.contains(&"inner press".to_string()));
    click(&mut ui, 20.0, 20.0, Button::Primary, 1, Modifiers::CTRL);
    let got = entries(&mut ui);
    assert!(got.contains(&"card menu Primary x1 10,10".to_string()), "{got:?}");
    assert!(!got.contains(&"inner press".to_string()), "a control-click is a menu, not a press");
}

#[test]
fn a_click_needs_the_release_on_the_pressed_element() {
    let mut ui = ui(card);
    button(&mut ui, 20.0, 20.0, Button::Primary, true, 1, Modifiers::NONE);
    button(&mut ui, 150.0, 80.0, Button::Primary, false, 1, Modifiers::NONE);
    let got = entries(&mut ui);
    assert!(!got.iter().any(|e| e.starts_with("inner click")), "{got:?}");
    assert!(got.contains(&"card click Primary x1 140,70".to_string()), "the card holds both ends: {got:?}");
}

#[test]
fn a_click_is_only_where_both_press_and_release_were() {
    let mut ui = ui(|_| {
        row()
            .child(el().size(50.0, 50.0).fill(Tok::Raised).on_click(describe("a")))
            .child(el().size(50.0, 50.0).fill(Tok::Raised).on_click(describe("b")))
    });
    button(&mut ui, 25.0, 25.0, Button::Primary, true, 1, Modifiers::NONE);
    button(&mut ui, 75.0, 25.0, Button::Primary, false, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty(), "pressed on a, released on b: no click");
}

fn popover(_: &mut Cx) -> El {
    stack()
        .size(W, H)
        .child(el().offset(0.0, 150.0).size(40.0, 40.0).fill(Tok::Raised).label("elsewhere"))
        .child(
            el().offset(10.0, 10.0)
                .size(100.0, 100.0)
                .fill(Tok::Raised)
                .label("menu")
                .on_press_outside(|act| log(act, "outside".into()))
                .child(el().size(20.0, 20.0).fill(Tok::Sunken).label("slider").capture().on_release(describe("released")).on_pointer_up(describe("slider up")).on_pointer_move(
                    |act, p| log(act, format!("drag {:.0},{:.0}", p.x, p.y)),
                ))
                .on_hover(|act, on| log(act, format!("hover {on}"))),
        )
}

#[test]
fn presses_outside_releases_anywhere_and_capture() {
    let mut ui = ui(popover);
    click(&mut ui, 50.0, 50.0, Button::Primary, 1, Modifiers::NONE);
    assert!(!entries(&mut ui).contains(&"outside".to_string()), "a press inside is not outside");
    click(&mut ui, 20.0, 170.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).contains(&"outside".to_string()));

    // Press the slider, drag far away, release there.
    ui.input(Input::PointerMove { x: 15.0, y: 15.0 });
    button(&mut ui, 15.0, 15.0, Button::Primary, true, 1, Modifiers::NONE);
    assert_eq!(ui.input(Input::PointerMove { x: 250.0, y: 190.0 }), Handled::Yes, "a held pointer is ours");
    ui.frame(W, H, DT);
    assert!(ui.tree_json().to_string().contains("\"hovered\":true"), "the holder stays hovered");
    button(&mut ui, 250.0, 190.0, Button::Primary, false, 1, Modifiers::NONE);
    let got = entries(&mut ui);
    assert!(got.contains(&"drag 250,190".to_string()), "moves go to the holder: {got:?}");
    assert!(got.contains(&"released Primary x1 240,180".to_string()), "release anywhere: {got:?}");
    assert!(got.contains(&"slider up Primary x1 240,180".to_string()), "the holder gets the up: {got:?}");
    assert!(got.contains(&"hover false".to_string()), "hover leaves once the hold ends: {got:?}");
    // Without a hold, moving away no longer reaches the slider.
    ui.input(Input::PointerMove { x: 260.0, y: 190.0 });
    assert!(!entries(&mut ui).iter().any(|e| e.starts_with("drag")));
}

fn rows(_: &mut Cx) -> El {
    column().size(W, H).child(row_el("a")).child(row_el("b"))
}

fn row_el(name: &'static str) -> El {
    row()
        .key(name)
        .height(30.0)
        .fill_width()
        .group("row")
        .child(text(name))
        .child(el().size(20.0, 20.0).label(format!("close {name}")).fill(Paint::rgb8(0, 0, 0)).group_hover("row", |e| e.fill(Paint::rgb8(255, 0, 0))))
}

fn fill_of(ui: &Ui, path: &str) -> String {
    let tree = ui.tree_json();
    let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["path"] == path).unwrap().clone();
    node["fill"].as_str().unwrap_or("").to_string()
}

#[test]
fn hover_groups_restyle_members_anywhere_in_the_group() {
    let mut ui = ui(rows);
    assert_eq!(fill_of(&ui, "root/a/#1"), "#000000");
    // Over the row's text, not the button: the button shows.
    let (x, y) = ui.find_label("a").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(W, H, DT);
    assert_eq!(fill_of(&ui, "root/a/#1"), "#ff0000");
    assert_eq!(fill_of(&ui, "root/b/#1"), "#000000", "the other row's group is not hovered");
}

fn layered(pass: bool) -> El {
    let cover = el().size(W, H).fill(Paint::rgba8(0, 0, 0, 40)).label("cover");
    stack()
        .size(W, H)
        .child(el().size(100.0, 100.0).fill(Tok::Raised).label("under").on_press(|act| log(act, "under".into())))
        .child(if pass { cover.pass_through() } else { cover })
}

#[test]
fn what_is_on_top_hides_what_is_below_unless_it_passes_through() {
    let mut ui = ui(|_| layered(false));
    click(&mut ui, 50.0, 50.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty(), "a tinted cover blocks the press");
    assert!(!ui.pressable_at(50.0, 50.0));
    let mut ui = self::ui(|_| layered(true));
    click(&mut ui, 50.0, 50.0, Button::Primary, 1, Modifiers::NONE);
    assert_eq!(entries(&mut ui), ["under"]);
}

#[derive(Clone, Default)]
struct Spot(f32);

#[test]
fn reported_rects_reach_the_host_each_frame_they_change() {
    let seen: Rc<RefCell<Vec<Vec<Report>>>> = Rc::default();
    let mut ui = Ui::new(theme(), |cx| {
        let x = cx.read::<Spot>().0;
        stack().size(W, H).child(el().offset(x, 5.0).size(40.0, 20.0).scale(2.0).report("page")).child(el().size(1.0, 1.0).report("dot"))
    });
    let sink = seen.clone();
    ui.on_reports(move |reports| sink.borrow_mut().push(reports.to_vec()));
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert_eq!(seen.borrow().len(), 1, "unchanged rects are not re-sent");
    assert_eq!(ui.reports()[0].name, "page");
    assert_eq!(ui.reports()[0].rect, [-20.0, -5.0, 80.0, 40.0], "transformed bounds (scaled about the center)");
    ui.provide(Spot(30.0));
    ui.frame(W, H, DT);
    assert_eq!(seen.borrow().len(), 2);
    assert_eq!(seen.borrow()[1][0].rect[0], 10.0);
    assert!(seen.borrow()[1][1].visible);
}

#[test]
fn hit_testing_follows_transforms_and_clips() {
    let mut ui = ui(|_| {
        stack()
            .size(W, H)
            .child(
                el().offset(100.0, 50.0)
                    .size(100.0, 20.0)
                    .rotate(90.0)
                    .fill(Tok::Raised)
                    .label("bar")
                    .on_pointer_down(describe("bar")),
            )
            .child(
                el().offset(0.0, 150.0)
                    .size(30.0, 30.0)
                    .clip()
                    .radius(15.0)
                    .child(el().size(30.0, 30.0).fill(Tok::Raised).on_pointer_down(describe("round"))),
            )
    });
    // The bar turned upright about its center (150, 60): (150, 100) is on
    // it, (190, 60) no longer is.
    click(&mut ui, 150.0, 100.0, Button::Primary, 1, Modifiers::NONE);
    let got = entries(&mut ui);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("bar Primary x1 90,"), "local coordinates are in the bar's own space: {got:?}");
    click(&mut ui, 190.0, 60.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty());
    // The rounded clip: the corner of the square child is cut away.
    click(&mut ui, 2.0, 152.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty(), "outside the rounded clip");
    click(&mut ui, 15.0, 165.0, Button::Primary, 1, Modifiers::NONE);
    assert_eq!(entries(&mut ui).len(), 1);
}

/// A clip inside a moved column is still inside the clip around that
/// column, for the pointer as for paint.
#[test]
fn a_clip_inside_a_moved_column_stays_inside_the_clip_around_it() {
    let mut ui = ui(|_| {
        stack().key("outer").size(100.0, 40.0).clip().child(
            column().key("moved").size(100.0, 40.0).translate(60.0, 0.0).child(
                column().key("inner").size(100.0, 40.0).clip().child(
                    el().key("leaf").size(100.0, 40.0).fill(Tok::Raised).label("leaf").on_pointer_down(describe("leaf")),
                ),
            ),
        )
    });
    click(&mut ui, 80.0, 20.0, Button::Primary, 1, Modifiers::NONE);
    assert_eq!(entries(&mut ui).len(), 1, "where it shows");
    click(&mut ui, 120.0, 20.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty(), "moved past the outer clip");
    click(&mut ui, 20.0, 20.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty(), "where it was before the move");
    assert_eq!(ui.rect_of_key("leaf"), Some([60.0, 0.0, 100.0, 40.0]), "its box on screen");
    assert_eq!(ui.find_label("leaf"), Some((80.0, 20.0)), "the middle of the part that shows");
}

/// Moved wholly out of the clip around it, a child can be neither hit nor
/// found.
#[test]
fn a_column_moved_out_of_its_clip_is_out_of_reach() {
    let mut ui = ui(|_| {
        stack().size(100.0, 40.0).clip().child(
            column().size(100.0, 40.0).translate(100.0, 0.0).child(
                column().size(100.0, 40.0).clip().child(el().size(100.0, 40.0).fill(Tok::Raised).label("gone").on_pointer_down(describe("gone"))),
            ),
        )
    });
    click(&mut ui, 150.0, 20.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty());
    assert_eq!(ui.find_label("gone"), None);
}

/// A scale between two clips still nests them, in the inner one's space.
#[test]
fn nested_clips_meet_through_a_scale() {
    let mut ui = ui(|_| {
        stack().size(100.0, 100.0).clip().child(
            column().size(100.0, 100.0).origin(0.0, 0.0).scale(2.0).child(
                column().size(100.0, 100.0).clip().child(el().size(100.0, 100.0).fill(Tok::Raised).on_pointer_down(describe("big"))),
            ),
        )
    });
    click(&mut ui, 90.0, 90.0, Button::Primary, 1, Modifiers::NONE);
    assert_eq!(entries(&mut ui).len(), 1);
    click(&mut ui, 150.0, 50.0, Button::Primary, 1, Modifiers::NONE);
    assert!(entries(&mut ui).is_empty(), "scaled past the outer clip");
}

/// A layer hung off an element moves with a translate around that element.
#[test]
fn a_layer_follows_its_owner_through_a_translate() {
    let build = |dx: f32, dy: f32| {
        ui(move |_| {
            stack().size(W, H).child(
                column().size(40.0, 20.0).translate(dx, dy).child(
                    el().size(40.0, 20.0).fill(Tok::Raised).child(el().key("pop").size(10.0, 10.0).fill(Tok::Accent).layer(Place::TOOLTIP)),
                ),
            )
        })
    };
    let (still, moved) = (build(0.0, 0.0), build(50.0, 30.0));
    let (a, b) = (still.rect_of_key("pop").unwrap(), moved.rect_of_key("pop").unwrap());
    assert_eq!((b[0] - a[0], b[1] - a[1]), (50.0, 30.0));
}

/// A payload's drag is held by where its source shows.
#[test]
fn a_drag_from_a_moved_element_starts_where_it_shows() {
    let seen: Rc<RefCell<Option<[f32; 4]>>> = Rc::default();
    let write = seen.clone();
    let mut ui = ui(move |cx| {
        if let Some(source) = cx.drag_source() {
            *write.borrow_mut() = Some(source.rect);
        }
        stack().size(W, H).child(column().size(60.0, 20.0).translate(40.0, 10.0).child(el().size(60.0, 20.0).fill(Tok::Raised).draggable(1u8)))
    });
    ui.input(Input::PointerMove { x: 50.0, y: 15.0 });
    ui.input(Input::PointerDown { x: 50.0, y: 15.0 });
    ui.frame(W, H, DT);
    ui.input(Input::PointerMove { x: 70.0, y: 15.0 });
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert_eq!(*seen.borrow(), Some([40.0, 10.0, 60.0, 20.0]));
}

/// The fade of the text in `ui`, as drawn.
fn drawn_fade(ui: &Ui) -> Option<[f32; 2]> {
    ui.scene().prims.iter().find_map(|p| match p {
        secant::scene::Prim::Text(t) => t.fade,
        _ => None,
    })
}

/// `fade_end_inset` in a state: it lands at once as the state begins, moves
/// back on the state's way out, and a line that fits its box but reaches
/// into the inset is gone before the inset.
#[test]
fn an_end_fade_moves_with_a_state() {
    let line = "Hamburgefonstiv";
    let mut probe = ui(move |_| column().width(280.0).child(text(line).font_size(14.0)));
    probe.frame(W, H, DT);
    let width = probe.scene().prims.iter().find_map(|p| match p {
        secant::scene::Prim::Text(t) => Some(t.shaped.width),
        _ => None,
    }).unwrap();
    let box_width = (width + 10.0).ceil();
    let mut ui = ui(move |_| {
        row().group("g").width(box_width).height(30.0).fill(Tok::Raised).child(
            text(line).font_size(14.0).fade_end(20.0).group_hover("g", |s| s.fade_end_inset(16.0, 24.0)).animate_look(motion::SNAPPY).grow(),
        )
    });
    ui.frame(W, H, DT);
    assert_eq!(drawn_fade(&ui), None, "it fits at rest");
    ui.input(Input::PointerMove { x: 5.0, y: 10.0 });
    ui.frame(W, H, DT);
    let room = box_width - 24.0;
    assert_eq!(drawn_fade(&ui), Some([room - 16.0, room]), "under the pointer, at once");
    ui.input(Input::PointerMove { x: 250.0, y: 150.0 });
    ui.frame(W, H, DT);
    let [_, end] = drawn_fade(&ui).expect("still leaving");
    assert!(end > room && end < box_width, "on its way back ({end})");
    ui.settle(W, H, DT, 120);
    assert_eq!(drawn_fade(&ui), None, "and home");
}

#[test]
fn hostile_pointer_input_is_ignored() {
    let mut ui = ui(card);
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(ui.input(Input::PointerMove { x: v, y: 1.0 }), Handled::No);
        button(&mut ui, v, v, Button::Other(200), true, 0, Modifiers::NONE);
        button(&mut ui, 1.0, v, Button::Other(200), false, 255, Modifiers::NONE);
    }
    // An up with no down, a down with no up.
    button(&mut ui, 20.0, 20.0, Button::Secondary, false, 1, Modifiers::NONE);
    button(&mut ui, 20.0, 20.0, Button::Middle, true, 1, Modifiers::NONE);
    ui.frame(W, H, DT);
    assert!(ui.diagnostics().is_empty());
}

#[test]
fn hover_enters_and_leaves_whole_subtrees() {
    let mut ui = ui(|_| {
        stack().size(W, H).child(
            el().offset(0.0, 0.0)
                .size(100.0, 100.0)
                .fill(Tok::Raised)
                .on_hover(|act, on| log(act, format!("panel {on}")))
                .child(el().size(40.0, 40.0).fill(Tok::Sunken).on_hover(|act, on| log(act, format!("control {on}")))),
        )
    });
    ui.input(Input::PointerMove { x: 80.0, y: 80.0 });
    assert_eq!(entries(&mut ui), ["panel true"]);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    assert_eq!(entries(&mut ui), ["control true"], "moving onto a control inside keeps the panel hovered");
    ui.input(Input::PointerMove { x: 200.0, y: 150.0 });
    assert_eq!(entries(&mut ui), ["control false", "panel false"]);
}

/// State kept from `on_hover` outlives the element that set it: a control
/// that goes away (or moves elsewhere in the tree) under the pointer must
/// still say it was left, or it comes back looking hovered.
#[test]
fn an_element_taken_away_under_the_pointer_is_left() {
    let mut ui = ui(|cx| {
        let shown = *cx.read::<bool>();
        let control = || el().size(40.0, 40.0).fill(Tok::Sunken).on_hover(|act, on| log(act, format!("control {on}")));
        stack().size(W, H).child(if shown { stack().key("moved").offset(200.0, 0.0).child(control()) } else { control() })
    });
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    assert_eq!(entries(&mut ui), ["control true"]);
    ui.provide(true);
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert_eq!(entries(&mut ui), ["control false"]);
    ui.provide(false);
    ui.input(Input::PointerMove { x: 100.0, y: 150.0 });
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert!(entries(&mut ui).is_empty(), "back without the pointer: not entered");
}

/// Only declared areas move the window: a bar's bare space does, and
/// nothing inside it that takes the pointer does (a button, a divider that
/// only has pointer handlers, a drag source, a field, text); bare surface
/// outside any declared area never does.
#[test]
fn only_declared_bare_areas_move_the_window() {
    let mut ui = ui(|_| {
        column()
            .size(W, H)
            .child(
                row()
                    .fill_width()
                    .height(40.0)
                    .window_drag()
                    .child(el().size(30.0, 30.0).label("button").on_press(|_| {}))
                    .child(el().size(30.0, 30.0).label("divider").on_pointer_down(|_, _| {}))
                    .child(el().size(30.0, 30.0).label("source").draggable(7u32))
                    .child(text("words").cursor(Cursor::Text)),
            )
            .child(el().size(W, 100.0).on_pointer_down(|_, _| {}).capture())
    });
    ui.frame(W, H, 0.0);
    let at = |ui: &Ui, label: &str| ui.find_label(label).unwrap();
    assert!(ui.window_drag_at(250.0, 20.0), "the bar's bare space");
    for label in ["button", "divider", "source"] {
        let (x, y) = at(&ui, label);
        assert!(!ui.window_drag_at(x, y), "{label} takes the pointer");
    }
    assert!(!ui.window_drag_at(110.0, 20.0), "text");
    assert!(!ui.window_drag_at(150.0, 80.0), "a pane with pointer handlers outside the bar");
    assert!(!ui.window_drag_at(150.0, 250.0), "bare surface nobody declared");
}

/// A declared field keeps its text to itself and gives the rest away, once
/// it has the focus: before, any press on it is there to focus it.
#[test]
fn a_declared_field_moves_the_window_past_its_text() {
    let mut ui = ui(|cx| {
        let words = cx.state("words", String::new);
        let plain = cx.state("plain", String::new);
        column()
            .size(W, H)
            .child(field(words).key("held").label("held").fill_width().height(40.0).placeholder("Search for anything").window_drag())
            .child(field(plain).key("plain").label("plain").fill_width().height(40.0))
    });
    ui.frame(W, H, 0.0);
    assert!(!ui.window_drag_at(250.0, 20.0), "not focused: the press is for the field");
    ui.focus_key("held");
    ui.frame(W, H, 0.0);
    assert!(ui.window_drag_at(4.0, 20.0) && ui.window_drag_at(250.0, 20.0), "a placeholder is not text");
    assert_eq!(ui.cursor_at(250.0, 20.0), Cursor::Default);
    ui.input(Input::Commit { text: "some words".into() });
    ui.frame(W, H, 0.0);
    assert!(!ui.window_drag_at(20.0, 20.0), "on the text");
    assert_eq!(ui.cursor_at(20.0, 20.0), Cursor::Text);
    assert!(ui.window_drag_at(250.0, 20.0), "past it");
    ui.focus_key("plain");
    ui.frame(W, H, 0.0);
    assert!(!ui.window_drag_at(250.0, 60.0), "a field nobody declared");
}

/// A click into a field takes the down (it focuses and places the caret)
/// and leaves the release to the host, even
/// inside a pressable card (the field is nearer); a button takes both.
#[test]
fn a_field_leaves_its_release() {
    let mut ui = ui(|cx| {
        let value = cx.state("value", String::new);
        let inner = cx.state("inner", String::new);
        column()
            .size(W, H)
            .gap(10.0)
            .child(field(value).label("Name").width(160.0).height(24.0))
            .child(el().size(60.0, 24.0).label("Go").on_press(|_| {}))
            .child(row().label("card").size(200.0, 40.0).on_press(|_| {}).child(field(inner).label("Inner").width(120.0).height(24.0)))
    });
    let click = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        let down = ui.input(Input::PointerDown { x, y });
        let up = ui.input(Input::PointerUp { x, y });
        ui.frame(W, H, DT);
        (down, up)
    };
    assert_eq!(click(&mut ui, "Name"), (Handled::Yes, Handled::No), "a field");
    assert_eq!(click(&mut ui, "Go"), (Handled::Yes, Handled::Yes), "a button");
    assert_eq!(click(&mut ui, "Inner"), (Handled::Yes, Handled::No), "a field in a pressable card");
}

/// Un-keyed controls keep their own handlers when a sibling is inserted
/// before them: what runs is the handler of the element under the pointer
/// as this frame built it.
#[test]
fn unkeyed_controls_keep_their_handlers_when_siblings_arrive() {
    #[derive(Clone, Default)]
    struct Card {
        status: bool,
        heard: Vec<&'static str>,
    }
    fn say(act: &mut Act, what: &'static str) {
        act.update::<Card>(|c| c.heard.push(what));
    }
    let mut ui = Ui::new(theme(), |cx| {
        let status = cx.read::<Card>().status;
        let mut card = row().gap(4.0).padding(4.0);
        if status {
            card = card.child(text("3 of 12"));
        }
        card = card
            .child(el().size(40.0, 24.0).label("Previous match").on_press(|act| say(act, "previous")))
            .child(el().size(40.0, 24.0).label("Next match").on_press(|act| say(act, "next")))
            .child(el().size(40.0, 24.0).label("Dismiss").on_press(|act| say(act, "dismiss")));
        column().size(W, H).child(card)
    });
    ui.provide(Card::default());
    ui.frame(W, H, DT);
    let click = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(W, H, DT);
    };
    click(&mut ui, "Next match");
    ui.update::<Card>(|c| c.status = true);
    ui.frame(W, H, DT);
    click(&mut ui, "Next match");
    click(&mut ui, "Previous match");
    // The sibling arrives between the press and its release.
    let (x, y) = ui.find_label("Next match").unwrap();
    ui.update::<Card>(|c| c.status = false);
    ui.input(Input::PointerDown { x, y });
    ui.frame(W, H, DT);
    let (x, y) = ui.find_label("Next match").unwrap();
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<Card>().heard, ["next", "next", "previous"], "each its own; a press whose element moved is not someone else's click");
}
