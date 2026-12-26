//! What `NSTextInputClient` asks of the focused field, in the UTF-16 code
//! units `NSRange` counts: its selection, its composition, a substring, and
//! selecting a replacement range.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 400.0;
const H: f32 = 200.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

fn form(cx: &mut Cx) -> El {
    let plain = cx.state("plain", || "é😀x".to_string());
    let secret = cx.state("secret", || "p😀ss".to_string());
    let custom = cx.state("custom", String::new);
    let replaced = secret.get(cx) == "pass";
    column()
        .fill_width()
        .fill_height()
        .align(Align::Start)
        .gap(6.0)
        .child(field(plain).label("Plain").width(200.0))
        .child(field(secret).label("Secret").secure().width(200.0))
        .child(text(format!("replaced:{replaced}")))
        .child(text(format!("custom:{}", custom.get(cx))))
        .child(
            el().size(200.0, 28.0)
                .label("Custom")
                .focusable()
                .on_text(move |act, input| {
                    if let TextInput::Commit(text) = input {
                        custom.update(act, |value| value.push_str(&text));
                    }
                    Handled::Yes
                }),
        )
        .child(el().size(100.0, 28.0).label("Button").role(Role::Button).focusable().on_press(|_| {}))
}

fn ui() -> Ui {
    let mut ui = Ui::new(theme(), form);
    ui.frame(W, H, DT);
    ui
}

fn click(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("no {label}"));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
}

fn key(ui: &mut Ui, key: Key, modifiers: Modifiers) {
    ui.input(Input::KeyDown { key, modifiers, repeat: false });
    ui.frame(W, H, DT);
}

fn compose(ui: &mut Ui, text: &str, selection: Option<(usize, usize)>) -> Handled {
    let handled = ui.input(Input::Compose { text: text.to_string(), selection });
    ui.frame(W, H, DT);
    handled
}

fn value(ui: &Ui, label: &str) -> String {
    let tree = ui.tree_json();
    fn find(node: &serde_json::Value, label: &str) -> Option<String> {
        if node["label"] == label {
            return node["value"].as_str().map(str::to_string);
        }
        node.as_array()
            .into_iter()
            .flatten()
            .chain(node["nodes"].as_array().into_iter().flatten())
            .chain(node["children"].as_array().into_iter().flatten())
            .find_map(|child| find(child, label))
    }
    find(&tree, label).unwrap_or_else(|| panic!("no value for {label} in {tree}"))
}

#[test]
fn nothing_focused_answers_none() {
    let mut ui = ui();
    assert_eq!(ui.focused_field_selection_utf16(), None);
    assert_eq!(ui.focused_field_marked_utf16(), None);
    assert_eq!(ui.focused_field_substring_utf16(0, 1), None);
    assert!(!ui.focused_field_select_utf16(0, 0));
}

#[test]
fn a_focused_element_that_is_not_a_field_answers_none() {
    let mut ui = ui();
    click(&mut ui, "Button");
    assert_eq!(ui.focused_field_selection_utf16(), None);
    assert_eq!(ui.focused_field_substring_utf16(0, 1), None);
    assert!(!ui.focused_field_select_utf16(0, 0));
}

#[test]
fn an_on_text_element_keeps_its_own_document() {
    let mut ui = ui();
    click(&mut ui, "Custom");
    assert!(ui.text_input_rect().is_some(), "it takes text");
    assert_eq!(ui.focused_field_selection_utf16(), None);
    assert_eq!(ui.focused_field_marked_utf16(), None);
    assert_eq!(ui.focused_field_substring_utf16(0, 1), None);
    assert!(!ui.focused_field_select_utf16(0, 0));
}

