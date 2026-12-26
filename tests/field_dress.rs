//! What a field paints over its text: `.spans(..)`, and misspelled words
//! with what a menu does about them.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use secant::prelude::*;
use secant::scene::Prim;
use secant::text::{ShapedText, shape_rich_wrapped};
use secant::theme::Syntax;
use secant::{Button, Input, Key, Misspelling, Modifiers, Speller};

const DT: f32 = 1.0 / 60.0;
const W: f32 = 360.0;
const H: f32 = 200.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.95, 0.4, 265.0), appearance: Appearance::Light }
}

const TEXT: &str = "Meet #anna at the office\nand bring #cake, not ~~pie~~.";

fn tags(text: &str) -> Vec<Span> {
    let mut spans: Vec<Span> = text
        .match_indices('#')
        .map(|(at, _)| {
            let end = text[at + 1..].find(|c: char| !c.is_alphanumeric()).map_or(text.len(), |n| at + 1 + n);
            Span::new(at..end).ink(Ink::Accent).background(Tok::Sunken).underline(Ink::Accent)
        })
        .collect();
    if let Some(at) = text.find("~~") {
        let end = text.rfind("~~").unwrap() + 2;
        spans.push(Span::new(at..end).ink(Syntax::Deleted).strikethrough());
    }
    spans
}

fn note(styled: bool) -> Ui {
    Ui::new(theme(), move |cx| {
        let text = cx.state("text", || TEXT.to_string());
        let mut note = field(text).label("Note").multiline().size(320.0, 120.0).padding(10.0).font_size(17.0);
        if styled {
            note = note.spans(tags);
        }
        column().padding(20.0).child(note)
    })
}

fn drawn(ui: &Ui) -> Rc<ShapedText> {
    ui.scene().texts().next().expect("the field's text").shaped.clone()
}

fn click(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("`{label}` is on screen"));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
}

