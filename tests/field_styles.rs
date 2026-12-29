//! A field sets its spans in their own weight, slant and face: it shapes
//! with their metrics, and its caret, selection, wrapping and hits go by
//! the same layout.

use secant::prelude::*;
use secant::text::{Font, ShapedText, Span, byte_at_x, caret_x, shape_rich_line, shape_rich_wrapped};

const DT: f32 = 1.0 / 60.0;
const W: f32 = 400.0;
const H: f32 = 240.0;
const SIZE: f32 = 15.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.82, 0.45, 265.0), appearance: Appearance::Light }
}

fn styler(text: &'static str, spans: Vec<Span>) -> Ui {
    let mut ui = Ui::new(theme(), move |cx| {
        let value = cx.state("value", || text.to_string());
        let styled = spans.clone();
        column().padding(10.0).child(
            field(value)
                .label("Field")
                .width(180.0)
                .padding(8.0)
                .font_size(SIZE)
                .spans(move |_| styled.clone()),
        )
    });
    ui.frame(W, H, DT);
    ui
}

fn drawn(ui: &Ui) -> ShapedText {
    (*ui.scene().texts().next().expect("the field's text").shaped).clone()
}

fn click(ui: &mut Ui) {
    let (x, y) = ui.find_label("Field").expect("the field is on screen");
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(W, H, DT);
}

fn selected(ui: &Ui) -> [u64; 2] {
    let tree = ui.tree_json();
    let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Field").unwrap();
    [node["selection"][0].as_u64().unwrap(), node["selection"][1].as_u64().unwrap()]
}

fn content(ui: &Ui) -> [f32; 4] {
    let rect = ui.rect_of("root/#0").expect("the field's box");
    [rect[0] + 8.0, rect[1] + 8.0, rect[2] - 16.0, rect[3] - 16.0]
}

fn glyphs(ui: &Ui) -> Vec<Vec<(u32, f32, f32)>> {
    drawn(ui).runs.iter().map(|run| run.glyphs.clone()).collect()
}

#[test]
fn a_field_shapes_its_spans_in_their_weight_slant_and_face() {
    let text = "iiii mmmm iiii";
    let spans = vec![Span::new(5..9).font(Font::Mono).weight(700.0).italic()];
    let ui = styler(text, spans.clone());
    assert!(ui.diagnostics().is_empty(), "nothing is left out: {:?}", ui.diagnostics());
    let shaped = drawn(&ui);
    let want = shape_rich_line(text, &spans, Font::System, SIZE, 400.0);
    assert_eq!(shaped.width, want.width, "the span's advance is the shaped one");
    assert_eq!(shaped.edges, want.edges, "every caret edge follows the span's metrics");
    assert_eq!(shaped.runs.iter().map(|r| r.style).collect::<Vec<_>>(), [0, 1, 0]);
    assert_eq!(glyphs(&ui), want.runs.iter().map(|r| r.glyphs.clone()).collect::<Vec<_>>());
    let plain = shape_rich_line(text, &[], Font::System, SIZE, 400.0);
    assert!((shaped.width - plain.width).abs() > 1.0, "the span moved the line: {} vs {}", shaped.width, plain.width);
}

#[test]
fn a_weighted_span_changes_where_a_multiline_field_wraps() {
    let text = "the quick brown fox jumps over the lazy dog";
    let spans = vec![Span::new(0..text.len()).font(Font::Mono).weight(700.0)];
    let width = 130.0;
    let mut ui = Ui::new(theme(), {
        let spans = spans.clone();
        move |cx| {
            let value = cx.state("value", || text.to_string());
            let styled = spans.clone();
            column().padding(10.0).child(
                field(value)
                    .label("Field")
                    .multiline()
                    .width(width)
                    .padding(0.0)
                    .font_size(SIZE)
                    .spans(move |_| styled.clone()),
            )
        }
    });
    ui.frame(W, H, DT);
    let shaped = drawn(&ui);
    let want = shape_rich_wrapped(text, &spans, Font::System, SIZE, 400.0, width);
    let plain = shape_rich_wrapped(text, &[], Font::System, SIZE, 400.0, width);
    assert!(shaped.lines.len() > 1, "it wraps");
    assert_eq!(shaped.lines.len(), want.lines.len());
    assert_eq!(shaped.edges, want.edges);
    assert_eq!(shaped.height, want.height);
    assert_ne!(shaped.lines.len(), plain.lines.len(), "spans changed the wrap");
}