/// Its composition is over when a field's would be: on a press in it, and
/// when focus leaves. It is told to commit the text as it stands, once.
#[test]
fn an_on_text_elements_composition_ends_like_a_fields() {
    let mut ui = ui();
    click(&mut ui, "Custom");
    assert_eq!(compose(&mut ui, "か😀", None), Handled::Yes);
    assert_eq!(ui.focused_field_marked_utf16(), Some((0, 3)), "in units, from zero");
    click(&mut ui, "Custom");
    assert_eq!(ui.focused_field_marked_utf16(), None);
    assert!(ui.find_label("custom:か😀").is_some(), "a press takes it");
    compose(&mut ui, "ん", None);
    click(&mut ui, "Plain");
    assert!(ui.find_label("custom:か😀ん").is_some(), "so does focus leaving");
    // Cancelled, and committed by the input method: nothing left to take.
    click(&mut ui, "Custom");
    compose(&mut ui, "x", None);
    compose(&mut ui, "", None);
    assert_eq!(ui.focused_field_marked_utf16(), None);
    compose(&mut ui, "y", None);
    ui.input(Input::Commit { text: "z".into() });
    click(&mut ui, "Custom");
    click(&mut ui, "Plain");
    assert!(ui.find_label("custom:か😀んz").is_some());
}

#[test]
fn the_selection_counts_utf16_units() {
    let mut ui = ui();
    click(&mut ui, "Plain");
    key(&mut ui, Key::Home, Modifiers::NONE);
    assert_eq!(ui.focused_field_selection_utf16(), Some((0, 0)), "a caret at the start");
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!(ui.focused_field_selection_utf16(), Some((1, 0)), "past é: one unit, two bytes");
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!(ui.focused_field_selection_utf16(), Some((3, 0)), "past 😀: two units, four bytes");
    key(&mut ui, Key::Left, Modifiers::SHIFT);
    assert_eq!(ui.focused_field_selection_utf16(), Some((1, 2)), "selected backwards, reported forwards");
    key(&mut ui, Key::End, Modifiers::NONE);
    assert_eq!(ui.focused_field_selection_utf16(), Some((4, 0)));
}

#[test]
fn a_substring_is_cut_on_utf16_units() {
    let mut ui = ui();
    click(&mut ui, "Plain");
    assert_eq!(ui.focused_field_substring_utf16(0, 1).as_deref(), Some("é"));
    assert_eq!(ui.focused_field_substring_utf16(1, 2).as_deref(), Some("😀"));
    assert_eq!(ui.focused_field_substring_utf16(0, 4).as_deref(), Some("é😀x"));
    assert_eq!(ui.focused_field_substring_utf16(3, 99).as_deref(), Some("x"), "stops at the end");
    assert_eq!(ui.focused_field_substring_utf16(4, 0).as_deref(), Some(""));
    assert_eq!(ui.focused_field_substring_utf16(5, 0), None, "past the end");
    assert_eq!(ui.focused_field_substring_utf16(2, 1), None, "inside the pair");
    assert_eq!(ui.focused_field_substring_utf16(isize::MAX as usize, 0), None, "NSNotFound");
}

#[test]
fn a_composition_is_marked_where_it_sits() {
    let mut ui = ui();
    click(&mut ui, "Plain");
    key(&mut ui, Key::Home, Modifiers::NONE);
    key(&mut ui, Key::Right, Modifiers::NONE);
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!(ui.focused_field_marked_utf16(), None, "nothing composed yet");

    // か𠀋: one unit, then a pair; the input method's caret after か.
    assert_eq!(compose(&mut ui, "か𠀋", Some((3, 3))), Handled::Yes);
    assert_eq!(ui.focused_field_marked_utf16(), Some((3, 3)), "after é😀, three units long");
    assert_eq!(ui.focused_field_selection_utf16(), Some((4, 0)), "the caret inside it, in the document");
    assert_eq!(ui.focused_field_substring_utf16(3, 3).as_deref(), Some("か𠀋"), "marked text is in the document");
    assert_eq!(ui.focused_field_substring_utf16(0, 7).as_deref(), Some("é😀か𠀋x"));

    assert!(!ui.focused_field_select_utf16(0, 1), "a composition says what it replaces");
    assert_eq!(ui.focused_field_marked_utf16(), Some((3, 3)), "and is left alone");

    assert_eq!(compose(&mut ui, "", None), Handled::Yes);
    assert_eq!(ui.focused_field_marked_utf16(), None, "cancelled");
    assert_eq!(ui.focused_field_substring_utf16(0, 99).as_deref(), Some("é😀x"));
}

