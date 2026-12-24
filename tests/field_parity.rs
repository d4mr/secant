//! Field parity: secure (password) fields, read-only fields, select on
//! focus, and multiline fields that grow between line bounds.

use std::cell::RefCell;
use std::rc::Rc;

use secant::prelude::*;
use serde_json::Value;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 400.0;
const H: f32 = 400.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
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

fn form(cx: &mut Cx) -> El {
    let secret = cx.state("secret", String::new);
    let fixed = cx.state("fixed", || "read me".to_string());
    let url = cx.state("url", || "example.com".to_string());
    let plain = cx.state("plain", || "plain text".to_string());
    let notes = cx.state("notes", String::new);
    let open = cx.state("open", String::new);
    let (shown, kept) = (secret.get(cx), fixed.get(cx));
    column()
        .fill_width()
        .fill_height()
        .align(Align::Start)
        .gap(6.0)
        .child(field(secret).label("Password").secure().width(200.0))
        .child(text(format!("secret:{shown}")))
        .child(field(fixed).label("Fixed").read_only().width(200.0))
        .child(text(format!("fixed:{kept}")))
        .child(field(url).label("Url").select_on_focus().width(200.0))
        .child(field(plain).label("Plain").width(200.0))
        .child(field(notes).label("Notes").lines(2, 4).width(200.0).key("notes"))
        .child(field(open).label("Open").lines(3, 0).width(200.0).key("open"))
        .child(field(cx.state("one", String::new)).label("One").width(200.0).key("one"))
        .child(el().size(60.0, 20.0).label("reset").on_press(move |act| {
            secret.set(act, "reset".to_string());
            fixed.set(act, "changed".to_string());
        }))
}

fn ui() -> (Ui, Board) {
    let mut ui = Ui::new(theme(), form);
    let board = Board::default();
    ui.set_clipboard(board.clone());
    ui.frame(W, H, DT);
    (ui, board)
}

fn click(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("`{label}` is on screen"));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
}

fn node(ui: &Ui, label: &str) -> Value {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).cloned().unwrap()
}

fn selection(ui: &Ui, label: &str) -> [u64; 2] {
    let s = &node(ui, label)["selection"];
    [s[0].as_u64().unwrap(), s[1].as_u64().unwrap()]
}

fn echo(ui: &Ui, prefix: &str) -> String {
    let tree = ui.tree_json();
    let found = tree["nodes"].as_array().unwrap().iter().find_map(|n| n["text"].as_str().filter(|t| t.starts_with(prefix)));
    found.unwrap()[prefix.len()..].to_string()
}

fn type_text(ui: &mut Ui, text: &str) -> Handled {
    let handled = ui.input(Input::Commit { text: text.to_string() });
    ui.frame(W, H, DT);
    handled
}

fn key(ui: &mut Ui, key: Key, modifiers: Modifiers) -> Handled {
    let handled = ui.input(Input::KeyDown { key, modifiers, repeat: false });
    ui.input(Input::KeyUp { key, modifiers });
    ui.frame(W, H, DT);
    handled
}

const BULLET: char = '\u{2022}';

fn bullets(n: usize) -> String {
    BULLET.to_string().repeat(n)
}