fn save(ui: &Ui, name: &str) {
    if let Ok(dir) = std::env::var("SECANT_PICTURES") {
        secant::gpu::snapshot(ui.scene(), W, H, 3.0).unwrap().write_png(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn spans_paint_a_fields_text_and_move_none_of_it() {
    let (mut plain, mut styled) = (note(false), note(true));
    plain.frame(W, H, DT);
    styled.frame(W, H, DT);
    let (a, b) = (drawn(&plain), drawn(&styled));
    let glyphs = |s: &ShapedText| s.runs.iter().flat_map(|r| r.glyphs.iter().copied()).collect::<Vec<_>>();
    assert_eq!(glyphs(&a), glyphs(&b), "the same glyphs in the same places");
    let styles: Vec<u32> = b.runs.iter().map(|r| r.style).collect();
    assert_eq!(styles, [0, 1, 0, 0, 2, 0, 3, 0], "cut where the ink changes, line by line");
    assert_eq!(b.runs[1].glyphs.len(), "#anna".len());

    // Behind, on and through the words.
    let scene = styled.scene();
    let text = scene.texts().next().unwrap();
    assert_ne!(text.color_of(1, scene), text.color, "a tag has the span's ink");
    let quads = |scene: &secant::scene::Scene| scene.prims.iter().filter(|p| matches!(p, Prim::Quad(_))).count();
    assert_eq!(quads(scene) - quads(plain.scene()), 2 + 2 + 1, "two chips, two underlines, one line through");
    save(&styled, "field_spans");
}

#[test]
fn spans_follow_the_text_as_it_is_typed() {
    // The view does not read the text, so typing alone must be enough.
    let asked = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = asked.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let text = cx.state("text", String::new);
        let seen = seen.clone();
        field(text).label("Search").width(300.0).spans(move |text| {
            seen.borrow_mut().push(text.to_string());
            tags(text)
        })
    });
    ui.frame(W, H, DT);
    click(&mut ui, "Search");
    ui.input(Input::Commit { text: "go #far".to_string() });
    ui.settle(W, H, DT, 60);
    assert_eq!(drawn(&ui).runs.iter().map(|r| r.style).collect::<Vec<_>>(), [0, 1]);
    // More text, the same spans.
    ui.input(Input::Commit { text: " and on".to_string() });
    ui.settle(W, H, DT, 60);
    let shaped = drawn(&ui);
    assert_eq!(shaped.runs.iter().map(|r| r.style).collect::<Vec<_>>(), [0, 1, 0]);
    let count = asked.borrow().len();
    for _ in 0..30 {
        ui.frame(W, H, DT);
    }
    assert_eq!(asked.borrow().len(), count, "the spans of a text that stays are kept");
    assert_eq!(asked.borrow().last().unwrap(), "go #far and on");
}

#[test]
fn spans_that_would_move_letters_are_reported() {
    let mut ui = Ui::new(theme(), |cx| {
        let text = cx.state("text", || "bold".to_string());
        field(text).label("Note").width(300.0).spans(|_| vec![Span::new(0..4).weight(700.0)])
    });
    ui.frame(W, H, DT);
    ui.frame(W, H, DT);
    let said: Vec<_> = ui.diagnostics().iter().filter(|d| d.contains(".spans(..)")).collect();
    assert_eq!(said.len(), 1, "{said:?}");
}

#[test]
fn a_secure_field_has_no_spans() {
    let mut ui = Ui::new(theme(), |cx| {
        let text = cx.state("text", || "#secret".to_string());
        field(text).label("Password").width(300.0).secure().spans(|_| panic!("a secure field's text is shown to nobody"))
    });
    ui.frame(W, H, DT);
    assert_eq!(drawn(&ui).runs.iter().map(|r| r.style).collect::<Vec<_>>(), [0]);
}

/// The boxes of ranges in wrapped text of both directions, against the
/// plain way of finding them.
#[test]
fn the_lines_of_a_range_are_the_ones_it_is_on() {
    let text = "One two three שלום עולם four five six\n\nseven مرحبا eight nine\nten";
    for width in [60.0, 95.0, 400.0] {
        let shaped = shape_rich_wrapped(text, &[], Font::System, 14.0, 400.0, width);
        for start in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
            for end in (start..=text.len()).filter(|&i| text.is_char_boundary(i)) {
                let mut got = Vec::new();
                shaped.decoration_rects(start..end, false, |r| got.push((r[0], r[1], r[2])));
                let mut want = Vec::new();
                for (line, d) in shaped.decorations.iter().enumerate() {
                    let mut edges: Vec<_> = shaped.edges.iter().filter(|e| e.line as usize == line).collect();
                    edges.sort_by(|a, b| a.x.total_cmp(&b.x));
                    let over = |p: &[&secant::text::Edge]| (start as u32..end as u32).contains(&p[0].byte.min(p[1].byte));
                    let covered: Vec<_> = edges.windows(2).filter(|p| over(p)).collect();
                    if let (Some(a), Some(b)) = (covered.first(), covered.last())
                        && b[1].x > a[0].x
                    {
                        want.push((a[0].x, d.underline[0], b[1].x - a[0].x));
                    }
                }
                assert_eq!(got, want, "{start}..{end} at {width}");
            }
        }
    }
}

/// Knows a handful of words, and counts what it is asked.
#[derive(Clone, Default)]
struct Words {
    checked: Rc<RefCell<Vec<String>>>,
    learned: Rc<RefCell<Vec<String>>>,
    /// It has not found out yet.
    slow: Rc<std::cell::Cell<bool>>,
}

impl Speller for Words {
    fn check(&mut self, text: &str) -> Option<Vec<Range<usize>>> {
        self.checked.borrow_mut().push(text.to_string());
        // The first paragraph takes longest.
        if self.slow.get() && text.starts_with("teh") {
            return None;
        }
        let mut at = 0;
        let mut wrong = Vec::new();
        for word in text.split(' ') {
            let letters = word.trim_matches(|c: char| !c.is_alphabetic());
            let known = ["the", "quick", "café", "is", "open", "word"].contains(&letters) || self.learned.borrow().iter().any(|w| w == letters);
            if !letters.is_empty() && !known {
                let start = at + word.find(letters).unwrap();
                wrong.push(start..start + letters.len());
            }
            at += word.len() + 1;
        }
        Some(wrong)
    }

    fn suggest(&mut self, text: &str, word: Range<usize>) -> Vec<String> {
        match &text[word] {
            "teh" => vec!["the".into(), "ten".into()],
            _ => Vec::new(),
        }
    }
}

type Found = Rc<RefCell<Option<Misspelling>>>;

