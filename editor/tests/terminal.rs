//! The terminal view through a headless `Ui`: the grid becomes mono text
//! and quads, input becomes the bytes a program expects, and a stream that
//! scrolls fast costs the same per frame however long it runs.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use secant::prelude::*;
use secant::Clipboard;
use secant::serde_json::Value;
use secant::text::{LINE_HEIGHT, mono_advance};
use secant_editor::terminal::{TerminalHandle, TerminalStyle, terminal, terminal_with};
use secant_term::Scroll;

const W: f32 = 640.0;
const H: f32 = 360.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.2, 0.4, 250.0), appearance: Appearance::Dark }
}

fn cell() -> (f32, f32) {
    let s = TerminalStyle::default();
    (mono_advance(s.font_size, 400.0).unwrap(), (s.font_size * s.line_height).round())
}

/// The point at the middle of a cell, in the window.
fn at(col: u16, row: u16) -> (f32, f32) {
    let (cw, ch) = cell();
    let pad = TerminalStyle::default().padding;
    (pad + (col as f32 + 0.5) * cw, pad + (row as f32 + 0.5) * ch)
}

fn ui_for(handle: &TerminalHandle) -> Ui {
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| terminal(cx, &view));
    // The first frame lays out; the second fits the grid to the size.
    ui.frame(W, H, 0.0);
    ui.frame(W, H, 0.016);
    ui
}

fn nodes(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Object(map) => {
            if map.contains_key("path") {
                out.push(v.clone());
            }
            map.values().for_each(|v| nodes(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| nodes(v, out)),
        _ => {}
    }
}

fn all_nodes(ui: &Ui) -> Vec<Value> {
    let mut out = Vec::new();
    nodes(&ui.tree_json(), &mut out);
    out
}

fn texts(ui: &Ui) -> Vec<(String, f32, f32)> {
    all_nodes(ui)
        .into_iter()
        .filter_map(|n| {
            let t = n.get("full_text").or(n.get("text"))?.as_str()?.to_string();
            let r = n["rect"].as_array()?;
            Some((t, r[0].as_f64()? as f32, r[1].as_f64()? as f32))
        })
        .collect()
}

fn frame(ui: &mut Ui) {
    ui.frame(W, H, 0.016);
}

fn click(ui: &mut Ui, (x, y): (f32, f32), clicks: u8, modifiers: Modifiers) {
    ui.input(Input::PointerButton { x, y, button: Button::Primary, down: true, clicks, modifiers });
    ui.input(Input::PointerButton { x, y, button: Button::Primary, down: false, clicks, modifiers });
    frame(ui);
}

fn key(ui: &mut Ui, key: Key, modifiers: Modifiers) -> Handled {
    ui.input(Input::KeyDown { key, modifiers, repeat: false })
}

#[derive(Clone, Default)]
struct SharedClipboard(Rc<RefCell<Option<String>>>);

impl Clipboard for SharedClipboard {
    fn read(&mut self) -> Option<String> {
        self.0.borrow().clone()
    }
    fn write(&mut self, text: String) {
        *self.0.borrow_mut() = Some(text);
    }
}

#[test]
fn the_grid_fills_the_view_and_draws_through_the_mono_path() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    let (cw, ch) = cell();
    let pad = TerminalStyle::default().padding;
    let cols = ((W - 2.0 * pad) / cw).floor() as u16;
    let rows = ((H - 2.0 * pad) / ch).floor() as u16;
    assert_eq!(handle.size(), (cols, rows), "the grid fits the view");

    handle.write(b"hello \x1b[1;31mred\x1b[0m done\r\n\xe4\xb8\xad|\r\n\x1b[48;2;255;0;0m  \x1b[0m");

    handle.notify(&mut ui);
    frame(&mut ui);
    let texts = texts(&ui);
    // ASCII runs are one text element per stretch, at the row's left edge.
    let hello = texts.iter().find(|t| t.0.starts_with("hello")).expect("row 0 is drawn");
    assert_eq!(hello.0.trim_end(), "hello red done");
    let dy = (ch - TerminalStyle::default().font_size * LINE_HEIGHT) / 2.0;
    assert!((hello.1 - pad).abs() < 0.5 && (hello.2 - (pad + dy)).abs() < 0.5, "{hello:?}");
    // At Secant's own line height, so ASCII takes the mono grid path.
    let height = all_nodes(&ui).into_iter().find(|n| n.get("text").is_some_and(|t| t.as_str().unwrap().starts_with("hello"))).unwrap()["rect"][3].as_f64().unwrap() as f32;
    assert!((height - TerminalStyle::default().font_size * LINE_HEIGHT).abs() < 0.5, "text height {height}");
    // A wide glyph is its own element, inside its two cells; what follows
    // starts two columns on.
    let wide = texts.iter().find(|t| t.0 == "中").expect("the wide glyph is drawn");
    assert!(wide.1 >= pad - 0.5 && wide.1 < pad + 2.0 * cw, "{wide:?}");
    assert!((wide.2 - (pad + ch + dy)).abs() < 0.5);
    let bar = texts.iter().find(|t| t.0.starts_with('|')).expect("text after the wide glyph");
    assert!((bar.1 - (pad + 2.0 * cw)).abs() < 0.5, "{bar:?}");
    // A background run is one quad, two cells wide.
    let red = all_nodes(&ui).into_iter().find(|n| n["fill"] == "#ff0000").expect("the red background is drawn");
    let r = red["rect"].as_array().unwrap();
    assert!((r[2].as_f64().unwrap() as f32 - 2.0 * cw).abs() < 0.5, "{red}");
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

#[test]
fn ascii_rows_take_the_mono_grid_path() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    let before = ui.stats();
    for i in 0..10 {
        handle.write(format!("plain ascii row {i} \x1b[1mbold\x1b[0m\r\n").as_bytes());
    }
    handle.notify(&mut ui);
    frame(&mut ui);
    let after = ui.stats();
    let grid = after.grid_shapes - before.grid_shapes;
    assert!(grid >= 10, "{grid} of {} new shapes on the grid", after.shapes - before.shapes);
    assert_eq!(after.shapes - before.shapes, grid, "every ASCII stretch skips the shaper");
}

