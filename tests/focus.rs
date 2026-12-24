//! Focus, Tab order, traps, key bubbling, shortcuts, cursors.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 300.0;
const H: f32 = 400.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct Log {
    presses: u32,
    modal: bool,
    hide_two: bool,
}

fn form(cx: &mut Cx) -> El {
    let state = cx.read::<Log>();
    let mut root = column()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .gap(4.0)
        .child(el().height(30.0).label("one").focusable())
        .child(el().height(30.0).label("plain"));
    if !state.hide_two {
        root = root.child(
            row().key("two").height(30.0).label("two").focusable().child(el().size(10.0, 10.0).label("inside two")),
        );
    }
    root = root
        .child(
            el().key("three")
                .height(30.0)
                .label("three")
                .focusable()
                .on_press(|act| act.update::<Log>(|log| log.presses += 1)),
        )
        .child(el().height(30.0).label("focus three").on_press(|act| act.focus("three")))
        .child(el().height(30.0).label("focus by path").on_press(|act| act.focus("root/two")))
        .child(el().height(30.0).label("focus plain").on_press(|act| act.focus("plain")))
        .child(el().height(30.0).label("focus missing").on_press(|act| act.focus("nope")))
        .child(el().height(30.0).label("blur").on_press(|act| act.blur()));
    if state.modal {
        root = root.child(
            column()
                .key("modal")
                .focus_scope()
                .child(el().height(20.0).label("modal a").focusable())
                .child(el().height(20.0).label("modal b").focusable()),
        );
    }
    root
}

fn ui() -> Ui {
    let mut ui = Ui::new(theme(), form);
    ui.frame(W, H, DT);
    ui
}

fn focused(ui: &Ui) -> Option<String> {
    ui.tree_json()["focused"].as_str().map(str::to_string)
}

fn key(ui: &mut Ui, key: Key, modifiers: Modifiers) -> Handled {
    let handled = ui.input(Input::KeyDown { key, modifiers, repeat: false });
    ui.input(Input::KeyUp { key, modifiers });
    handled
}

fn tab(ui: &mut Ui) -> Handled {
    key(ui, Key::Tab, Modifiers::NONE)
}

fn press_label(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("`{label}` is on screen"));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
}

