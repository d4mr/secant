//! Text fields: typing, caret and selection, editing keys, clipboard, undo,
//! IME composition, the caret blink, and keeping the caret in view.

use std::cell::RefCell;
use std::rc::Rc;

use secant::prelude::*;
use serde_json::Value;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 400.0;
const H: f32 = 300.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct App {
    submitted: Vec<String>,
}

fn form(cx: &mut Cx) -> El {
    let value = cx.state("value", String::new);
    let notes = cx.state("notes", String::new);
    let shown = value.get(cx);
    column()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .padding(10.0)
        .gap(8.0)
        .align(Align::Start)
        .child(
            field(value)
                .label("Address")
                .placeholder("Search or enter address")
                .width(200.0)
                .padding_xy(6.0, 4.0)
                .radius(6.0)
                .fill(Tok::Sunken)
                .on_submit(move |act| {
                    let typed = value.get(act);
                    act.update::<App>(|app| app.submitted.push(typed));
                }),
        )
        .child(text(format!("echo:{shown}")))
        .child(field(notes).label("Notes").multiline().width(120.0).fill(Tok::Sunken))
        .child(el().size(60.0, 20.0).label("clear").on_press(move |act| value.set(act, String::new())))
        .child(el().size(60.0, 20.0).label("nowhere"))
}

fn ui() -> Ui {
    let mut ui = Ui::new(theme(), form);
    ui.frame(W, H, DT);
    ui
}

/// A `Ui` with the address field focused by a click.
fn focused() -> Ui {
    let mut ui = ui();
    click(&mut ui, "Address");
    ui.frame(W, H, DT);
    ui
}

fn click(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("`{label}` is on screen"));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
}

fn node(ui: &Ui, label: &str) -> Value {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).cloned().unwrap()
}

fn value(ui: &Ui) -> String {
    node(ui, "Address")["value"].as_str().unwrap().to_string()
}

fn selection(ui: &Ui) -> [u64; 2] {
    let s = &node(ui, "Address")["selection"];
    [s[0].as_u64().unwrap(), s[1].as_u64().unwrap()]
}

fn caret(ui: &Ui) -> u64 {
    let [anchor, focus] = selection(ui);
    assert_eq!(anchor, focus, "collapsed");
    focus
}

fn type_text(ui: &mut Ui, text: &str) -> Handled {
    ui.input(Input::Commit { text: text.to_string() })
}

fn key(ui: &mut Ui, key: Key, modifiers: Modifiers) -> Handled {
    let handled = ui.input(Input::KeyDown { key, modifiers, repeat: false });
    ui.input(Input::KeyUp { key, modifiers });
    handled
}

fn echo(ui: &Ui) -> String {
    let tree = ui.tree_json();
    let echo = tree["nodes"].as_array().unwrap().iter().find_map(|n| n["text"].as_str().filter(|t| t.starts_with("echo:")));
    echo.unwrap().to_string()
}

#[test]
fn typing_writes_the_value_into_its_state() {
    let mut ui = focused();
    assert_eq!(ui.tree_json()["focused"], "root/#0");
    assert!(ui.text_input_rect().is_some(), "a focused field asks for text input");
    assert_eq!(type_text(&mut ui, "hello"), Handled::Yes);
    type_text(&mut ui, " world");
    assert_eq!(value(&ui), "hello world");
    assert_eq!(caret(&ui), 11);
    // The state has it: the next build shows it elsewhere.
    ui.frame(W, H, DT);
    assert_eq!(echo(&ui), "echo:hello world");
    assert_eq!(node(&ui, "Address")["text"], "hello world");
}

