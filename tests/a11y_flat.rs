//! The accessibility tree as the flat list UIKit's adapter serves
//! (`Bridge::elements`): what is on it, in what order, what each says and
//! does, and paging, backing out and modals through it.

use accesskit::{Action, ActionRequest, TreeId};
use secant::a11y::{Bridge, Element, GroupKind, Toward, Traits};
use secant::prelude::*;

const W: f32 = 300.0;
const H: f32 = 400.0;

fn ui(view: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }, view);
    settle(&mut ui);
    ui
}

fn settle(ui: &mut Ui) {
    ui.settle(W, H, 1.0 / 120.0, 400);
}

fn find<'a>(list: &'a [Element], label: &str) -> &'a Element {
    let found: Vec<&Element> = list.iter().filter(|e| e.label == label).collect();
    assert_eq!(found.len(), 1, "one {label:?} in {:?}", labels(list));
    found[0]
}

fn labels(list: &[Element]) -> Vec<&str> {
    list.iter().map(|e| e.label.as_str()).collect()
}

fn act(bridge: &mut Bridge, ui: &mut Ui, element: &Element, action: Action) -> bool {
    let done = bridge.act(ui, &ActionRequest { action, target_tree: TreeId::ROOT, target_node: element.id, data: None }).yes();
    settle(ui);
    done
}

