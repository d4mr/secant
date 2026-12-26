//! What a phone's host tells a `Ui` and asks of it: facts views read,
//! haptics, whose a touch is, and the focused field as `UITextInput` sees it.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;
use secant::{Preferences, Reserved, ReservedKind};

fn ui(root: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Light }, root);
    ui.frame(400.0, 800.0, 0.0);
    ui
}

fn tap(ui: &mut Ui, x: f32, y: f32) {
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
}

#[test]
fn a_fact_builds_only_the_views_that_read_it() {
    let (outer, inner) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (o, i) = (outer.clone(), inner.clone());
    let mut ui = ui(move |cx| {
        o.set(o.get() + 1);
        let i = i.clone();
        column().child(cx.memo("bar", (), move |cx, _| {
            i.set(i.get() + 1);
            el().size(10.0, 10.0 + cx.keyboard_inset()).fill(Tok::Raised).report("bar")
        }))
    });
    let (outer_was, inner_was) = (outer.get(), inner.get());
    ui.set_keyboard_inset(300.0);
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(ui.reports()[0].rect[3], 310.0);
    assert_eq!(inner.get(), inner_was + 1);
    // The same again, or a fact nobody reads, builds nothing.
    let was = (outer.get(), inner.get());
    ui.set_keyboard_inset(300.0);
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!((outer.get(), inner.get()), was);
    ui.set_safe_area([59.0, 0.0, 34.0, 0.0]);
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(inner.get(), was.1, "it does not read the safe area");
    assert!(outer.get() >= outer_was);
}

#[test]
fn facts_reach_views_and_nonsense_does_not() {
    let mut ui = ui(|cx| {
        let [top, right, bottom, left] = cx.safe_area();
        let fold = cx.reserved().iter().filter(|r| r.kind == ReservedKind::Division).map(|r| r.rect[3]).sum::<f32>();
        el().size(top + right + bottom + left + 1.0, 1.0 + fold + cx.text_scale() * 10.0).fill(Tok::Raised).report("all")
    });
    ui.set_safe_area([50.0, f32::NAN, 30.0, -4.0]);
    ui.set_text_scale(1.5);
    ui.set_text_scale(0.0);
    ui.set_reserved(&[Reserved { kind: ReservedKind::Division, rect: [0.0, 380.0, 400.0, 40.0] }]);
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(ui.reports()[0].rect, [0.0, 0.0, 81.0, 56.0]);
    ui.set_reserved(&[]);
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(ui.reports()[0].rect[3], 16.0);
}

#[test]
fn the_same_haptic_twice_in_a_blink_is_one() {
    let mut ui = ui(|_| {
        column()
            .child(el().size(100.0, 100.0).on_press(|act| act.haptic(Haptic::Light)))
            .child(el().size(100.0, 100.0).on_press(|act| act.haptic(Haptic::Success)))
    });
    ui.frame_at(400.0, 800.0, 10.0);
    let at = |ui: &mut Ui, y: f32, now: f64| {
        tap(ui, 50.0, y);
        ui.frame_at(400.0, 800.0, now);
        ui.take_haptics()
    };
    assert_eq!(at(&mut ui, 50.0, 10.010), [Haptic::Light]);
    assert_eq!(at(&mut ui, 50.0, 10.020), []);
    assert_eq!(at(&mut ui, 150.0, 10.025), [Haptic::Success], "another kind is felt");
    assert_eq!(at(&mut ui, 50.0, 10.100), [Haptic::Light]);
    assert_eq!(ui.take_haptics(), []);
}

#[test]
fn a_touch_on_a_cut_is_the_hosts_unless_something_listens_there() {
    let open = Rc::new(Cell::new(false));
    let seen = open.clone();
    let mut ui = ui(move |_| {
        let menu = el().size(50.0, 50.0).fill(Tok::Raised);
        let menu = if seen.get() { menu.on_press_outside(|_| {}) } else { menu };
        stack()
            .fill_width()
            .fill_height()
            .child(el().fill_width().fill_height().cut().report("page"))
            .child(el().size(100.0, 100.0).offset(0.0, 200.0).fill(Tok::Raised))
            .child(el().size(100.0, 100.0).offset(200.0, 200.0).on_press(|_| {}))
            .child(el().size(100.0, 100.0).offset(200.0, 400.0).cut().child(el().size(20.0, 20.0).fill(Tok::Raised)))
            .child(menu)
    });
    assert!(!ui.takes_touch_at(300.0, 700.0), "the page");
    assert!(ui.takes_touch_at(50.0, 250.0), "a panel, though it does nothing");
    assert!(ui.takes_touch_at(250.0, 250.0), "a listener that draws nothing");
    assert!(ui.takes_touch_at(205.0, 405.0), "what is drawn over a cut");
    assert!(!ui.takes_touch_at(280.0, 480.0), "glass around it");
    assert!(!ui.takes_touch_at(-5.0, 900.0), "outside the surface");
    open.set(true);
    ui.set_theme(ThemeSpec { seed: Seed::new(0.3, 0.6, 20.0), appearance: Appearance::Light });
    ui.frame(400.0, 800.0, 0.01);
    assert!(ui.takes_touch_at(300.0, 700.0), "a menu hears a press anywhere, to close");
}