#[test]
fn arrows_move_by_character_word_and_line_the_macos_way() {
    let mut ui = focused();
    type_text(&mut ui, "hello brave world");
    key(&mut ui, Key::Left, Modifiers::NONE);
    assert_eq!(caret(&ui), 16);
    key(&mut ui, Key::Left, Modifiers::ALT);
    assert_eq!(caret(&ui), 12, "option-left: start of the word");
    key(&mut ui, Key::Left, Modifiers::ALT);
    assert_eq!(caret(&ui), 6);
    key(&mut ui, Key::Right, Modifiers::ALT);
    assert_eq!(caret(&ui), 11, "option-right: end of the word");
    key(&mut ui, Key::Left, Modifiers::CMD);
    assert_eq!(caret(&ui), 0, "cmd-left: start of the line");
    key(&mut ui, Key::Right, Modifiers::CMD);
    assert_eq!(caret(&ui), 17);
    for _ in 0..5 {
        key(&mut ui, Key::Left, Modifiers::SHIFT);
    }
    assert_eq!(selection(&ui), [17, 12], "shift extends from the anchor");
    key(&mut ui, Key::Left, Modifiers::SHIFT | Modifiers::ALT);
    assert_eq!(selection(&ui), [17, 6]);
    key(&mut ui, Key::Left, Modifiers::NONE);
    assert_eq!(caret(&ui), 6, "left collapses a selection to its start");
    key(&mut ui, Key::Right, Modifiers::SHIFT | Modifiers::CMD);
    assert_eq!(selection(&ui), [6, 17]);
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!(caret(&ui), 17, "right collapses to the end");
    // Single line: up and down go to the ends.
    key(&mut ui, Key::Up, Modifiers::NONE);
    assert_eq!(caret(&ui), 0);
    key(&mut ui, Key::Down, Modifiers::SHIFT);
    assert_eq!(selection(&ui), [0, 17]);
    key(&mut ui, Key::Home, Modifiers::NONE);
    assert_eq!(caret(&ui), 0);
    key(&mut ui, Key::End, Modifiers::NONE);
    assert_eq!(caret(&ui), 17);
    // The emacs keys.
    key(&mut ui, Key::Char('a'), Modifiers::CTRL);
    assert_eq!(caret(&ui), 0);
    key(&mut ui, Key::Char('f'), Modifiers::CTRL);
    assert_eq!(caret(&ui), 1);
    key(&mut ui, Key::Char('e'), Modifiers::CTRL);
    assert_eq!(caret(&ui), 17);
    key(&mut ui, Key::Char('b'), Modifiers::CTRL);
    assert_eq!(caret(&ui), 16);
    key(&mut ui, Key::Char('a'), Modifiers::CMD);
    assert_eq!(selection(&ui), [0, 17], "cmd-a selects all");
}

#[test]
fn deleting_by_character_word_and_line() {
    let mut ui = focused();
    type_text(&mut ui, "one two three");
    key(&mut ui, Key::Backspace, Modifiers::NONE);
    assert_eq!(value(&ui), "one two thre");
    key(&mut ui, Key::Backspace, Modifiers::ALT);
    assert_eq!(value(&ui), "one two ");
    key(&mut ui, Key::Left, Modifiers::CMD);
    key(&mut ui, Key::Delete, Modifiers::NONE);
    assert_eq!(value(&ui), "ne two ");
    key(&mut ui, Key::Delete, Modifiers::ALT);
    assert_eq!(value(&ui), " two ");
    key(&mut ui, Key::Char('d'), Modifiers::CTRL);
    assert_eq!(value(&ui), "two ");
    // ctrl-k kills to the end of the line, ctrl-y puts it back.
    key(&mut ui, Key::Right, Modifiers::NONE);
    key(&mut ui, Key::Char('k'), Modifiers::CTRL);
    assert_eq!(value(&ui), "t");
    key(&mut ui, Key::Char('y'), Modifiers::CTRL);
    assert_eq!(value(&ui), "two ");
    key(&mut ui, Key::Backspace, Modifiers::CMD);
    assert_eq!(value(&ui), "");
    assert_eq!(key(&mut ui, Key::Backspace, Modifiers::NONE), Handled::Yes, "at the start: nothing to do, still the field's");
    assert_eq!(value(&ui), "");
}

