//! The views through a headless `Ui`: keys reach the editor through focus,
//! pointer input lands where the text is drawn, and only visible rows
//! become elements.

#![allow(clippy::single_range_in_vec_init)]

use secant::prelude::*;
use secant::Clipboard;
use secant_editor::{ClickModifiers, Editor, EditorHandle, EditorStyle, Language, Viewport, code_block, editor_with};

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.22, 0.5, 265.0), appearance: Appearance::Dark }
}

/// Elements in the tree (every entry with a path).
fn count_nodes(v: &secant::serde_json::Value) -> usize {
    use secant::serde_json::Value;
    match v {
        Value::Object(map) => usize::from(map.contains_key("path")) + map.values().map(count_nodes).sum::<usize>(),
        Value::Array(items) => items.iter().map(count_nodes).sum(),
        _ => 0,
    }
}

/// The rect of the element labeled `label` (paths carry a per-editor key).
fn labeled_rect(ui: &Ui, label: &str) -> Option<[f32; 4]> {
    use secant::serde_json::Value;
    fn find(v: &Value, label: &str) -> Option<[f32; 4]> {
        match v {
            Value::Object(map) => {
                if map.get("label").and_then(Value::as_str) == Some(label) {
                    let r = map.get("rect")?.as_array()?;
                    return Some([0, 1, 2, 3].map(|i| r[i].as_f64().unwrap_or(0.0) as f32));
                }
                map.values().find_map(|v| find(v, label))
            }
            Value::Array(items) => items.iter().find_map(|v| find(v, label)),
            _ => None,
        }
    }
    find(&ui.tree_json(), label)
}

fn ui_for(handle: &EditorHandle) -> Ui {
    let view = handle.clone();
    let mut ui = Ui::new(theme(), move |cx| column().child(editor_with(cx, &view, &EditorStyle::default())));
    ui.frame(900.0, 700.0, 0.0);
    ui
}

#[test]
fn keys_reach_the_editor_through_focus() {
    let handle = EditorHandle::new(Editor::new("fn main() {}\n").with_language(Language::Rust));
    handle.update(|e| e.set_viewport(Viewport { rows: 20, cols: 60 }));
    let mut ui = ui_for(&handle);
    let (x, y) = ui.find_label("Editor").expect("the editor is labeled");
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(900.0, 700.0, 0.016);
    handle.update(|e| e.set_selections([0..0]));
    for c in "// hi\n".chars() {
        let key = if c == '\n' { Key::Enter } else { Key::Char(c) };
        ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false });
    }
    ui.frame(900.0, 700.0, 0.032);
    assert_eq!(handle.with(|e| e.text()), "// hi\nfn main() {}\n");
    // Unbound keys go back to the host.
    let handled = ui.input(Input::KeyDown { key: Key::Char('q'), modifiers: Modifiers::CMD, repeat: false });
    assert_eq!(handled, Handled::No);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

#[test]
fn pointer_lands_on_the_drawn_text() {
    let text = "alpha beta\ngamma delta\n";
    let handle = EditorHandle::new(Editor::new(text));
    handle.update(|e| e.set_viewport(Viewport { rows: 10, cols: 40 }));
    let _ui = ui_for(&handle);
    // Row 1, far right: the end of "gamma delta".
    handle.pointer_down(2000.0, 8.0 + 20.0 * 1.5, 1, ClickModifiers::default());
    assert_eq!(handle.with(|e| e.newest().head), text.len() - 1);
    // Far left of row 0: the line start.
    handle.pointer_down(0.0, 8.0 + 10.0, 1, ClickModifiers::default());
    assert_eq!(handle.with(|e| e.newest().head), 0);
    // Drag to the end of row 0 selects it.
    handle.pointer_drag(2000.0, 8.0 + 10.0);
    handle.pointer_up();
    assert_eq!(handle.with(|e| e.newest().range()), 0..10);
    // Double click selects a word.
    handle.pointer_down(2000.0, 8.0 + 30.0, 2, ClickModifiers::default());
    assert_eq!(handle.with(|e| e.newest().range()), 17..22);
}

