//! A field as a phone's text system has it: suggestions, undo, moving by what
//! is seen, filling in, and room for the keyboard.

use secant::prelude::*;
use secant::ComposeStyle;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 400.0;
const H: f32 = 600.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

fn one(cx: &mut Cx) -> El {
    let value = cx.state("value", String::new);
    let shown = value.get(cx);
    column().fill_width().fill_height().align(Align::Start).child(field(value).label("One").width(120.0).padding(4.0)).child(text(format!("echo:{shown}")))
}

fn many(cx: &mut Cx) -> El {
    let value = cx.state("value", String::new);
    column().fill_width().fill_height().align(Align::Start).child(field(value).label("Many").multiline().width(120.0).height(60.0))
}

fn typing(view: fn(&mut Cx) -> El, label: &str) -> Ui {
    let mut ui = Ui::new(theme(), view);
    ui.frame(W, H, DT);
    press(&mut ui, label);
    ui
}

fn press(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
}

fn commit(ui: &mut Ui, text: &str) {
    ui.input(Input::Commit { text: text.into() });
}

fn all(ui: &Ui) -> String {
    ui.focused_field_substring_utf16(0, usize::MAX).unwrap()
}

#[test]
fn a_suggestion_is_shown_and_not_typed() {
    let mut ui = typing(one, "One");
    commit(&mut ui, "Hel");
    ui.compose_styled("lo", Some((0, 0)), &[(0..2, ComposeStyle::Suggested)]);
    ui.frame(W, H, DT);
    assert_eq!(all(&ui), "Hello");
    assert!(ui.find_label("echo:Hel").is_some(), "the value has only what was typed");
    assert_eq!(ui.focused_field_selection_utf16(), Some((3, 0)));
    // Told to stay where it is, the caret leaves the suggestion alone.
    assert!(ui.focused_field_move_utf16(3, 0, false));
    assert_eq!(all(&ui), "Hello");
    // Moved away, it does not.
    assert!(ui.focused_field_move_utf16(1, 0, false));
    assert_eq!(all(&ui), "Hel");
    assert_eq!(ui.focused_field_selection_utf16(), Some((1, 0)));
    // Nor is it typed when the field is left.
    ui.focused_field_move_utf16(3, 0, false);
    ui.compose_styled("lo", Some((0, 0)), &[(0..2, ComposeStyle::Suggested)]);
    ui.blur();
    ui.frame(W, H, DT);
    assert!(ui.find_label("echo:Hel").is_some());
}

#[test]
fn a_suggestion_after_marked_letters_leaves_the_letters() {
    let mut ui = typing(one, "One");
    ui.compose_styled("hello", Some((3, 3)), &[(3..5, ComposeStyle::Suggested)]);
    assert!(ui.finish_focused_composition());
    ui.frame(W, H, DT);
    assert!(ui.find_label("echo:hel").is_some());
    assert_eq!(ui.focused_field_selection_utf16(), Some((3, 0)));
}

#[test]
fn a_caret_moves_inside_a_composition_without_ending_it() {
    let mut ui = typing(one, "One");
    commit(&mut ui, "a");
    ui.input(Input::Compose { text: "かな".into(), selection: Some((6, 6)) });
    assert!(ui.focused_field_move_utf16(2, 0, false));
    assert_eq!(ui.focused_field_marked_utf16(), Some((1, 2)));
    assert_eq!(ui.focused_field_selection_utf16(), Some((2, 0)));
    assert!(ui.focused_field_move_utf16(0, 0, false));
    assert_eq!(ui.focused_field_marked_utf16(), None);
    assert_eq!(all(&ui), "aかな");
}

#[test]
fn suggestions_between_letters_do_not_cut_undo_into_letters() {
    let mut ui = typing(one, "One");
    for (typed, rest) in [("H", "ello"), ("e", "llo"), ("l", "lo")] {
        commit(&mut ui, typed);
        ui.compose_styled(rest, Some((0, 0)), &[(0..rest.len(), ComposeStyle::Suggested)]);
        ui.frame(W, H, DT);
    }
    assert_eq!(ui.focused_field_undoes(), (true, false));
    ui.focused_field_undo(false);
    assert_eq!(all(&ui), "");
    assert_eq!(ui.focused_field_undoes(), (false, true));
    ui.focused_field_undo(true);
    assert_eq!(all(&ui), "Hel");
}