#[test]
fn clicks_place_the_caret_and_select_words_and_lines() {
    let mut ui = focused();
    type_text(&mut ui, "hello world");
    let field = ui.rect_of("root/#0").unwrap();
    let (start, end, y) = (field[0] + 7.0, field[0] + field[2] - 4.0, field[1] + field[3] / 2.0);
    let press = |ui: &mut Ui, x: f32| {
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
    };
    press(&mut ui, start);
    assert_eq!(caret(&ui), 0);
    ui.settle(W, H, DT, 200); // more than a double-click interval apart
    press(&mut ui, end);
    assert_eq!(caret(&ui), 11);
    press(&mut ui, end);
    assert_eq!(selection(&ui), [6, 11], "double click: the word");
    press(&mut ui, end);
    assert_eq!(selection(&ui), [0, 11], "triple click: everything");

    // Drag to select.
    ui.settle(W, H, DT, 200);
    ui.input(Input::PointerDown { x: start, y });
    assert_eq!(ui.cursor(), Cursor::Text);
    ui.input(Input::PointerMove { x: end, y });
    assert_eq!(selection(&ui), [0, 11]);
    ui.input(Input::PointerUp { x: end, y });
    ui.input(Input::PointerMove { x: start, y });
    assert_eq!(selection(&ui), [0, 11], "the drag ended with the press");
}

#[test]
fn shift_click_extends_the_selection() {
    let mut ui = focused();
    type_text(&mut ui, "hello world");
    let field = ui.rect_of("root/#0").unwrap();
    let (start, end, y) = (field[0] + 7.0, field[0] + field[2] - 4.0, field[1] + field[3] / 2.0);
    let press = |ui: &mut Ui, x: f32, modifiers: Modifiers| {
        ui.input(Input::PointerButton { x, y, button: Button::Primary, down: true, clicks: 1, modifiers });
        ui.input(Input::PointerButton { x, y, button: Button::Primary, down: false, clicks: 1, modifiers });
        ui.settle(W, H, DT, 200);
    };
    press(&mut ui, start, Modifiers::NONE);
    assert_eq!(caret(&ui), 0);
    press(&mut ui, end, Modifiers::SHIFT);
    assert_eq!(selection(&ui), [0, 11], "from the caret to the click");
    // The anchor stays: a second shift-click moves only the focus end.
    let middle = start + 25.0; // a few characters in
    press(&mut ui, middle, Modifiers::SHIFT);
    let [anchor, focus] = selection(&ui);
    assert_eq!(anchor, 0);
    assert!(focus > 2 && focus < 9, "{focus}");
    // A plain click collapses it again.
    press(&mut ui, end, Modifiers::NONE);
    assert_eq!(caret(&ui), 11);
}

#[derive(Clone, Default)]
struct Board(Rc<RefCell<Option<String>>>);

impl secant::Clipboard for Board {
    fn read(&mut self) -> Option<String> {
        self.0.borrow().clone()
    }
    fn write(&mut self, text: String) {
        *self.0.borrow_mut() = Some(text);
    }
}

#[test]
fn copy_cut_and_paste_go_through_the_host_clipboard() {
    let mut ui = focused();
    let board = Board::default();
    ui.set_clipboard(board.clone());
    type_text(&mut ui, "copy me");
    key(&mut ui, Key::Char('a'), Modifiers::CMD);
    assert_eq!(key(&mut ui, Key::Char('c'), Modifiers::CMD), Handled::Yes);
    assert_eq!(board.0.borrow().as_deref(), Some("copy me"));
    key(&mut ui, Key::Right, Modifiers::NONE);
    key(&mut ui, Key::Char('v'), Modifiers::CMD);
    assert_eq!(value(&ui), "copy mecopy me");
    key(&mut ui, Key::Left, Modifiers::SHIFT | Modifiers::ALT);
    key(&mut ui, Key::Char('x'), Modifiers::CMD);
    assert_eq!(value(&ui), "copy mecopy ");
    assert_eq!(board.0.borrow().as_deref(), Some("me"));
    // What the host's pasteboard holds is cleaned for a single line.
    *board.0.borrow_mut() = Some("a\nb\tc\u{7}d".to_string());
    key(&mut ui, Key::Char('v'), Modifiers::CMD);
    assert_eq!(value(&ui), "copy mecopy a b cd");
}

