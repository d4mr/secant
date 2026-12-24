//! Editing behaviour, written as before/after text. `|` is a caret,
//! `«..»` a selection whose head is at `»` (`»..«` has its head at `»`
//! first).

#![allow(clippy::single_range_in_vec_init)]

use secant::{Key, KeyPress, Modifiers};
use secant_editor::keymap::handle_key;
use secant_editor::testing::Rng;
use secant_editor::{Bias, Command, DisplayPoint, Editor, Language, Motion, SearchQuery, Viewport};

fn parse(marked: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let mut text = String::new();
    let mut sels = Vec::new();
    let mut open: Option<(usize, bool)> = None;
    for c in marked.chars() {
        match c {
            '|' => sels.push(text.len()..text.len()),
            '«' => match open.take() {
                // `»..«`: reversed, opened by the head.
                Some((head, true)) => sels.push(text.len()..head),
                _ => open = Some((text.len(), false)),
            },
            '»' => match open.take() {
                Some((tail, false)) => sels.push(tail..text.len()),
                _ => open = Some((text.len(), true)),
            },
            c => text.push(c),
        }
    }
    (text, sels)
}

fn show(ed: &Editor) -> String {
    let text = ed.text();
    let mut marks: Vec<(usize, u8, &str)> = Vec::new();
    for s in ed.selections() {
        if s.is_empty() {
            marks.push((s.head, 1, "|"));
        } else if s.reversed() {
            marks.push((s.head, 0, "»"));
            marks.push((s.tail, 2, "«"));
        } else {
            marks.push((s.tail, 2, "«"));
            marks.push((s.head, 0, "»"));
        }
    }
    marks.sort_by_key(|m| (m.0, m.1));
    let mut out = String::new();
    let mut at = 0;
    for (o, _, m) in marks {
        out.push_str(&text[at..o]);
        out.push_str(m);
        at = o;
    }
    out.push_str(&text[at..]);
    out
}

fn editor(marked: &str, language: Language) -> Editor {
    let (text, sels) = parse(marked);
    let mut ed = Editor::new(&text).with_language(language);
    ed.set_viewport(Viewport { rows: 20, cols: 80 });
    ed.set_selections(sels);
    ed
}

fn check(language: Language, before: &str, commands: &[Command], after: &str) {
    let mut ed = editor(before, language);
    for c in commands {
        ed.run(c.clone());
    }
    assert_eq!(show(&ed), after, "from {before:?} by {commands:?}");
}

use Command::*;

#[test]
fn motions() {
    let p = Language::Plain;
    check(p, "foo.bar| baz", &[Move(Motion::WordLeft)], "foo.|bar baz");
    check(p, "foo.|bar baz", &[Move(Motion::WordLeft), Move(Motion::WordLeft)], "|foo.bar baz");
    check(p, "|foo.bar baz", &[Move(Motion::WordRight), Move(Motion::WordRight)], "foo.|bar baz");
    check(p, "  x|", &[Move(Motion::LineStart)], "  |x");
    check(p, "  |x", &[Move(Motion::LineStart)], "|  x");
    check(p, "ab|c\nd", &[Move(Motion::Down), Move(Motion::Down)], "abc\nd|");
    check(p, "abc|\nd\nefgh", &[Move(Motion::Down), Move(Motion::Down)], "abc\nd\nefg|h");
    check(p, "a|b", &[Select(Motion::Right), Select(Motion::Right)], "a«b»");
    check(p, "a«bc»d", &[Move(Motion::Left)], "a|bcd");
    check(p, "e\u{301}|x", &[Move(Motion::Left)], "|e\u{301}x");
    check(p, "a\n\nb\nc\n\nd|", &[Move(Motion::ParagraphUp)], "a\n\nb\nc\n|\nd");
    check(p, "a|bc\ndef", &[Select(Motion::DocEnd)], "a«bc\ndef»");
}