#[test]
fn left_and_right_go_by_what_is_seen() {
    let mut ui = typing(one, "One");
    commit(&mut ui, "\u{5d0}\u{5d1}\u{5d2}");
    ui.frame(W, H, DT);
    assert_eq!(ui.focused_field_reads_rtl(), Some(true));
    // The start is at the right; left goes on through the text.
    assert_eq!(ui.focused_field_step_utf16(0, false, false).map(|s| s.0), Some(1));
    assert_eq!(ui.focused_field_step_utf16(0, false, true), None);
    let start = ui.focused_field_caret_utf16(0).unwrap();
    let end = ui.focused_field_caret_utf16(3).unwrap();
    assert!(start[0] > end[0]);
    // A short line that reads from the right stands at the right edge.
    let area = ui.focused_field_text_rect().unwrap();
    assert!((start[0] - (area[0] + area[2])).abs() < 3.0, "{start:?} in {area:?}");
}

#[test]
fn the_ends_of_a_selection_in_mixed_text_are_where_its_letters_are() {
    let mut ui = typing(one, "One");
    commit(&mut ui, "ab \u{5d0}\u{5d1}\u{5d2}");
    ui.frame(W, H, DT);
    // `b`, the space and the first Hebrew letter, which is the rightmost.
    let boxes = ui.focused_field_boxes_utf16(1, 3);
    assert_eq!(boxes.len(), 2);
    let start = boxes.iter().find(|b| b.starts).unwrap();
    let end = boxes.iter().find(|b| b.ends).unwrap();
    assert!(!start.rtl && end.rtl);
    assert!(end.rect[0] > start.rect[0]);
}

#[test]
fn a_wrapped_line_has_two_ends_at_one_offset() {
    let mut ui = typing(many, "Many");
    commit(&mut ui, "aaaa bbbb cccc dddd eeee ffff");
    ui.frame(W, H, DT);
    let (at, len) = ui.focused_field_line_utf16(0, false).unwrap();
    assert_eq!(at, 0);
    let (next, _) = ui.focused_field_line_utf16(len, false).unwrap();
    assert_eq!(next, len, "it wraps here");
    assert_eq!(ui.focused_field_line_utf16(len, true), Some((0, len)));
    let below = ui.focused_field_caret_beside_utf16(len, false).unwrap();
    let beside = ui.focused_field_caret_beside_utf16(len, true).unwrap();
    assert!(below[1] > beside[1] && beside[0] > below[0]);
    ui.focused_field_move_utf16(len, 0, true);
    assert_eq!(ui.focused_field_upstream(), Some(true));
}

fn touch(ui: &mut Ui, phase: TouchPhase, x: f32, y: f32, time: f64) {
    ui.input(Input::Touch(Touch::new(1, phase, x, y, time)));
}

#[test]
fn a_finger_scrolls_a_fields_text_and_a_frame_does_not_bring_it_back() {
    let mut ui = typing(many, "Many");
    commit(&mut ui, "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight");
    ui.frame(W, H, DT);
    let end = ui.focused_field_caret_utf16(0).unwrap()[1];
    let (x, y) = ui.find_label("Many").unwrap();
    let mut time = 1.0;
    touch(&mut ui, TouchPhase::Began, x, y, time);
    for i in 1..=12 {
        time += DT as f64;
        touch(&mut ui, TouchPhase::Moved, x, y + 4.0 * i as f32, time);
        ui.frame(W, H, DT);
    }
    let pulled = ui.focused_field_caret_utf16(0).unwrap()[1];
    assert!(pulled > end + 25.0, "{end} to {pulled}");
    touch(&mut ui, TouchPhase::Moved, x, y + 48.0, time + 0.3);
    touch(&mut ui, TouchPhase::Ended, x, y + 48.0, time + 0.3);
    for _ in 0..240 {
        ui.frame(W, H, DT);
    }
    let rested = ui.focused_field_caret_utf16(0).unwrap()[1];
    assert!(rested > end + 25.0, "it stays: {end} to {rested}");
    // Typing brings the caret back into view.
    commit(&mut ui, "!");
    ui.frame(W, H, DT);
    let area = ui.focused_field_text_rect().unwrap();
    let (at, _) = ui.focused_field_selection_utf16().unwrap();
    let caret = ui.focused_field_caret_utf16(at).unwrap();
    assert!(caret[1] + caret[3] <= area[1] + area[3] + 0.6, "{caret:?} in {area:?}");
}