#[test]
fn undo_and_redo_step_through_edits_typing_in_runs() {
    let mut ui = focused();
    for c in ["a", "b", "c"] {
        type_text(&mut ui, c);
    }
    key(&mut ui, Key::Left, Modifiers::NONE);
    type_text(&mut ui, "X");
    assert_eq!(value(&ui), "abXc");
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(value(&ui), "abc", "moving the caret ends a run of typing");
    assert_eq!(caret(&ui), 2, "the selection comes back too");
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(value(&ui), "");
    assert_eq!(key(&mut ui, Key::Char('z'), Modifiers::CMD), Handled::Yes, "nothing left to undo");
    key(&mut ui, Key::Char('z'), Modifiers::CMD | Modifiers::SHIFT);
    assert_eq!(value(&ui), "abc");
    key(&mut ui, Key::Char('Z'), Modifiers::CMD | Modifiers::SHIFT);
    assert_eq!(value(&ui), "abXc");
    ui.frame(W, H, DT);
    assert_eq!(echo(&ui), "echo:abXc", "undo writes the state like any edit");
    // A new edit drops the redo history.
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    type_text(&mut ui, "Q");
    key(&mut ui, Key::Char('z'), Modifiers::CMD | Modifiers::SHIFT);
    assert_eq!(value(&ui), "abQc");
}

#[test]
fn a_period_ends_a_word() {
    let steps = |text: &str, k: Key, m: Modifiers, start: bool| {
        let mut ui = focused();
        type_text(&mut ui, text);
        if start {
            key(&mut ui, Key::Home, Modifiers::NONE);
        }
        let mut seen = Vec::new();
        for _ in 0..8 {
            let was = (value(&ui), selection(&ui)[1]);
            key(&mut ui, k, m);
            if (value(&ui), selection(&ui)[1]) == was {
                break;
            }
            seen.push(if value(&ui) == text { selection(&ui)[1].to_string() } else { value(&ui) });
        }
        seen
    };
    let (alt, more) = (Modifiers::ALT, Modifiers::ALT | Modifiers::SHIFT);
    let site = "www.example.com";
    assert_eq!(steps(site, Key::Backspace, alt, false), ["www.example.", "www.", ""]);
    assert_eq!(steps(site, Key::Delete, alt, true), [".example.com", ".com", ""]);
    for m in [alt, more] {
        assert_eq!(steps(site, Key::Left, m, false), ["12", "4", "0"]);
        assert_eq!(steps(site, Key::Right, m, true), ["3", "11", "15"]);
    }
    assert_eq!(steps("Hello big. world...", Key::Backspace, alt, false), ["Hello big. ", "Hello ", ""]);
    assert_eq!(steps("big. world", Key::Right, alt, true), ["3", "10"]);
    assert_eq!(steps("pi is 3.14", Key::Backspace, alt, false), ["pi is 3.", "pi is ", "pi ", ""]);
    // Only periods: there is no word to go with.
    assert_eq!(steps("...", Key::Backspace, alt, false), [""]);
    // Hebrew reads from the right; deleting still goes back through the text.
    assert_eq!(steps("שלום.עולם", Key::Backspace, alt, false), ["שלום.", ""]);
    // One step to undo, and a selection is only deleted.
    let mut ui = focused();
    type_text(&mut ui, site);
    key(&mut ui, Key::Backspace, alt);
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(value(&ui), site);
    key(&mut ui, Key::Left, Modifiers::SHIFT);
    key(&mut ui, Key::Backspace, alt);
    assert_eq!(value(&ui), "www.example.co");
}