#[test]
fn typing_pairs_and_indent() {
    let r = Language::Rust;
    check(r, "fn f|", &[Insert("(".into())], "fn f(|)");
    check(r, "fn f(|)", &[Insert(")".into())], "fn f()|");
    check(r, "x = «a»", &[Insert("[".into())], "x = [«a»]");
    check(r, "fn f() {|}", &[Newline], "fn f() {\n    |\n}");
    check(r, "    let x|", &[Newline], "    let x\n    |");
    check(r, "    |", &[Insert("}".into())], "}|");
    check(r, "a(|)", &[Backspace], "a|");
    check(r, "        |x", &[Backspace], "    |x");
    check(r, "it|", &[Insert("\"".into())], "it\"|");
    check(r, "x = |", &[Insert("\"".into())], "x = \"|\"");
    check(Language::Python, "def f():|", &[Newline], "def f():\n    |");
    check(r, "a|", &[Tab], "a   |");
}

#[test]
fn line_operations() {
    let p = Language::Rust;
    check(p, "one\ntw|o\nthree", &[MoveLineUp], "tw|o\none\nthree");
    check(p, "one\ntw|o\nthree", &[MoveLineDown], "one\nthree\ntw|o");
    check(p, "one\ntw|o\nthree", &[DuplicateLineDown], "one\ntwo\ntw|o\nthree");
    check(p, "one\ntw|o\nthree", &[DuplicateLineUp], "one\ntw|o\ntwo\nthree");
    check(p, "one\ntw|o\nthree", &[DeleteLine], "one\n|three");
    check(p, "«a\nb»\nc", &[Indent], "    «a\n    b»\nc");
    check(p, "    «a\n    b»", &[Outdent], "«a\nb»");
    check(p, "    a|\n    b", &[ToggleComment], "    // a|\n    b");
    check(p, "    // a|\n    b", &[ToggleComment], "    a|\n    b");
    check(p, "«x\n  y»", &[ToggleComment], "// «x\n//   y»");
    check(Language::Markdown, "«hi»", &[ToggleComment], "«<!-- hi -->»");
}

#[test]
fn emacs_keys() {
    let p = Language::Plain;
    check(p, "ab|cd\nef", &[KillToLineEnd, Move(Motion::DocEnd), Yank], "ab\nefcd|");
    check(p, "ab|c", &[Transpose], "acb|");
    check(p, "abc|", &[Transpose], "acb|");
}

#[test]
fn multi_cursor() {
    let p = Language::Plain;
    check(p, "a|bc\nabc\nabc", &[AddCursorBelow, AddCursorBelow, Insert("X".into())], "aX|bc\naX|bc\naX|bc");
    check(p, "foo| foo foo", &[AddNextOccurrence], "«foo» foo foo");
    check(p, "foo| foo foo", &[AddNextOccurrence, AddNextOccurrence, AddNextOccurrence], "«foo» «foo» «foo»");
    check(p, "foo| bar foo", &[SelectAllOccurrences, Insert("z".into())], "z| bar z|");
    check(p, "«ab\ncd»", &[SplitSelectionIntoLines], "«ab»\n«cd»");
    check(p, "a|b a|b", &[Backspace], "|b |b");
    check(p, "x|\ny|", &[Insert("(".into())], "x(|)\ny(|)");
    // Copying from two carets and pasting into two puts one line in each.
    let mut ed = editor("«one» «two»", p);
    ed.run(Copy);
    ed.run(Move(Motion::DocEnd));
    ed.set_selections([1..1, 5..5]);
    ed.run(Paste);
    assert_eq!(ed.text(), "oonene ttwowo");
    // Escape collapses to the newest caret.
    let mut ed = editor("a|b|c", p);
    ed.run(Escape);
    assert_eq!(ed.selections().len(), 1);
}

#[test]
fn box_selection() {
    let mut ed = editor("abcdef\nab\nabcdef", Language::Plain);
    ed.select_box(DisplayPoint::new(0, 1), DisplayPoint::new(2, 4));
    assert_eq!(show(&ed), "a«bcd»ef\na«b»\na«bcd»ef", "a short row is selected as far as it goes");
    ed.insert("X");
    assert_eq!(ed.text(), "aXef\naX\naXef");
    let mut ed = editor("abcdef\na\nabcdef", Language::Plain);
    ed.select_box(DisplayPoint::new(0, 2), DisplayPoint::new(2, 4));
    assert_eq!(show(&ed), "ab«cd»ef\na\nab«cd»ef", "a row that does not reach the box is skipped");
}