#[test]
fn a_committed_composition_is_no_longer_marked() {
    let mut ui = ui();
    click(&mut ui, "Plain");
    compose(&mut ui, "か", None);
    assert!(ui.focused_field_marked_utf16().is_some());
    ui.input(Input::Commit { text: "か".to_string() });
    ui.frame(W, H, DT);
    assert_eq!(ui.focused_field_marked_utf16(), None);
    assert_eq!(value(&ui, "Plain"), "é😀xか");
}

#[test]
fn a_secure_field_answers_in_bullets() {
    let mut ui = ui();
    click(&mut ui, "Secret");
    // Four characters, five UTF-16 units: a range must not say so.
    assert_eq!(ui.focused_field_selection_utf16(), Some((4, 0)), "one unit a bullet");
    assert_eq!(ui.focused_field_substring_utf16(0, 99).as_deref(), Some("••••"));
    assert_eq!(ui.focused_field_substring_utf16(1, 2).as_deref(), Some("••"));
    assert_eq!(ui.focused_field_substring_utf16(5, 0), None, "its real length is not an offset");
    for location in 0..=4 {
        for length in 0..=5 {
            let text = ui.focused_field_substring_utf16(location, length).unwrap();
            assert!(text.chars().all(|c| c == '•'), "{location},{length} leaked {text:?}");
        }
    }
    assert_eq!(compose(&mut ui, "か", None), Handled::No, "a secure field never composes");
    assert_eq!(ui.focused_field_marked_utf16(), None);
}

#[test]
fn a_secure_field_replaces_by_bullets() {
    let mut ui = ui();
    click(&mut ui, "Secret");
    assert!(ui.focused_field_select_utf16(1, 1), "the second bullet: 😀");
    ui.input(Input::Commit { text: "a".to_string() });
    ui.frame(W, H, DT);
    let tree = ui.tree_json().to_string();
    assert!(tree.contains("replaced:true"), "the value became pass: the emoji, not a byte of it, was replaced");
    assert!(!tree.contains("\"pass\""), "the value stays out of reports");
    assert_eq!(ui.focused_field_substring_utf16(0, 99).as_deref(), Some("••••"));
    click(&mut ui, "Plain");
    assert_eq!(ui.focused_field_substring_utf16(0, 99).as_deref(), Some("é😀x"), "the other field is untouched");
}

#[test]
fn a_replacement_range_is_what_the_next_text_replaces() {
    let mut ui = ui();
    click(&mut ui, "Plain");
    // The accent menu: replace the 😀 (units 1..3) with what it sends.
    assert!(ui.focused_field_select_utf16(1, 2));
    assert_eq!(ui.focused_field_selection_utf16(), Some((1, 2)));
    ui.input(Input::Commit { text: "é".to_string() });
    ui.frame(W, H, DT);
    assert_eq!(value(&ui, "Plain"), "ééx");
    assert_eq!(ui.focused_field_selection_utf16(), Some((2, 0)));
}

#[test]
fn a_range_that_is_not_in_the_text_selects_nothing() {
    let mut ui = ui();
    click(&mut ui, "Plain");
    let before = ui.focused_field_selection_utf16();
    assert!(!ui.focused_field_select_utf16(2, 0), "inside the pair");
    assert!(!ui.focused_field_select_utf16(1, 1), "ends inside the pair");
    assert!(!ui.focused_field_select_utf16(5, 0), "past the end");
    assert!(!ui.focused_field_select_utf16(usize::MAX, 1), "no overflow");
    assert_eq!(ui.focused_field_selection_utf16(), before);
}