#[test]
fn the_arrow_past_the_end_completes_in_one_step() {
    fn app(over_selection: bool, to: &'static str) -> Ui {
        let mut ui = Ui::new(theme(), move |cx| {
            let value = cx.state("value", String::new);
            let shown = value.get(cx);
            column()
                .fill_width()
                .child(field(value).label("Address").width(200.0).completes_to(to, over_selection))
                .child(text(format!("echo:{shown}")))
        });
        ui.frame(W, H, DT);
        click(&mut ui, "Address");
        ui
    }
    let mut ui = app(false, "deepseek v4");
    type_text(&mut ui, "deep");
    // What it completed to was for the text before this.
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!(value(&ui), "deep");
    ui.frame(W, H, DT);
    // Inside the text, and with Shift, the key is the caret's.
    key(&mut ui, Key::Left, Modifiers::NONE);
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!((value(&ui), caret(&ui)), ("deep".into(), 4));
    key(&mut ui, Key::Right, Modifiers::SHIFT);
    key(&mut ui, Key::Left, Modifiers::NONE);
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!(value(&ui), "deep");
    // Held down it stops at the end.
    ui.input(Input::KeyDown { key: Key::Right, modifiers: Modifiers::NONE, repeat: true });
    assert_eq!(value(&ui), "deep");
    key(&mut ui, Key::Right, Modifiers::NONE);
    assert_eq!((value(&ui), caret(&ui)), ("deepseek v4".into(), 11));
    ui.frame(W, H, DT);
    assert_eq!(echo(&ui), "echo:deepseek v4", "the app hears of it as of typing");
    type_text(&mut ui, "!");
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(value(&ui), "deepseek v4");
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(value(&ui), "deep", "one step");
    key(&mut ui, Key::Char('z'), Modifiers::CMD | Modifiers::SHIFT);
    assert_eq!(value(&ui), "deepseek v4");
    // A text selected whole is only deselected, unless the app says so.
    for over in [false, true] {
        let mut ui = app(over, "deepseek v4");
        type_text(&mut ui, "deep");
        ui.frame(W, H, DT);
        key(&mut ui, Key::Char('a'), Modifiers::CMD);
        key(&mut ui, Key::Right, Modifiers::NONE);
        assert_eq!(value(&ui), if over { "deepseek v4" } else { "deep" });
    }
    // In text that reads from right to left the end is at the left.
    let mut ui = app(false, "שלום עולם");
    type_text(&mut ui, "שלום");
    ui.frame(W, H, DT);
    key(&mut ui, Key::Left, Modifiers::NONE);
    assert_eq!(value(&ui), "שלום עולם");
}

#[test]
fn an_empty_field_shows_its_placeholder_in_a_faint_ink() {
    let mut ui = ui();
    let placeholder = "Search or enter address";
    let glyphs = |ui: &Ui| ui.scene().texts().map(|t| t.shaped.runs.iter().map(|r| r.glyphs.len()).sum::<usize>()).collect::<Vec<_>>();
    assert_eq!(node(&ui, "Address")["placeholder"], placeholder);
    assert_eq!(glyphs(&ui)[0], placeholder.chars().count());
    let faint = ui.theme().ink(Ink::Faint, ui.theme().sunken.l).premultiplied();
    assert_eq!(ui.scene().texts().next().unwrap().color, faint);
    click(&mut ui, "Address");
    type_text(&mut ui, "x");
    ui.frame(W, H, DT);
    assert_eq!(glyphs(&ui)[0], 1, "typing replaces the placeholder");
}

#[test]
fn an_input_method_composes_before_it_commits() {
    let mut ui = focused();
    type_text(&mut ui, "a");
    let field = ui.rect_of("root/#0").unwrap();
    let before = ui.text_input_rect().unwrap();
    let compose = |ui: &mut Ui, text: &str, selection| ui.input(Input::Compose { text: text.into(), selection });
    assert_eq!(compose(&mut ui, "ni", Some((2, 2))), Handled::Yes);
    let n = node(&ui, "Address");
    assert_eq!(n["text"], "ani", "the composition is shown");
    assert_eq!(n["value"], "a", "but it is not the value");
    assert_eq!(n["composing"], serde_json::json!([1, 3]));
    ui.frame(W, H, DT);
    assert_eq!(echo(&ui), "echo:a", "nor written to the state");
    // The candidate window goes by the composed text, inside the field.
    let rect = ui.text_input_rect().unwrap();
    assert!(rect[0] >= field[0] && rect[0] + rect[2] <= field[0] + field[2] + 0.5, "{rect:?} in {field:?}");
    assert!(rect[1] >= field[1] && rect[1] + rect[3] <= field[1] + field[3]);
    assert!(rect[2] >= before[2]);
    // The composition is underlined.
    let underline = ui.scene().quads().filter(|q| q.rect[3] == 1.0).count();
    assert_eq!(underline, 1);

    compose(&mut ui, "nih", Some((3, 3)));
    assert_eq!(node(&ui, "Address")["text"], "anih");
    assert_eq!(type_text(&mut ui, "日"), Handled::Yes);
    let n = node(&ui, "Address");
    assert_eq!(n["value"], "a日");
    assert!(n.get("composing").is_none());
    assert_eq!(caret(&ui), 4);
    ui.frame(W, H, DT);
    assert_eq!(echo(&ui), "echo:a日");

    // Cancelling a composition leaves the value alone.
    compose(&mut ui, "x", None);
    compose(&mut ui, "", None);
    assert_eq!(node(&ui, "Address")["text"], "a日");
    // Selections outside the composed text, or inside a character, are
    // clamped rather than trusted.
    compose(&mut ui, "日本", Some((1, 99)));
    compose(&mut ui, "日本", Some((99, 4)));
    type_text(&mut ui, "日本");
    assert_eq!(value(&ui), "a日日本");
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(value(&ui), "a日", "one commit, one undo step");
}

