//! Components: states, keyboard, roles and labels, and contrast.

use std::cell::Cell;
use std::rc::Rc;

use secant::color;
use secant::serde_json;
use secant::prelude::*;
use secant::theme::{Theme, Under};
use secant_kit::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn spec(dark: bool) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 275.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } }
}

fn node(ui: &Ui, label: &str) -> serde_json::Value {
    let tree = ui.tree_json();
    tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == label)
        .unwrap_or_else(|| panic!("no node labelled {label}"))
        .clone()
}

fn center(ui: &Ui, label: &str) -> (f32, f32) {
    let r: Vec<f32> = node(ui, label)["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

fn key(ui: &mut Ui, key: Key) {
    ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(400.0, 200.0, DT);
}

fn click(ui: &mut Ui, at: (f32, f32)) {
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.input(Input::PointerDown { x: at.0, y: at.1 });
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(400.0, 200.0, DT);
}

/// Lc an ink reaches over the band an element's own surface shows.
fn contrast(theme: &Theme, el: &El, under: Under, ink: Ink) -> f32 {
    let band = el.surface_under(theme, under);
    let l = theme.ink_over(ink, band.lo, band.hi).color.l;
    color::lc_over_range(l, band.lo, band.hi)
}

fn some_specs() -> impl Iterator<Item = ThemeSpec> {
    (0..360).step_by(15).flat_map(|hue| {
        [0.17f32, 0.3, 0.5, 0.75, 0.93].into_iter().flat_map(move |l| {
            [0.0f32, 0.6, 1.0].into_iter().flat_map(move |s| {
                [Appearance::Light, Appearance::Dark].map(|appearance| ThemeSpec { seed: Seed::new(l, s, hue as f32), appearance })
            })
        })
    })
}

#[derive(Clone, Default)]
struct Count(u32);

#[test]
fn buttons_hover_press_and_take_the_keyboard() {
    for dark in [true, false] {
        let builds = Rc::new(Cell::new(0));
        let counter = builds.clone();
        let mut ui = Ui::new(spec(dark), move |cx| {
            counter.set(counter.get() + 1);
            row().padding(20.0).gap(10.0).children([
                El::from(button(cx, "Save").primary().finish(Finish::CANDY).on_press(|act| act.update::<Count>(|c| c.0 += 1))),
                button(cx, "Other").into(),
            ])
        });
        ui.frame(400.0, 200.0, DT);
        let save = node(&ui, "Save");
        assert_eq!(save["role"], "button");
        assert_eq!(save["focusable"], true);
        assert_eq!(save["pressable"], true);
        let rest = save["fill"].clone();

        let at = center(&ui, "Save");
        let before = builds.get();
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.settle(400.0, 200.0, DT, 120);
        let hover = node(&ui, "Save")["fill"].clone();
        assert_ne!(hover, rest, "hover lightens the body");
        assert_eq!(builds.get(), before, "hover restyles without rebuilding");
        ui.input(Input::PointerDown { x: at.0, y: at.1 });
        ui.settle(400.0, 200.0, DT, 120);
        let pressed = node(&ui, "Save");
        assert_ne!(pressed["fill"], hover, "pressing darkens it");
        assert_eq!(pressed["transform"][5], 1.0, "candy sinks a pixel");
        ui.input(Input::PointerUp { x: at.0, y: at.1 });
        ui.frame(400.0, 200.0, DT);
        assert_eq!(ui.read::<Count>().0, 1);

        // Keyboard: Tab reaches it, Enter and Space press it. (A click
        // does not focus a push button, as a macOS button's does not, so
        // Tab starts from the first.)
        assert_ne!(node(&ui, "Save")["focused"], true, "the press did not focus it");
        key(&mut ui, Key::Tab);
        assert_eq!(node(&ui, "Save")["focused"], true);
        key(&mut ui, Key::Tab);
        assert_eq!(node(&ui, "Other")["focused"], true);
        key(&mut ui, Key::Tab);
        assert_eq!(node(&ui, "Save")["focused"], true);
        key(&mut ui, Key::Enter);
        key(&mut ui, Key::Char(' '));
        assert_eq!(ui.read::<Count>().0, 3);
    }
}

#[test]
fn disabled_buttons_ignore_pointer_and_keyboard() {
    let mut ui = Ui::new(spec(true), |cx| {
        row().padding(20.0).children([
            El::from(button(cx, "Off").primary().disabled(true).on_press(|act| act.update::<Count>(|c| c.0 += 1))),
            button(cx, "On").into(),
        ])
    });
    ui.frame(400.0, 200.0, DT);
    let off = node(&ui, "Off");
    assert_eq!(off["disabled"], true);
    assert!(off["opacity"].as_f64().unwrap() < 0.6, "dimmed: {off}");
    let at = center(&ui, "Off");
    click(&mut ui, at);
    key(&mut ui, Key::Tab);
    assert_eq!(node(&ui, "On")["focused"], true, "Tab skips a disabled button");
    assert_eq!(ui.read::<Count>().0, 0);
}

#[test]
fn every_button_variant_carries_its_label() {
    for spec in some_specs() {
        let theme = Theme::resolve(spec);
        for variant in [Variant::Primary, Variant::Secondary, Variant::Ghost, Variant::Danger, Variant::Glass] {
            for finish in [Finish::CANDY, Finish::Matte] {
                let el = El::from(button(&theme, "x").variant(variant).finish(finish));
                // Glass sits over anything; the rest over the theme's surface.
                let under = if variant == Variant::Glass {
                    Under { lo: 0.0, hi: 1.0, color: theme.surface }
                } else {
                    Under::solid(theme.surface)
                };
                let lc = contrast(&theme, &el, under, Ink::Primary);
                assert!(lc + 0.5 >= Ink::Primary.guaranteed_lc(), "{spec:?} {variant:?} {finish:?}: label Lc {lc:.1}");
            }
        }
        for selected in [false, true] {
            let row = El::from(list_row(&theme, "x").selected(selected));
            for ink in [Ink::Primary, Ink::Quiet] {
                let lc = contrast(&theme, &row, Under::solid(theme.surface), ink);
                assert!(lc + 0.5 >= ink.guaranteed_lc(), "{spec:?} list row {selected}: {ink:?} Lc {lc:.1}");
            }
        }
        let card = card(&theme);
        let lc = contrast(&theme, &card, Under::solid(theme.surface), Ink::Quiet);
        assert!(lc + 0.5 >= Ink::Quiet.guaranteed_lc(), "{spec:?} card: Lc {lc:.1}");
    }
}

#[derive(Clone, Default)]
struct Form {
    segment: usize,
    on: bool,
    row: usize,
}

fn form(cx: &mut Cx) -> El {
    let f = cx.read::<Form>();
    let name = cx.state("name", String::new);
    column().padding(10.0).gap(8.0).children([
        segmented(cx, &["Day", "Week", "Month"], f.segment, |act, i| act.update::<Form>(|f| f.segment = i)),
        toggle(cx, "Sync", f.on, |act, on| act.update::<Form>(|f| f.on = on)),
        text_field(cx, name).placeholder("Name").label("Name").into(),
        El::from(list_row(cx, "Inbox").selected(f.row == 0).on_press(|act| act.update::<Form>(|f| f.row = 0))),
        list_row(cx, "Drafts").detail("4").selected(f.row == 1).on_press(|act| act.update::<Form>(|f| f.row = 1)).into(),
        divider(cx),
    ])
}

#[test]
fn segmented_controls_select_by_pointer_and_arrows() {
    let mut ui = Ui::new(spec(true), form);
    ui.frame(400.0, 200.0, DT);
    assert_eq!(node(&ui, "Day")["role"], "radio");
    assert_eq!(node(&ui, "Day")["selected"], true);
    assert_eq!(node(&ui, "Week")["selected"], false);
    let at = center(&ui, "Week");
    click(&mut ui, at);
    assert_eq!(ui.read::<Form>().segment, 1);
    assert_eq!(node(&ui, "Week")["selected"], true);
    // Clicking focused the group, which moves with arrows.
    key(&mut ui, Key::Right);
    assert_eq!(ui.read::<Form>().segment, 2);
    key(&mut ui, Key::Right);
    assert_eq!(ui.read::<Form>().segment, 2, "stops at the end");
    key(&mut ui, Key::Home);
    assert_eq!(ui.read::<Form>().segment, 0);
    let group = ui.tree_json()["nodes"].as_array().unwrap().iter().any(|n| n["role"] == "radiogroup" && n["focused"] == true);
    assert!(group);
}

#[test]
fn toggles_switch_by_pointer_and_space_and_slide_on_a_spring() {
    let mut ui = Ui::new(spec(false), form);
    ui.frame(400.0, 200.0, DT);
    assert_eq!(node(&ui, "Sync")["role"], "switch");
    assert_eq!(node(&ui, "Sync")["selected"], false);
    let at = center(&ui, "Sync");
    click(&mut ui, at);
    assert!(ui.read::<Form>().on);
    let knob = |ui: &Ui| {
        ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().unwrap().ends_with("knob")).unwrap()["transform"][4]
            .as_f64()
            .unwrap_or(0.0)
    };
    let early = knob(&ui);
    assert!(early > 0.0 && early < 16.0, "in flight: {early}");
    ui.settle(400.0, 200.0, DT, 300);
    assert!((knob(&ui) - 16.0).abs() < 0.01);
    // From the keyboard: Tab past the segmented control to the switch.
    let mut ui = Ui::new(spec(false), form);
    ui.frame(400.0, 200.0, DT);
    key(&mut ui, Key::Tab);
    key(&mut ui, Key::Tab);
    assert_eq!(node(&ui, "Sync")["focused"], true);
    key(&mut ui, Key::Char(' '));
    assert!(ui.read::<Form>().on);
    key(&mut ui, Key::Char(' '));
    assert!(!ui.read::<Form>().on);
}

#[test]
fn text_fields_show_focus_in_their_chrome_and_take_typing() {
    let mut ui = Ui::new(spec(true), form);
    ui.frame(400.0, 200.0, DT);
    let field = node(&ui, "Name");
    assert_eq!(field["role"], "textfield");
    let rest = ui.scene().quads().find(|q| q.border_widths == [1.0; 4]).map(|q| q.border_color);
    let at = center(&ui, "Name");
    click(&mut ui, at);
    ui.settle(400.0, 200.0, DT, 120);
    assert_eq!(node(&ui, "Name")["focused"], true);
    let focused = ui.scene().quads().find(|q| q.border_widths == [1.5; 4]).map(|q| q.border_color);
    assert!(rest.is_some() && focused.is_some(), "the edge thickens and takes the accent");
    assert_ne!(rest, focused);
    ui.input(Input::Commit { text: "Ada".into() });
    ui.frame(400.0, 200.0, DT);
    let typed = ui.tree_json()["nodes"].as_array().unwrap().iter().any(|n| n["text"] == "Ada");
    assert!(typed);
}

#[test]
fn list_rows_select_hover_and_press_on_enter() {
    let mut ui = Ui::new(spec(true), form);
    ui.frame(400.0, 200.0, DT);
    assert_eq!(node(&ui, "Drafts")["role"], "listitem");
    assert_eq!(node(&ui, "Inbox")["selected"], true);
    let bare = node(&ui, "Drafts").get("fill").cloned();
    let at = center(&ui, "Drafts");
    ui.input(Input::PointerMove { x: at.0, y: at.1 });
    ui.settle(400.0, 200.0, DT, 120);
    assert!(bare.is_none() && node(&ui, "Drafts").get("fill").is_some(), "hover shows a wash");
    click(&mut ui, at);
    assert_eq!(ui.read::<Form>().row, 1);
    assert_eq!(node(&ui, "Drafts")["selected"], true);
    // Focus Inbox from the keyboard and press it with Enter.
    let path = node(&ui, "Inbox")["path"].as_str().unwrap().to_string();
    ui.input(Input::PointerLeave);
    for _ in 0..6 {
        if node(&ui, "Inbox")["focused"] == true {
            break;
        }
        key(&mut ui, Key::Tab);
    }
    assert_eq!(node(&ui, "Inbox")["focused"], true, "{path} reachable by Tab");
    key(&mut ui, Key::Enter);
    assert_eq!(ui.read::<Form>().row, 0);
}

#[test]
fn dividers_are_one_device_pixel_and_panels_are_glass() {
    let mut ui = Ui::new(spec(true), |cx| {
        column().fill_width().fill_height().padding(10.0).gap(10.0).children([
            divider(cx),
            panel(cx, Material::Regular).height(40.0).label("glass"),
            panel(cx, Material::System).height(40.0).label("system"),
            card(cx).height(40.0).label("card"),
        ])
    });
    ui.frame(100.0, 200.0, DT);
    assert!(ui.tree_json()["nodes"].as_array().unwrap().iter().any(|n| n["role"] == "separator"));
    let image = secant::gpu::snapshot(ui.scene(), 100.0, 200.0, 2.0).expect("a GPU");
    let lit = (0..40).filter(|&y| image.pixel(100, y)[3] > 0).count();
    assert_eq!(lit, 1, "one device pixel at 2x");
    assert!(node(&ui, "glass")["backdrop_blur"].as_f64().unwrap() > 10.0);
    assert_eq!(node(&ui, "system")["cut"], true);
    assert_eq!(node(&ui, "card")["shadows"], 3);
}

#[derive(Clone, Default)]
struct Level(u8);

fn elevated(cx: &mut Cx) -> El {
    let level = cx.read::<Level>().0;
    column().fill_width().fill_height().fill(Tok::Surface).align(Align::Center).justify(Justify::Center).child(
        button(cx, "Lifted").primary().finish(Finish::CANDY).size(Size::Large).elevation(level).on_press(|_| {}),
    )
}

fn luma(p: [u8; 4]) -> f32 {
    (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0
}

/// The button at `level` in `state`: its rendered image, its rect, and the
/// shade summed down a column under it, out to 40 px.
fn render_lifted(level: u8, state: &str) -> (secant::gpu::Image, Vec<f32>, f32) {
    let (w, h) = (400.0, 240.0);
    let mut ui = Ui::new(spec(false), elevated);
    ui.provide(Level(level));
    ui.frame(w, h, DT);
    let r: Vec<f32> = node(&ui, "Lifted")["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
    let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    if state != "rest" {
        ui.input(Input::PointerMove { x: cx, y: cy });
    }
    if state == "pressed" {
        ui.input(Input::PointerDown { x: cx, y: cy });
    }
    ui.settle(w, h, DT, 240);
    let image = secant::gpu::snapshot(ui.scene(), w, h, 1.0).unwrap();
    let background = luma(image.pixel(10, 10));
    let bottom = (r[1] + r[3]).ceil() as u32 + 2;
    let shade = (bottom..bottom + 40).map(|y| background - luma(image.pixel(cx as u32, y))).sum();
    (image, r, shade)
}

#[test]
fn an_elevated_candy_button_keeps_its_gloss_and_its_height_in_every_state() {
    let mut lift = Vec::new();
    for state in ["rest", "hover", "pressed"] {
        let (image, r, shade) = render_lifted(3, state);
        let (_, _, flat) = render_lifted(0, state);
        lift.push(shade - flat);
        // The specular line along the top inside edge outshines the body
        // just under it (above the label).
        let (cx, top) = ((r[0] + r[2] / 2.0) as u32, r[1].ceil() as u32);
        let line = (top..top + 3).map(|y| luma(image.pixel(cx, y))).fold(0.0, f32::max);
        let body = luma(image.pixel(cx, top + 6));
        assert!(line > body + 12.0, "{state}: the specular line ({line}) does not outshine the body ({body})");
    }
    let [rest, hover, pressed] = [lift[0], lift[1], lift[2]];
    assert!(pressed > 5.0, "pressed, the elevation is gone: {pressed} more shade than a flat button");
    assert!(hover > rest && rest > pressed, "hover {hover}, rest {rest} and pressed {pressed} should step down");
}

/// Controls that live in their surface rest flat: no shadow, no gloss, no
/// movement under the press. Depth is opt-in (a finish, an elevation).
#[test]
fn resting_controls_are_flat_and_candy_is_opt_in() {
    for dark in [true, false] {
        let mut ui = Ui::new(spec(dark), |cx| {
            column().padding(20.0).gap(10.0).children([
                El::from(button(cx, "Go").primary()),
                button(cx, "Other").into(),
                segmented(cx, &["One", "Two"], 0, |_, _| {}),
                toggle(cx, "Wi-Fi", true, |_, _| {}),
                toggle(cx, "Bluetooth", false, |_, _| {}),
                El::from(list_row(cx, "Row").selected(true)),
                El::from(button(cx, "Shiny").primary().finish(Finish::CANDY)),
            ])
        });
        ui.frame(400.0, 400.0, DT);
        for label in ["Go", "Other", "One", "Two", "Wi-Fi", "Bluetooth", "Row"] {
            let n = node(&ui, label);
            assert!(n.get("shadows").is_none(), "{label} rests flat in {} but casts {} shadows", if dark { "dark" } else { "light" }, n["shadows"]);
        }
        assert!(node(&ui, "Shiny").get("shadows").is_some(), "candy, asked for, still has its depth");
        let at = center(&ui, "Other");
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.input(Input::PointerDown { x: at.0, y: at.1 });
        ui.settle(400.0, 400.0, DT, 120);
        let pressed = node(&ui, "Other");
        assert!(pressed.get("transform").is_none() || pressed["transform"][5] == 0.0, "an in-surface button does not move when pressed");
    }
}

/// One button with `finish` and `variant` on the theme's surface, rendered
/// at 2x: the image and the button's rect in pixels.
fn render_button(dark: bool, variant: Variant, finish: Finish) -> (secant::gpu::Image, [u32; 4]) {
    let (w, h) = (300.0, 120.0);
    let mut ui = Ui::new(spec(dark), move |cx| {
        column().fill_width().fill_height().fill(Tok::Surface).align(Align::Center).justify(Justify::Center).child(
            El::from(button(cx, "x").variant(variant).finish(finish).size(Size::Large)).width(240.0),
        )
    });
    ui.settle(w, h, DT, 60);
    let r: Vec<u32> = node(&ui, "x")["rect"].as_array().unwrap().iter().map(|v| (v.as_f64().unwrap() * 2.0) as u32).collect();
    (secant::gpu::snapshot(ui.scene(), w, h, 2.0).expect("a GPU"), [r[0], r[1], r[2], r[3]])
}

/// Average luma over a short run of a row inside the button, away from
/// its label (which sits in the middle third).
fn band(image: &secant::gpu::Image, r: [u32; 4], y: u32) -> f32 {
    let x0 = r[0] + r[2] / 10;
    (x0..x0 + r[2] / 6).map(|x| luma(image.pixel(x, y))).sum::<f32>() / (r[2] / 6) as f32
}

/// Subtle, regular and lush candy are three different glosses: the light
/// along the top (line, band and gradient) stands further above the body
/// at each step.
#[test]
fn each_gloss_is_glossier_than_the_one_below_it() {
    for dark in [true, false] {
        let spread = Gloss::ALL.map(|gloss| {
            let (image, r) = render_button(dark, Variant::Primary, Finish::Candy(gloss));
            let highlight = (r[1] + 1..r[1] + 12).map(|y| band(&image, r, y)).fold(0.0, f32::max);
            highlight - band(&image, r, r[1] + r[3] / 2)
        });
        println!("{}: highlight over body {spread:?}", if dark { "dark" } else { "light" });
        assert!(spread[0] + 8.0 < spread[1] && spread[1] + 8.0 < spread[2], "subtle < regular < lush: {spread:?}");
    }
}

/// The sheen is lit low and right of center: the
/// brightest column sits past the middle, the left edge is the darkest, and
/// the light is paler (less colorful) than the body.
#[test]
fn the_sheen_glows_low_and_right_with_a_paler_light() {
    let (image, r) = render_button(true, Variant::Positive, Finish::Sheen);
    let y = r[1] + r[3] * 4 / 5;
    let column = |x: u32| image.pixel(x, y);
    let xs: Vec<u32> = (r[0] + 8..r[0] + r[2] - 8).collect();
    let brightest = *xs.iter().max_by(|a, b| luma(column(**a)).total_cmp(&luma(column(**b)))).unwrap();
    let at = (brightest - r[0]) as f32 / r[2] as f32;
    assert!((0.6..0.85).contains(&at), "the glow's heart is at {at:.2} across");
    let left = column(r[0] + 8);
    let heart = column(brightest);
    assert!(luma(heart) > luma(left) + 30.0, "a real glow: left {left:?}, heart {heart:?}");
    let chroma = |p: [u8; 4]| {
        let c = Oklch::from_srgb(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        c.c
    };
    assert!(chroma(heart) < chroma(left) * 1.1, "the light is no more colorful than the body: left {left:?}, heart {heart:?}");
}

fn oklch_at(image: &secant::gpu::Image, x: f32, y: f32) -> Oklch {
    let p = image.pixel(x as u32, y as u32);
    Oklch::from_srgb(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0)
}

/// Turns from `a` to `b` in degrees, -180..180.
fn turn(a: f32, b: f32) -> f32 {
    (b - a + 540.0).rem_euclid(360.0) - 180.0
}

/// The drift finish: a band of the second hue (on round the wheel from the
/// base) moves continuously across the body, and rests under Reduce Motion.
#[test]
fn the_drift_moves_a_second_hue_across_and_rests_under_reduce_motion() {
    const W: f32 = 300.0;
    let base = Oklch::new(0.6, 0.15, 255.0);
    let view = move |cx: &mut Cx| {
        let still = cx.reduced_motion();
        stack().fill_width().fill_height().fill(Paint::Raw(base, 1.0)).clip().child(secant_kit::drift(base, still))
    };
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.2, 0.3, 255.0), appearance: Appearance::Dark }, view);
    ui.frame(W, 40.0, 0.0);
    let second = secant_kit::drift_hue(base);
    assert!(turn(base.h_deg, second.h_deg) > 30.0, "the second hue is on round the wheel: {second:?}");
    // Along the body, the hue reaches toward the second hue at the band.
    let hues = |ui: &Ui| {
        let image = secant::gpu::snapshot(ui.scene(), W, 40.0, 1.0).expect("a GPU");
        (0..30).map(|i| turn(base.h_deg, oklch_at(&image, i as f32 * 10.0 + 5.0, 20.0).h_deg)).collect::<Vec<f32>>()
    };
    let at = |h: &[f32]| h.iter().cloned().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let first = hues(&ui);
    let (peak, most) = at(&first);
    assert!(most > 20.0, "a band of the second hue: {first:?}");
    assert!(first.iter().cloned().fold(f32::MAX, f32::min) < 5.0, "and the base between bands: {first:?}");
    // A second on, the band has moved right.
    for _ in 0..60 {
        ui.frame(W, 40.0, 1.0 / 60.0);
    }
    let later = hues(&ui);
    let (moved, _) = at(&later);
    assert!(moved > peak, "the band drifts right: from {peak} to {moved} ({later:?})");
    // Under Reduce Motion, it rests.
    ui.set_reduced_motion(true);
    ui.frame(W, 40.0, 1.0 / 60.0);
    let rest = hues(&ui);
    for _ in 0..60 {
        ui.frame(W, 40.0, 1.0 / 60.0);
    }
    assert_eq!(hues(&ui), rest, "still under Reduce Motion");
    assert!(at(&rest).1 > 20.0, "the band still shows, resting: {rest:?}");
}

/// A kit push button's press does not focus it, nor take focus from a
/// field, as on macOS; Tab still reaches it.
#[test]
fn a_push_buttons_press_leaves_focus_alone() {
    let mut ui = Ui::new(spec(true), |cx| {
        let value = cx.state("v", String::new);
        column().gap(8.0).child(El::from(text_field(cx, value).placeholder("Name").label("Name"))).child(El::from(button(cx, "Create").primary().on_press(|_| {})))
    });
    ui.frame(320.0, 200.0, 0.0);
    let focused = |ui: &Ui| {
        ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_string())
    };
    let click = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(320.0, 200.0, 0.0);
    };
    click(&mut ui, "Name");
    assert_eq!(focused(&ui).as_deref(), Some("Name"));
    click(&mut ui, "Create");
    assert_eq!(focused(&ui).as_deref(), Some("Name"), "the button's press left the field focused");
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(320.0, 200.0, 0.0);
    assert_eq!(focused(&ui).as_deref(), Some("Create"), "Tab reaches it");
}