#[test]
fn tab_walks_focusable_elements_in_tree_order_and_wraps() {
    let mut ui = ui();
    assert_eq!(focused(&ui), None);
    assert_eq!(tab(&mut ui), Handled::Yes);
    assert_eq!(focused(&ui).as_deref(), Some("root/#0"));
    tab(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/two"), "`plain` is skipped");
    tab(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/three"));
    tab(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/#0"), "wraps to the first");
    key(&mut ui, Key::Tab, Modifiers::SHIFT);
    assert_eq!(focused(&ui).as_deref(), Some("root/three"), "shift-tab goes back, wrapping");
    assert_eq!(ui.tree_json()["focus_visible"], true);
}

#[test]
fn a_focus_scope_traps_tab() {
    let mut ui = ui();
    ui.update::<Log>(|log| log.modal = true);
    ui.frame(W, H, DT);
    // Focus starts outside the trap; Tab enters it.
    press_label(&mut ui, "one");
    assert_eq!(focused(&ui).as_deref(), Some("root/#0"));
    tab(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/modal/#0"));
    tab(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/modal/#1"));
    tab(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("root/modal/#0"), "cycles inside the trap");
    key(&mut ui, Key::Tab, Modifiers::SHIFT);
    assert_eq!(focused(&ui).as_deref(), Some("root/modal/#1"));
    // Closing the modal drops the focus it held.
    ui.update::<Log>(|log| log.modal = false);
    ui.frame(W, H, DT);
    assert_eq!(focused(&ui), None);
}

#[test]
fn a_press_focuses_the_nearest_focusable_and_blurs_otherwise() {
    let mut ui = ui();
    press_label(&mut ui, "inside two");
    assert_eq!(focused(&ui).as_deref(), Some("root/two"));
    assert_eq!(ui.tree_json()["focus_visible"], false, "pointer focus shows no ring");
    let rings = ui.scene().quads().filter(|quad| quad.border_widths == [2.0; 4]).count();
    assert_eq!(rings, 0);
    press_label(&mut ui, "plain");
    assert_eq!(focused(&ui), None);
}

#[test]
fn handlers_move_focus_by_label_or_key_path() {
    let mut ui = ui();
    press_label(&mut ui, "focus three");
    assert_eq!(focused(&ui).as_deref(), Some("root/three"));
    assert_eq!(ui.tree_json()["focus_visible"], true, "programmatic focus shows the ring");
    press_label(&mut ui, "focus by path");
    assert_eq!(focused(&ui).as_deref(), Some("root/two"));
    press_label(&mut ui, "blur");
    assert_eq!(focused(&ui), None);

    press_label(&mut ui, "focus missing");
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("`act.focus(\"nope\")` found no element"), "{problems}");
    assert!(problems.contains("\"one\""), "it lists labels to pick from: {problems}");
    press_label(&mut ui, "focus plain");
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("not focusable. Add `.focusable()`"), "{problems}");
}

#[test]
fn focus_goes_away_with_its_element() {
    let mut ui = ui();
    press_label(&mut ui, "inside two");
    assert_eq!(focused(&ui).as_deref(), Some("root/two"));
    ui.update::<Log>(|log| log.hide_two = true);
    ui.frame(W, H, DT);
    assert_eq!(focused(&ui), None);
    assert_eq!(tab(&mut ui), Handled::Yes);
    assert_eq!(focused(&ui).as_deref(), Some("root/#0"));
}

#[derive(Clone, Default)]
struct Rows {
    gone: Vec<&'static str>,
}

/// A page that keeps focus inside: a list that does too, a field and a
/// button under it, and a control beside the page.
fn page_of_rows(cx: &mut Cx) -> El {
    let gone = cx.read::<Rows>().gone.clone();
    let draft = cx.state("draft", String::new);
    let stop = |key: &'static str| el().key(key).height(30.0).label(key).focusable();
    let list = column().key("list").keeps_focus_inside().children(["a", "b", "c"].into_iter().filter(|key| !gone.contains(key)).map(|key| row().key(format!("row {key}")).child(stop(key))));
    let page = column().key("page").keeps_focus_inside().child(list).child(field(draft).key("field")).children((!gone.contains(&"button")).then(|| stop("button")));
    column().fill_width().fill_height().child(stop("beside")).children((!gone.contains(&"page")).then_some(page))
}

#[test]
fn focus_of_an_element_that_leaves_goes_to_its_neighbour_where_asked() {
    let after = |quiet: bool, steps: &[(&str, &'static str)]| {
        let mut ui = Ui::new(theme(), page_of_rows);
        ui.frame(W, H, DT);
        let mut went = Vec::new();
        for (focus, gone) in steps {
            if !focus.is_empty() {
                assert!(if quiet { ui.focus_key_quietly(focus) } else { ui.focus_key(focus) });
            }
            ui.update::<Rows>(|rows| rows.gone.push(gone));
            ui.frame(W, H, DT);
            went.push(ui.focused_key().map(str::to_string));
        }
        went.into_iter().map(|key| key.unwrap_or_default()).collect::<Vec<_>>()
    };
    assert_eq!(after(false, &[("a", "a"), ("", "b"), ("", "c")]), ["b", "c", "field"], "the next, and past an empty list the page's next");
    assert_eq!(after(false, &[("c", "c"), ("", "b"), ("", "a")]), ["b", "a", "field"], "after the last its neighbour before");
    assert_eq!(after(false, &[("button", "button")]), ["field"]);
    assert_eq!(after(true, &[("c", "c"), ("", "b"), ("", "a")]), ["b", "a", "button"], "after a pointer's press no field takes a caret");
    assert_eq!(after(false, &[("b", "page")]), [""], "the page itself gone, nothing beside it is asked");
}

/// The neighbour lies below the edge. The keyboard has to see where it went;
/// after a pointer's press the page stays where it is under the pointer.
#[test]
fn only_the_keyboard_scrolls_to_where_focus_went() {
    let after = |quiet: bool| {
        let mut ui = Ui::new(theme(), |cx| {
            let gone = !cx.read::<Rows>().gone.is_empty();
            let stop = |key: &'static str| el().key(key).height(30.0).label(key).focusable();
            let list = column().key("list").keeps_focus_inside().children((!gone).then(|| stop("a"))).child(el().height(200.0)).child(stop("b"));
            column().fill_width().child(column().key("area").fill_width().height(100.0).scroll().child(list))
        });
        ui.frame(W, H, DT);
        assert!(if quiet { ui.focus_key_quietly("a") } else { ui.focus_key("a") });
        ui.update::<Rows>(|rows| rows.gone.push("a"));
        ui.settle(W, H, DT, 60);
        assert_eq!(ui.focused_key(), Some("b"));
        ui.scroll_state("area").unwrap().offset
    };
    assert!(after(false) > 0.0);
    assert_eq!(after(true), 0.0);
}

#[test]
fn a_view_reads_whether_focus_is_inside_it() {
    let mut ui = Ui::new(theme(), |cx| {
        column()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .child(cx.scope("search", |cx| {
                let inside = cx.focused();
                column()
                    .label("search panel")
                    .height(60.0)
                    .fill(if inside { Tok::Accent } else { Tok::Raised })
                    .child(cx.scope("box", |_| el().height(30.0).label("search box").focusable()))
            }))
            .child(cx.scope("other", |cx| {
                let inside = cx.focused();
                el().height(30.0).label("other").focusable().fill(if inside { Tok::Accent } else { Tok::Raised })
            }))
    });
    ui.frame(W, H, DT);
    let fill = |ui: &Ui, label: &str| {
        let tree = ui.tree_json();
        tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap()["fill"].clone()
    };
    let accent = serde_json::json!(ui.theme().accent.to_hex());
    assert_ne!(fill(&ui, "search panel"), accent);
    let builds = ui.stats().builds;
    tab(&mut ui);
    ui.frame(W, H, DT);
    assert_eq!(fill(&ui, "search panel"), accent, "focus in a descendant scope counts");
    assert_ne!(fill(&ui, "other"), accent);
    assert_eq!(ui.stats().builds, builds + 1, "a focus change rebuilds once");
    tab(&mut ui);
    ui.frame(W, H, DT);
    assert_ne!(fill(&ui, "search panel"), accent);
    assert_eq!(fill(&ui, "other"), accent);
}

#[test]
fn the_focus_ring_is_solved_against_the_surface_around_it() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .padding(10.0)
            .gap(10.0)
            .child(el().height(30.0).radius(6.0).label("on surface").focusable())
            .child(column().fill(Tok::Accent).padding(10.0).child(el().height(30.0).label("on accent").focusable()))
    });
    ui.frame(W, H, DT);
    let ring = |ui: &mut Ui| {
        tab(ui);
        ui.frame(W, H, DT);
        let quad = *ui.scene().quads().last().unwrap();
        assert_eq!(quad.border_widths, [2.0; 4]);
        assert_eq!(quad.color, [0.0; 4], "a ring, not a fill");
        let [r, g, b, a] = quad.border_color;
        (quad, Oklch::from_srgb(r / a, g / a, b / a))
    };
    let (quad, on_surface) = ring(&mut ui);
    let rect = ui.rect_of("root/#0").unwrap();
    assert_eq!(quad.rect, [rect[0] - 3.0, rect[1] - 3.0, rect[2] + 6.0, rect[3] + 6.0], "drawn outside the element");
    assert_eq!(quad.radii, [9.0; 4]);
    let (_, on_accent) = ring(&mut ui);
    assert!((on_surface.l - on_accent.l).abs() > 0.2, "{on_surface:?} vs {on_accent:?}");
    let surface_l = ui.theme().surface.l;
    let accent_l = ui.theme().accent.l;
    assert!(secant::color::lc(on_surface.l, surface_l).abs() >= 40.0);
    assert!(secant::color::lc(on_accent.l, accent_l).abs() >= 40.0);
}

#[derive(Clone, Default)]
struct Keys {
    seen: Vec<String>,
}

fn keyed(cx: &mut Cx) -> El {
    let _ = cx.read::<Keys>();
    column()
        .fill_width()
        .fill_height()
        .on_key(|act, press| {
            act.update::<Keys>(|keys| keys.seen.push(format!("root {}", press.key.name())));
            Handled::No
        })
        .shortcut("cmd-k", |act| act.update::<Keys>(|keys| keys.seen.push("root cmd-k".into())))
        .shortcut("escape", |act| act.update::<Keys>(|keys| keys.seen.push("root escape".into())))
        .child(
            column()
                .key("panel")
                .on_key(|act, press| {
                    act.update::<Keys>(|keys| keys.seen.push(format!("panel {}", press.key.name())));
                    if press.key == Key::Char('y') { Handled::Yes } else { Handled::No }
                })
                .shortcut("cmd-k", |act| act.update::<Keys>(|keys| keys.seen.push("panel cmd-k".into())))
                .child(el().height(30.0).label("inner").focusable()),
        )
        .child(el().height(30.0).label("outer").focusable())
        .child(el().key("bad").shortcut("cmd-kk", |_| {}).shortcut("hyper-k", |_| {}))
}

fn seen(ui: &mut Ui) -> Vec<String> {
    let seen = ui.read::<Keys>().seen.clone();
    ui.update::<Keys>(|keys| keys.seen.clear());
    seen
}

#[test]
fn key_presses_bubble_from_the_focus_to_the_root() {
    let mut ui = Ui::new(theme(), keyed);
    ui.frame(W, H, DT);
    tab(&mut ui);
    assert_eq!(seen(&mut ui), ["root tab"], "with nothing focused, keys start at the root");
    assert_eq!(ui.tree_json()["focused"], "root/panel/#0");
    tab(&mut ui);
    assert_eq!(seen(&mut ui), ["panel tab", "root tab"], "Tab bubbles before it moves focus");
    key(&mut ui, Key::Tab, Modifiers::SHIFT);
    seen(&mut ui);

    // Key handlers run during input: the host needs their answer now.
    assert_eq!(key(&mut ui, Key::Char('x'), Modifiers::NONE), Handled::No);
    assert_eq!(seen(&mut ui), ["panel x", "root x"]);
    assert_eq!(key(&mut ui, Key::Char('y'), Modifiers::NONE), Handled::Yes);
    assert_eq!(seen(&mut ui), ["panel y"], "a handled key stops bubbling");
}

#[test]
fn shortcuts_resolve_in_the_nearest_scope() {
    let mut ui = Ui::new(theme(), keyed);
    ui.frame(W, H, DT);
    // Nothing focused: the root's shortcut.
    assert_eq!(key(&mut ui, Key::Char('k'), Modifiers::CMD), Handled::Yes);
    assert_eq!(seen(&mut ui).last().map(String::as_str), Some("root cmd-k"));
    // Focus inside the panel: the panel's own declaration is nearer.
    tab(&mut ui);
    seen(&mut ui);
    assert_eq!(key(&mut ui, Key::Char('K'), Modifiers::CMD), Handled::Yes, "case does not matter");
    assert_eq!(seen(&mut ui).last().map(String::as_str), Some("panel cmd-k"));
    // Focus outside the panel: the root's again.
    tab(&mut ui);
    seen(&mut ui);
    key(&mut ui, Key::Char('k'), Modifiers::CMD);
    assert_eq!(seen(&mut ui).last().map(String::as_str), Some("root cmd-k"));
    key(&mut ui, Key::Escape, Modifiers::NONE);
    assert_eq!(seen(&mut ui).last().map(String::as_str), Some("root escape"));
    // Modifiers must match exactly.
    assert_eq!(key(&mut ui, Key::Char('k'), Modifiers::CMD | Modifiers::SHIFT), Handled::No);

    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("`root/bad`: `.shortcut(\"cmd-kk\", ..)`: `kk` is not a key"), "{problems}");
    assert!(problems.contains("`hyper` is not a modifier"), "{problems}");
    let tree = ui.tree_json();
    let root = &tree["nodes"][0];
    assert_eq!(root["shortcuts"], serde_json::json!(["cmd-k", "escape"]));
}