#[test]
fn losing_focus_keeps_what_was_being_composed() {
    let mut ui = focused();
    ui.input(Input::Compose { text: "ab".into(), selection: Some((2, 2)) });
    click(&mut ui, "nowhere");
    ui.frame(W, H, DT);
    assert_eq!(ui.tree_json()["focused"], Value::Null);
    assert_eq!(value(&ui), "ab");
    assert_eq!(echo(&ui), "echo:ab");
    assert_eq!(ui.text_input_rect(), None);
}

#[test]
fn text_without_a_focused_field_is_refused_and_diagnosed() {
    let mut ui = ui();
    assert_eq!(type_text(&mut ui, "lost"), Handled::No);
    assert!(ui.diagnostics().iter().any(|d| d.contains("`Input::Commit` with no field focused")));
    assert_eq!(ui.input(Input::Compose { text: "x".into(), selection: Some((0, 1)) }), Handled::No);
    assert!(ui.diagnostics().iter().any(|d| d.contains("`Input::Compose` with no field focused")));
    assert_eq!(value(&ui), "");

    // Control characters never reach the value; line breaks become spaces
    // on a single line.
    click(&mut ui, "Address");
    type_text(&mut ui, "a\u{0}b\u{7}c\u{1b}");
    type_text(&mut ui, "line1\nline2\r\n");
    assert_eq!(value(&ui), "abcline1 line2  ");
    // Plain character keys are not text: text arrives as a Commit.
    assert_eq!(key(&mut ui, Key::Char('q'), Modifiers::NONE), Handled::No);
    assert_eq!(key(&mut ui, Key::Char('\u{0}'), Modifiers::CTRL), Handled::No);
    assert_eq!(value(&ui), "abcline1 line2  ");
}

#[test]
fn the_caret_blinks_on_the_frame_clock_without_rebuilding_or_reshaping() {
    let mut ui = focused();
    type_text(&mut ui, "blink");
    ui.frame(W, H, DT);
    let before = ui.stats();
    assert!(!ui.animating(), "a blinking caret alone does not keep the host ticking");
    let wake = ui.wake_in().expect("the host must wake for the next blink");
    assert!(wake > 0.0 && wake <= 0.5, "{wake}");
    let mut shown = Vec::new();
    for _ in 0..240 {
        ui.frame(W, H, DT);
        shown.push(node(&ui, "Address")["caret_visible"].as_bool().unwrap());
    }
    assert!(shown.iter().any(|&on| on) && shown.iter().any(|&on| !on), "it blinks");
    let toggles = shown.windows(2).filter(|w| w[0] != w[1]).count();
    assert!((3..=5).contains(&toggles), "two seconds of half-second blinks: {toggles}");
    let after = ui.stats();
    assert_eq!(after.builds, before.builds, "blinking must not rebuild");
    assert_eq!(after.shapes, before.shapes, "blinking must not re-shape text");
    // Moving the caret shows it at once, and moving does not re-shape.
    key(&mut ui, Key::Left, Modifiers::NONE);
    assert_eq!(node(&ui, "Address")["caret_visible"], true);
    assert_eq!(ui.stats().shapes, after.shapes);
    // The caret is a quad in the field's ink, at the caret position.
    ui.frame(W, H, DT);
    let field = ui.rect_of("root/#0").unwrap();
    let carets: Vec<_> = ui.scene().quads().filter(|q| q.rect[2] == 1.5).collect();
    assert_eq!(carets.len(), 1);
    assert!(carets[0].rect[0] > field[0] && carets[0].rect[0] < field[0] + field[2]);
    // Unfocused: no caret, nothing to wake for.
    click(&mut ui, "nowhere");
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert_eq!(ui.scene().quads().filter(|q| q.rect[2] == 1.5).count(), 0);
    assert_eq!(ui.wake_in(), None);
}