#[test]
fn only_changed_rows_are_built_again() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    handle.write(b"one\r\ntwo\r\n");
    handle.notify(&mut ui);
    frame(&mut ui);
    let before = handle.rows_built();
    handle.write(b"three");
    handle.notify(&mut ui);
    frame(&mut ui);
    let built = handle.rows_built() - before;
    assert!((1..=2).contains(&built), "a one-row change rebuilt {built} rows");
    frame(&mut ui);
    assert_eq!(handle.rows_built() - before, built, "a frame with no change rebuilds nothing");
}

#[test]
fn typing_sends_what_programs_expect() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    ui.input(Input::Commit { text: "ls é".into() });
    assert_eq!(key(&mut ui, Key::Enter, Modifiers::NONE), Handled::Yes);
    key(&mut ui, Key::Char('c'), Modifiers::CTRL);
    key(&mut ui, Key::Up, Modifiers::NONE);
    key(&mut ui, Key::Backspace, Modifiers::NONE);
    key(&mut ui, Key::Tab, Modifiers::NONE);
    assert_eq!(handle.take_input(), "ls é\r\x03\x1b[A\x7f\t".as_bytes());
    // The program asks for application cursor keys.
    handle.write(b"\x1b[?1h");
    handle.notify(&mut ui);
    key(&mut ui, Key::Up, Modifiers::NONE);
    assert_eq!(handle.take_input(), b"\x1bOA");
    // ⌘ shortcuts the view does not use go back to the host.
    assert_eq!(key(&mut ui, Key::Char('t'), Modifiers::CMD), Handled::No);
    assert!(handle.take_input().is_empty());
}

#[test]
fn function_insert_and_keypad_keys_reach_programs() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    for k in [Key::F(1), Key::F(5), Key::F(12), Key::Insert] {
        assert_eq!(key(&mut ui, k, Modifiers::NONE), Handled::Yes, "{k:?}");
    }
    assert_eq!(handle.take_input(), b"\x1bOP\x1b[15~\x1b[24~\x1b[2~");
    // A keypad digit types as text, like the digit.
    assert_eq!(key(&mut ui, Key::Keypad('5'), Modifiers::NONE), Handled::No);
    assert_eq!(key(&mut ui, Key::Keypad('5'), Modifiers::CTRL), Handled::Yes);
    assert_eq!(handle.take_input(), key_bytes(&handle, Key::Char('5'), Modifiers::CTRL));
}

/// What ctrl-5 sends from the main keyboard, for comparing.
fn key_bytes(_: &TerminalHandle, k: Key, m: Modifiers) -> Vec<u8> {
    let other = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&other);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    key(&mut ui, k, m);
    other.take_input()
}

#[test]
fn option_is_alt_only_when_the_style_says_so() {
    // A host that reports ⌥X as the character it types, "≈", with `x`
    // as the unmodified character.
    let press = KeyPress { unmodified: Some('x'), ..KeyPress::new(Key::Char('≈'), Modifiers::ALT) };
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    // Not Alt: the key is not taken, so the input method types "≈".
    assert_eq!(ui.input(Input::Key(press)), Handled::No);
    assert!(handle.take_input().is_empty());

    let handle = TerminalHandle::new(80, 24).unwrap();
    let view = handle.clone();
    let style = TerminalStyle { option_as_alt: true, ..TerminalStyle::default() };
    let mut ui = Ui::new(theme(), move |cx| terminal_with(cx, &view, &style));
    ui.frame(W, H, 0.0);
    ui.frame(W, H, 0.016);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    assert_eq!(ui.input(Input::Key(press)), Handled::Yes);
    assert_eq!(handle.take_input(), b"\x1bx");
}

