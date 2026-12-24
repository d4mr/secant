//! The expanding notice: how it opens and closes, by pointer and keyboard,
//! and that its motion keeps the bottom edge still without rebuilding.

use secant::prelude::*;
use secant::serde_json;
use secant_kit::prelude::*;
use secant_kit::{NOTICE_GRACE as GRACE, NOTICE_OPEN_HEIGHT as OPEN_HEIGHT, NOTICE_PILL_HEIGHT as PILL_HEIGHT};

const DT: f32 = 1.0 / 60.0;
const W: f32 = 260.0;
const H: f32 = 320.0;
const TITLE: &str = "New Version Available";

fn view(cx: &mut Cx) -> El {
    let n = notice(cx, "open", TITLE).focus_first("Automatic Updates");
    let open = n.is_open();
    let n = n
        .child(checkbox(cx, "Automatic Updates", false, |_, _| {}).disabled(!open))
        .child(El::from(button(cx, "Restart and Update").size(Size::Small).variant(Variant::Positive).lit_by(NOTICE_GROUP).inert(!open).on_press(|_| {})).fill_width());
    column().fill_width().fill_height().padding(10.0).justify(Justify::End).child(n)
}

fn ui() -> Ui {
    ui_of(view)
}

fn ui_of(view: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.2, 0.5, 5.0), appearance: Appearance::Dark }, view);
    ui.frame(W, H, DT);
    ui
}

fn frames(ui: &mut Ui, n: usize) {
    for _ in 0..n {
        ui.frame(W, H, DT);
    }
}

fn panel(ui: &Ui) -> serde_json::Value {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == TITLE).expect("the notice's panel").clone()
}

fn rect(ui: &Ui) -> [f32; 4] {
    let path = panel(ui)["path"].as_str().unwrap().to_string();
    ui.rect_of(&path).unwrap()
}

fn is_open(ui: &Ui) -> bool {
    panel(ui)["expanded"] == true
}

fn focused_label(ui: &Ui) -> Option<String> {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["focused"] == true).and_then(|n| n["label"].as_str().map(String::from))
}

fn press(ui: &mut Ui, at: (f32, f32)) {
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.input(Input::PointerDown { x: at.0, y: at.1 });
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(W, H, DT);
}

fn key(ui: &mut Ui, key: Key) {
    ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(W, H, DT);
}