#[test]
fn unused_keys_go_back_to_the_host() {
    let mut ui = Ui::new(theme(), |_| column().fill_width().fill_height().child(el().height(20.0)));
    ui.frame(W, H, DT);
    assert_eq!(key(&mut ui, Key::Char('q'), Modifiers::NONE), Handled::No);
    assert_eq!(tab(&mut ui), Handled::No, "with nothing focusable, Tab is the host's");
    assert_eq!(ui.input(Input::KeyUp { key: Key::Left, modifiers: Modifiers::NONE }), Handled::No);
    for c in ['\u{0}', '\u{7f}', '\u{fffd}', '\u{10ffff}'] {
        assert_eq!(key(&mut ui, Key::Char(c), Modifiers::CMD | Modifiers::ALT), Handled::No);
    }

    // The release of a handled key is handled too, so the host does not
    // see half a key press.
    let mut ui = self::ui();
    assert_eq!(ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false }), Handled::Yes);
    assert_eq!(ui.input(Input::KeyUp { key: Key::Tab, modifiers: Modifiers::NONE }), Handled::Yes);
    assert_eq!(ui.input(Input::KeyUp { key: Key::Tab, modifiers: Modifiers::NONE }), Handled::No);
}

#[test]
fn enter_and_space_press_the_focused_element() {
    let mut ui = ui();
    press_label(&mut ui, "focus three");
    assert_eq!(key(&mut ui, Key::Enter, Modifiers::NONE), Handled::Yes);
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<Log>().presses, 1);
    key(&mut ui, Key::Char(' '), Modifiers::NONE);
    ui.input(Input::KeyDown { key: Key::Char(' '), modifiers: Modifiers::NONE, repeat: true });
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<Log>().presses, 2, "auto-repeat does not press again");
    // Something focused without `on_press` leaves Enter to the host.
    press_label(&mut ui, "one");
    assert_eq!(key(&mut ui, Key::Enter, Modifiers::NONE), Handled::No);
}

