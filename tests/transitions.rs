//! Enter and exit looks, and shared elements that travel between places.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 200.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn nodes(ui: &Ui) -> Vec<serde_json::Value> {
    ui.tree_json()["nodes"].as_array().unwrap().clone()
}

fn node(ui: &Ui, label: &str) -> Option<serde_json::Value> {
    nodes(ui).into_iter().find(|n| n["label"] == label)
}

fn opacity(ui: &Ui, label: &str) -> Option<f64> {
    node(ui, label).map(|n| n.get("opacity").and_then(|o| o.as_f64()).unwrap_or(1.0))
}

fn rect(ui: &Ui, label: &str) -> [f32; 4] {
    let n = node(ui, label).unwrap_or_else(|| panic!("no `{label}`"));
    std::array::from_fn(|i| n["rect"][i].as_f64().unwrap() as f32)
}

#[derive(Clone, Default)]
struct Shown(bool);

#[derive(Clone, Default)]
struct Pressed(u32);

fn toast_ui() -> Ui {
    let mut ui = Ui::new(theme(), |cx| {
        let shown = cx.read::<Shown>().0;
        // The page is under everything, the toast at its bottom.
        let mut root = stack().size(W, W).child(
            el().size(W, W).fill(Tok::Sunken).label("page").on_press(|act| act.update::<Pressed>(|p| p.0 += 1)),
        );
        if shown {
            root = root.child(
                el().key("toast")
                    .offset(0.0, 100.0)
                    .size(100.0, 40.0)
                    .fill(Tok::Raised)
                    .label("toast")
                    .on_press(|_| {})
                    .enter(|e| e.opacity(0.0).translate(0.0, 10.0))
                    .exit(|e| e.opacity(0.0)),
            );
        }
        root
    });
    ui.provide(Shown(false));
    ui.provide(Pressed(0));
    ui.frame(W, W, DT);
    ui
}

#[test]
fn an_element_enters_from_its_enter_look() {
    let mut ui = toast_ui();
    ui.update::<Shown>(|s| s.0 = true);
    ui.frame(W, W, DT);
    let first = opacity(&ui, "toast").unwrap();
    assert!(first < 0.2, "starts nearly transparent: {first}");
    assert!(ui.animating());
    ui.settle(W, W, DT, 600);
    assert_eq!(opacity(&ui, "toast"), Some(1.0), "and arrives at its own look");
    assert_eq!(rect(&ui, "toast"), [0.0, 100.0, 100.0, 40.0]);
}

#[test]
fn an_element_leaves_through_its_exit_look_and_is_never_hit_meanwhile() {
    let mut ui = toast_ui();
    ui.update::<Shown>(|s| s.0 = true);
    ui.settle(W, W, DT, 600);
    ui.update::<Shown>(|s| s.0 = false);
    ui.frame(W, W, DT);
    let leaving = opacity(&ui, "toast").expect("still on screen while it leaves");
    assert!(leaving > 0.8, "{leaving}");
    assert_eq!(rect(&ui, "toast"), [0.0, 100.0, 100.0, 40.0], "where it was");
    // A press on it while it leaves reaches the page under it.
    ui.input(Input::PointerDown { x: 50.0, y: 120.0 });
    ui.input(Input::PointerUp { x: 50.0, y: 120.0 });
    ui.frame(W, W, DT);
    assert_eq!(ui.read::<Pressed>().0, 1, "never hit while leaving");
    for _ in 0..12 {
        ui.frame(W, W, DT);
    }
    let later = opacity(&ui, "toast").unwrap();
    assert!(later < leaving, "fading: {later}");
    ui.settle(W, W, DT, 600);
    assert!(node(&ui, "toast").is_none(), "gone once it got there");
    assert!(!ui.animating());
}

#[test]
fn coming_back_mid_exit_reverses_from_where_it_got_to() {
    let mut ui = toast_ui();
    ui.update::<Shown>(|s| s.0 = true);
    ui.settle(W, W, DT, 600);
    ui.update::<Shown>(|s| s.0 = false);
    for _ in 0..15 {
        ui.frame(W, W, DT);
    }
    let mid = opacity(&ui, "toast").unwrap();
    assert!(mid > 0.05 && mid < 0.95, "{mid}");
    ui.update::<Shown>(|s| s.0 = true);
    ui.frame(W, W, DT);
    let back = opacity(&ui, "toast").unwrap();
    assert!((back - mid).abs() < 0.1, "no jump: {mid} -> {back}");
    assert_eq!(nodes(&ui).iter().filter(|n| n["label"] == "toast").count(), 1, "one toast, not a ghost too");
    ui.settle(W, W, DT, 600);
    assert_eq!(opacity(&ui, "toast"), Some(1.0));
    ui.input(Input::PointerDown { x: 50.0, y: 120.0 });
    ui.input(Input::PointerUp { x: 50.0, y: 120.0 });
    ui.frame(W, W, DT);
    assert_eq!(ui.read::<Pressed>().0, 0, "the live one takes presses again");
}

#[derive(Clone, Default)]
struct Detail(bool);

