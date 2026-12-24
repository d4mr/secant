//! Monospace, rich text (several inks, weights, slants and backgrounds in
//! one element), and caret geometry.

use secant::prelude::*;
use secant::text::{
    Font, Span, byte_at, byte_at_x, caret_x, mono_advance, shape_line, shape_line_in, shape_rich_line,
    shape_rich_line_shaper,
};

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn xs(shaped: &secant::text::ShapedText) -> Vec<f32> {
    shaped.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| g.1)).collect()
}

#[test]
fn mono_sets_ascii_on_an_exact_grid() {
    for (size, weight) in [(11.0, 400.0), (13.0, 400.0), (13.0, 700.0), (15.5, 500.0)] {
        let advance = mono_advance(size, weight).expect("a monospaced system font");
        let line = "Wii mm || {}[] -> 0O1lI";
        let shaped = shape_line_in(line, Font::Mono, size, weight);
        for (i, x) in xs(&shaped).iter().enumerate() {
            assert_eq!(*x, advance * i as f32, "column {i} at {size}/{weight}");
        }
        assert_eq!(shaped.width, advance * line.len() as f32);
        let ui_font = shape_line(line, size, weight);
        assert_ne!(ui_font.width, shaped.width, "the UI font is not the mono face");
    }
    // Bold is the same grid as regular: weights can mix in one line.
    assert_eq!(mono_advance(13.0, 400.0), mono_advance(13.0, 700.0));
}

#[test]
fn the_grid_path_draws_what_the_shaper_would() {
    let line = "pub fn grid(x: u32) -> Option<&'static str> { None } // ok";
    let spans = vec![Span::new(0..3).weight(700.0), Span::new(7..11).ink(Ink::Accent), Span::new(54..58).weight(500.0)];
    for size in [11.0, 13.0, 17.0] {
        let fast = shape_rich_line(line, &spans, Font::Mono, size, 400.0);
        let slow = shape_rich_line_shaper(line, &spans, Font::Mono, size, 400.0);
        assert_eq!(fast.width, slow.width);
        assert_eq!(fast.height, slow.height);
        assert_eq!(fast.runs.len(), slow.runs.len(), "runs split at the same spans");
        for (a, b) in fast.runs.iter().zip(&slow.runs) {
            assert_eq!(a.style, b.style);
            assert_eq!(a.coords, b.coords, "the same weight axes");
            assert_eq!(a.font.data.id(), b.font.data.id());
            assert_eq!(a.glyphs.len(), b.glyphs.len());
            for (g, h) in a.glyphs.iter().zip(&b.glyphs) {
                assert_eq!(g.0, h.0);
                assert!((g.1 - h.1).abs() < 1e-3 && (g.2 - h.2).abs() < 1e-3, "{g:?} vs {h:?}");
            }
        }
        assert_eq!(fast.edges.len(), slow.edges.len());
        for (a, b) in fast.edges.iter().zip(&slow.edges) {
            assert_eq!(a.byte, b.byte);
            assert!((a.x - b.x).abs() < 1e-3);
        }
    }
}

#[test]
fn spans_keep_kerning_and_set_their_own_weight() {
    // A span edge between a kerned pair does not break the kerning.
    let plain = shape_line("AVAV", 22.0, 400.0);
    let rich = shape_rich_line("AVAV", &[Span::new(1..2).ink(Ink::Accent)], Font::System, 22.0, 400.0);
    assert_eq!(xs(&plain), xs(&rich));
    assert_eq!(rich.runs.iter().map(|r| r.style).collect::<Vec<_>>(), [0, 1, 0]);
    // A weight span is drawn at that weight.
    let bold = shape_rich_line("a bold word", &[Span::new(2..6).weight(700.0)], Font::System, 13.0, 400.0);
    let styles: Vec<_> = bold.runs.iter().map(|r| (r.style, r.coords.clone())).collect();
    assert_eq!(styles.len(), 3);
    assert_ne!(styles[0].1, styles[1].1, "the span's run has its own weight axes");
    assert_eq!(styles[0].1, styles[2].1);
    assert!(bold.width > shape_line("a bold word", 13.0, 400.0).width);
}