fn spelled(text: &'static str) -> (Ui, Words, Found) {
    let words = Words::default();
    let found = Found::default();
    let menu = found.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let text = cx.state("text", || text.to_string());
        let menu = menu.clone();
        let note = field(text).label("Note").multiline().size(320.0, 120.0).padding(10.0).font_size(17.0);
        let wrong = menu.clone();
        let fix = move |act: &mut Act| {
            if let Some(wrong) = &*wrong.borrow() {
                act.correct(wrong, "the");
            }
        };
        column().padding(20.0).gap(8.0).children([
            note.on_context_menu(move |act, _| *menu.borrow_mut() = act.misspelling()),
            el().label("Fix").size(40.0, 20.0).on_press(fix),
        ])
    });
    ui.set_speller(words.clone());
    ui.frame(W, H, DT);
    (ui, words, found)
}

/// How many words are marked.
fn marks(ui: &Ui) -> usize {
    let mut tops: Vec<(i32, i32)> = Vec::new();
    let mut waves: Vec<[f32; 4]> = ui.scene().prims.iter().filter_map(|p| if let Prim::Vector(v) = p { Some(v.rect) } else { None }).collect();
    waves.sort_by(|a, b| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap());
    let mut end: Option<[f32; 2]> = None;
    for w in &waves {
        if end != Some([w[0], w[1]]) {
            tops.push((w[0] as i32, w[1] as i32));
        }
        end = Some([w[0] + w[2], w[1]]);
    }
    tops.len()
}

fn menu(ui: &mut Ui, x: f32, y: f32) {
    for down in [true, false] {
        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down, clicks: 1, modifiers: Modifiers::NONE });
    }
    ui.settle(W, H, DT, 60);
}

#[test]
fn a_misspelled_word_is_marked_once_the_field_is_used() {
    let (mut ui, words, _) = spelled("teh quick café\n\nis opne");
    assert_eq!(marks(&ui), 0, "nobody has been in the field");
    assert!(words.checked.borrow().is_empty());
    click(&mut ui, "Note");
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 2);
    assert_eq!(*words.checked.borrow(), ["teh quick café", "is opne"], "paragraph by paragraph, and no empty ones");
    save(&ui, "field_spelling");
    // It says so on every surface as clearly as any ink.
    let mark = ui.scene().prims.iter().find_map(|p| if let Prim::Vector(v) = p { Some(v.color) } else { None }).unwrap();
    assert!(mark[0] > mark[1] && mark[0] > mark[2], "red: {mark:?}");

    // An edit checks its own paragraph and no other.
    words.checked.borrow_mut().clear();
    ui.input(Input::KeyDown { key: Key::Right, modifiers: Modifiers::NONE, repeat: false });
    ui.input(Input::Commit { text: " word".to_string() });
    ui.settle(W, H, DT, 60);
    assert_eq!(*words.checked.borrow(), ["is opne word"]);
    assert_eq!(marks(&ui), 2);
}

#[test]
fn a_checker_can_take_its_time() {
    let (mut ui, words, _) = spelled("teh quick\nis opne");
    words.slow.set(true);
    click(&mut ui, "Note");
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 1, "what is known shows");
    assert_eq!(words.checked.borrow().iter().filter(|text| *text == "is opne").count(), 1);
    words.slow.set(false);
    words.checked.borrow_mut().clear();
    ui.waker().wake();
    ui.frame(W, H, DT);
    assert_eq!(marks(&ui), 2, "the frame it woke has the marks");
    ui.waker().wake();
    ui.frame(W, H, DT);
    assert_eq!(*words.checked.borrow(), ["teh quick"], "told once");
}

#[test]
fn a_word_is_left_alone_while_it_is_typed() {
    let (mut ui, _, _) = spelled("");
    click(&mut ui, "Note");
    let mut seen = Vec::new();
    for text in ["t", "e", "h", " "] {
        ui.input(Input::Commit { text: text.to_string() });
        ui.settle(W, H, DT, 60);
        seen.push(marks(&ui));
    }
    assert_eq!(seen, [0, 0, 0, 1], "marked when the word is over");
    // Nor while an input method composes it, wherever the caret came from.
    ui.input(Input::Compose { text: "kana".to_string(), selection: None });
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 1);
    // Leaving the field ends the word too.
    ui.input(Input::Compose { text: "".to_string(), selection: None });
    ui.input(Input::Commit { text: "opne".to_string() });
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 1);
    click(&mut ui, "Fix");
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 2);
}