#[test]
fn pointer() {
    use secant_editor::ClickModifiers as M;
    let mut ed = editor("hello world\nsecond line", Language::Plain);
    ed.click(DisplayPoint::new(0, 7), 2, M::default());
    assert_eq!(show(&ed), "hello «world»\nsecond line");
    ed.drag_to(DisplayPoint::new(1, 2));
    assert_eq!(show(&ed), "hello «world\nsecond» line", "word drags extend by words");
    ed.release();
    ed.click(DisplayPoint::new(1, 0), 3, M::default());
    assert_eq!(show(&ed), "hello world\n«second line»");
    ed.click(DisplayPoint::new(0, 2), 1, M::default());
    ed.click(DisplayPoint::new(0, 5), 1, M { shift: true, ..M::default() });
    assert_eq!(show(&ed), "he«llo» world\nsecond line");
    ed.click(DisplayPoint::new(1, 1), 1, M { cmd: true, ..M::default() });
    assert_eq!(ed.selections().len(), 2);
    ed.click(DisplayPoint::new(0, 1), 1, M { alt: true, ..M::default() });
    ed.drag_to(DisplayPoint::new(1, 3));
    assert_eq!(show(&ed), "h«el»lo world\ns«ec»ond line");
    // Hostile points clip.
    ed.click(DisplayPoint::new(u32::MAX, u32::MAX), 7, M::default());
}

#[test]
fn undo_restores_selections() {
    let mut ed = editor("ab|", Language::Plain);
    for c in "cde".chars() {
        ed.insert(&c.to_string());
    }
    ed.run(Move(Motion::DocStart));
    ed.insert("X");
    ed.run(Undo);
    assert_eq!(show(&ed), "|abcde");
    ed.run(Undo);
    assert_eq!(show(&ed), "ab|", "typed run is one step, caret restored");
    ed.run(Redo);
    assert_eq!(show(&ed), "abcde|");
}

#[test]
fn find_and_replace() {
    let mut ed = editor("|let a = 1; let bb = 22;", Language::Rust);
    assert_eq!(ed.set_search(SearchQuery::plain("let")), Ok(2));
    assert!(ed.find_next(true));
    assert_eq!(show(&ed), "«let» a = 1; let bb = 22;");
    ed.replace_next("var");
    assert_eq!(show(&ed), "var a = 1; «let» bb = 22;");
    let q = SearchQuery { text: r"(\d+)".into(), regex: true, case_sensitive: true, whole_word: false };
    assert_eq!(ed.set_search(q), Ok(2));
    assert_eq!(ed.replace_all("<$1>"), 2);
    assert_eq!(ed.text(), "var a = <1>; let bb = <22>;");
    ed.run(Undo);
    assert_eq!(ed.text(), "var a = 1; let bb = 22;", "replace all is one step");
    let bad = SearchQuery { text: "(".into(), regex: true, ..SearchQuery::default() };
    assert!(ed.set_search(bad).unwrap_err().contains("Turn regex off"));
    let word = SearchQuery { text: "a".into(), whole_word: true, case_sensitive: true, ..SearchQuery::default() };
    assert_eq!(ed.set_search(word), Ok(1));
    // Matches follow edits.
    ed.set_search(SearchQuery::plain("bb")).unwrap();
    ed.edit([(0..0, "bb ")]);
    assert_eq!(ed.matches().len(), 2);
}

#[test]
fn folding_and_brackets() {
    let mut ed = editor("fn a() {\n    x|\n}\nnext", Language::Rust);
    ed.run(Fold);
    assert_eq!(ed.display().debug_text(), "fn a() {⋯}\nnext");
    assert_eq!(ed.selections()[0].head, 8, "a caret inside a fold moves to its start");
    ed.run(Unfold);
    assert_eq!(ed.display().row_count(), 4);
    let ed = editor("f(a[b]|)", Language::Rust);
    assert_eq!(ed.bracket_match(6), Some((6, 1)));
    let mut ed = editor("f(a[b]|)", Language::Rust);
    ed.run(JumpToBracket);
    assert_eq!(show(&ed), "f|(a[b])");
}