#[test]
fn a_shared_element_travels_from_where_it_was() {
    let mut ui = Ui::new(theme(), |cx| {
        if cx.read::<Detail>().0 {
            stack().size(W, W).child(el().key("big").offset(50.0, 60.0).size(100.0, 80.0).fill(Tok::Raised).label("photo").shared("photo"))
        } else {
            stack().size(W, W).child(el().key("thumb").offset(10.0, 10.0).size(20.0, 20.0).fill(Tok::Raised).label("photo").shared("photo"))
        }
    });
    ui.provide(Detail(false));
    ui.settle(W, W, DT, 600);
    assert_eq!(rect(&ui, "photo"), [10.0, 10.0, 20.0, 20.0]);
    ui.update::<Detail>(|d| d.0 = true);
    ui.frame(W, W, DT);
    let first = rect(&ui, "photo");
    assert!(first[0] < 20.0 && first[2] < 40.0, "starts at the thumbnail: {first:?}");
    ui.settle(W, W, DT, 600);
    assert_eq!(rect(&ui, "photo"), [50.0, 60.0, 100.0, 80.0]);
    // And back, after the host has been idle between frames.
    ui.update::<Detail>(|d| d.0 = false);
    ui.frame(W, W, 1.0);
    let first = rect(&ui, "photo");
    assert!(first[0] > 40.0 && first[2] > 80.0, "starts at the detail: {first:?}");
}

#[test]
fn a_shared_id_on_two_living_elements_hands_nothing_over() {
    let mut ui = Ui::new(theme(), |cx| {
        let mut root = stack().size(W, W);
        if !cx.read::<Shown>().0 {
            root = root.child(el().key("thumb").offset(10.0, 10.0).size(20.0, 20.0).fill(Tok::Raised).label("thumb").shared("photo"));
        }
        if cx.read::<Detail>().0 {
            root = root.child(el().key("big").offset(50.0, 60.0).size(100.0, 80.0).fill(Tok::Raised).label("big").shared("photo"));
        }
        root
    });
    ui.provide(Detail(false));
    ui.provide(Shown(false));
    ui.settle(W, W, DT, 600);
    ui.update::<Detail>(|d| d.0 = true);
    ui.frame(W, W, DT);
    assert_eq!(rect(&ui, "big"), [50.0, 60.0, 100.0, 80.0], "the thumbnail did not leave");
    assert_eq!(rect(&ui, "thumb"), [10.0, 10.0, 20.0, 20.0]);
    // The thumbnail leaving does not pull the one already there to it.
    ui.update::<Shown>(|s| s.0 = true);
    ui.frame(W, W, DT);
    assert_eq!(rect(&ui, "big"), [50.0, 60.0, 100.0, 80.0]);
}

#[derive(Clone, Default)]
struct Two(bool);

fn quads_at(ui: &Ui, rect: [f32; 4]) -> usize {
    let near = |q: &[f32; 4]| q.iter().zip(&rect).all(|(a, b)| (a - b).abs() < 0.5);
    ui.scene().prims.iter().filter(|p| matches!(p, secant::scene::Prim::Quad(q) if near(&q.rect))).count()
}

#[test]
fn each_exit_finishes_on_its_own_and_takes_its_children_with_it() {
    let mut ui = Ui::new(theme(), |cx| {
        let mut root = stack().size(W, W);
        if cx.read::<Two>().0 {
            root = root
                .child(
                    el().key("fast")
                        .offset(0.0, 0.0)
                        .size(50.0, 50.0)
                        .fill(Tok::Raised)
                        .label("fast")
                        .animate(motion::SNAPPY)
                        .exit(|e| e.opacity(0.5)),
                )
                .child(
                    el().key("slow")
                        .offset(100.0, 0.0)
                        .size(50.0, 50.0)
                        .fill(Tok::Raised)
                        .label("slow")
                        .animate(Spring::new(1.5, 0.0))
                        .exit(|e| e.opacity(0.3))
                        .child(el().size(20.0, 20.0).fill(Tok::Accent).label("child")),
                );
        }
        root
    });
    ui.provide(Two(true));
    ui.settle(W, W, DT, 600);
    ui.update::<Two>(|t| t.0 = false);
    for _ in 0..12 {
        ui.frame(W, W, DT);
    }
    let child = opacity(&ui, "child").expect("the child leaves with its parent");
    assert!(child < 0.99, "and fades with it: {child}");
    // The fast one gets to its exit look long before the slow one.
    for _ in 0..80 {
        ui.frame(W, W, DT);
    }
    assert!(ui.animating(), "the slow one is still going");
    assert_eq!(quads_at(&ui, [0.0, 0.0, 50.0, 50.0]), 0, "the fast one is no longer drawn");
    // A build meanwhile does not bring it back.
    ui.update::<Two>(|t| t.0 = false);
    ui.frame(W, W, DT);
    assert!(node(&ui, "fast").is_none(), "{:?}", nodes(&ui));
    assert!(node(&ui, "slow").is_some());
    ui.settle(W, W, DT, 2000);
    assert!(node(&ui, "slow").is_none());
    assert!(ui.scene().prims.is_empty(), "the last frame drew neither: {}", ui.scene().prims.len());
}