#[test]
fn a_menu_offers_better_words_and_puts_one_in() {
    let (mut ui, words, found) = spelled("café teh\nopne teh");
    click(&mut ui, "Note");
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 3);
    // On the last word of the second line.
    let wave = ui.scene().prims.iter().filter_map(|p| if let Prim::Vector(v) = p { Some(v.rect) } else { None }).last().unwrap();
    menu(&mut ui, wave[0] - 4.0, wave[1] - 6.0);
    let wrong = found.borrow().clone().expect("the word under the press");
    assert_eq!((wrong.word.as_str(), wrong.suggestions.clone()), ("teh", vec!["the".to_string(), "ten".to_string()]));

    let value = |ui: &Ui| ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Note").unwrap()["value"].as_str().unwrap().to_string();
    click(&mut ui, "Fix");
    ui.settle(W, H, DT, 60);
    assert_eq!(value(&ui), "café teh\nopne the", "that word and not the other one spelled the same");
    assert_eq!(marks(&ui), 2);
    // The word is not there any more: nothing to put right.
    ui.correct(&wrong, "ten");
    ui.settle(W, H, DT, 60);
    assert_eq!(value(&ui), "café teh\nopne the");
    // One step back.
    ui.input(Input::KeyDown { key: Key::Char('z'), modifiers: Modifiers::CMD, repeat: false });
    ui.settle(W, H, DT, 60);
    assert_eq!(value(&ui), "café teh\nopne teh");

    // A press on a word that is right, and one on no word.
    menu(&mut ui, 40.0, 40.0);
    assert_eq!(*found.borrow(), None);
    menu(&mut ui, 320.0, wave[1] - 6.0);
    assert_eq!(*found.borrow(), None);

    words.learned.borrow_mut().push("opne".into());
    ui.recheck_spelling();
    ui.settle(W, H, DT, 60);
    assert_eq!(marks(&ui), 2, "a learned word is not marked");
}

#[test]
fn fields_that_hold_no_prose_are_not_checked() {
    let words = Words::default();
    let mut ui = Ui::new(theme(), |cx| {
        let one = cx.state("one", || "teh".to_string());
        let asks = cx.state("asks", || "teh".to_string());
        let code = cx.state("code", || "teh".to_string());
        let shown = cx.state("shown", || "teh".to_string());
        let secret = cx.state("secret", || "teh".to_string());
        column().children([
            field(one).label("One"),
            field(asks).label("Asks").spell_check(true),
            field(code).label("Code").multiline().spell_check(false),
            field(shown).label("Shown").multiline().read_only(),
            field(secret).label("Secret").secure().spell_check(true),
        ])
    });
    ui.set_speller(words.clone());
    ui.frame(W, H, DT);
    for name in ["One", "Code", "Shown", "Secret"] {
        click(&mut ui, name);
        ui.settle(W, H, DT, 60);
        assert_eq!(words.checked.borrow().len(), 0, "{name}");
    }
    click(&mut ui, "Asks");
    ui.settle(W, H, DT, 60);
    assert_eq!(*words.checked.borrow(), ["teh"]);
}

/// The marks on surfaces of every kind, to look at with `SECANT_PICTURES`.
#[test]
fn the_mark_is_red_on_every_surface() {
    let mut gpu = secant::gpu::Headless::new().expect("a GPU is available");
    for (name, l, s, h, appearance) in [
        ("light", 0.95, 0.4, 265.0, Appearance::Light),
        ("blue_grey", 0.6, 0.3, 240.0, Appearance::Light),
        ("red", 0.55, 0.9, 25.0, Appearance::Light),
        ("dark", 0.2, 0.4, 265.0, Appearance::Dark),
        ("mid_dark", 0.45, 0.6, 150.0, Appearance::Dark),
    ] {
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(l, s, h), appearance }, |cx| {
            let text = cx.state("text", || "teh quick opne word".to_string());
            column().fill_width().fill_height().fill(Tok::Surface).padding(12.0).child(field(text).label("Note").multiline().size(200.0, 40.0).font_size(16.0).focus_ring(false))
        });
        ui.set_speller(Words::default());
        ui.frame(224.0, 60.0, DT);
        click(&mut ui, "Note");
        ui.settle(224.0, 60.0, DT, 60);
        let mark = ui.scene().prims.iter().find_map(|p| if let Prim::Vector(v) = p { Some(v.color) } else { None }).unwrap();
        assert!(mark[0] > mark[1] + 0.1 && mark[0] > mark[2] + 0.1, "{name}: {mark:?}");
        if let Some(out) = std::env::var_os("SECANT_PICTURES") {
            gpu.render(ui.scene(), 224.0, 60.0, 3.0).unwrap().write_png(&std::path::Path::new(&out).join(format!("mark_{name}.png"))).unwrap();
        }
    }
}