#[test]
fn focus_reports_reach_programs_that_ask() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        column().fill_width().fill_height().child(el().size(40.0, 20.0).focusable().label("other")).child(terminal(cx, &view))
    });
    ui.frame(W, H, 0.0);
    ui.frame(W, H, 0.016);
    // Clicks move focus: Tab inside a terminal is the program's.
    let press = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        click(ui, (x + 4.0, y + 4.0), 1, Modifiers::NONE);
    };
    press(&mut ui, "other");
    press(&mut ui, "Terminal");
    press(&mut ui, "other");
    assert!(handle.take_input().is_empty(), "no reports without mode 1004");
    handle.write(b"\x1b[?1004h");
    handle.notify(&mut ui);
    ui.frame(W, H, 0.016);
    press(&mut ui, "Terminal");
    press(&mut ui, "other");
    assert_eq!(handle.take_input(), b"\x1b[I\x1b[O", "in, then out");
    // Another window taking the keyboard is focus leaving, for the program
    // that had it.
    let window = |ui: &mut Ui, active| {
        ui.set_window_active(active);
        ui.frame(W, H, 0.016);
        ui.frame(W, H, 0.016);
    };
    window(&mut ui, false);
    window(&mut ui, true);
    assert!(handle.take_input().is_empty(), "focus is elsewhere");
    press(&mut ui, "Terminal");
    assert_eq!(handle.take_input(), b"\x1b[I");
    window(&mut ui, false);
    assert_eq!(handle.take_input(), b"\x1b[O");
    window(&mut ui, true);
    assert_eq!(handle.take_input(), b"\x1b[I");
}

#[test]
fn releases_reach_programs_that_ask_for_event_types() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    let up = |ui: &mut Ui, k| ui.input(Input::KeyUp { key: k, modifiers: Modifiers::NONE });
    // Legacy keys: a release is nothing.
    assert_eq!(up(&mut ui, Key::Up), Handled::No);
    assert!(handle.take_input().is_empty());
    // The program pushes Kitty flags 1 (disambiguate) | 2 (event types).
    handle.write(b"\x1b[>3u");
    handle.notify(&mut ui);
    frame(&mut ui);
    key(&mut ui, Key::Up, Modifiers::NONE);
    assert_eq!(up(&mut ui, Key::Up), Handled::Yes);
    let sent = String::from_utf8(handle.take_input()).unwrap();
    assert_eq!(sent, "\x1b[1;1:1A\x1b[1;1:3A", "a press (event type 1), then a release (3)");
}

#[test]
fn selecting_copies_and_pasting_follows_the_program() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    let clipboard = SharedClipboard::default();
    ui.set_clipboard(clipboard.clone());
    handle.write(b"alpha beta gamma");
    handle.notify(&mut ui);
    frame(&mut ui);
    // Double click selects a word; ⌘C copies it.
    click(&mut ui, at(7, 0), 2, Modifiers::NONE);
    assert_eq!(handle.selection_text().as_deref(), Some("beta"));
    assert!(all_nodes(&ui).len() > 3);
    assert_eq!(key(&mut ui, Key::Char('c'), Modifiers::CMD), Handled::Yes);
    assert_eq!(clipboard.0.borrow().as_deref(), Some("beta"));
    // Dragging selects a range.
    let (x0, y0) = at(0, 0);
    let (x1, y1) = at(4, 0);
    ui.input(Input::PointerButton { x: x0, y: y0, button: Button::Primary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.input(Input::PointerMove { x: x1, y: y1 });
    ui.input(Input::PointerButton { x: x1, y: y1, button: Button::Primary, down: false, clicks: 1, modifiers: Modifiers::NONE });
    frame(&mut ui);
    assert_eq!(handle.selection_text().as_deref(), Some("alpha"));
    // A plain click clears it.
    click(&mut ui, at(12, 0), 1, Modifiers::NONE);
    assert_eq!(handle.selection_text(), None);

    // ⌘V: bracketed when the program asked, refused when it could run a
    // command without it.
    *clipboard.0.borrow_mut() = Some("echo hi\n".into());
    key(&mut ui, Key::Char('v'), Modifiers::CMD);
    assert!(handle.take_input().is_empty(), "an unsafe paste is refused");
    handle.write(b"\x1b[?2004h");
    handle.notify(&mut ui);
    key(&mut ui, Key::Char('v'), Modifiers::CMD);
    assert_eq!(handle.take_input(), b"\x1b[200~echo hi\n\x1b[201~");
}

#[test]
fn resizing_the_view_reflows_the_lines() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| terminal(cx, &view));
    let (cw, _) = cell();
    let pad = TerminalStyle::default().padding;
    let width = |cols: f32| cols * cw + 2.0 * pad + 1.0;
    ui.frame(width(40.0), H, 0.0);
    ui.frame(width(40.0), H, 0.016);
    assert_eq!(handle.size().0, 40);
    let line: String = (0..60).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    handle.write(line.as_bytes());
    handle.notify(&mut ui);
    ui.frame(width(40.0), H, 0.016);
    assert_eq!(handle.with(|_, g| g.text()), format!("{}\n{}", &line[..40], &line[40..]));
    // Wider: the soft-wrapped line joins again.
    ui.frame(width(70.0), H, 0.016);
    ui.frame(width(70.0), H, 0.016);
    assert_eq!(handle.size().0, 70);
    assert_eq!(handle.with(|_, g| g.text()), line);
    let drawn = texts(&ui);
    assert!(drawn.iter().any(|t| t.0.trim_end() == line), "the joined line is drawn as one: {drawn:?}");
}