#[test]
fn a_report_carries_the_corners() {
    let ui = ui(|_| el().size(100.0, 60.0).cut().radius(18.0).report("glass"));
    assert_eq!(ui.reports()[0].radii, [18.0; 4]);
}

#[test]
fn time_that_passed_asleep_is_not_a_frames_step() {
    let step = |asleep: bool| {
        let wide = Rc::new(Cell::new(false));
        let seen = wide.clone();
        let mut ui = ui(move |cx| {
            let w = if seen.get() { 200.0 } else { 100.0 };
            let _ = cx.keyboard_inset();
            el().size(w, 50.0).fill(Tok::Raised).animate(motion::SNAPPY).report("box")
        });
        ui.frame_at(400.0, 800.0, 100.0);
        if asleep {
            ui.idle_until(160.0);
        }
        wide.set(true);
        ui.set_keyboard_inset(1.0);
        ui.frame_at(400.0, 800.0, 160.008);
        ui.reports()[0].rect[2]
    };
    assert!(step(true) < 160.0, "the spring has just begun: {}", step(true));
    assert!(step(false) > step(true), "without it, the rest is one long step");
}

fn field_ui(start: &'static str, set: impl Fn(El) -> El + 'static) -> Ui {
    let mut ui = ui(move |cx| {
        let value = cx.state("value", || start.to_string());
        column().padding(20.0).child(set(field(value).key("f").width(300.0).height(40.0).padding_xy(10.0, 8.0)))
    });
    assert!(ui.focus_key("f"));
    ui.frame(400.0, 800.0, 0.01);
    ui
}

#[test]
fn the_field_answers_in_utf16() {
    let mut ui = field_ui("héy 👩🏽‍🚀 you", |f| f);
    let text = "héy 👩🏽‍🚀 you";
    let len = text.encode_utf16().count();
    assert_eq!(ui.focused_field_len_utf16(), Some(len));
    assert_eq!(ui.focused_field_rect(), Some([20.0, 20.0, 300.0, 40.0]));
    assert_eq!(ui.focused_field_text_rect(), Some([30.0, 28.0, 280.0, 24.0]));
    // Every caret position finds itself again from where it stands.
    let mut last = 0.0;
    for at in [0, 1, 2, 3, 4, len - 4, len - 3, len - 2, len - 1, len] {
        let caret = ui.focused_field_caret_utf16(at).unwrap();
        assert!(at == 0 || caret[0] > last, "carets go right: {at}");
        last = caret[0];
        assert_eq!(ui.focused_field_offset_at(caret[0] + 0.1, caret[1] + 5.0), Some(at));
    }
    let word = ui.focused_field_word_utf16(1).unwrap();
    assert_eq!(ui.focused_field_substring_utf16(word.0, word.1).unwrap(), "héy");
    let rects = ui.focused_field_rects_utf16(0, 3);
    assert_eq!(rects.len(), 1);
    let (from, to) = (ui.focused_field_caret_utf16(0).unwrap(), ui.focused_field_caret_utf16(3).unwrap());
    assert!((rects[0][0] - from[0]).abs() < 0.6 && (rects[0][0] + rects[0][2] - to[0]).abs() < 0.6, "{rects:?} {from:?} {to:?}");
    assert!(ui.focused_field_rects_utf16(0, len + 1).is_empty());
    assert!(ui.focused_field_at(100.0, 40.0) && !ui.focused_field_at(100.0, 300.0));
    ui.blur();
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(ui.focused_field_len_utf16(), None);
}

#[test]
fn a_correction_replaces_its_range_and_leaves_the_caret_after_it() {
    let mut ui = field_ui("teh cat", |f| f);
    let before = ui.focused_field_revision();
    assert!(ui.focused_field_replace_utf16(0, 3, "the"));
    assert_eq!(ui.focused_field_substring_utf16(0, 99).unwrap(), "the cat");
    assert_eq!(ui.focused_field_selection_utf16(), Some((3, 0)));
    ui.frame(400.0, 800.0, 0.01);
    assert_ne!(ui.focused_field_revision(), before);
    assert!(ui.focused_field_replace_utf16(3, 4, ""));
    assert_eq!(ui.focused_field_substring_utf16(0, 99).unwrap(), "the");
    assert!(!ui.focused_field_replace_utf16(2, 9, "x"), "not in the text");
    assert_eq!(ui.focused_field_substring_utf16(0, 99).unwrap(), "the");
    let mut fixed = field_ui("fixed", |f| f.read_only());
    assert!(!fixed.focused_field_replace_utf16(0, 5, "x"));
    assert_eq!(fixed.focused_field_substring_utf16(0, 99).unwrap(), "fixed");
}