#[test]
fn carets_and_hits_round_trip() {
    let line = "héllo wörld";
    let shaped = shape_line(line, 13.0, 400.0);
    let mut last = -1.0;
    for (byte, _) in line.char_indices().chain([(line.len(), ' ')]) {
        let x = caret_x(&shaped, byte);
        assert!(x > last, "carets move right: {byte}");
        last = x;
        assert_eq!(byte_at_x(&shaped, x), byte);
        assert_eq!(byte_at_x(&shaped, x + 0.2), byte, "a near miss still lands there");
    }
    assert_eq!(caret_x(&shaped, line.len()), shaped.width);
    // Hostile input lands somewhere sensible.
    assert_eq!(caret_x(&shaped, 2), caret_x(&shaped, 1), "inside a character: its start");
    assert_eq!(caret_x(&shaped, usize::MAX), shaped.width);
    assert_eq!(byte_at_x(&shaped, f32::NAN), 0);
    assert_eq!(byte_at_x(&shaped, -100.0), 0);
    assert_eq!(byte_at_x(&shaped, 1e9), line.len());
    assert_eq!(byte_at(&shaped, 1e9, f32::INFINITY), line.len());
    let empty = shape_line("", 13.0, 400.0);
    assert_eq!((caret_x(&empty, 3), byte_at_x(&empty, 5.0)), (0.0, 0));
}

#[test]
fn rich_text_draws_each_span_in_its_ink_with_backgrounds() {
    let line = "let x = 42;";
    let mut ui = Ui::new(theme(), move |_| {
        stack().size(300.0, 40.0).fill(Tok::Surface).child(
            rich_text(
                line,
                vec![
                    Span::new(0..3).ink(Paint::rgb8(255, 0, 0)),
                    Span::new(8..10).ink(Paint::rgb8(0, 255, 0)).background(Paint::rgb8(0, 0, 255)),
                ],
            )
            .font(Font::Mono)
            .offset(10.0, 5.0),
        )
    });
    ui.frame(300.0, 40.0, DT);
    assert_eq!(ui.stats().grid_shapes, ui.stats().shapes, "mono ASCII skips the shaper");
    let scene = ui.scene();
    let texts: Vec<_> = scene.texts().collect();
    assert_eq!(texts.len(), 1, "one element, one text");
    let t = texts[0];
    let colors: Vec<[f32; 4]> = t.shaped.runs.iter().map(|r| t.color_of(r.style, scene)).collect();
    assert_eq!(colors[0], [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(colors[1], t.color, "between spans: the element's ink");
    assert_eq!(colors[2], [0.0, 1.0, 0.0, 1.0]);
    let shaped = shape_line_in(line, Font::Mono, 13.0, 400.0);
    let bg = scene.quads().find(|q| q.color == [0.0, 0.0, 1.0, 1.0]).expect("the background");
    assert_eq!(bg.rect[0], 10.0 + caret_x(&shaped, 8));
    assert_eq!(bg.rect[0] + bg.rect[2], 10.0 + caret_x(&shaped, 10));
    assert_eq!(bg.rect[3], shaped.height, "a line high");
    let bg_at = scene.prims.iter().position(|p| matches!(p, secant::scene::Prim::Quad(q) if q.color == [0.0, 0.0, 1.0, 1.0]));
    let text_at = scene.prims.iter().position(|p| matches!(p, secant::scene::Prim::Text(_)));
    assert!(bg_at < text_at, "backgrounds go under the glyphs");
}

#[test]
fn changing_an_ink_does_not_reshape() {
    #[derive(Clone, Default)]
    struct Hot(bool);
    let mut ui = Ui::new(theme(), |cx| {
        let hot = cx.read::<Hot>().0;
        let ink = if hot { Paint::rgb8(255, 0, 0) } else { Paint::rgb8(0, 0, 255) };
        rich_text("fn shaped_once()", vec![Span::new(0..2).ink(ink)])
    });
    ui.frame(300.0, 40.0, DT);
    let before = ui.stats().shapes;
    assert_eq!(ui.stats().grid_shapes, 0, "the UI font goes through the shaper");
    let shaped = ui.scene().texts().next().unwrap().shaped.clone();
    ui.provide(Hot(true));
    ui.frame(300.0, 40.0, DT);
    assert_eq!(ui.stats().shapes, before);
    let after = ui.scene().texts().next().unwrap();
    assert!(std::rc::Rc::ptr_eq(&shaped, &after.shaped));
    assert_eq!(after.color_of(1, ui.scene()), [1.0, 0.0, 0.0, 1.0]);
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn hostile_spans_do_not_panic() {
    let line = "añb🙂c";
    let spans = vec![
        Span::new(5..2).ink(Ink::Accent),
        Span::new(2..3).weight(f32::NAN),
        Span::new(4..usize::MAX).italic().background(Tok::Raised),
        Span::new(usize::MAX..usize::MAX),
        Span::new(1..2).weight(-5.0),
    ];
    for font in [Font::System, Font::Mono] {
        let shaped = shape_rich_line(line, &spans, font, 13.0, 400.0);
        assert!(shaped.width > 0.0);
        let mut ui = Ui::new(theme(), {
            let spans = spans.clone();
            move |_| column().width(30.0).child(rich_text(line, spans.clone()).font(font).truncate())
        });
        ui.frame(30.0, 40.0, DT);
        ui.frame(30.0, 40.0, DT);
        assert!(ui.scene().texts().count() == 1);
    }
}