#[test]
fn embedded_cursor_overrides_are_opt_in_and_follow_the_nearest_declaration() {
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height()
            .child(row().height(40.).native_cursor(Cursor::Pointer).role(Role::Link)
                .child(el().size(20., 20.).label("icon"))
                .child(el().size(20., 20.).label("button").cursor(Cursor::Pointer)))
            .child(el().height(30.).native_cursor(Cursor::Pointer).disabled(true).label("disabled"))
    });
    ui.frame(W, H, DT);
    for (name, expected) in [("icon", Cursor::Pointer), ("button", Cursor::Default), ("disabled", Cursor::Default)] {
        let (x, y) = ui.find_label(name).unwrap();
        assert_eq!(ui.native_cursor_at(x, y), expected, "{name}");
        assert_eq!(ui.cursor_at(x, y), Cursor::Pointer, "{name}");
    }
    assert_eq!(ui.cursor(), Cursor::Default);
}

#[test]
fn the_cursor_is_what_the_element_under_the_pointer_asks_for() {
    let mut ui = Ui::new(theme(), |cx| {
        let value = cx.state("value", String::new);
        column()
            .fill_width()
            .fill_height()
            .child(row().height(40.0).cursor(Cursor::Pointer).label("link").child(el().size(20.0, 20.0).label("icon")))
            .child(field(value).label("field").height(30.0))
            .child(el().height(40.0).label("nothing"))
    });
    ui.frame(W, H, DT);
    assert_eq!(ui.cursor(), Cursor::Default, "no pointer yet");
    let at = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.cursor()
    };
    assert_eq!(at(&mut ui, "link"), Cursor::Pointer);
    assert_eq!(at(&mut ui, "icon"), Cursor::Pointer, "inherited from the parent");
    assert_eq!(at(&mut ui, "field"), Cursor::Text);
    let (x, y) = ui.find_label("icon").unwrap();
    assert_eq!(ui.cursor_at(x, y), Cursor::Pointer);
    assert_eq!(ui.cursor(), Cursor::Text, "a native query must not move the pointer");
    assert_eq!(ui.tree_json()["cursor"], "text");
    assert_eq!(at(&mut ui, "nothing"), Cursor::Default);
    ui.input(Input::PointerLeave);
    assert_eq!(ui.cursor(), Cursor::Default);
}

