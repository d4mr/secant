//! Layers: elements drawn above everything, out of their place in the
//! tree. Anchored placement with flip and shift, escaping clips, modal
//! focus and blocking, opt-in dismissal, and tooltip timing.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 200.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn frame(ui: &mut Ui) {
    ui.frame(W, W, DT);
}

fn node(ui: &Ui, label: &str) -> Option<serde_json::Value> {
    ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).cloned()
}

fn rect(ui: &Ui, label: &str) -> [f32; 4] {
    let node = node(ui, label).unwrap_or_else(|| panic!("no `{label}`"));
    let r = node["rect"].as_array().unwrap();
    std::array::from_fn(|i| r[i].as_f64().unwrap() as f32)
}

fn order(ui: &Ui, label: &str) -> usize {
    ui.tree_json()["nodes"].as_array().unwrap().iter().position(|n| n["label"] == label).unwrap()
}

fn click(ui: &mut Ui, x: f32, y: f32) {
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    frame(ui);
    frame(ui);
}

fn key(ui: &mut Ui, key: Key) -> Handled {
    let handled = ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false });
    ui.input(Input::KeyUp { key, modifiers: Modifiers::NONE });
    frame(ui);
    frame(ui);
    handled
}

fn focused(ui: &Ui) -> Option<String> {
    let path = ui.tree_json()["focused"].as_str()?.to_string();
    let nodes = ui.tree_json()["nodes"].as_array().unwrap().clone();
    nodes.iter().find(|n| n["path"] == path.as_str()).and_then(|n| n["label"].as_str().map(String::from))
}

#[derive(Clone, Default)]
struct Count(u32, u32);

#[test]
fn a_layer_escapes_clips_draws_on_top_and_is_hit_first() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(
                el().size(100.0, 30.0).clip().fill(Tok::Raised).label("anchor").child(
                    column()
                        .layer(Place::MENU)
                        .size(80.0, 60.0)
                        .fill(Tok::Sunken)
                        .label("menu")
                        .on_press(|act| act.update::<Count>(|c| c.0 += 1)),
                ),
            )
            .child(el().size(200.0, 100.0).fill(Tok::Raised).label("below").on_press(|act| act.update::<Count>(|c| c.1 += 1)))
    });
    ui.provide(Count::default());
    frame(&mut ui);
    // Below its anchor, 4 points away, kept 8 points in from the edge.
    assert_eq!(rect(&ui, "menu"), [8.0, 34.0, 80.0, 60.0]);
    assert!(ui.find_label("menu").is_some(), "the anchor's clip does not cut it");
    assert!(order(&ui, "menu") > order(&ui, "below"), "painted after everything");
    // It takes no room where it was written: "below" sits right under the anchor.
    assert_eq!(rect(&ui, "below")[1], 30.0);
    click(&mut ui, 40.0, 60.0);
    let count = ui.read::<Count>();
    assert_eq!((count.0, count.1), (1, 0), "the layer is hit, not what is under it");
}

#[test]
fn a_layer_still_belongs_to_the_tree_it_was_written_in() {
    // Fading the whole tree out fades its layers too.
    let mut ui = Ui::new(theme(), |_| {
        column().opacity(0.0).child(el().size(40.0, 20.0).child(el().layer(Place::MENU).size(80.0, 60.0).fill(Tok::Raised)))
    });
    frame(&mut ui);
    assert!(ui.scene().prims.is_empty(), "nothing drawn: {}", ui.scene().prims.len());
}

#[test]
fn surface_layers_are_pinned_to_the_surface_not_their_parent() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .left(10.0)
            .top(20.0)
            .size(50.0, 50.0)
            .child(el().layer(Place::Surface).left(5.0).top(5.0).size(10.0, 10.0).fill(Tok::Raised).label("pinned"))
            .child(el().layer(Place::Surface).size(30.0, 10.0).fill(Tok::Raised).label("corner"))
            .child(el().layer(Place::Surface).right(8.0).bottom(8.0).size(60.0, 30.0).fill(Tok::Raised).label("toast"))
    });
    frame(&mut ui);
    assert_eq!(rect(&ui, "pinned"), [5.0, 5.0, 10.0, 10.0]);
    assert_eq!(rect(&ui, "corner"), [0.0, 0.0, 30.0, 10.0], "its own size, at the top-left");
    assert_eq!(rect(&ui, "toast"), [132.0, 162.0, 60.0, 30.0]);
}