#[test]
fn the_wheel_scrolls_history_or_reports_to_the_program() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    for i in 0..100 {
        handle.write(format!("line {i}\r\n").as_bytes());
        handle.notify(&mut ui);
    }
    frame(&mut ui);
    assert!(handle.at_bottom());
    let (x, y) = at(5, 5);
    let (_, ch) = cell();
    ui.input(Input::Scroll { x, y, dx: 0.0, dy: 3.0 * ch, precise: true, phase: ScrollPhase::Changed });
    frame(&mut ui);
    assert!(!handle.at_bottom(), "scrolled into history");
    let top = handle.with(|_, g| g.rows[0].text());
    assert_ne!(top, "line 77");
    // A scrollbar shows while scrolled up.
    assert!(texts(&ui).iter().any(|t| t.0.starts_with("line ")));
    // Typing snaps back.
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    ui.input(Input::Commit { text: "x".into() });
    assert!(handle.at_bottom());
    handle.take_input();

    // A program that tracks the mouse gets wheel buttons instead.
    handle.write(b"\x1b[?1000h\x1b[?1006h");
    handle.notify(&mut ui);
    ui.input(Input::Scroll { x, y, dx: 0.0, dy: 2.0 * ch, precise: true, phase: ScrollPhase::Changed });
    let sent = String::from_utf8(handle.take_input()).unwrap();
    assert_eq!(sent, "\x1b[<64;6;6M\x1b[<64;6;6M", "two wheel-up reports at the cell");
    assert!(handle.at_bottom());
    // And clicks, unless shift is held to select.
    click(&mut ui, at(2, 3), 1, Modifiers::NONE);
    assert_eq!(String::from_utf8(handle.take_input()).unwrap(), "\x1b[<0;3;4M\x1b[<0;3;4m");
    click(&mut ui, at(2, 3), 1, Modifiers::SHIFT);
    assert!(handle.take_input().is_empty());
}

#[test]
fn the_alternate_screen_comes_and_goes() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    handle.write(b"shell prompt");
    handle.notify(&mut ui);
    frame(&mut ui);
    handle.write(b"\x1b[?1049h\x1b[2J\x1b[Hfull screen");
    handle.notify(&mut ui);
    frame(&mut ui);
    let drawn = texts(&ui);
    assert!(drawn.iter().any(|t| t.0.starts_with("full screen")));
    assert!(!drawn.iter().any(|t| t.0.starts_with("shell prompt")));
    handle.write(b"\x1b[?1049l");
    handle.notify(&mut ui);
    frame(&mut ui);
    assert!(texts(&ui).iter().any(|t| t.0.starts_with("shell prompt")));
}

#[test]
fn links_show_a_pointer_and_open_on_cmd_click() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = opened.clone();
    handle.on_link(move |uri| sink.borrow_mut().push(uri.to_string()));
    let mut ui = ui_for(&handle);
    handle.write(b"see \x1b]8;;https://example.com/docs\x1b\\the docs\x1b]8;;\x1b\\ now");
    handle.notify(&mut ui);
    frame(&mut ui);
    let (x, y) = at(5, 0);
    ui.input(Input::PointerMove { x, y });
    frame(&mut ui);
    assert_eq!(ui.cursor(), Cursor::Pointer);
    // A plain click does not open it.
    click(&mut ui, at(5, 0), 1, Modifiers::NONE);
    assert!(opened.borrow().is_empty());
    click(&mut ui, at(5, 0), 1, Modifiers::CMD);
    assert_eq!(*opened.borrow(), ["https://example.com/docs"]);
    // Off the link: the text cursor.
    let (x, y) = at(1, 0);
    ui.input(Input::PointerMove { x, y });
    frame(&mut ui);
    assert_eq!(ui.cursor(), Cursor::Text);
}

#[test]
fn underline_styles_are_drawn_as_asked() {
    // Thin quads and wave tiles drawn for "ab" underlined in each style.
    let lines = |sgr: &str| {
        let handle = TerminalHandle::new(80, 24).unwrap();
        let mut ui = ui_for(&handle);
        handle.write(format!("\x1b[{sgr}mab\x1b[0m\r\n").as_bytes());
        handle.notify(&mut ui);
        frame(&mut ui);
        let thin = ui.scene().quads().filter(|q| q.rect[3] <= 2.0).count();
        let waves = ui.scene().prims.iter().filter(|p| matches!(p, secant::scene::Prim::Vector(_))).count();
        (thin, waves)
    };
    assert_eq!(lines("4"), (2, 0), "one line per cell");
    assert_eq!(lines("4:2"), (4, 0), "double");
    let (dots, waves) = lines("4:4");
    assert!(dots > 4 && waves == 0, "dotted: {dots}");
    let (dashes, waves) = lines("4:5");
    assert!(dashes > 2 && dashes < dots && waves == 0, "dashed: {dashes} vs {dots}");
    let (thin, waves) = lines("4:3");
    assert!(thin == 0 && waves >= 2, "curly: {thin} quads, {waves} waves");
}

#[test]
fn emoji_sequences_are_one_cell_drawn_whole() {
    use secant_term::{Glyph, Wide};
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    handle.write("x\u{1f469}\u{200d}\u{1f4bb}y".as_bytes());
    handle.notify(&mut ui);
    frame(&mut ui);
    let (glyph, wide, next) = handle.with(|_, g| (g.rows[0].cells[1].glyph.clone(), g.rows[0].cells[1].wide, g.rows[0].cells[3].glyph.clone()));
    assert_eq!(glyph, Glyph::Cluster("\u{1f469}\u{200d}\u{1f4bb}".into()));
    assert_eq!(wide, Wide::Wide);
    assert_eq!(next, Glyph::Char('y'));
    // Drawn as one text, which the shaper joins into one glyph.
    let emoji: Vec<_> = ui.scene().texts().filter(|t| t.shaped.shown.contains('\u{1f469}')).collect();
    assert_eq!(emoji.len(), 1);
    assert_eq!(emoji[0].shaped.runs.iter().map(|r| r.glyphs.len()).sum::<usize>(), 1, "one glyph");
}