/// What a host asks when it hands the chrome the keyboard and takes it
/// back: `focus_first` focuses the first Tab stop (as Tab from nothing
/// would, inside an open trap), `has_focus` and `focused_key` say whether
/// and where a control holds focus, and `blur` lets it go so Escape can
/// give the keyboard back.
#[test]
fn hosts_hand_focus_in_ask_about_it_and_take_it_back() {
    #[derive(Clone, Default)]
    struct Trap(bool);
    let mut ui = Ui::new(theme(), |cx| {
        let trap = cx.read::<Trap>().0;
        let mut root = column()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .child(el().key("label").height(30.0).label("not a stop"))
            .child(el().key("passed-by").height(30.0).label("off the walk").focus_on_press())
            .child(el().height(30.0).label("unkeyed").focusable())
            .child(field(cx.state("q", || "words".to_string())).key("query").height(30.0).label("Query"));
        if trap {
            root = root.child(column().key("dialog").focus_scope().child(el().key("ok").height(30.0).label("OK").focusable().on_press(|_| {})));
        }
        root
    });
    ui.frame(W, H, 0.0);
    assert!(!ui.has_focus(), "nothing holds focus to begin with");
    assert_eq!(ui.focused_key(), None);
    assert!(ui.focus_first(), "there is a Tab stop");
    ui.frame(W, H, DT);
    assert!(ui.has_focus());
    // The first stop is unkeyed: it holds focus but has no key to name.
    assert_eq!(ui.focused_key(), None, "an unkeyed stop has no key");
    // Tab on from it reaches the field, whose key is named.
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(W, H, DT);
    assert_eq!(ui.focused_key(), Some("query"));
    // Blur lets it go, and a key is the host's again.
    ui.blur();
    ui.frame(W, H, DT);
    assert!(!ui.has_focus(), "blurred");
    assert_eq!(ui.focused_key(), None);
    assert_eq!(ui.input(Input::KeyDown { key: Key::Char('a'), modifiers: Modifiers::NONE, repeat: false }), Handled::No, "a key with nothing focused is the host's");
    // Inside an open trap, the first stop is the trap's.
    ui.provide(Trap(true));
    ui.frame(W, H, DT);
    assert!(ui.focus_first());
    ui.frame(W, H, DT);
    assert_eq!(ui.focused_key(), Some("ok"), "the trap's first stop");
    // Nothing to focus: false, and focus stays as it was.
    let mut empty = Ui::new(theme(), |_| column().fill_width().fill_height().fill(Tok::Surface).child(el().height(30.0).label("plain")));
    empty.frame(W, H, 0.0);
    assert!(!empty.focus_first(), "no Tab stop");
    assert!(!empty.has_focus());
}