#[test]
fn anchored_layers_flip_and_shift_to_stay_on_the_surface() {
    let menu = |name: &'static str, place: Place| el().layer(place).size(100.0, 60.0).fill(Tok::Sunken).label(name);
    let mut ui = Ui::new(theme(), move |_| {
        stack()
            .size(W, W)
            .child(el().left(10.0).top(10.0).size(40.0, 20.0).fill(Tok::Raised).child(menu("fits", Place::MENU)))
            .child(el().left(150.0).top(170.0).size(40.0, 20.0).fill(Tok::Raised).child(menu("flipped", Place::MENU)))
            .child(el().left(10.0).top(100.0).size(40.0, 20.0).fill(Tok::Raised).child(menu("centered", Place::TOOLTIP)))
            .child(
                el().left(170.0)
                    .top(60.0)
                    .size(20.0, 20.0)
                    .fill(Tok::Raised)
                    .child(menu("right", Place::Anchored { side: Side::Right, along: Along::Start, gap: 2.0 })),
            )
    });
    frame(&mut ui);
    assert_eq!(rect(&ui, "fits"), [10.0, 34.0, 100.0, 60.0]);
    // No room below (200 - 194 - 8 < 60), room above: flipped above, then
    // shifted left so its right edge is 8 points in.
    assert_eq!(rect(&ui, "flipped"), [92.0, 106.0, 100.0, 60.0]);
    // Centered under a 40-wide anchor would start at -20: shifted to 8.
    assert_eq!(rect(&ui, "centered"), [8.0, 126.0, 100.0, 60.0]);
    // No room on the right: on the left, 2 points away.
    assert_eq!(rect(&ui, "right"), [68.0, 60.0, 100.0, 60.0]);
}

#[derive(Clone, Default)]
struct Rebuild(u32);

#[test]
fn an_anchored_layer_moves_with_its_scrolled_anchor() {
    let mut ui = Ui::new(theme(), |cx| {
        let _ = cx.read::<Rebuild>();
        column().size(W, W).scroll().child(el().size(W, 150.0)).child(
            el().size(60.0, 20.0).fill(Tok::Raised).label("anchor").child(
                el().layer(Place::MENU).size(80.0, 30.0).fill(Tok::Sunken).label("menu"),
            ),
        ).child(el().size(W, 400.0))
    });
    ui.provide(Rebuild(0));
    frame(&mut ui);
    // No room below (200 - 174 - 8 < 30): above.
    assert_eq!(rect(&ui, "menu")[1], 116.0);
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -30.0, precise: true, phase: ScrollPhase::Changed });
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: 0.0, precise: true, phase: ScrollPhase::Ended });
    ui.settle(W, W, DT, 600);
    let anchor = rect(&ui, "anchor");
    assert!(anchor[1] < 150.0, "scrolled: {anchor:?}");
    assert_eq!(rect(&ui, "menu")[1], anchor[1] - 34.0, "the menu follows without a rebuild");
    // Placed again from where the anchor is on screen: room below now.
    ui.update::<Rebuild>(|r| r.0 += 1);
    frame(&mut ui);
    assert_eq!(rect(&ui, "menu")[1], anchor[1] + 24.0);
}

#[derive(Clone, Default)]
struct Open(bool);