#[test]
fn only_visible_rows_are_built() {
    let nodes = |lines: usize| {
        let text: String = (0..lines).map(|i| format!("let x{i} = {i} + 1; // note\n")).collect();
        let handle = EditorHandle::new(Editor::new(&text).with_language(Language::Rust));
        handle.update(|e| {
            e.set_viewport(Viewport { rows: 30, cols: 80 });
            e.set_scroll_top((lines / 2) as f32);
        });
        let ui = ui_for(&handle);
        count_nodes(&ui.tree_json())
    };
    let small = nodes(200);
    let big = nodes(50_000);
    assert!(small > 60, "the visible rows are built: {small}");
    assert!(big <= small + 40, "elements grow with the document: {small} vs {big}");
}

#[test]
fn code_block_grows_by_appending() {
    let text = std::rc::Rc::new(std::cell::RefCell::new(String::from("fn a() {")));
    let shown = text.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let t = shown.borrow().clone();
        column().child(code_block(cx, &t, Language::Rust))
    });
    ui.frame(600.0, 400.0, 0.0);
    let before = count_nodes(&ui.tree_json());
    text.borrow_mut().push_str("\n    1\n}");
    ui.update::<secant_editor::EditorRevision>(|r| r.0 += 1);
    ui.frame(600.0, 400.0, 0.016);
    let after = count_nodes(&ui.tree_json());
    assert!(after >= before + 2, "the appended lines are drawn: {before} -> {after}");
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