/// A host puts the keyboard at the start of a page it opened: nothing shows,
/// and Tab goes on from there, either way, not from the first stop there is.
#[test]
fn quiet_focus_shows_nothing_and_tab_goes_on_from_it() {
    let mut ui = Ui::new(theme(), |_| {
        let stop = |key: &'static str| el().key(key).height(30.0).label(key).focusable();
        column().fill_width().fill_height().fill(Tok::Surface).children([stop("sidebar"), el().key("page").focus_on_press(), stop("first"), stop("second")])
    });
    ui.frame(W, H, 0.0);
    assert!(!ui.focus_key_quietly("missing"));
    assert!(!ui.has_focus());
    let after = |ui: &mut Ui, shift: bool| {
        assert!(ui.focus_key_quietly("page"));
        ui.frame(W, H, DT);
        assert_eq!((ui.focused_key(), ui.focus_visible()), (Some("page"), false));
        ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers { shift, ..Modifiers::NONE }, repeat: false });
        ui.frame(W, H, DT);
        assert!(ui.focus_visible(), "Tab shows where it went");
        ui.focused_key().map(str::to_string)
    };
    assert_eq!(after(&mut ui, false).as_deref(), Some("first"));
    assert_eq!(after(&mut ui, true).as_deref(), Some("sidebar"));
}