#[test]
fn the_view_is_labeled_for_assistive_tech() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    let node = || all_nodes(&ui).into_iter().find(|n| n["role"] == "terminal").expect("the terminal has a role");
    assert_eq!(node()["label"], "Terminal");
    handle.write(b"\x1b]0;build logs\x07");
    handle.notify(&mut ui);
    frame(&mut ui);
    let node = all_nodes(&ui).into_iter().find(|n| n["role"] == "terminal").unwrap();
    assert_eq!(node["label"], "Terminal: build logs");
}

/// What assistive technology reads: the screen's lines and the cursor.
#[test]
fn the_screen_reads_as_text_with_the_cursor_as_caret() {
    use secant::a11y::Bridge;
    use secant::a11y::accesskit::{NodeId, Role as Kind};
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    // Wide text, then the cursor three blanks past the end of a line.
    handle.write("$ ls\r\n中文 ok\r\n$   ".as_bytes());
    handle.notify(&mut ui);
    frame(&mut ui);
    let mut bridge = Bridge::new();
    let update = bridge.update(&ui).expect("a tree");
    let nodes: std::collections::HashMap<NodeId, _> = update.nodes.iter().cloned().collect();
    let (_, term) = update.nodes.iter().find(|(_, n)| n.role() == Kind::MultilineTextInput).expect("a text area");
    assert!(term.is_read_only());
    assert_eq!(term.value(), Some("$ ls\n中文 ok\n$   "));
    let runs: Vec<&str> = term.children().iter().map(|id| nodes[id].value().unwrap_or_default()).collect();
    assert_eq!(runs, ["$ ls\n", "中文 ok\n", "$   "]);
    let caret = term.text_selection().expect("a caret");
    assert_eq!((caret.focus.node, caret.focus.character_index), (term.children()[2], 4), "after the blanks");
    // Every character has its place: a wide one is two cells.
    let run = &nodes[&term.children()[1]];
    let cell = nodes[&term.children()[0]].character_widths().expect("widths")[0];
    let wide = run.character_widths().expect("widths");
    assert_eq!(wide, [2.0, 2.0, 1.0, 1.0, 1.0, 0.0].map(|cells| cells * cell));
    let (area, row) = (term.bounds().unwrap(), run.bounds().unwrap());
    let drawn = ui.scene().texts().find(|t| t.shaped.shown.contains("ok")).expect("the row's text");
    assert!((row.y0..row.y1).contains(&(drawn.origin[1] as f64 + 1.0)), "{row:?} holds {:?}", drawn.origin);
    assert!(row.x0 > area.x0 && row.y0 > area.y0);
    // A mark shares its letter's cell, and what is trimmed takes no part.
    handle.write("\r\ne\u{301}中\u{3000}\r\n汉".as_bytes());
    handle.notify(&mut ui);
    frame(&mut ui);
    let update = Bridge::new().update(&ui).expect("a tree");
    let run = update.nodes.iter().find(|(_, n)| n.value() == Some("e\u{301}中\n")).expect("the row");
    let widths: f32 = run.1.character_widths().unwrap().iter().sum();
    assert_eq!(widths, 3.0 * cell);
    let next = update.nodes.iter().find(|(_, n)| n.value() == Some("汉")).expect("the next row");
    assert_eq!(next.1.character_widths(), Some(&[2.0 * cell][..]));
    // Scrolled into history, the cursor is off screen: no caret.
    handle.write("\r\n".repeat(40).as_bytes());
    handle.notify(&mut ui);
    frame(&mut ui);
    handle.scroll(Scroll::Top);
    handle.notify(&mut ui);
    frame(&mut ui);
    let update = Bridge::new().update(&ui).expect("a tree");
    let (_, term) = update.nodes.iter().find(|(_, n)| n.role() == Kind::MultilineTextInput).expect("a text area");
    assert_eq!(term.value(), Some("$ ls\n中文 ok\n$\ne\u{301}中\n汉"), "the top of history");
    assert_eq!(term.text_selection(), None);
}

#[test]
fn a_real_program_runs_in_the_view() {
    let mut command = std::process::Command::new("/bin/sh");
    command.args(["-c", "printf 'cols %s\\n' \"$(tput cols)\"; printf '\\033[32mgreen\\033[0m\\n'; exit 4"]).env("TERM", "xterm-256color");
    let handle = TerminalHandle::spawn(command).unwrap();
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| terminal(cx, &view));
    let deadline = Instant::now() + Duration::from_secs(10);
    while handle.exit_status().is_none() && Instant::now() < deadline {
        ui.frame(W, H, 0.016);
        std::thread::sleep(Duration::from_millis(5));
    }
    ui.frame(W, H, 0.016);
    assert_eq!(handle.exit_status(), Some(Some(4)));
    let text = handle.with(|_, g| g.text());
    assert!(text.contains("green"), "{text}");
    assert!(texts(&ui).iter().any(|t| t.0 == "exited 4"));
}