#[test]
fn hits_and_the_caret_follow_the_spans_metrics() {
    let text = "one boldword two";
    let spans = vec![Span::new(4..12).font(Font::Mono).weight(700.0)];
    let mut ui = styler(text, spans.clone());
    click(&mut ui);
    let shaped = drawn(&ui);
    let content = content(&ui);
    let baseline_y = content[1] + shaped.lines[0][0] + shaped.lines[0][1] / 2.0;
    // Every caret edge can be hit, including one inside and just after the
    // wide span.
    for byte in [0usize, 4, 5, 8, 12, 16] {
        let x = content[0] + caret_x(&shaped, byte);
        let offset = ui.focused_field_offset_at(x, baseline_y).expect("a place in the field");
        assert_eq!(offset, byte as usize, "at byte {byte}");
    }
    // The caret box is drawn at the styled position, not the plain one.
    let at = 12;
    let rect = ui.focused_field_caret_utf16(at).expect("a focused caret");
    let want = content[0] + caret_x(&shaped, at);
    assert!((rect[0] - want).abs() < 0.75, "caret at {want}, drawn at {}", rect[0]);
    // A point over the end of the span spells that byte, not one the UI
    // font would put there.
    let x = content[0] + caret_x(&shaped, 8) - 1.0;
    assert_eq!(ui.focused_field_character_at(x, baseline_y).map(|(at, _)| at), Some(7));
}

#[test]
fn a_selection_box_is_the_spans_advance() {
    let text = "aa boldword zz";
    let spans = vec![Span::new(3..11).font(Font::Mono).weight(800.0)];
    let mut ui = styler(text, spans.clone());
    click(&mut ui);
    ui.input(Input::KeyDown { key: Key::Left, modifiers: Modifiers::CMD, repeat: false });
    ui.input(Input::KeyUp { key: Key::Left, modifiers: Modifiers::CMD });
    ui.input(Input::KeyDown { key: Key::Right, modifiers: Modifiers::SHIFT, repeat: false });
    ui.input(Input::KeyUp { key: Key::Right, modifiers: Modifiers::SHIFT });
    // Reach across the span with shift-right.
    for _ in 0..3 {
        ui.input(Input::KeyDown { key: Key::Right, modifiers: Modifiers::SHIFT, repeat: false });
        ui.input(Input::KeyUp { key: Key::Right, modifiers: Modifiers::SHIFT });
    }
    ui.frame(W, H, DT);
    assert_eq!(selected(&ui), [0, 4]);
    let shaped = drawn(&ui);
    let content = content(&ui);
    let mut want = Vec::new();
    shaped.range_rects(0..4, |line, rect| {
        if line == 0 {
            want.push([content[0] + rect[0], content[1] + rect[1], rect[2], rect[3]]);
        }
    });
    let got = ui.focused_field_rects_utf16(0, 4);
    assert_eq!(got.len(), want.len());
    for (a, b) in got.iter().zip(&want) {
        assert!((a[0] - b[0]).abs() < 0.75 && (a[2] - b[2]).abs() < 0.75, "{a:?} against {b:?}");
    }
}

#[test]
fn typing_reshapes_with_the_spans_and_cached_frames_do_not() {
    let mut ui = Ui::new(theme(), |cx| {
        let value = cx.state("value", String::new);
        field(value).label("Field").width(260.0).padding(0.0).font_size(SIZE).spans(|text| {
            if text.starts_with('#') {
                vec![Span::new(0..text.len()).font(Font::Mono).weight(700.0)]
            } else {
                Vec::new()
            }
        })
    });
    ui.frame(W, H, DT);
    click(&mut ui);
    ui.input(Input::Commit { text: "#far and on".to_string() });
    ui.settle(W, H, DT, 30);
    let text = "#far and on";
    let spans = vec![Span::new(0..text.len()).font(Font::Mono).weight(700.0)];
    let want = shape_rich_line(text, &spans, Font::System, SIZE, 400.0);
    let shaped = drawn(&ui);
    assert_eq!(shaped.width, want.width);
    assert_eq!(shaped.edges, want.edges);
    assert_eq!(shaped.runs.iter().map(|r| r.style).collect::<Vec<_>>(), [1]);

    // Caret moves and frames that keep the text do not shape it again.
    let shapes = ui.stats().shapes;
    ui.input(Input::KeyDown { key: Key::Left, modifiers: Modifiers::NONE, repeat: false });
    ui.input(Input::KeyUp { key: Key::Left, modifiers: Modifiers::NONE });
    for _ in 0..10 {
        ui.frame(W, H, DT);
    }
    assert_eq!(ui.stats().shapes, shapes, "the spans' text is kept shaped");
}

#[test]
fn a_bold_span_comes_to_an_end_the_ui_font_would_not() {
    let text = "iiiiiiii";
    let spans = vec![Span::new(0..4).font(Font::Mono).weight(700.0)];
    let mut ui = styler(text, spans.clone());
    click(&mut ui);
    // Press past where the plain UI font ends the line: the caret still
    // lands at the text's end and not earlier.
    let content = content(&ui);
    let shaped = drawn(&ui);
    let x = content[0] + shaped.width + 40.0;
    let y = content[1] + shaped.lines[0][0] + shaped.lines[0][1] / 2.0;
    let offset = ui.focused_field_offset_at(x, y).expect("a place in the field");
    assert_eq!(offset, text.len());
    assert_eq!(byte_at_x(&shaped, x - content[0]), text.len());
}