#[test]
fn hostile_transitions_do_not_panic() {
    #[derive(Clone, Default)]
    struct Flip(u32);
    let mut ui = Ui::new(theme(), |cx| {
        let n = cx.read::<Flip>().0;
        let mut root = column().exit(|e| e.opacity(f32::NAN)).shared("root");
        for i in 0..(n % 4) {
            root = root.child(
                el().key(i as u64)
                    .size(10.0, 10.0)
                    .shared("same")
                    .enter(|e| e.opacity(f32::NAN).scale(f32::INFINITY))
                    .exit(|e| e.fill(Tok::Accent).border(1.0, Tok::Raised).opacity(-1.0))
                    .child(el().size(5.0, 5.0).exit(|e| e.opacity(0.0)).child(el().layer(Place::MENU).size(5.0, 5.0).exit(|e| e.opacity(0.0)))),
            );
        }
        root
    });
    ui.provide(Flip(0));
    for step in 0..40u32 {
        ui.update::<Flip>(|f| f.0 = step.wrapping_mul(7));
        ui.frame(W, W, if step % 3 == 0 { 1.0 } else { DT });
        ui.input(Input::PointerMove { x: 5.0, y: 5.0 });
    }
    ui.settle(W, W, DT, 2000);
}

#[test]
fn an_exiting_scroller_keeps_the_last_visible_rows_without_a_live_scroll_target() {
    let mut ui = Ui::new(theme(), |cx| {
        let mut root = stack().size(W, W);
        if cx.read::<Shown>().0 {
            root = root.child(
                column().key("files").size(W, 80.0).scroll().clip()
                    .exit(|s| s.opacity(0.0))
                    .children((0..8).map(|i| column().height(40.0).child(text(format!("File {i}"))))),
            );
        }
        root
    });
    ui.provide(Shown(true));
    ui.frame(W, W, DT);
    ui.input(Input::Scroll { x: 50.0, y: 30.0, dx: 0.0, dy: -160.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(W, W, DT);
    let rows = |ui: &Ui| ui.scene().texts().map(|t| (t.shaped.shown.clone(), t.xf.apply(t.origin))).collect::<Vec<_>>();
    let visible = rows(&ui);
    assert!(visible.iter().any(|(name, _)| name == "File 4"));
    for _ in 0..2 {
        ui.provide(Shown(false));
        ui.frame(W, W, DT);
        assert_eq!(rows(&ui), visible);
        assert!(ui.scroll_state("files").is_none());
    }
}

/// A held element is laid out and can hold the keyboard, and draws nothing.
/// When it is let go it is there at once, in the theme it has then, with no
/// trace of the one it was held in. It has waited: it doesn't fade in as well.
#[test]
fn a_held_element_waits_unseen_and_then_appears() {
    use secant::scene::Prim;
    #[derive(Clone, Copy, Default)]
    struct Hold(bool, bool);
    let dark = secant::theme::Theme::resolve(ThemeSpec { appearance: Appearance::Dark, ..theme() });
    let card = move |hold: Hold| {
        let el = column()
            .key("card")
            .label("card")
            .size(100.0, 40.0)
            .backdrop(Backdrop::blur(4.0))
            .fill(Tok::Raised)
            .enter(|e| e.opacity(0.0))
            .child(text("Words").key("words"))
            .child(el().key("field").size(20.0, 10.0).focusable().focus_ring(true).label("field"))
            .held(hold.0);
        if hold.1 { el.theme(&dark) } else { el }
    };
    let waited = card.clone();
    let light = ThemeSpec { appearance: Appearance::Light, ..theme() };
    let mut ui = Ui::new(light, move |cx| stack().size(W, W).child(waited(*cx.read::<Hold>())));
    ui.provide(Hold(true, false));
    for _ in 0..20 {
        ui.frame(W, W, DT);
        ui.focus_key("field");
        assert!(ui.scene().prims.is_empty(), "nothing of it shows, its focus ring included");
        assert_eq!(ui.held_panes(), [[0.0, 0.0, 100.0, 40.0]]);
    }
    assert_eq!(ui.focused_key(), Some("field"));
    let mut fresh = Ui::new(light, move |_| stack().size(W, W).child(card(Hold(false, true))));
    fresh.settle(W, W, DT, 200);
    ui.provide(Hold(false, true));
    let colors = |ui: &Ui| {
        let of = |prim: &Prim| match prim {
            Prim::Quad(quad) if quad.backdrop.is_some() => Some(quad.color),
            Prim::Text(text) => Some(text.color),
            _ => None,
        };
        ui.scene().prims.iter().filter_map(of).collect::<Vec<_>>()
    };
    for frame in 0..20 {
        ui.frame(W, W, DT);
        assert_eq!(opacity(&ui, "card"), Some(1.0), "frame {frame}");
        assert_eq!(colors(&ui), colors(&fresh), "frame {frame}");
        assert!(!colors(&ui).is_empty() && ui.held_panes().is_empty());
    }
    assert_eq!(ui.focused_key(), Some("field"), "the keyboard stayed");
}