#[test]
fn a_long_line_scrolls_to_keep_the_caret_in_view() {
    let mut ui = focused();
    let field = ui.rect_of("root/#0").unwrap();
    type_text(&mut ui, &"wide words ".repeat(20));
    let scroll = node(&ui, "Address")["text_scroll"][0].as_f64().unwrap();
    assert!(scroll > 200.0, "scrolled to the end: {scroll}");
    let at = ui.text_input_rect().unwrap();
    assert!(at[0] <= field[0] + field[2] && at[0] >= field[0], "the caret is inside the field: {at:?} {field:?}");
    ui.frame(W, H, DT);
    // Glyphs scrolled out are clipped to the field's text area.
    let text = ui.scene().texts().next().unwrap();
    assert!(text.origin[0] < field[0]);
    assert!(text.clip.unwrap().rect[0] >= field[0] && text.clip.unwrap().rect[2] <= field[2]);
    key(&mut ui, Key::Left, Modifiers::CMD);
    assert!(node(&ui, "Address").get("text_scroll").is_none(), "back at the start");
}

#[test]
fn a_long_line_shows_its_start_while_nobody_types_in_it() {
    let mut ui = focused();
    type_text(&mut ui, &"wide words ".repeat(20));
    ui.frame(W, H, DT);
    let scroll = node(&ui, "Address")["text_scroll"].clone();
    click(&mut ui, "nowhere");
    ui.frame(W, H, DT);
    assert!(node(&ui, "Address").get("text_scroll").is_none(), "left: at the start");
    assert!(ui.focus_path("root/#0"));
    ui.frame(W, H, DT);
    assert_eq!(node(&ui, "Address")["text_scroll"], scroll, "back at the caret");
}

#[test]
fn a_long_line_fades_at_its_end_while_nobody_types_in_it() {
    let mut ui = Ui::new(theme(), |cx| {
        let value = cx.state("v", || "wide words ".repeat(20));
        let empty = cx.state("empty", String::new);
        column().width(200.0)
            .child(field(value).label("Address").fill_width().fade_end(24.0))
            .child(field(empty).label("Hint").placeholder("short").placeholder_ink(Paint::rgb8(255, 0, 0)).fill_width().fade_end(24.0))
    });
    ui.frame(W, H, DT);
    let fade = |ui: &Ui, says: &str| ui.scene().texts().find(|t| t.shaped.shown.starts_with(says)).unwrap().fade;
    assert_eq!(fade(&ui, "wide"), Some([176.0, 200.0]));
    assert_eq!(fade(&ui, "short"), None, "it fits");
    assert_eq!(ui.scene().texts().find(|t| t.shaped.shown == "short").unwrap().color, [1.0, 0.0, 0.0, 1.0]);
    click(&mut ui, "Address");
    ui.frame(W, H, DT);
    assert_eq!(fade(&ui, "wide"), None, "the caret is there");
}

#[test]
fn a_multiline_field_breaks_lines_and_grows() {
    let mut ui = ui();
    click(&mut ui, "Notes");
    ui.frame(W, H, DT);
    let one_line = ui.rect_of("root/#2").unwrap()[3];
    ui.input(Input::Commit { text: "one".into() });
    assert_eq!(key(&mut ui, Key::Enter, Modifiers::NONE), Handled::Yes);
    ui.input(Input::Commit { text: "two".into() });
    let notes = |ui: &Ui| node(ui, "Notes");
    assert_eq!(notes(&ui)["value"], "one\ntwo");
    assert_eq!(notes(&ui)["selection"][1], 7);
    key(&mut ui, Key::Up, Modifiers::NONE);
    let s = notes(&ui)["selection"][1].as_u64().unwrap();
    assert!(s <= 3, "up moves to the first line: {s}");
    key(&mut ui, Key::Down, Modifiers::CMD);
    assert_eq!(notes(&ui)["selection"][1], 7);
    ui.frame(W, H, DT);
    let two_lines = ui.rect_of("root/#2").unwrap()[3];
    assert!(two_lines > one_line * 1.8, "{one_line} -> {two_lines}");
    // Long text wraps at the field's width.
    ui.input(Input::Commit { text: " and a long line that has to wrap".into() });
    ui.frame(W, H, DT);
    assert!(ui.rect_of("root/#2").unwrap()[3] > two_lines * 1.4);
    assert_eq!(ui.rect_of("root/#2").unwrap()[2], 120.0);
}