fn center(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

#[test]
fn rests_as_a_pill_and_a_press_opens_it_while_the_pointer_stays() {
    stays_open_while_the_pointer_is_inside(ui());
}

/// A body control that tracks hover itself (a tooltip's trigger, say) does
/// not take the hover from the panel: core reports the pointer entering and
/// leaving the panel's whole subtree.
#[test]
fn a_hover_tracking_control_in_the_body_keeps_it_open() {
    stays_open_while_the_pointer_is_inside(ui_of(|cx| {
        let n = notice(cx, "open", TITLE);
        let open = n.is_open();
        let n = n.child(El::from(button(cx, "Restart and Update").disabled(!open).on_press(|_| {})).fill_width().on_hover(|_, _| {}));
        column().fill_width().fill_height().padding(10.0).justify(Justify::End).child(n)
    }));
}

fn stays_open_while_the_pointer_is_inside(mut ui: Ui) {
    let rest = rect(&ui);
    assert!((rest[3] - PILL_HEIGHT).abs() < 0.5, "the resting pill is {PILL_HEIGHT} tall, got {rest:?}");
    assert!(!is_open(&ui));
    let at = center(rest);
    press(&mut ui, at);
    // The pointer has not moved: whatever the body puts under it as the
    // panel grows, the notice stays open.
    for frame in 0..40 {
        assert!(is_open(&ui), "the notice closed by itself {frame} frames after opening, with the pointer still on it");
        ui.frame(W, H, DT);
    }
    let open = rect(&ui);
    assert!((open[3] - OPEN_HEIGHT).abs() < 0.5, "open, it is {OPEN_HEIGHT} tall, got {open:?}");
    // Moving around inside it, over the body's controls, is still inside it.
    for y in [open[1] + 10.0, open[1] + 50.0, at.1 - 2.0] {
        ui.input(Input::PointerMove { x: at.0, y });
        ui.frame(W, H, DT);
        assert!(is_open(&ui), "moving to y {y} inside the open panel closed it");
    }
}

#[test]
fn the_bottom_edge_stays_put_while_it_grows_and_nothing_is_rebuilt_per_frame() {
    let mut ui = ui();
    let rest = rect(&ui);
    let bottom = rest[1] + rest[3];
    press(&mut ui, center(rest));
    let builds = ui.stats().builds;
    let mut heights = Vec::new();
    for _ in 0..30 {
        ui.frame(W, H, DT);
        let r = rect(&ui);
        assert!((r[1] + r[3] - bottom).abs() < 0.5, "the bottom edge moved from {bottom} to {} mid-flight", r[1] + r[3]);
        heights.push(r[3]);
    }
    assert!(heights[2] > PILL_HEIGHT + 5.0 && heights[2] < OPEN_HEIGHT - 1.0, "three frames in, it is part way open: {heights:?}");
    assert!(heights[14] > OPEN_HEIGHT - 2.0, "a quarter second in, it is open: {heights:?}");
    assert_eq!(ui.stats().builds, builds, "the animation rebuilt the tree");
}

/// The hover rule: in at once. The pointer arriving opens it the same
/// frame, with no press.
#[test]
fn the_pointer_arriving_opens_it_at_once() {
    let mut ui = ui();
    let at = center(rect(&ui));
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.frame(W, H, DT);
    assert!(is_open(&ui), "the pointer is on it: open");
    frames(&mut ui, 2);
    assert!(rect(&ui)[3] > PILL_HEIGHT + 5.0, "and growing: {:?}", rect(&ui));
}

/// Leaving, it waits out a short grace (a pointer slipping over an edge
/// and back keeps it open), then closes.
#[test]
fn the_pointer_leaving_closes_it_after_a_grace() {
    let mut ui = ui();
    let at = center(rect(&ui));
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    frames(&mut ui, 30);
    let open = rect(&ui);
    // Out over the edge and straight back: still open throughout.
    ui.input(Input::PointerMove { x: W / 2.0, y: open[1] - 3.0 });
    ui.frame(W, H, DT);
    assert!(is_open(&ui), "within the grace it stays open");
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    frames(&mut ui, 10);
    assert!(is_open(&ui), "back inside, it stays open");
    // Out for good.
    ui.input(Input::PointerMove { x: W / 2.0, y: 5.0 });
    let t0 = ui.now();
    let mut closed_at = None;
    for _ in 0..20 {
        ui.frame(W, H, DT);
        if !is_open(&ui) {
            closed_at = Some(ui.now() - t0);
            break;
        }
    }
    let closed_at = closed_at.expect("it closes once the pointer has left");
    assert!(closed_at >= GRACE - 1e-6 && closed_at < GRACE + 2.0 * DT as f64, "closed {closed_at:.3}s after the pointer left; the grace is {GRACE}");
    frames(&mut ui, 40);
    assert!((rect(&ui)[3] - PILL_HEIGHT).abs() < 0.5, "closed, it is a pill again: {:?}", rect(&ui));
}

/// Focus reaching it from the keyboard opens it; Enter or Space takes the
/// keys into the body; Escape closes it back to the pill. A pointer press
/// focusing it does not hold it open once the pointer has gone.
#[test]
fn keyboard_focus_opens_it_and_escape_closes_back_to_the_pill() {
    for open_with in [Key::Enter, Key::Char(' ')] {
        let mut ui = ui();
        key(&mut ui, Key::Tab);
        assert_eq!(focused_label(&ui).as_deref(), Some(TITLE), "Tab reaches the notice first");
        assert!(is_open(&ui), "keyboard focus opens it");
        frames(&mut ui, 10);
        assert!(is_open(&ui), "and holds it open with the pointer elsewhere");
        key(&mut ui, open_with);
        assert!(is_open(&ui), "{open_with:?} keeps it open");
        frames(&mut ui, 2);
        assert_eq!(focused_label(&ui).as_deref(), Some("Automatic Updates"), "opened by keyboard, focus moves into the body");
        let tree = ui.tree_json();
        let check = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Automatic Updates").unwrap();
        assert_eq!(check["role"], "checkbox");
        key(&mut ui, Key::Escape);
        assert!(!is_open(&ui), "Escape closes it");
        assert_eq!(focused_label(&ui).as_deref(), Some(TITLE), "focus returns to the pill");
        frames(&mut ui, 10);
        assert!(!is_open(&ui), "and it stays closed");
    }
    // Pressed with the pointer, focused by it: closes once the pointer goes.
    let mut ui = ui();
    let at = center(rect(&ui));
    press(&mut ui, at);
    assert_eq!(focused_label(&ui).as_deref(), Some(TITLE));
    ui.input(Input::PointerMove { x: W / 2.0, y: 5.0 });
    frames(&mut ui, 10);
    assert!(!is_open(&ui), "pointer focus does not hold it open");
}

fn luma(p: [u8; 4]) -> f32 {
    (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0
}

/// Closing, frame by frame: it holds, black and
/// full size, for a couple of frames after the pointer leaves, then shrinks
/// and greys together (about half grey when about half way down), and
/// lands as the grey pill. Measured on rendered pixels over a mid-grey
/// backdrop, where black and the 8% white pill are far apart.
#[test]
fn closing_holds_black_then_greys_as_it_shrinks_and_lands_as_the_pill() {
    let mut ui = ui_of(|cx| stack().fill_width().fill_height().fill(Paint::white(0.5)).child(view(cx)));
    let at = center(rect(&ui));
    press(&mut ui, at);
    frames(&mut ui, 30);
    let open = rect(&ui)[3];
    ui.input(Input::PointerMove { x: W / 2.0, y: 5.0 });
    let shade = |ui: &Ui| {
        let r = rect(ui);
        let image = secant::gpu::snapshot(ui.scene(), W, H, 1.0).expect("a GPU");
        // Inside the left padding, near the bottom: neither label nor control.
        (r, luma(image.pixel((r[0] + 4.0) as u32, (r[1] + r[3] - 6.0) as u32)))
    };
    let (_, black) = shade(&ui);
    let mut seen = Vec::new();
    for _ in 0..40 {
        ui.frame(W, H, DT);
        seen.push(shade(&ui));
    }
    let (_, pill) = *seen.last().unwrap();
    assert!(pill > black + 60.0, "the pill is far from the open black: {black} then {pill}");
    let held = seen.iter().take_while(|(r, _)| r[3] > open - 2.0).count();
    assert!((1..=4).contains(&held), "it holds full size a couple of frames, not {held}: {seen:?}");
    assert!(seen[..held].iter().all(|&(_, l)| l < black + 8.0), "and stays black while it holds: {seen:?}");
    let shrunk = |r: [f32; 4]| (open - r[3]) / (open - PILL_HEIGHT);
    let mid = seen.iter().find(|(r, _)| shrunk(*r) > 0.4).expect("it shrinks");
    let grey = (mid.1 - black) / (pill - black);
    assert!((0.2..0.85).contains(&grey), "it greys as it shrinks: {:.0}% grey at {:.0}% down", grey * 100.0, shrunk(mid.0) * 100.0);
    let landed = seen.iter().position(|(r, _)| (r[3] - PILL_HEIGHT).abs() < 1.0).expect("it lands");
    assert!(landed <= 14, "down within about a quarter second: frame {landed}");
}

fn title_ink_l(ui: &Ui) -> f32 {
    let tree = ui.tree_json();
    let hex = tree["nodes"].as_array().unwrap().iter().find(|n| n["text"] == TITLE).expect("the title text")["ink"].as_str().unwrap().to_string();
    let v = u32::from_str_radix(hex.trim_start_matches('#').get(0..6).unwrap(), 16).unwrap();
    Oklch::from_srgb((v >> 16) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0).l
}

/// In a light theme the resting pill takes a dark label and the open panel
/// a light one. Closing, the label keeps its light ink while the panel is
/// still dark under it, and takes the dark one once it has greyed.
#[test]
fn closing_in_a_light_theme_the_label_stays_light_while_the_panel_is_black() {
    let light = ThemeSpec { seed: Seed::new(0.93, 0.4, 250.0), appearance: Appearance::Light };
    let mut ui = Ui::new(light, |cx| stack().fill_width().fill_height().fill(Tok::Surface).child(view(cx)));
    ui.frame(W, H, DT);
    assert!(title_ink_l(&ui) < 0.5, "the resting pill's label is dark in a light theme");
    let at = center(rect(&ui));
    press(&mut ui, at);
    frames(&mut ui, 30);
    assert!(title_ink_l(&ui) > 0.75, "open, the label is light on the black panel");
    ui.input(Input::PointerMove { x: W / 2.0, y: 5.0 });
    let mut inks = Vec::new();
    for _ in 0..30 {
        ui.frame(W, H, DT);
        inks.push(title_ink_l(&ui));
    }
    // Light until the skin has greyed, then dark; never dark first.
    let flip = inks.iter().position(|&l| l < 0.5).expect("the label turns dark as the pill lands");
    assert!(flip >= 3, "the label stayed light while the panel held black: {inks:?}");
    assert!(inks[..flip].iter().all(|&l| l > 0.75) && inks[flip..].iter().all(|&l| l < 0.5), "one change, light to dark: {inks:?}");
    frames(&mut ui, 40);
    assert!(title_ink_l(&ui) < 0.5, "landed, the label is dark again");
}

/// The body's sheen button glows only while the pointer is in the notice
/// (anywhere in it, not only on the button), and is flat the moment it
/// leaves.
#[test]
fn the_restart_button_glows_while_the_pointer_is_in_the_notice() {
    let mut ui = ui();
    let at = center(rect(&ui));
    press(&mut ui, at);
    frames(&mut ui, 30);
    let button = |ui: &Ui| {
        let tree = ui.tree_json();
        let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Restart and Update").unwrap().clone();
        let r = ui.rect_of(n["path"].as_str().unwrap()).unwrap();
        let image = secant::gpu::snapshot(ui.scene(), W, H, 2.0).expect("a GPU");
        let y = ((r[1] + r[3] * 0.8) * 2.0) as u32;
        let px = |f: f32| luma(image.pixel(((r[0] + r[2] * f) * 2.0) as u32, y));
        px(0.72) - px(0.08)
    };
    // The pointer on the header: in the notice, off the button.
    let header = rect(&ui);
    ui.input(Input::PointerMove { x: at.0, y: header[1] + 12.0 });
    ui.settle(W, H, DT, 60);
    assert!(is_open(&ui));
    let lit = button(&ui);
    assert!(lit > 25.0, "lit while the pointer is in the notice: glow {lit}");
    ui.input(Input::PointerMove { x: W / 2.0, y: 5.0 });
    // It starts going flat the frame the pointer leaves, while the grace
    // still holds the panel open. (Core fades
    // every hover look out over its 240 ms STATE_OUT.)
    let mut fading = Vec::new();
    for _ in 0..2 {
        ui.frame(W, H, DT);
        assert!(is_open(&ui));
        fading.push(button(&ui));
    }
    assert!(fading[0] < lit * 0.96 && fading[1] < fading[0], "going flat from the frame it leaves: {lit} then {fading:?}");
    // The grace over: the first frame it is closed.
    for _ in 0..10 {
        if !is_open(&ui) {
            break;
        }
        ui.frame(W, H, DT);
    }
    assert!(!is_open(&ui));
    let tree = ui.tree_json();
    let restart = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Restart and Update").unwrap().clone();
    // Fading with the body as it goes, and no more than the body.
    let body = tree["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().unwrap().ends_with("/body")).unwrap().clone();
    assert_eq!(restart.get("opacity"), body.get("opacity"), "closing, the button does not dim as a disabled one would: {restart} in {body}");
    assert_eq!(restart["disabled"], true, "closed, it is out of reach");
}