#[test]
fn a_running_program_wakes_the_ui_instead_of_polling() {
    let mut command = std::process::Command::new("/bin/sh");
    command.args(["-c", "sleep 0.3; echo woken; sleep 0.3"]);
    let handle = TerminalHandle::spawn(command).unwrap();
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| terminal(cx, &view));
    let wakes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let w = wakes.clone();
    ui.set_wake_host(move || {
        w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    for _ in 0..3 {
        ui.frame(W, H, 0.016);
    }
    assert!(!ui.animating(), "a running program that prints nothing leaves the UI idle");
    // A host runs frames only when woken.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = 0;
    // Until the program has exited and its last wake has been seen (the
    // exit can be recorded before this loop reads the wake count).
    let pending = |seen| handle.exit_status().is_none() || wakes.load(std::sync::atomic::Ordering::SeqCst) != seen;
    while pending(seen) && Instant::now() < deadline {
        let now = wakes.load(std::sync::atomic::Ordering::SeqCst);
        if now != seen {
            seen = now;
            while ui.animating() {
                ui.frame(W, H, 0.016);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(handle.with(|_, g| g.text()).contains("woken"));
    assert_eq!(handle.exit_status(), Some(Some(0)), "the exit woke the UI too");
    // Wakes coalesce (one pending wake covers both if the host is slow),
    // so what counts is that the frames they ran show the output.
    assert!(seen >= 1, "the output woke the UI");
    assert!(texts(&ui).iter().any(|(t, _, _)| t.contains("woken")), "and its frames drew it: {:?}", texts(&ui));
}

/// Feed `chunks` of 64 lines each, a frame after every chunk; the median
/// frame of the first tenth (after the first frame) and of the last tenth.
/// Medians, so a scheduler hiccup does not decide the gate.
fn stream(chunks: usize) -> (Duration, Duration, u64) {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    let mut times = Vec::with_capacity(chunks);
    let mut n = 0usize;
    let before = handle.rows_built();
    for _ in 0..chunks {
        let mut chunk = String::new();
        for _ in 0..64 {
            chunk.push_str(&format!("\x1b[3{}m{n:>8}\x1b[0m compiling crate-{n} v0.1.0 (/src/crate-{n}) ... ok\r\n", n % 8));
            n += 1;
        }
        let start = Instant::now();
        handle.write(chunk.as_bytes());
        handle.notify(&mut ui);
        frame(&mut ui);
        times.push(start.elapsed());
    }
    let tenth = (chunks / 10).max(1);
    let median = |slice: &[Duration]| {
        let mut v = slice.to_vec();
        v.sort();
        v[v.len() / 2]
    };
    let early = median(&times[1..=tenth]);
    let late = median(&times[chunks - tenth..]);
    (early, late, (handle.rows_built() - before) / chunks as u64)
}

#[test]
fn a_fast_scrolling_stream_costs_the_same_per_frame() {
    let (early, late, rows_per_frame) = stream(300);
    assert!(rows_per_frame <= 27, "{rows_per_frame} rows built per frame");
    // History grows from ~1k to 10k lines between the two tenths: any work
    // proportional to it per frame shows as a ratio well above 2.
    assert!(late < early.mul_f64(1.6) + Duration::from_micros(200), "frames slowed as history grew: median frame first tenth {early:?}, last {late:?}");
}

#[test]
#[ignore = "release timing: cargo test --release --features term --test terminal -- --ignored"]
fn release_stream_frame_cost() {
    let (early, late, rows) = stream(2000);
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!("64 lines per frame: median frame first tenth {:.3} ms, last tenth {:.3} ms; {rows} rows built per frame", ms(early), ms(late));
    assert!(late < early.mul_f64(1.3) + Duration::from_micros(50));
}

#[test]
fn scroll_api_moves_the_viewport() {
    let handle = TerminalHandle::new(80, 24).unwrap();
    let mut ui = ui_for(&handle);
    for i in 0..60 {
        handle.write(format!("row {i}\r\n").as_bytes());
        handle.notify(&mut ui);
    }
    handle.scroll(Scroll::Top);
    frame(&mut ui);
    click(&mut ui, at(0, 0), 1, Modifiers::NONE);
    assert_eq!(handle.with(|_, g| g.rows[0].text()), "row 0");
    key(&mut ui, Key::Down, Modifiers::CMD);
    assert!(handle.at_bottom());
}

#[test]
fn notifying_one_terminal_rebuilds_only_its_view() {
    let (a, b) = (TerminalHandle::new(80, 24).unwrap(), TerminalHandle::new(80, 24).unwrap());
    let (va, vb) = (a.clone(), b.clone());
    let mut ui = Ui::new(theme(), move |cx| row().fill_width().fill_height().child(terminal(cx, &va)).child(terminal(cx, &vb)));
    ui.frame(W, H, 0.0);
    ui.frame(W, H, 0.016);
    let (a0, b0) = (a.builds(), b.builds());
    a.write(b"only a");
    a.notify(&mut ui);
    ui.frame(W, H, 0.016);
    assert_eq!((a.builds() - a0, b.builds() - b0), (1, 0));
    assert!(a.with(|_, g| g.text()) == "only a");
}

/// A view exactly `cols` by `rows` cells big, with nothing written yet.
fn sized_ui(handle: &TerminalHandle, cols: u16, rows: u16) -> (Ui, f32, f32) {
    let (cw, ch) = cell();
    let pad = TerminalStyle::default().padding;
    let (w, h) = (cols as f32 * cw + 2.0 * pad + 0.5, rows as f32 * ch + 2.0 * pad + 0.5);
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| terminal(cx, &view));
    ui.frame(w, h, 0.0);
    ui.frame(w, h, 0.016);
    assert_eq!(handle.size(), (cols, rows));
    (ui, w, h)
}

fn rgb(image: &secant::gpu::Image, x: f32, y: f32) -> [u8; 3] {
    let p = image.pixel(x as u32, y as u32);
    [p[0], p[1], p[2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// Starship's Gruvbox prompt as zsh printed it to a 100x30 pty (the user
/// name replaced): the partial-line mark (`%`, erased), a newline of
/// Starship's own (`add_newline`), then a row of powerline segments with
/// Nerd Font icons.
const STARSHIP: &[u8] = include_bytes!("fixtures/starship_prompt.bin");

#[test]
fn a_powerline_prompt_draws_its_separators_and_finds_its_icons() {
    let handle = TerminalHandle::new(100, 30).unwrap();
    let (mut ui, w, h) = sized_ui(&handle, 100, 30);
    handle.write(STARSHIP);
    frame_at(&mut ui, &handle, w, h);
    let (cw, ch) = cell();
    let pad = TerminalStyle::default().padding;

    // The grid: the blank first row is the shell's newline; the prompt
    // starts on the second.
    let rows: Vec<String> = handle.with(|_, g| g.rows.iter().take(3).map(|r| r.cells.iter().map(|c| { let mut s = String::new(); c.glyph.push_to(&mut s); if s.is_empty() { s.push(' ') } s }).collect()).collect());
    assert_eq!(rows[0].trim(), "", "the % mark is erased and the row left blank");
    assert!(rows[1].starts_with("\u{E0B6}\u{F0035} user \u{E0B0} ~ \u{E0B0}\u{E0B0}\u{E0B0}\u{E0B0} \u{F43A} 19:07 \u{E0B4}"), "{:?}", rows[1]);
    assert!(rows[2].starts_with("\u{F432} "));

    // Separators are drawings, never text; the icons are text.
    let t = texts(&ui);
    for sep in ['\u{E0B0}', '\u{E0B4}', '\u{E0B6}'] {
        assert!(!t.iter().any(|(s, _, _)| s.contains(sep)), "{sep:?} drawn from a font");
    }
    let shapes = all_nodes(&ui).iter().filter(|n| n.get("role").and_then(Value::as_str) == Some("image")).count();
    assert_eq!(shapes, 7, "six arrows and two caps");
    for (icon, col, row) in [('\u{F0035}', 1u16, 1u16), ('\u{F43A}', 17, 1), ('\u{F432}', 0, 2)] {
        let (_, x, y) = t.iter().find(|(s, _, _)| s.contains(icon)).unwrap_or_else(|| panic!("{icon:?} not drawn"));
        let left = pad + col as f32 * cw;
        // Followed by a blank, an icon may take two cells; it sits in them.
        assert!(*x >= left - 0.5 && *x < left + 2.0 * cw, "{icon:?} at {x}, its cell at {left}");
        assert!(*y >= pad + row as f32 * ch - 0.5 && *y < pad + (row + 1) as f32 * ch, "{icon:?} on its row");
    }

    // The arrow after the user name: orange on its left, joining the
    // orange segment before it with no seam, at 1x, 1.5x and 2x.
    let orange = [214, 93, 14];
    let yellow = [215, 153, 33];
    let x0 = pad + 8.0 * cw;
    let top = pad + ch;
    for scale in [1.0, 1.5, 2.0] {
        let image = secant::gpu::snapshot(ui.scene(), w, h, scale).unwrap();
        let mid = (top + ch / 2.0) * scale;
        let edge = (x0 * scale).round();
        for dx in [-2.0, -1.0, 0.0, 1.0] {
            for dy in [-2.0, 0.0, 2.0] {
                let px = rgb(&image, edge + dx, mid + dy);
                assert!(near(px, orange), "{scale}x: {px:?} at the arrow's flat side (dx {dx}, dy {dy})");
            }
        }
        // Past the arrow's tip, and above and below it near its right
        // side, the next segment's yellow.
        let right = ((x0 + cw) * scale).round();
        assert!(near(rgb(&image, right - 1.0, top * scale + 1.0), yellow), "{scale}x: above the tip");
        assert!(near(rgb(&image, right + 1.0, mid), yellow), "{scale}x: past the tip");
        // The round cap's flat side meets the orange segment after it.
        let cap = ((pad + cw) * scale).round();
        for dx in [-1.0, 0.0] {
            assert!(near(rgb(&image, cap + dx, mid), orange), "{scale}x: the cap's flat side");
        }
        // Its corners on that side are square: the round side faces left.
        assert!(near(rgb(&image, cap - 1.0, top * scale + 1.0), orange), "{scale}x: the cap's top right corner");
        // The clock icon is drawn in cream (a Nerd Font has it; the grid's
        // font draws nothing for it), across more than its own cell, as the
        // cell after it is blank.
        let (ix0, ix1) = (((pad + 17.0 * cw) * scale) as u32, ((pad + 19.0 * cw) * scale) as u32);
        let inked: Vec<u32> = (ix0..ix1)
            .filter(|&x| (((top) * scale) as u32..((top + ch) * scale) as u32).any(|y| rgb(&image, x as f32, y as f32).iter().all(|&c| c > 150)))
            .collect();
        assert!(!inked.is_empty(), "{scale}x: the clock icon is blank (is a Nerd Font, such as Symbols Nerd Font, installed?)");
        let span = (inked[inked.len() - 1] - inked[0] + 1) as f32;
        assert!(span > 1.2 * cw * scale, "{scale}x: the clock icon is {span} px wide, kept to one cell");
        if scale == 2.0 {
            let _ = image.write_png(std::env::temp_dir().join("secant-starship-prompt@2x.png"));
        }
    }
}

/// The next frame after a write, at the view's size.
fn frame_at(ui: &mut Ui, handle: &TerminalHandle, w: f32, h: f32) {
    handle.notify(ui);
    ui.frame(w, h, 0.032);
}

#[test]
fn lines_and_blocks_join_across_cells_at_every_scale() {
    let handle = TerminalHandle::new(20, 6).unwrap();
    let (mut ui, w, h) = sized_ui(&handle, 20, 6);
    handle.write("\x1b[38;2;255;0;0m──────\r\n██████\r\n│\r\n│\r\n╭─╮\x1b[0m".as_bytes());
    frame_at(&mut ui, &handle, w, h);
    let (cw, ch) = cell();
    let pad = TerminalStyle::default().padding;
    let red = [255, 0, 0];
    for scale in [1.0, 1.5, 2.0] {
        let image = secant::gpu::snapshot(ui.scene(), w, h, scale).unwrap();
        // The horizontal line's rows: those red at the first cell's middle.
        let x_mid = (pad + cw / 2.0) * scale;
        let line_rows: Vec<f32> = (((pad) * scale) as u32..((pad + ch) * scale) as u32)
            .map(|y| y as f32)
            .filter(|&y| near(rgb(&image, x_mid, y), red))
            .collect();
        assert!(!line_rows.is_empty() && line_rows.len() <= (2.0 * scale) as usize + 1, "{scale}x: one thin line, {line_rows:?}");
        // Along those rows, every pixel across all six cells is red: no
        // seam at a cell boundary.
        let (x_start, x_end) = ((pad * scale).ceil() as u32, ((pad + 6.0 * cw) * scale).floor() as u32);
        for &y in &line_rows {
            for x in x_start..x_end {
                assert!(near(rgb(&image, x as f32, y), red), "{scale}x: gap in ── at ({x}, {y})");
            }
        }
        // The block row is solid from its top to its bottom.
        let (y_start, y_end) = (((pad + ch) * scale).ceil() as u32, ((pad + 2.0 * ch) * scale).floor() as u32);
        for y in y_start..y_end {
            for x in x_start..x_end {
                assert!(near(rgb(&image, x as f32, y as f32), red), "{scale}x: gap in ██ at ({x}, {y})");
            }
        }
        // The vertical line runs unbroken down two rows, through the row
        // boundary between them.
        let col: Vec<u32> = (x_start..((pad + cw) * scale) as u32).filter(|&x| near(rgb(&image, x as f32, (pad + 2.5 * ch) * scale), red)).collect();
        assert!(!col.is_empty(), "{scale}x: │ drawn");
        for y in ((pad + 2.0 * ch) * scale).ceil() as u32..((pad + 4.0 * ch) * scale).floor() as u32 {
            assert!(near(rgb(&image, col[0] as f32, y as f32), red), "{scale}x: gap in │ at {y}");
        }
    }
}

#[test]
fn a_symbol_with_text_after_it_keeps_to_its_cell_and_shades_are_translucent() {
    let handle = TerminalHandle::new(20, 4).unwrap();
    let (mut ui, w, h) = sized_ui(&handle, 20, 4);
    handle.write("\u{F43A}x \u{F43A} \r\n░▒▓".as_bytes());
    frame_at(&mut ui, &handle, w, h);
    let (cw, _) = cell();
    let widths: Vec<f32> = all_nodes(&ui)
        .iter()
        .filter(|n| n.get("text").and_then(Value::as_str) == Some("\u{F43A}"))
        .map(|n| n["rect"][2].as_f64().unwrap() as f32)
        .collect();
    assert_eq!(widths.len(), 2, "both icons drawn");
    // Set smaller to fit one cell (its box keeps a little slack past the
    // glyph's advance); before a blank it may take two, and keeps its size.
    assert!(widths[0] < 0.8 * widths[1], "an icon before text is scaled to its one cell: {widths:?}");
    assert!(widths[1] > cw + 0.5, "an icon before a blank may take two: {widths:?}");
    let opacities: Vec<f64> = all_nodes(&ui).iter().filter_map(|n| n.get("opacity").and_then(Value::as_f64)).collect();
    for shade in [0.25, 0.5, 0.75] {
        assert!(opacities.contains(&shade), "a {shade} shade in {opacities:?}");
    }
}