/// The editor wires core's pointer, text, scroll and size input itself:
/// no forwarding from the host.
#[test]
fn input_reaches_the_editor_through_its_element() {
    let text: String = (0..200).map(|i| format!("alpha beta {i}\n")).collect();
    let handle = EditorHandle::new(Editor::new(&text));
    let view = handle.clone();
    let style = EditorStyle { fill: true, gutter: false, ..EditorStyle::default() };
    let mut ui = Ui::new(theme(), move |cx| column().size(400.0, 216.0).child(editor_with(cx, &view, &style)));
    ui.frame(900.0, 700.0, 0.0);
    // Fill: the viewport fits the 400 x 216 it was given, in the first frame.
    assert_eq!(handle.with(|e| e.viewport().rows), 10);
    let rect = labeled_rect(&ui, "Editor").expect("the editor element, by its label");
    assert_eq!([rect[2], rect[3]], [400.0, 216.0]);
    // A double click (as the host counts it) on row 1 selects a word there.
    let at = |x: f32, y: f32, down: bool, clicks: u8| Input::PointerButton {
        x,
        y,
        button: Button::Primary,
        down,
        clicks,
        modifiers: Modifiers::NONE,
    };
    let word_x = 8.0 + 8.5 * secant::text::mono_advance(13.0, 400.0).unwrap();
    ui.input(at(word_x, 8.0 + 30.0, true, 2));
    ui.input(at(word_x, 8.0 + 30.0, false, 2));
    ui.frame(900.0, 700.0, 0.016);
    let line1 = text.find('\n').unwrap() + 1;
    assert_eq!(handle.with(|e| e.newest().range()), line1 + 6..line1 + 10, "\"beta\" on line 1");
    // A drag from row 0's start to row 2 selects across, released outside.
    ui.input(at(8.0, 8.0 + 10.0, true, 1));
    ui.input(Input::PointerMove { x: 8.0, y: 8.0 + 50.0 });
    ui.input(at(1000.0, 1000.0, false, 1));
    ui.frame(900.0, 700.0, 0.032);
    assert_eq!(handle.with(|e| e.newest().range()), 0..2 * line1);
    // Typed text and an input method's commit insert; it has focus.
    handle.update(|e| e.set_selections([0..0]));
    assert!(ui.text_input_rect().is_some(), "the host routes text to it");
    ui.input(Input::Compose { text: "´".into(), selection: None });
    ui.input(Input::Commit { text: "é".into() });
    ui.frame(900.0, 700.0, 0.048);
    assert!(handle.with(|e| e.text()).starts_with("éalpha"));
    // The wheel scrolls it, not a container around it.
    ui.input(Input::Scroll { x: 100.0, y: 100.0, dx: 0.0, dy: -60.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(900.0, 700.0, 0.064);
    assert_eq!(handle.with(|e| e.scroll_top()), 3.0);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

/// Notifying one editor rebuilds its views only: another editor's view is
/// reused as it was.
#[test]
fn notify_rebuilds_only_that_editors_views() {
    let left = EditorHandle::new(Editor::new("left\n"));
    let right = EditorHandle::new(Editor::new("right\n"));
    for handle in [&left, &right] {
        handle.update(|e| e.set_viewport(Viewport { rows: 10, cols: 40 }));
    }
    let (l, r) = (left.clone(), right.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let a = cx.scope("left", |cx| editor_with(cx, &l, &EditorStyle::default()));
        let b = cx.scope("right", |cx| editor_with(cx, &r, &EditorStyle::default()));
        row().child(a).child(b)
    });
    ui.frame(900.0, 700.0, 0.0);
    ui.frame(900.0, 700.0, 0.016);
    let before = ui.stats();
    left.update(|e| e.set_text("changed\n"));
    ui.frame(900.0, 700.0, 0.016);
    assert_eq!(ui.stats().builds, before.builds, "no notify, no build");
    left.notify(&mut ui);
    ui.frame(900.0, 700.0, 0.016);
    let after = ui.stats();
    assert_eq!(after.memo_runs - before.memo_runs, 1, "the left editor ran");
    assert_eq!(after.memo_reuses - before.memo_reuses, 1, "the right one was reused");
    let tree = ui.tree_json().to_string();
    assert!(tree.contains("changed") && tree.contains("right"), "{tree}");
}

#[test]
fn notifying_one_editor_rebuilds_only_its_view() {
    let (a, b) = (EditorHandle::new(Editor::new("a\n")), EditorHandle::new(Editor::new("b\n")));
    for h in [&a, &b] {
        h.update(|e| e.set_viewport(Viewport { rows: 10, cols: 40 }));
    }
    let (va, vb) = (a.clone(), b.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        column().child(editor_with(cx, &va, &EditorStyle::default())).child(editor_with(cx, &vb, &EditorStyle::default()))
    });
    ui.frame(900.0, 700.0, 0.0);
    ui.frame(900.0, 700.0, 0.016);
    let before = ui.stats().memo_runs;
    a.update(|e| e.insert("x"));
    a.notify(&mut ui);
    ui.frame(900.0, 700.0, 0.032);
    assert_eq!(ui.stats().memo_runs - before, 1, "only the notified editor's view runs");
    assert_eq!(b.with(|e| e.text()), "b\n");
}

/// A host sees keys and typed text before the editor's own bindings, and
/// takes the ones it handles.
#[test]
fn hooks_see_keys_and_text_first() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let handle = EditorHandle::new(Editor::new("ab"));
    handle.update(|e| e.set_viewport(Viewport { rows: 5, cols: 40 }));
    let mut ui = ui_for(&handle);
    let (x, y) = ui.find_label("Editor").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(900.0, 700.0, 0.016);
    handle.update(|e| e.set_selections([2..2]));
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let keys = seen.clone();
    handle.set_key_hook(Some(move |_: &mut Act, press: KeyPress| {
        keys.borrow_mut().push(format!("{:?}", press.key));
        if press.key == Key::Enter { Handled::Yes } else { Handled::No }
    }));
    let texts = seen.clone();
    handle.set_text_hook(Some(move |_: &mut Act, text: &str| {
        texts.borrow_mut().push(text.to_string());
        if text == "!" { Handled::Yes } else { Handled::No }
    }));
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.input(Input::KeyDown { key: Key::Backspace, modifiers: Modifiers::NONE, repeat: false });
    ui.input(Input::Commit { text: "!".into() });
    ui.input(Input::Commit { text: "c".into() });
    ui.frame(900.0, 700.0, 0.032);
    assert_eq!(handle.with(|e| e.text()), "ac", "Enter and '!' taken by the host; Backspace and 'c' reached the editor");
    assert_eq!(*seen.borrow(), ["Enter", "Backspace", "!", "c"]);
    // Without hooks, everything is the editor's again.
    handle.set_key_hook(None::<fn(&mut Act, KeyPress) -> Handled>);
    handle.set_text_hook(None::<fn(&mut Act, &str) -> Handled>);
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(900.0, 700.0, 0.048);
    assert_eq!(handle.with(|e| e.text()), "ac\n");
}