#[test]
fn a_modal_takes_focus_traps_it_blocks_what_is_under_it_and_gives_it_back() {
    let mut ui = Ui::new(theme(), |cx| {
        let open = cx.read::<Open>().0;
        let mut root = column()
            .child(el().size(40.0, 40.0).fill(Tok::Raised).label("behind").focusable().on_press(|act| act.update::<Count>(|c| c.0 += 1)))
            .child(el().size(40.0, 40.0).fill(Tok::Raised).label("opener").focusable());
        if open {
            root = root.child(
                column()
                    .modal()
                    .left(100.0)
                    .top(100.0)
                    .size(80.0, 80.0)
                    .fill(Tok::Sunken)
                    .label("dialog")
                    .child(el().size(30.0, 20.0).fill(Tok::Raised).label("ok").focusable())
                    .child(el().size(30.0, 20.0).fill(Tok::Raised).label("cancel").focusable()),
            );
        }
        root
    });
    ui.provide(Count::default());
    ui.provide(Open(false));
    frame(&mut ui);
    key(&mut ui, Key::Tab);
    key(&mut ui, Key::Tab);
    assert_eq!(focused(&ui).as_deref(), Some("opener"));

    ui.update::<Open>(|o| o.0 = true);
    frame(&mut ui);
    frame(&mut ui);
    assert_eq!(node(&ui, "dialog").unwrap()["role"], "dialog");
    assert_eq!(focused(&ui).as_deref(), Some("ok"), "it takes focus");
    key(&mut ui, Key::Tab);
    assert_eq!(focused(&ui).as_deref(), Some("cancel"));
    key(&mut ui, Key::Tab);
    assert_eq!(focused(&ui).as_deref(), Some("ok"), "Tab stays inside");

    click(&mut ui, 20.0, 20.0);
    assert_eq!(ui.read::<Count>().0, 0, "nothing under it can be pressed");
    assert!(!ui.interactive_at(20.0, 20.0));
    assert_eq!(ui.cursor(), Cursor::Default);
    // A press outside a modal does not move focus out of it either.
    assert_eq!(focused(&ui).as_deref(), Some("ok"));

    ui.update::<Open>(|o| o.0 = false);
    frame(&mut ui);
    frame(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("opener"), "focus goes back");
    click(&mut ui, 20.0, 20.0);
    assert_eq!(ui.read::<Count>().0, 1, "unblocked once it is gone");
}

#[derive(Clone, Default)]
struct Menus {
    open: bool,
    sub: bool,
    dismissed: u32,
    sub_dismissed: u32,
}

fn menus() -> Ui {
    let mut ui = Ui::new(theme(), |cx| {
        let menus = cx.read::<Menus>();
        let mut anchor = el()
            .size(60.0, 20.0)
            .fill(Tok::Raised)
            .label("anchor")
            .on_press(|act| act.update::<Menus>(|m| m.open = !m.open));
        if menus.open {
            let mut item = el().size(60.0, 20.0).fill(Tok::Raised).label("item");
            if menus.sub {
                item = item.child(
                    el().layer(Place::Anchored { side: Side::Right, along: Along::Start, gap: 0.0 })
                        .size(50.0, 40.0)
                        .fill(Tok::Sunken)
                        .label("sub")
                        .on_dismiss(|act| act.update::<Menus>(|m| (m.sub, m.sub_dismissed) = (false, m.sub_dismissed + 1))),
                );
            }
            anchor = anchor.child(
                column()
                    .layer(Place::MENU)
                    .size(80.0, 60.0)
                    .fill(Tok::Sunken)
                    .label("menu")
                    .on_dismiss(|act| act.update::<Menus>(|m| (m.open, m.dismissed) = (false, m.dismissed + 1)))
                    .child(item),
            );
        }
        column().child(anchor).child(el().size(W, 150.0).fill(Tok::Raised).label("page"))
    });
    ui.provide(Menus::default());
    frame(&mut ui);
    ui
}

#[test]
fn escape_dismisses_the_topmost_dismissible_layer() {
    let mut ui = menus();
    assert_eq!(key(&mut ui, Key::Escape), Handled::No, "nothing to dismiss: the host gets Escape");
    ui.update::<Menus>(|m| (m.open, m.sub) = (true, true));
    frame(&mut ui);
    assert!(node(&ui, "sub").is_some());
    assert_eq!(key(&mut ui, Key::Escape), Handled::Yes);
    let m = ui.read::<Menus>();
    assert_eq!((m.open, m.sub, m.dismissed, m.sub_dismissed), (true, false, 0, 1), "the submenu first");
    key(&mut ui, Key::Escape);
    let m = ui.read::<Menus>();
    assert_eq!((m.open, m.dismissed), (false, 1));
}