#[test]
fn a_value_changed_by_a_handler_is_adopted() {
    let mut ui = focused();
    type_text(&mut ui, "stale");
    click(&mut ui, "clear");
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    assert_eq!(value(&ui), "");
    assert_eq!(selection(&ui), [0, 0]);
    assert_eq!(echo(&ui), "echo:");
}

#[test]
fn enter_submits_a_single_line_field() {
    let mut ui = focused();
    type_text(&mut ui, "example.com");
    assert_eq!(key(&mut ui, Key::Enter, Modifiers::NONE), Handled::Yes);
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<App>().submitted, ["example.com"]);

    // A field without `on_submit` leaves Enter to the host.
    let mut ui = Ui::new(theme(), |cx| {
        let value = cx.state("v", String::new);
        column().fill_width().child(field(value).label("plain"))
    });
    ui.frame(W, H, DT);
    click(&mut ui, "plain");
    assert_eq!(key(&mut ui, Key::Enter, Modifiers::NONE), Handled::No);
}

#[test]
fn tab_into_a_field_selects_its_text() {
    let mut ui = focused();
    type_text(&mut ui, "keep");
    key(&mut ui, Key::Tab, Modifiers::NONE);
    assert_eq!(ui.tree_json()["focused"], "root/#2");
    key(&mut ui, Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.tree_json()["focused"], "root/#0");
    assert_eq!(selection(&ui), [0, 4]);
    // The focused field shows a ring like any focused element.
    ui.frame(W, H, DT);
    assert_eq!(ui.scene().quads().last().unwrap().border_widths, [2.0; 4]);
}

#[test]
fn field_editing_keys_come_before_shortcuts() {
    let mut ui = Ui::new(theme(), |cx| {
        let value = cx.state("v", String::new);
        let count = cx.state("count", || 0u32);
        column()
            .fill_width()
            .shortcut("cmd-a", move |act| count.update(act, |c| *c += 1))
            .shortcut("cmd-l", |act| act.focus("field"))
            .child(field(value).label("field"))
            .child(text(format!("count {}", count.get(cx))))
    });
    ui.frame(W, H, DT);
    key(&mut ui, Key::Char('a'), Modifiers::CMD);
    ui.frame(W, H, DT);
    assert!(ui.find_label("count 1").is_some(), "unfocused, cmd-a is the app's");
    key(&mut ui, Key::Char('l'), Modifiers::CMD);
    ui.frame(W, H, DT);
    assert_eq!(ui.tree_json()["focused"], "root/#0", "a shortcut focuses the field");
    ui.input(Input::Commit { text: "abc".into() });
    key(&mut ui, Key::Char('a'), Modifiers::CMD);
    ui.frame(W, H, DT);
    assert!(ui.find_label("count 1").is_some(), "in a field, cmd-a selects text");
    let tree = ui.tree_json();
    assert_eq!(tree["nodes"][1]["selection"], serde_json::json!([0, 3]));
}

#[test]
fn a_field_without_its_state_says_so() {
    let mut ui = Ui::new(theme(), |cx| {
        cx.scope("a", |cx| {
            let v = cx.state("v", String::new);
            field(v).label("a")
        })
    });
    ui.frame(W, H, DT);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    let mut ui = Ui::new(theme(), |_| field(secant_state_from_nowhere()).child(el()));
    ui.frame(W, H, DT);
    let problems = ui.diagnostics().join("\n");
    assert!(problems.contains("cannot have children"), "{problems}");
    assert!(problems.contains("state is not declared in this build"), "{problems}");
}

/// A state handle whose slot no build declares: the view below lost it.
fn secant_state_from_nowhere() -> State<String> {
    thread_local! {
        static HANDLE: RefCell<Option<State<String>>> = const { RefCell::new(None) };
    }
    HANDLE.with(|handle| {
        if let Some(state) = *handle.borrow() {
            return state;
        }
        let mut ui = Ui::new(theme(), |cx| {
            let v = cx.state("gone", String::new);
            HANDLE.with(|h| *h.borrow_mut() = Some(v));
            el()
        });
        ui.frame(10.0, 10.0, DT);
        handle.borrow().unwrap()
    })
}