#[test]
fn everything_is_on_the_list_once_and_says_what_it_is() {
    let mut ui = ui(|cx| {
        let on = cx.state("on", || true);
        let query = cx.state("query", String::new);
        let secret = cx.state("secret", || String::from("abc"));
        let now = on.get(cx);
        column()
            .child(text("Settings").heading(1))
            .child(row().role(Role::Search).child(field(query).label("Find").placeholder("Search or enter address").width(200.0)))
            .child(field(secret).label("Password").secure().width(200.0))
            .child(
                row().role(Role::Switch).selected(now).focusable().on_press(move |act| on.set(act, !now)).child(text("Block ads")).description("On every page"),
            )
            .child(row().role(Role::ListItem).on_press(|_| {}).child(text("Wikipedia")).child(text("en.wikipedia.org")).child(
                el().size(20.0, 20.0).role(Role::Button).label("Close").on_press(|_| {}),
            ))
            .child(row().role(Role::TabList).children(["One", "Two"].map(|n| text(n).role(Role::Tab).selected(n == "Two").on_press(|_| {}))))
            .child(el().size(100.0, 4.0).role(Role::ProgressBar).label("Loading").range(1.0, 0.0, 4.0))
            .child(text("Read the terms").role(Role::Link).on_press(|_| {}))
            .child(text("Just words"))
            .child(el().size(10.0, 10.0).role(Role::Button).label("Not now").on_press(|_| {}).disabled(true))
            .child(row().label("Nothing yet"))
            .child(el().size(5.0, 5.0).fill(Tok::Accent))
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    assert_eq!(
        labels(&list),
        ["Settings", "Find", "Password", "Block ads", "Wikipedia, en.wikipedia.org", "Close", "One", "Two", "Loading", "Read the terms", "Just words", "Not now", "Nothing yet"]
    );
    let is = |label: &str, traits: &[Traits]| {
        let all = [
            Traits::BUTTON, Traits::LINK, Traits::HEADER, Traits::IMAGE, Traits::STATIC_TEXT, Traits::ADJUSTABLE, Traits::TOGGLE, Traits::SELECTED,
            Traits::DISABLED, Traits::FIELD, Traits::SEARCH_FIELD, Traits::UPDATES_OFTEN, Traits::FOCUSED,
        ];
        for t in all {
            assert_eq!(find(&list, label).traits.has(t), traits.contains(&t), "{label} {t:?}");
        }
    };
    is("Settings", &[Traits::HEADER]);
    is("Find", &[Traits::FIELD, Traits::SEARCH_FIELD]);
    is("Password", &[Traits::FIELD]);
    is("Block ads", &[Traits::TOGGLE]);
    is("Wikipedia, en.wikipedia.org", &[Traits::BUTTON]);
    is("Two", &[Traits::BUTTON, Traits::SELECTED]);
    is("One", &[Traits::BUTTON]);
    is("Loading", &[Traits::UPDATES_OFTEN]);
    is("Read the terms", &[Traits::LINK]);
    is("Just words", &[Traits::STATIC_TEXT]);
    is("Nothing yet", &[Traits::STATIC_TEXT]);
    assert!(find(&list, "Not now").traits.has(Traits::DISABLED));
    assert_eq!(find(&list, "Settings").level, Some(1));
    assert_eq!(find(&list, "Find").value.as_deref(), Some("Search or enter address"));
    assert_eq!(find(&list, "Password").value.as_deref(), Some("\u{2022}\u{2022}\u{2022}"));
    assert_eq!(find(&list, "Loading").value.as_deref(), Some("25%"));
    let switch = find(&list, "Block ads").clone();
    assert_eq!((switch.value.as_deref(), switch.hint.as_deref()), (Some("1"), Some("On every page")));

    // A double tap: the same id, the new value.
    assert!(act(&mut bridge, &mut ui, &switch, Action::Click));
    let list = bridge.elements(&ui);
    let after = find(&list, "Block ads");
    assert_eq!((after.id, after.value.as_deref()), (switch.id, Some("0")));
    let field = find(&list, "Find").clone();
    assert!(act(&mut bridge, &mut ui, &field, Action::Click));
    assert!(find(&bridge.elements(&ui), "Find").traits.has(Traits::FOCUSED));
}

#[test]
fn a_group_that_answers_for_its_bare_parts_is_nothing_to_stop_on() {
    let ui = ui(|_| {
        column()
            .child(column().role(Role::Group).on_press(|act| act.blur()).child(text("History").heading(1)).child(text("Clear").role(Role::Button).on_press(|_| {})))
            .child(row().role(Role::Group).label("Card").on_press(|_| {}).child(text("Kyoto")))
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    assert_eq!(labels(&list), ["History", "Clear", "Card"]);
}

#[test]
fn a_list_scrolls_by_pages_and_to_the_element_the_cursor_lands_on() {
    let mut ui = ui(|_| {
        column().child(text("Above").height(50.0)).child(
            column().key("list").size(W, 200.0).scroll().children((0..20).map(|i| text(format!("Row {i}")).key(i).height(50.0).fill_width())),
        )
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    assert_eq!(list.len(), 21, "those out of sight too: {:?}", labels(&list));
    let row = |list: &[Element], i: usize| find(list, &format!("Row {i}")).clone();
    assert!(!row(&list, 3).away && row(&list, 4).away);
    assert_eq!(row(&list, 0).frame, [0.0, 50.0, W, 50.0]);

    assert_eq!(bridge.scroll_page(&mut ui, row(&list, 0).id, Toward::Up), None, "at the top");
    assert_eq!(bridge.scroll_page(&mut ui, find(&list, "Above").id, Toward::Down), None, "not in the list");
    assert_eq!(bridge.scroll_page(&mut ui, row(&list, 0).id, Toward::Down), Some((2, 5)));
    settle(&mut ui);
    let list = bridge.elements(&ui);
    assert!(row(&list, 0).away && !row(&list, 5).away, "{:?}", row(&list, 5));

    assert!(act(&mut bridge, &mut ui, &row(&list, 19), Action::ScrollIntoView));
    let list = bridge.elements(&ui);
    let last = row(&list, 19);
    assert!(!last.away);
    assert_eq!(last.frame, [0.0, 200.0, W, 50.0]);
    assert_eq!(bridge.scroll_page(&mut ui, last.id, Toward::Down), None, "at the end");
}

/// Only what shows of an element is its frame: a highlight never runs over
/// the bar a list scrolls under.
#[test]
fn a_cut_elements_frame_is_what_shows_of_it() {
    let mut ui = ui(|_| column().key("list").height(120.0).fill_width().scroll().children((0..9).map(|i| text(format!("Row {i}")).key(i).height(50.0).fill_width())));
    let list = Bridge::new().elements(&ui);
    assert_eq!(find(&list, "Row 2").frame, [0.0, 100.0, W, 20.0]);
    settle(&mut ui);
}

#[test]
fn a_modal_is_all_there_is_and_the_scrub_closes_it() {
    let mut ui = ui(|cx| {
        let open = cx.state("open", || false);
        let dialog = open.get(cx).then(|| {
            column()
                .role(Role::Dialog)
                .label("Clear history?")
                .modal()
                .on_dismiss(move |act| open.set(act, false))
                .child(text("Clear history?").heading(2))
                .child(el().size(60.0, 20.0).role(Role::Button).label("Clear").on_press(|_| {}))
                .layer(Place::Surface)
        });
        column()
            .child(el().size(60.0, 20.0).role(Role::Button).label("Behind").on_press(move |act| open.set(act, true)))
            .children(dialog)
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    assert_eq!(labels(&list), ["Behind"]);
    assert!(!bridge.escape(&mut ui).yes(), "nothing to back out of");
    assert!(act(&mut bridge, &mut ui, &list[0], Action::Click));
    assert_eq!(labels(&bridge.elements(&ui)), ["Clear history?", "Clear"]);
    assert!(bridge.escape(&mut ui).yes());
    settle(&mut ui);
    assert_eq!(labels(&bridge.elements(&ui)), ["Behind"]);
}

#[test]
fn sliders_menus_and_actions_are_on_the_element() {
    let mut ui = ui(|cx| {
        let at = cx.state("at", || 2i32);
        let now = at.get(cx);
        column()
            .child(el().size(50.0, 20.0).label("Zoom").range(now as f64, 0.0, 4.0).on_adjust(move |act, adjust| {
                at.set(act, if adjust == Adjust::Increment { now + 1 } else { now - 1 })
            }))
            .child(text("Tab").role(Role::Tab).on_press(|_| {}).on_context_menu(|_, _| {}).action("Close", |_| {}).action("Pin", |_| {}))
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    let zoom = find(&list, "Zoom").clone();
    assert!(zoom.traits.has(Traits::ADJUSTABLE));
    assert_eq!(zoom.value.as_deref(), Some("50%"));
    assert!(act(&mut bridge, &mut ui, &zoom, Action::Increment));
    assert_eq!(find(&bridge.elements(&ui), "Zoom").value.as_deref(), Some("75%"));
    let tab = find(&list, "Tab");
    assert!(tab.menu && tab.presses);
    assert_eq!(tab.actions, ["Close", "Pin"]);
}

/// What is read out without being asked: announcements, and an alert or a
/// status when it comes or its words change; not what was there to begin
/// with, and nothing twice.
#[test]
fn news_is_read_out_once() {
    let mut ui = ui(|cx| {
        let count = cx.state("count", || 3);
        let failed = cx.state("failed", || false);
        let n = count.get(cx);
        column()
            .child(row().role(Role::Status).child(text(format!("{n} results"))).child(text("for \u{201c}rust\u{201d}")))
            .child(el().size(60.0, 20.0).role(Role::Button).label("Less").on_press(move |act| {
                count.set(act, n - 1);
                act.announce("Filtered");
            }))
            .child(el().size(60.0, 20.0).role(Role::Button).label("Break").on_press(move |act| failed.set(act, true)))
            .children(failed.get(cx).then(|| text("No connection").role(Role::Alert)))
    });
    let mut bridge = Bridge::new();
    let mut hear = |bridge: &mut Bridge, ui: &Ui| {
        bridge.elements(ui);
        bridge.take_news().into_iter().map(|news| (news.text, news.urgent)).collect::<Vec<_>>()
    };
    assert_eq!(hear(&mut bridge, &ui), []);
    let list = bridge.elements(&ui);
    let press = |bridge: &mut Bridge, ui: &mut Ui, label: &str| {
        let ask = ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: find(&list, label).id, data: None };
        assert!(bridge.act(ui, &ask).yes());
        ui.frame(W, H, 1.0 / 120.0);
    };
    press(&mut bridge, &mut ui, "Less");
    assert_eq!(hear(&mut bridge, &ui), [("Filtered".to_string(), false), ("2 results, for \u{201c}rust\u{201d}".to_string(), false)]);
    assert_eq!(hear(&mut bridge, &ui), []);
    press(&mut bridge, &mut ui, "Break");
    assert_eq!(hear(&mut bridge, &ui), [("No connection".to_string(), true)]);
    assert_eq!(hear(&mut bridge, &ui), []);
}

#[test]
fn elements_carry_what_an_app_says_for_tests_voices_and_rotors() {
    let ui = ui(|_| {
        column()
            .child(row().role(Role::Toolbar).label("Bar").child(
                el().size(20.0, 20.0).role(Role::Button).label("Reload page").identifier("reload").spoken_as(["Reload", "Refresh"]).on_press(|_| {}),
            ))
            .child(column().role(Role::List).label("Open tabs").children(["東京", "大阪"].map(|t| text(t).lang("ja").rotor("Tabs").on_press(|_| {}))))
            .child(row().role(Role::TabList).child(text("One").role(Role::Tab).on_press(|_| {})))
            .child(text("Plain"))
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    let reload = find(&list, "Reload page");
    assert_eq!((reload.identifier.as_deref(), &reload.spoken[..]), (Some("reload"), &["Reload".to_string(), "Refresh".into()][..]));
    let tokyo = find(&list, "東京");
    assert_eq!((tokyo.lang.as_deref(), &tokyo.rotors[..]), (Some("ja"), &["Tabs".to_string()][..]));
    let group = |label: &str| bridge.group(find(&list, label).group?).map(|g| (g.kind, g.label.as_str()));
    assert_eq!(group("Reload page"), Some((GroupKind::Landmark, "Bar")));
    assert_eq!(group("東京"), Some((GroupKind::List, "Open tabs")));
    assert_eq!(group("One"), Some((GroupKind::Tabs, "")));
    assert_eq!(group("Plain"), None);
    assert!(reload.interactive() && !find(&list, "Plain").interactive());
}

#[test]
fn a_hole_has_its_place_in_the_reading_order() {
    let ui = ui(|_| {
        column()
            .child(text("Above"))
            .child(el().size(W, 100.0).cut().report("page").child(text("Over the page")))
            .child(text("Below"))
    });
    let list = Bridge::new().elements(&ui);
    let order: Vec<&str> = list.iter().map(|e| e.hole.as_deref().unwrap_or(&e.label)).collect();
    assert_eq!(order, ["Above", "page", "Over the page", "Below"]);
}

#[test]
fn the_screen_in_front_is_the_last_one() {
    let mut ui = ui(|cx| {
        let open = cx.state("open", || false);
        let page = column()
            .screen("Settings")
            .child(text("Settings").heading(1))
            .child(text("Open").on_press(move |act| {
                open.set(act, true);
                act.read_from("sheet");
            }));
        let sheet = column().key("sheet").modal().label("Sure?").child(text("Yes").on_press(move |act| open.set(act, false)));
        stack().child(page).children(open.get(cx).then_some(sheet))
    });
    let mut bridge = Bridge::new();
    let list = bridge.elements(&ui);
    let screen = bridge.screen().cloned().expect("a screen");
    assert_eq!((screen.name.as_str(), screen.first), ("Settings", Some(find(&list, "Settings").id)));
    let open = find(&list, "Open").clone();
    assert!(act(&mut bridge, &mut ui, &open, Action::Click));
    let to = ui.take_read_from().expect("asked for");
    assert_eq!(ui.take_read_from(), None);
    let list = bridge.elements(&ui);
    assert_eq!((labels(&list), bridge.screen().map(|s| s.name.as_str())), (vec!["Yes"], Some("Sure?")));
    assert_eq!(bridge.found(&to), Some(list[0].id));
    let yes = list[0].clone();
    assert!(act(&mut bridge, &mut ui, &yes, Action::Click));
    let list = bridge.elements(&ui);
    assert_eq!(bridge.screen().map(|s| s.id), Some(screen.id));
    assert_eq!(find(&list, "Open").id, open.id, "a reader can go back to where it was");
}

#[test]
fn a_magic_tap_and_a_large_name_reach_their_controls() {
    let mut ui = ui(|cx| {
        let (played, pressed) = (cx.state("played", || 0), cx.state("pressed", || 0));
        column()
            .on_magic_tap(move |act| played.update(act, |n| *n += 1))
            .child(row().large_content().child(el().size(40.0, 40.0).label("Tabs").on_press(move |act| pressed.update(act, |n| *n += 1))))
            .child(el().size(40.0, 40.0).label("Not in a bar").on_press(|_| {}))
            .child(row().large_content().child(el().size(40.0, 40.0).label("Held").on_press(|_| {}).gesture(Gesture::long_press(|_, _| {}))))
            .child(text(format!("{} {}", played.get(cx), pressed.get(cx))))
    });
    assert!(ui.magic_tap().yes());
    let large = ui.large_content_at(10.0, 10.0).expect("a control in a bar");
    assert_eq!(large.title, "Tabs");
    assert_eq!(ui.large_content_at(10.0, 60.0), None);
    assert_eq!(ui.large_content_at(10.0, 100.0), None, "a finger that rests on it does something else");
    assert!(ui.press_large(&large).yes());
    settle(&mut ui);
    find(&Bridge::new().elements(&ui), "1 1");
}

#[test]
fn controls_without_a_name_are_told_of() {
    let ui = ui(|cx| {
        let value = cx.state("value", String::new);
        column()
            .child(el().key("icon").size(20.0, 20.0).on_press(|_| {}))
            .child(el().size(20.0, 20.0).label("Back").on_press(|_| {}))
            .child(row().on_press(|_| {}).child(text("Words")))
            .child(field(value).key("bare").width(50.0))
            .child(field(value).placeholder("Search").width(50.0))
            .child(row().decorative().child(el().size(20.0, 20.0).on_press(|_| {})))
    });
    let told = ui.unnamed_controls();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("icon") && told[1].contains("bare"), "{told:?}");
    find(&Bridge::new().elements(&ui), "Search");
}

#[test]
fn what_is_drawn_over_what_doesnt_change_what_is_read_first() {
    let mut ui = ui(|_| {
        let part = |name: &'static str| el().size(50.0, 50.0).left(0.0).top(0.0).child(text(name)).child(text(format!("in {name}")));
        stack().size(100.0, 100.0).child(part("cards").z(1)).child(part("list").z(-1)).child(part("bar"))
    });
    assert_eq!(labels(&Bridge::default().elements(&mut ui)), ["cards", "in cards", "list", "in list", "bar", "in bar"]);
}