#[test]
fn unmarking_keeps_the_composition() {
    let mut ui = field_ui("", |f| f);
    ui.input(Input::Compose { text: "にほ".into(), selection: Some((6, 6)) });
    assert_eq!(ui.focused_field_marked_utf16(), Some((0, 2)));
    assert!(ui.finish_focused_composition());
    assert_eq!(ui.focused_field_marked_utf16(), None);
    assert_eq!(ui.focused_field_substring_utf16(0, 99).unwrap(), "にほ");
    assert!(!ui.finish_focused_composition());
}

#[test]
fn a_keyboard_is_told_what_the_field_is_for() {
    let traits = |set: fn(El) -> El| {
        let traits = field_ui("", set).focused_field_traits().unwrap();
        (traits.resolved_capitals(), traits.resolved_autocorrect())
    };
    assert_eq!(traits(|f| f), (Capitals::Sentences, true));
    assert_eq!(traits(|f| f.keyboard(Keyboard::Url)), (Capitals::None, false));
    assert_eq!(traits(|f| f.keyboard(Keyboard::WebSearch).autocorrect(true)), (Capitals::None, true));
    assert_eq!(traits(|f| f.content(FieldContent::Name)), (Capitals::Words, false));
    assert_eq!(traits(|f| f.secure()), (Capitals::None, false));
    let mut wrong = ui(|_| el().size(10.0, 10.0).keyboard(Keyboard::Url));
    wrong.frame(400.0, 800.0, 0.01);
    assert!(wrong.diagnostics().iter().any(|d| d.contains("keyboard")), "{:?}", wrong.diagnostics());
}

#[test]
fn a_secure_field_copies_nothing() {
    let mut ui = field_ui("hunter2", |f| f.secure());
    ui.focused_field_select_utf16(0, 7);
    assert_eq!(ui.focused_field_selected_text(), None);
    let mut open = field_ui("hunter2", |f| f);
    open.focused_field_select_utf16(0, 6);
    assert_eq!(open.focused_field_selected_text().as_deref(), Some("hunter"));
}

#[test]
fn a_native_caret_leaves_the_fields_to_the_host() {
    let mut ui = field_ui("abc", |f| f);
    // Focus from the keyboard selects it all; a caret shows for none.
    ui.focused_field_select_utf16(1, 0);
    ui.settle(400.0, 800.0, 1.0 / 60.0, 200);
    let drawn = ui.scene().prims.len();
    assert!(ui.wake_in().is_some(), "the caret blinks");
    ui.set_native_caret(true);
    ui.settle(400.0, 800.0, 1.0 / 60.0, 200);
    assert_eq!(ui.scene().prims.len(), drawn - 1);
    assert_eq!(ui.wake_in(), None);
}

#[test]
fn preferences_reach_the_views_that_read_them() {
    let built = Rc::new(Cell::new(0));
    let count = built.clone();
    let mut ui = ui(move |cx| {
        let count = count.clone();
        let reads = cx.memo("reads", (), move |cx, _| {
            count.set(count.get() + 1);
            let set = cx.preferences();
            el().size(if set.button_shapes { 20.0 } else { 10.0 }, 10.0 + set.language.len() as f32).fill(Tok::Raised).report("it")
        });
        column().child(reads)
    });
    let was = built.get();
    let mut set = Preferences::default();
    ui.set_preferences(set.clone());
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(built.get(), was, "nothing new builds nothing");
    set.button_shapes = true;
    set.language = "pt".into();
    ui.set_preferences(set.clone());
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!((built.get(), ui.reports()[0].rect), (was + 1, [0.0, 0.0, 20.0, 12.0]));
}

#[test]
fn bold_text_sets_every_text_heavier_and_back() {
    let widths = |ui: &Ui| ui.reports().iter().map(|r| r.rect[2]).collect::<Vec<_>>();
    let mut ui = ui(|cx| {
        // A view that reads nothing is set anew too.
        let kept = cx.memo("kept", (), |_, _| text("A kept heading").font_size(20.0).weight(400.0).report("kept"));
        column()
            .align(Align::Start)
            .child(kept)
            .child(rich_text("one two", [Span::new(0..3).weight(600.0)]).font_size(20.0).report("rich"))
            .child(text("A kept heading").font_size(20.0).weight(600.0).report("semibold"))
            .child(text("A kept heading").font_size(20.0).weight(800.0).report("heavy"))
    });
    let plain = widths(&ui);
    ui.set_preferences({
        let mut set = Preferences::default();
        set.bold_text = true;
        set
    });
    ui.frame(400.0, 800.0, 0.01);
    let bold = widths(&ui);
    assert!(bold[0] > plain[0] && bold[1] > plain[1], "{plain:?} {bold:?}");
    assert_eq!(bold[0], plain[2], "regular is semibold, as on iOS");
    assert_eq!(bold[2], plain[3], "and semibold heavy");
    ui.set_preferences(Preferences::default());
    ui.frame(400.0, 800.0, 0.01);
    assert_eq!(widths(&ui), plain);
}