#[test]
fn go_to_line_and_keys() {
    let mut ed = editor("|", Language::Plain);
    ed.set_text(&"line\n".repeat(500));
    ed.go_to_line(250, 2);
    assert_eq!(ed.cursor_position(), (250, 2));
    assert!(ed.visible_rows().contains(&250));
    let press = |key, modifiers| KeyPress::new(key, modifiers);
    assert!(handle_key(&mut ed, press(Key::Char('X'), Modifiers::SHIFT)));
    assert!(handle_key(&mut ed, press(Key::Char('z'), Modifiers::CMD)));
    assert!(!handle_key(&mut ed, press(Key::Char('q'), Modifiers::CMD)));
    assert_eq!(ed.cursor_position(), (250, 2));
}

#[test]
fn read_only_blocks_edits_but_not_motion() {
    let mut ed = editor("ab|c", Language::Plain);
    ed.set_read_only(true);
    assert!(!ed.run(Insert("x".into())));
    assert!(ed.run(Move(Motion::Left)));
    assert_eq!(show(&ed), "a|bc");
    assert_eq!(ed.copy(), "abc\n");
}

#[test]
fn scroll_anchoring_and_tail_following() {
    let mut ed = Editor::new(&"x\n".repeat(200));
    ed.set_viewport(Viewport { rows: 10, cols: 40 });
    ed.set_scroll_top(100.0);
    // Inserting lines above the view keeps the same text at the top.
    ed.edit([(0..0, "new\nnew\nnew\n")]);
    assert_eq!(ed.scroll_top(), 103.0);
    ed.set_follow_tail(true);
    ed.append("more\nand more\n");
    assert!(ed.at_bottom());
    ed.scroll_by(-5.0);
    assert!(!ed.follow_tail());
    let top = ed.scroll_top();
    ed.append("tail\n");
    assert_eq!(ed.scroll_top(), top, "scrolled up: appends do not move the view");
}

/// Random commands never panic and keep every selection on a char boundary.
#[test]
fn random_commands_keep_invariants() {
    let commands = [
        Move(Motion::Left), Move(Motion::Right), Move(Motion::Up), Move(Motion::Down), Move(Motion::WordLeft),
        Move(Motion::WordRight), Move(Motion::LineStart), Move(Motion::LineEnd), Move(Motion::PageDown),
        Select(Motion::Right), Select(Motion::Down), Select(Motion::WordLeft), Insert("é".into()), Insert("(".into()),
        Insert("\"".into()), Insert("}".into()), Newline, Tab, Indent, Outdent, Backspace, Delete, DeleteWordLeft,
        DeleteWordRight, DeleteToLineStart, KillToLineEnd, Yank, Transpose, Undo, Redo, SelectLine, SelectWord, Cut,
        Paste, MoveLineUp, MoveLineDown, DuplicateLineUp, DuplicateLineDown, DeleteLine, AddCursorAbove,
        AddCursorBelow, AddNextOccurrence, SplitSelectionIntoLines, ToggleComment, Fold, Unfold, JumpToBracket,
        Escape, NewlineAbove, NewlineBelow, SelectAll,
    ];
    for seed in 0..30 {
        let mut rng = Rng::new(seed);
        let text = rng.text(150);
        let lang = *rng.pick(&Language::ALL);
        let mut ed = Editor::new(&text).with_language(lang);
        ed.set_viewport(Viewport { rows: 5, cols: 20 });
        if rng.chance(2) {
            ed.set_soft_wrap(Some(1 + rng.below(10) as u32));
        }
        for step in 0..150 {
            let c = rng.pick(&commands).clone();
            ed.run(c.clone());
            let text = ed.text();
            for s in ed.selections() {
                assert!(text.is_char_boundary(s.tail) && text.is_char_boundary(s.head), "seed {seed} step {step} {c:?}");
                assert!(s.head <= text.len() && s.tail <= text.len());
            }
            let d = ed.display();
            assert!(d.to_buffer(d.to_display(ed.newest().head, Bias::Right), Bias::Right) <= text.len());
        }
        while ed.buffer().can_undo() {
            ed.run(Undo);
        }
        assert_eq!(ed.text(), secant_editor::Buffer::new(&text_of(seed)).text(), "seed {seed}: undo all");
    }
}

fn text_of(seed: u64) -> String {
    Rng::new(seed).text(150)
}