#[test]
fn a_secure_field_shows_bullets_and_keeps_the_value() {
    let (mut ui, board) = ui();
    click(&mut ui, "Password");
    type_text(&mut ui, "hunter2");
    assert_eq!(echo(&ui, "secret:"), "hunter2", "the state holds what was typed");
    let n = node(&ui, "Password");
    assert_eq!(n["value"], bullets(7), "reports never carry the value");
    assert_eq!(n["secure"], true);
    // What is drawn: seven glyphs, all the same.
    let drawn: Vec<u32> = ui
        .scene()
        .texts()
        .find(|t| t.shaped.shown.starts_with(BULLET))
        .expect("the bullets are drawn")
        .shaped
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.0))
        .collect();
    assert_eq!(drawn.len(), 7);
    assert!(drawn.iter().all(|g| *g == drawn[0]));
    assert!(
        ui.scene().texts().all(|t| t.shaped.shown.starts_with("secret:") || !t.shaped.shown.contains("hunter")),
        "the field never shapes the value"
    );

    // Deleting in the middle removes the right character.
    key(&mut ui, Key::Backspace, Modifiers::NONE);
    assert_eq!(echo(&ui, "secret:"), "hunter");
    key(&mut ui, Key::Left, Modifiers::NONE);
    key(&mut ui, Key::Left, Modifiers::NONE);
    key(&mut ui, Key::Backspace, Modifiers::NONE);
    assert_eq!(echo(&ui, "secret:"), "huner");
    key(&mut ui, Key::Delete, Modifiers::NONE);
    assert_eq!(echo(&ui, "secret:"), "hunr");
    type_text(&mut ui, "XY");
    assert_eq!(echo(&ui, "secret:"), "hunXYr");
    // A selection typed over.
    key(&mut ui, Key::Left, Modifiers::SHIFT);
    key(&mut ui, Key::Left, Modifiers::SHIFT);
    type_text(&mut ui, "z");
    assert_eq!(echo(&ui, "secret:"), "hunzr");
    // Deleting to the line start.
    key(&mut ui, Key::Backspace, Modifiers::CMD);
    assert_eq!(echo(&ui, "secret:"), "r");

    // Copy and cut give nothing away.
    *board.0.borrow_mut() = Some("pasted".to_string());
    key(&mut ui, Key::Char('a'), Modifiers::CMD);
    assert_eq!(key(&mut ui, Key::Char('c'), Modifiers::CMD), Handled::Yes);
    assert_eq!(key(&mut ui, Key::Char('x'), Modifiers::CMD), Handled::Yes);
    assert_eq!(board.0.borrow().as_deref(), Some("pasted"), "the clipboard is untouched");
    assert_eq!(echo(&ui, "secret:"), "r", "cut removes nothing");
    // Paste goes in as the value, bullets on screen.
    key(&mut ui, Key::Char('v'), Modifiers::CMD);
    assert_eq!(echo(&ui, "secret:"), "pasted");
    assert_eq!(node(&ui, "Password")["value"], bullets(6));
    // Undo and redo restore the value, not the bullets.
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(echo(&ui, "secret:"), "r");
    key(&mut ui, Key::Char('z'), Modifiers::CMD | Modifiers::SHIFT);
    assert_eq!(echo(&ui, "secret:"), "pasted");
    // Characters of any width count as one bullet each.
    key(&mut ui, Key::Char('a'), Modifiers::CMD);
    type_text(&mut ui, "p\u{e4}\u{1F600}");
    assert_eq!(node(&ui, "Password")["value"], bullets(3));
    key(&mut ui, Key::Backspace, Modifiers::NONE);
    assert_eq!(echo(&ui, "secret:"), "p\u{e4}");
    // Compositions are refused, so nothing shows what is typed.
    let composed = ui.input(Input::Compose { text: "\u{304b}".to_string(), selection: None });
    assert_eq!(composed, Handled::No);
    assert_eq!(node(&ui, "Password")["text"], bullets(2));
    // A value set by a handler shows as bullets.
    click(&mut ui, "reset");
    assert_eq!(echo(&ui, "secret:"), "reset");
    assert_eq!(node(&ui, "Password")["value"], bullets(5));
    // The emacs kill does not keep what it killed.
    click(&mut ui, "Password");
    key(&mut ui, Key::Char('a'), Modifiers::CTRL);
    key(&mut ui, Key::Char('k'), Modifiers::CTRL);
    assert_eq!(echo(&ui, "secret:"), "");
    key(&mut ui, Key::Char('y'), Modifiers::CTRL);
    assert_eq!(echo(&ui, "secret:"), "", "nothing to yank back");
}