fn sign_in(cx: &mut Cx) -> El {
    let (name, word, note) = (cx.state("name", String::new), cx.state("word", String::new), cx.state("note", String::new));
    let heard = cx.state("heard", String::new);
    let said = heard.get(cx);
    column()
        .child(field(name).label("Name").content(FieldContent::Username).return_key(ReturnKey::Next))
        .child(el().size(40.0, 20.0).label("Button").on_press(|_| {}))
        .child(field(note).label("Fixed").read_only())
        .child(field(word).label("Word").secure().content(FieldContent::Password).return_key(ReturnKey::Done).on_edit(move |act, text| heard.set(act, text.to_string())))
        .child(text(format!("heard:{said}")))
}

#[test]
fn next_goes_to_the_next_field_and_done_ends() {
    let mut ui = typing(sign_in, "Name");
    let enter = |ui: &mut Ui| ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    assert_eq!(enter(&mut ui), Handled::Yes);
    assert!(ui.focused_path().unwrap().contains("column") || ui.focused_field_traits().unwrap().secure);
    assert!(ui.focused_field_traits().unwrap().secure);
    assert_eq!(enter(&mut ui), Handled::Yes);
    assert!(!ui.has_focus());
}

#[test]
fn the_system_fills_in_the_fields_beside_the_focused_one() {
    let mut ui = typing(sign_in, "Name");
    let fields = ui.fillable_fields();
    assert_eq!(fields.len(), 1);
    assert!(fields[0].traits.secure && fields[0].empty);
    assert!(ui.fill_field(&fields[0].path, "hunter2"));
    ui.frame(W, H, DT);
    assert!(ui.find_label("heard:hunter2").is_some());
    assert!(!ui.fillable_fields()[0].empty);
}

fn tall(cx: &mut Cx) -> El {
    let last = cx.state("last", String::new);
    column()
        .fill_width()
        .fill_height()
        .scroll()
        .label("Page")
        .child(el().height(500.0).shrink(0.0))
        .child(field(last).label("Last").height(40.0).shrink(0.0))
        .child(el().height(20.0).shrink(0.0))
}

#[test]
fn the_keyboard_never_covers_the_field() {
    let mut ui = typing(tall, "Last");
    assert_eq!(ui.scroll_state("Page").unwrap().max, 0.0);
    for i in 1..=20 {
        ui.set_keyboard_inset(15.0 * i as f32);
        ui.frame(W, H, DT);
        let [_, y, _, h] = ui.focused_field_rect().unwrap();
        assert!(y + h <= H - 15.0 * i as f32 + 1.0 || y + h <= 541.0 && H - 15.0 * i as f32 >= 541.0, "covered at {i}: {}", y + h);
    }
    // Scrolled away by the person, it is left there.
    ui.input(Input::Scroll { x: 100.0, y: 100.0, dx: 0.0, dy: 60.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(W, H, DT);
    let away = ui.focused_field_rect().unwrap();
    ui.frame(W, H, DT);
    assert_eq!(ui.focused_field_rect().unwrap(), away);
    assert!(away[1] + away[3] > H - 300.0);
    // And everything goes back with the keyboard.
    for i in (0..20).rev() {
        ui.set_keyboard_inset(15.0 * i as f32);
        ui.frame(W, H, DT);
    }
    assert_eq!(ui.focused_field_rect().unwrap()[1], 500.0);
}

#[test]
fn an_emoji_is_never_cut_in_half() {
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let words = family.repeat(12);
    let mut ui = Ui::new(theme(), move |_: &mut Cx| column().align(Align::Start).child(text(words.clone()).truncate().width(100.0)));
    ui.frame(W, H, DT);
    let shown = ui.scene().prims.iter().find_map(|prim| match prim {
        secant::scene::Prim::Text(text) => Some(text.shaped.shown.clone()),
        _ => None,
    });
    let shown = shown.expect("a text");
    let kept = shown.strip_suffix('\u{2026}').expect("it was cut");
    assert_eq!(kept.replace(family, ""), "", "whole families only");
}