/// An input method's text is drawn at the caret, over what was selected,
/// with the caret inside it, and is not in the buffer until it is taken.
#[test]
fn a_composition_is_drawn_where_it_will_go() {
    let handle = EditorHandle::new(Editor::new("let a = old;\nnext"));
    handle.update(|e| e.set_viewport(Viewport { rows: 5, cols: 40 }));
    let mut ui = ui_for(&handle);
    let (x, y) = ui.find_label("Editor").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(900.0, 700.0, 0.016);
    handle.update(|e| e.set_selections([8..11]));
    handle.notify(&mut ui);
    ui.frame(900.0, 700.0, 0.016);
    let texts = |ui: &Ui| ui.scene().texts().map(|t| (t.shaped.shown.to_string(), t.origin[0])).collect::<Vec<_>>();
    let caret = |ui: &Ui| ui.text_input_rect().expect("it takes text")[0];
    let cell = secant::text::mono_advance(13.0, 400.0).unwrap();
    // How wide the fallback font sets a full-width character.
    let wide = 13.0;
    let start = texts(&ui).iter().find(|t| t.0.starts_with("let")).expect("the line").1;
    assert_eq!(ui.input(Input::Compose { text: "かな".into(), selection: Some((3, 3)) }), Handled::Yes);
    ui.frame(900.0, 700.0, 0.016);
    assert_eq!(handle.with(|e| e.text()), "let a = ;\nnext", "the selection is replaced, the composition is not text yet");
    let drawn = texts(&ui).into_iter().find(|t| t.0 == "かな").expect("the composition is drawn");
    assert!((drawn.1 - (start + 8.0 * cell)).abs() < 1.0, "{} is at column 8", drawn.1);
    assert!((caret(&ui) - (start + 8.0 * cell + wide)).abs() < 1.0, "the caret is after か");
    if let Some(out) = std::env::var_os("SECANT_PICTURES") {
        let picture = secant::gpu::snapshot(ui.scene(), 360.0, 80.0, 2.0).unwrap();
        picture.write_png(std::path::Path::new(&out).join("composition.png")).unwrap();
    }
    // It changes and is taken: one insertion, one undo.
    ui.input(Input::Compose { text: "仮名".into(), selection: None });
    ui.frame(900.0, 700.0, 0.016);
    assert!(texts(&ui).iter().all(|t| t.0 != "かな"));
    assert!((caret(&ui) - (start + 8.0 * cell + 2.0 * wide)).abs() < 1.0, "at its end");
    ui.input(Input::Commit { text: "仮名".into() });
    ui.frame(900.0, 700.0, 0.016);
    assert_eq!(handle.with(|e| (e.text(), e.composing().is_some())), ("let a = 仮名;\nnext".to_string(), false));
    handle.update(|e| e.run(secant_editor::Command::Undo));
    assert_eq!(handle.with(|e| e.text()), "let a = old;\nnext", "one undo");
    handle.update(|e| e.run(secant_editor::Command::Redo));
    handle.update(|e| e.set_selections([14..14]));
    // Cancelled, nothing stays.
    ui.input(Input::Compose { text: "x".into(), selection: None });
    ui.input(Input::Compose { text: String::new(), selection: None });
    ui.frame(900.0, 700.0, 0.016);
    assert_eq!(handle.with(|e| e.display().inlays().len()), 0);
    // A press elsewhere takes it first, then moves the caret.
    ui.input(Input::Compose { text: "ん".into(), selection: None });
    ui.frame(900.0, 700.0, 0.016);
    ui.input(Input::PointerDown { x: start + 0.2 * cell, y: caret_y(&ui) });
    ui.input(Input::PointerUp { x: start + 0.2 * cell, y: caret_y(&ui) });
    ui.frame(900.0, 700.0, 0.016);
    assert_eq!(handle.with(|e| (e.text(), e.newest().head)), ("let a = 仮名ん;\nnext".to_string(), 0));
    // A read-only editor composes nothing.
    handle.update(|e| e.set_read_only(true));
    ui.input(Input::Compose { text: "x".into(), selection: None });
    assert!(handle.with(|e| e.composing().is_none()));
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

fn caret_y(ui: &Ui) -> f32 {
    let [_, y, _, h] = ui.text_input_rect().unwrap();
    y + h / 2.0
}

/// What assistive technology reads: the rows that show, where their
/// characters stand, and the selection.
#[test]
fn the_editor_reads_as_text_with_its_selection() {
    use secant::a11y::Bridge;
    use secant::a11y::accesskit::{NodeId, Role as Kind};
    let handle = EditorHandle::new(Editor::new(&format!("fn a() {{\n\tb中c\n}}\nfour\n{}", "more\n".repeat(20))));
    handle.update(|e| {
        e.set_viewport(Viewport { rows: 4, cols: 40 });
        e.set_selections([3..14]);
    });
    let mut ui = ui_for(&handle);
    let read = |ui: &Ui| {
        let update = Bridge::new().update(ui).expect("a tree");
        let (id, area) = update.nodes.iter().find(|(_, n)| n.role() == Kind::MultilineTextInput).expect("a text area").clone();
        let nodes: std::collections::HashMap<NodeId, _> = update.nodes.into_iter().collect();
        assert!(area.children().iter().all(|id| nodes[id].role() == Kind::TextRun), "the drawing inside {id:?} is not read again");
        (area, nodes)
    };
    let (area, nodes) = read(&ui);
    assert_eq!(area.label(), Some("Editor"));
    let value = area.value().unwrap().to_string();
    assert!(value.starts_with("fn a() {\n    b中c\n}\nfour"), "{value:?}");
    let selection = area.text_selection().expect("a selection");
    let run = |at: usize| area.children()[at];
    assert_eq!((selection.anchor.node, selection.anchor.character_index), (run(0), 3));
    // Byte 14 is after b and 中: four columns of tab, then two characters.
    assert_eq!((selection.focus.node, selection.focus.character_index), (run(1), 6));
    let cell = secant::text::mono_advance(13.0, 400.0).unwrap();
    let widths = nodes[&run(1)].character_widths().unwrap();
    assert!(widths.iter().zip([cell, cell, cell, cell, cell, 13.0, cell, 0.0]).all(|(w, wide)| (w - wide).abs() < 0.01), "{widths:?}");
    // The second row's `b` is drawn where the run says it is.
    let place = nodes[&run(1)].bounds().unwrap().x0 as f32 + nodes[&run(1)].character_positions().unwrap()[4];
    let drawn = ui.scene().texts().find(|t| t.shaped.shown.starts_with('b')).expect("the row's text").origin[0];
    assert!((place - drawn).abs() < 1.0, "{place} and {drawn}");
    // Scrolled, the ends that are out of sight are the ends of what shows.
    handle.update(|e| e.set_scroll_top(12.0));
    handle.notify(&mut ui);
    ui.frame(900.0, 700.0, 0.016);
    let (area, _) = read(&ui);
    assert!(area.value().unwrap().starts_with("more"), "{:?}", area.value());
    let selection = area.text_selection().expect("a selection");
    assert_eq!((selection.anchor.character_index, selection.focus.character_index), (0, 0));
    assert_eq!(selection.focus.node, area.children()[0]);
}

/// Copy and paste go through the clipboard the host gave the `Ui`, like a
/// field's, unless the editor has one of its own.
#[test]
fn copy_and_paste_use_the_uis_clipboard() {
    use std::cell::RefCell;
    use std::rc::Rc;
    #[derive(Clone, Default)]
    struct Shared(Rc<RefCell<Option<String>>>);
    impl Clipboard for Shared {
        fn read(&mut self) -> Option<String> {
            self.0.borrow().clone()
        }
        fn write(&mut self, text: String) {
            *self.0.borrow_mut() = Some(text);
        }
    }
    let handle = EditorHandle::new(Editor::new("one two\n"));
    handle.update(|e| e.set_viewport(Viewport { rows: 5, cols: 40 }));
    let mut ui = ui_for(&handle);
    let system = Shared::default();
    ui.set_clipboard(system.clone());
    let (x, y) = ui.find_label("Editor").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(900.0, 700.0, 0.016);
    let mut cmd = |c: char| {
        ui.input(Input::KeyDown { key: Key::Char(c), modifiers: Modifiers::CMD, repeat: false });
        ui.frame(900.0, 700.0, 0.016);
    };
    handle.update(|e| e.set_selections([0..3]));
    cmd('c');
    assert_eq!(system.0.borrow().as_deref(), Some("one"));
    handle.update(|e| e.set_selections([4..7]));
    cmd('x');
    assert_eq!(system.0.borrow().as_deref(), Some("two"));
    *system.0.borrow_mut() = Some("elsewhere".into());
    cmd('v');
    assert_eq!(handle.with(|e| e.text()), "one elsewhere\n");
    // A picture on the clipboard is no text: not the last text again.
    *system.0.borrow_mut() = None;
    cmd('v');
    assert_eq!(handle.with(|e| e.text()), "one elsewhere\n");
    // Its own clipboard is the only one it touches.
    let own = Shared::default();
    handle.update(|e| {
        e.set_clipboard(own.clone());
        e.set_selections([0..3]);
    });
    cmd('c');
    assert_eq!((own.0.borrow().as_deref(), system.0.borrow().as_deref()), (Some("one"), None));
}

/// Held past the bottom, a selection scrolls on by itself, faster further
/// out; back inside, or let go, it stops.
#[test]
fn a_drag_held_past_the_edge_scrolls_on() {
    let text = "a line\n".repeat(400);
    let handle = EditorHandle::new(Editor::new(&text));
    handle.update(|e| e.set_viewport(Viewport { rows: 10, cols: 40 }));
    let mut ui = ui_for(&handle);
    let [x, y, _, h] = labeled_rect(&ui, "Editor").unwrap();
    let run = |ui: &mut Ui, frames: usize| {
        let from = handle.with(|e| e.scroll_top());
        for _ in 0..frames {
            ui.frame(900.0, 700.0, 1.0 / 60.0);
        }
        handle.with(|e| e.scroll_top()) - from
    };
    ui.input(Input::PointerDown { x: x + 80.0, y: y + 30.0 });
    ui.input(Input::PointerMove { x: x + 90.0, y: y + h + 20.0 });
    let near = run(&mut ui, 60);
    assert!((8.0..16.0).contains(&near), "240 points in a second: {near} rows");
    let head = handle.with(|e| (e.newest().head, e.scroll_top()));
    let last_row = head.1 + 9.0;
    assert!((head.0 as f32 / 7.0 - last_row).abs() <= 1.5, "the selection reaches the last row that shows: {head:?}");
    ui.input(Input::PointerMove { x: x + 90.0, y: y + h + 100.0 });
    assert!(run(&mut ui, 60) > 3.0 * near, "faster further out");
    ui.input(Input::PointerMove { x: x + 90.0, y: y + 60.0 });
    run(&mut ui, 2);
    assert_eq!(run(&mut ui, 30), 0.0, "inside it rests");
    ui.input(Input::PointerMove { x: x + 90.0, y: y - 50.0 });
    assert!(run(&mut ui, 30) < -5.0, "and up");
    ui.input(Input::PointerUp { x: x + 90.0, y: y - 50.0 });
    run(&mut ui, 2);
    assert_eq!(run(&mut ui, 30), 0.0);
    assert!(!ui.animating());
    assert!(handle.with(|e| !e.newest().is_empty()));
}