#[test]
fn a_read_only_field_selects_and_copies_but_never_changes() {
    let (mut ui, board) = ui();
    click(&mut ui, "Fixed");
    assert_eq!(type_text(&mut ui, "typed"), Handled::No, "typing is refused, so the host can beep");
    assert_eq!(echo(&ui, "fixed:"), "read me");
    for (k, m) in [
        (Key::Backspace, Modifiers::NONE),
        (Key::Delete, Modifiers::NONE),
        (Key::Backspace, Modifiers::ALT),
        (Key::Backspace, Modifiers::CMD),
        (Key::Char('k'), Modifiers::CTRL),
        (Key::Char('d'), Modifiers::CTRL),
    ] {
        key(&mut ui, k, m);
        assert_eq!(echo(&ui, "fixed:"), "read me", "{k:?} {m:?}");
    }
    assert_eq!(ui.input(Input::Compose { text: "x".into(), selection: None }), Handled::No);
    assert_eq!(node(&ui, "Fixed")["text"], "read me");
    // Moving and selecting work.
    key(&mut ui, Key::Left, Modifiers::CMD);
    key(&mut ui, Key::Right, Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(selection(&ui, "Fixed"), [0, 4]);
    assert_eq!(key(&mut ui, Key::Char('c'), Modifiers::CMD), Handled::Yes);
    assert_eq!(board.0.borrow().as_deref(), Some("read"));
    // Cut copies nothing and removes nothing; paste and undo do nothing.
    *board.0.borrow_mut() = Some("other".to_string());
    key(&mut ui, Key::Char('x'), Modifiers::CMD);
    assert_eq!(board.0.borrow().as_deref(), Some("other"));
    key(&mut ui, Key::Char('v'), Modifiers::CMD);
    key(&mut ui, Key::Char('z'), Modifiers::CMD);
    assert_eq!(echo(&ui, "fixed:"), "read me");
    assert_eq!(node(&ui, "Fixed")["read_only"], true);
    // A handler can still change it.
    click(&mut ui, "reset");
    assert_eq!(echo(&ui, "fixed:"), "changed");
    assert_eq!(node(&ui, "Fixed")["value"], "changed");
}

#[test]
fn select_on_focus_selects_everything_on_the_press_that_focuses() {
    let (mut ui, _) = ui();
    click(&mut ui, "Url");
    assert_eq!(selection(&ui, "Url"), [0, 11], "the focusing press selects all");
    click(&mut ui, "Url");
    let [a, b] = selection(&ui, "Url");
    assert_eq!(a, b, "a later press places the caret");
    // Without the option the first press places the caret.
    click(&mut ui, "Plain");
    let [a, b] = selection(&ui, "Plain");
    assert_eq!(a, b);
    // Coming back is focusing again.
    click(&mut ui, "Url");
    assert_eq!(selection(&ui, "Url"), [0, 11]);
}

#[test]
fn a_field_grows_between_its_line_bounds_then_scrolls() {
    let (mut ui, _) = ui();
    let line = ui.rect_of("root/one").unwrap()[3];
    let height = |ui: &Ui| ui.rect_of("root/notes").unwrap()[3];
    assert_eq!(height(&ui), 2.0 * line, "empty: the minimum");
    click(&mut ui, "Notes");
    type_text(&mut ui, "1");
    for n in 2..=3 {
        key(&mut ui, Key::Enter, Modifiers::NONE);
        type_text(&mut ui, &n.to_string());
    }
    assert!((height(&ui) - 3.0 * line).abs() <= 1.0, "three lines: {} vs {}", height(&ui), line);
    for n in 4..=7 {
        key(&mut ui, Key::Enter, Modifiers::NONE);
        type_text(&mut ui, &n.to_string());
    }
    assert_eq!(height(&ui), 4.0 * line, "capped at four lines");
    let scroll = node(&ui, "Notes")["text_scroll"][1].as_f64().unwrap_or(0.0);
    assert!(scroll > line as f64 * 2.0, "scrolled to the caret on line seven: {scroll}");
    // No upper bound grows without limit.
    let open = |ui: &Ui| ui.rect_of("root/open").unwrap()[3];
    assert_eq!(open(&ui), 3.0 * line);
    click(&mut ui, "Open");
    type_text(&mut ui, "a");
    for _ in 0..7 {
        key(&mut ui, Key::Enter, Modifiers::NONE);
        type_text(&mut ui, "a");
    }
    assert!(open(&ui) >= 8.0 * line - 1.0, "{}", open(&ui));
}

#[test]
fn misuse_is_diagnosed_and_hostile_input_is_safe() {
    let mut ui = Ui::new(theme(), |cx| {
        let a = cx.state("a", String::new);
        let b = cx.state("b", String::new);
        column()
            .child(field(a).label("A").secure().multiline())
            .child(field(b).label("B").secure().lines(2, 3))
            .child(text("x").secure().read_only().select_on_focus().lines(1, 2))
            .child(field(cx.state("c", String::new)).label("C").lines(0, 0))
            .child(field(cx.state("d", String::new)).label("D").lines(u32::MAX, 1))
            .child(field(cx.state("e", String::new)).label("E").multiline().secure())
    });
    ui.frame(W, H, DT);
    let report = ui.diagnostics().join("\n");
    for needle in ["`.multiline()` on a `.secure()`", "`.lines(..)` on a `.secure()`", "`.secure()` only applies", "`.read_only()` only applies"] {
        assert!(report.contains(needle), "{needle}: {report}");
    }
    click(&mut ui, "A");
    let huge = "\u{0}\u{7}x\n\r\t".repeat(5000);
    type_text(&mut ui, &huge);
    assert_eq!(node(&ui, "A")["value"].as_str().unwrap().chars().count(), 20000, "controls dropped, one bullet a character");
    key(&mut ui, Key::Enter, Modifiers::NONE);
    for _ in 0..5 {
        key(&mut ui, Key::Backspace, Modifiers::ALT);
        key(&mut ui, Key::Char('z'), Modifiers::CMD);
        key(&mut ui, Key::Char('z'), Modifiers::CMD | Modifiers::SHIFT);
    }
    // Secure after multiline: one line all the same.
    assert!(node(&ui, "E").get("multiline").is_none_or(|m| m.is_null()), "secure fields are one line");
    click(&mut ui, "D");
    type_text(&mut ui, "ok");
    click(&mut ui, "C");
    type_text(&mut ui, "ok");
}