/// `focus_first` focuses as the keyboard does: a field's text is selected
/// whole, so typing replaces it.
#[test]
fn focus_first_selects_a_fields_text() {
    let mut ui = Ui::new(theme(), |cx| {
        let q = cx.state("q", || "old words".to_string());
        column().fill_width().fill_height().fill(Tok::Surface).child(field(q).key("query").height(30.0).label("Query"))
    });
    ui.frame(W, H, 0.0);
    assert!(ui.focus_first());
    ui.frame(W, H, DT);
    ui.input(Input::Commit { text: "new".into() });
    ui.frame(W, H, DT);
    let value = ui.tree_json().to_string();
    assert!(value.contains("\"new\"") && !value.contains("old words"), "typing replaced the selected text: {value}");
}

/// `shortcut_through` runs like `shortcut` (on a field, taking the key
/// from editing) but answers the host `Handled::No`.
#[test]
fn a_shortcut_through_runs_and_leaves_the_key() {
    #[derive(Clone, Default)]
    struct Hits(u32, u32);
    let mut ui = Ui::new(theme(), |cx| {
        let q = cx.state("q", || "abc".to_string());
        column()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .child(
                field(q)
                    .key("query")
                    .height(30.0)
                    .label("Query")
                    .shortcut_through("down", |act| act.update::<Hits>(|h| h.0 += 1))
                    .shortcut("up", |act| act.update::<Hits>(|h| h.1 += 1)),
            )
    });
    ui.provide(Hits::default());
    ui.frame(W, H, 0.0);
    assert!(ui.focus_key("query"));
    ui.frame(W, H, DT);
    let down = ui.input(Input::KeyDown { key: Key::Down, modifiers: Modifiers::NONE, repeat: false });
    let up = ui.input(Input::KeyDown { key: Key::Up, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(W, H, DT);
    assert_eq!((down, up), (Handled::No, Handled::Yes), "through leaves the key; a plain shortcut takes it");
    let hits = ui.read::<Hits>();
    assert_eq!((hits.0, hits.1), (1, 1), "both ran once");
}

/// A push button's press leaves focus where it is (a field keeps it);
/// Tab still reaches the button, and a plain focusable element still takes
/// focus on a press.
#[test]
fn a_press_on_a_push_button_keeps_focus_where_it_is() {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }, |cx| {
        let name = cx.state("name", String::new);
        column()
            .gap(8.0)
            .child(field(name).key("name").label("Name").width(160.0).height(24.0))
            .child(el().key("go").size(60.0, 24.0).label("Go").focusable().press_keeps_focus().on_press(|_| {}))
            .child(el().key("tile").size(60.0, 24.0).label("Tile").focusable().on_press(|_| {}))
    });
    ui.frame(300.0, 200.0, 0.0);
    let click = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(300.0, 200.0, 0.0);
    };
    click(&mut ui, "Name");
    assert_eq!(ui.focused_key(), Some("name"));
    click(&mut ui, "Go");
    assert_eq!(ui.focused_key(), Some("name"), "the button's press left the field focused");
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(300.0, 200.0, 0.0);
    assert_eq!(ui.focused_key(), Some("go"), "Tab reaches it");
    click(&mut ui, "Tile");
    assert_eq!(ui.focused_key(), Some("tile"), "a plain focusable element takes focus on a press");
}