#[test]
fn a_press_outside_dismisses_but_not_on_the_anchor_or_inside() {
    let mut ui = menus();
    ui.update::<Menus>(|m| (m.open, m.sub) = (true, true));
    frame(&mut ui);
    let sub = rect(&ui, "sub");
    let item = rect(&ui, "item");
    // Inside the submenu: inside the menu too, through where it was written.
    click(&mut ui, sub[0] + 10.0, sub[1] + 10.0);
    click(&mut ui, item[0] + 10.0, item[1] + 10.0);
    let m = ui.read::<Menus>();
    assert_eq!((m.open, m.sub, m.dismissed, m.sub_dismissed), (true, true, 0, 0));
    // The anchor toggles the menu itself; that press is not a dismissal.
    click(&mut ui, 10.0, 10.0);
    let m = ui.read::<Menus>();
    assert_eq!((m.open, m.dismissed), (false, 0), "closed by its anchor, not dismissed");
    ui.update::<Menus>(|m| (m.open, m.sub) = (true, false));
    frame(&mut ui);
    click(&mut ui, 150.0, 150.0);
    let m = ui.read::<Menus>();
    assert_eq!((m.open, m.dismissed), (false, 1), "a press on the page dismisses");
}

/// Holding a button down counts nothing as under the pointer, but its
/// tooltip stays suppressed through the hold and after it: it comes back
/// only once the pointer has left the button.
#[test]
fn a_held_press_keeps_its_tooltip_suppressed_until_the_pointer_leaves() {
    let mut ui = Ui::new(theme(), |_| {
        row()
            .child(el().size(40.0, 40.0).fill(Tok::Raised).label("go").tooltip(|| text("tip go")).on_press(|act| act.update::<Count>(|c| c.0 += 1)))
            .child(el().size(40.0, 40.0).fill(Tok::Raised).label("plain"))
    });
    ui.provide(Count::default());
    let wait = |ui: &mut Ui, secs: f32| {
        let mut t = 0.0;
        while t < secs - 1e-4 {
            ui.frame(W, W, 0.05);
            t += 0.05;
        }
    };
    frame(&mut ui);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    wait(&mut ui, 0.55);
    assert!(node(&ui, "tip go").is_some(), "shown after the delay");
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    wait(&mut ui, 0.3);
    assert!(node(&ui, "tip go").is_none(), "hidden by the press");
    ui.input(Input::PointerUp { x: 20.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(ui.read::<Count>().0, 1);
    wait(&mut ui, 1.0);
    assert!(node(&ui, "tip go").is_none(), "not back while the pointer stays on the button");
    ui.input(Input::PointerMove { x: 60.0, y: 20.0 });
    frame(&mut ui);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    wait(&mut ui, 0.55);
    assert!(node(&ui, "tip go").is_some(), "back once the pointer left and returned");
}

#[test]
fn tooltips_wait_then_stay_warm_and_a_press_hides_them() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(
                row()
                    .child(el().size(40.0, 40.0).fill(Tok::Raised).label("a").tooltip(|| text("tip a")))
                    .child(el().size(40.0, 40.0).fill(Tok::Raised).label("b").tooltip(|| text("tip b")))
                    .child(el().size(40.0, 40.0).fill(Tok::Raised).label("plain")),
            )
            .child(el().size(W, 100.0).fill(Tok::Sunken).label("under").on_press(|act| act.update::<Count>(|c| c.0 += 1)))
    });
    ui.provide(Count::default());
    let shown = |ui: &Ui| ["tip a", "tip b"].into_iter().find(|t| node(ui, t).is_some());
    let wait = |ui: &mut Ui, secs: f32| {
        let mut t = 0.0;
        while t < secs - 1e-4 {
            ui.frame(W, W, 0.05);
            t += 0.05;
        }
    };
    frame(&mut ui);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    frame(&mut ui);
    let wake = ui.wake_in().unwrap();
    assert!(wake > 0.4 && wake <= 0.5, "the host is told when to come back: {wake}");
    wait(&mut ui, 0.4);
    assert_eq!(shown(&ui), None, "not before the delay");
    wait(&mut ui, 0.15);
    assert_eq!(shown(&ui), Some("tip a"));
    assert_eq!(node(&ui, "tip a").unwrap()["role"], "tooltip");
    let tip = rect(&ui, "tip a");
    assert!(tip[1] >= 46.0 - 0.01, "below its element: {tip:?}");
    // The tooltip is never hit: a press on it reaches what is under it.
    let (x, y) = (tip[0] + 2.0, tip[1] + 2.0);
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    frame(&mut ui);
    assert_eq!(ui.read::<Count>().0, 1);
    assert_eq!(shown(&ui), None);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    wait(&mut ui, 0.55);
    assert_eq!(shown(&ui), Some("tip a"));

    // Warm: straight to the next one.
    ui.input(Input::PointerMove { x: 60.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(shown(&ui), Some("tip b"), "shown at once while warm");
    ui.input(Input::PointerMove { x: 100.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(shown(&ui), None);
    wait(&mut ui, 0.3);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(shown(&ui), Some("tip a"), "still warm soon after one hid");

    // A press hides it and keeps it hidden until the pointer leaves.
    ui.input(Input::PointerDown { x: 20.0, y: 20.0 });
    ui.input(Input::PointerUp { x: 20.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(shown(&ui), None);
    wait(&mut ui, 1.0);
    assert_eq!(shown(&ui), None, "not back while the pointer stays");
    assert_eq!(ui.wake_in(), None, "nothing to wake for");
    ui.input(Input::PointerMove { x: 60.0, y: 20.0 });
    wait(&mut ui, 0.55);
    assert_eq!(shown(&ui), Some("tip b"));
    // A press cools tooltips: the next one waits, however soon.
    ui.input(Input::PointerDown { x: 60.0, y: 20.0 });
    ui.input(Input::PointerUp { x: 60.0, y: 20.0 });
    frame(&mut ui);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(shown(&ui), None, "cold after a press");
    wait(&mut ui, 0.55);
    assert_eq!(shown(&ui), Some("tip a"));
    // Cold again after a long gap.
    ui.input(Input::PointerLeave);
    frame(&mut ui);
    wait(&mut ui, 1.0);
    ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    frame(&mut ui);
    assert_eq!(shown(&ui), None, "cold after a long gap");
}

#[test]
fn hostile_layers_do_not_panic() {
    let mut ui = Ui::new(theme(), |_| {
        // A layer as the root, NaN gaps, huge sizes, layers in layers, an
        // empty modal, a layer under a disabled element.
        column()
            .layer(Place::MENU)
            .child(
                el().size(10.0, 10.0).child(
                    el().layer(Place::Anchored { side: Side::Left, along: Along::End, gap: f32::NAN })
                        .size(1e9, 1e9)
                        .child(el().layer(Place::TOOLTIP).size(5.0, 5.0).child(el().layer(Place::MENU).size(f32::INFINITY, 3.0))),
                ),
            )
            .child(el().modal())
            .child(el().disabled(true).child(el().layer(Place::Surface).on_dismiss(|_| {}).size(10.0, 10.0)))
            .child(el().size(10.0, 10.0).tooltip(|| el().layer(Place::Surface).size(-5.0, f32::NAN)))
    });
    for (w, h) in [(W, W), (0.0, 0.0), (1.0, 1e9), (-5.0, f32::NAN)] {
        ui.frame(w, h, DT);
        ui.input(Input::PointerMove { x: 5.0, y: 5.0 });
        ui.input(Input::PointerDown { x: 5.0, y: 5.0 });
        ui.input(Input::PointerUp { x: 5.0, y: 5.0 });
        ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
        ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
        ui.frame(w, h, 1.0);
        ui.frame(w, h, 1.0);
    }
    let _ = ui.tree_json();
}
