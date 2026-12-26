//! Wrapped rich text for measuring, and spans that change the face or draw
//! a line.

use secant::prelude::*;
use secant::scene::Prim;
use secant::text::{Font, Span, caret_x, mono_advance, shape_rich_line, shape_rich_wrapped};

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

const PROSE: &str = "Wrapped rich text breaks at word boundaries the way the element does, with bold and code inside.";

fn prose_spans() -> Vec<Span> {
    vec![Span::new(75..79).weight(700.0), Span::new(84..88).font(Font::Mono)]
}

#[test]
fn shape_rich_wrapped_breaks_where_the_element_does() {
    let width = 180.0;
    let wrapped = shape_rich_wrapped(PROSE, &prose_spans(), Font::System, 13.0, 400.0, width);
    assert!(wrapped.lines.len() >= 3, "it wraps: {} lines", wrapped.lines.len());
    assert!(wrapped.width <= width + 0.5, "no line is wider than the width: {}", wrapped.width);
    let one = shape_rich_line(PROSE, &prose_spans(), Font::System, 13.0, 400.0);
    assert_eq!(one.lines.len(), 1);
    assert!(wrapped.height > one.height * 2.5);
    // Where each line starts, in bytes, against the element in a box that wide.
    let starts = |shaped: &secant::text::ShapedText| -> Vec<u32> {
        (0..shaped.lines.len() as u32)
            .map(|line| shaped.edges.iter().filter(|e| e.line == line).map(|e| e.byte).min().unwrap())
            .collect()
    };
    let mut ui = Ui::new(theme(), move |_| column().child(rich_text(PROSE, prose_spans()).wrap().width(width)));
    ui.frame(400.0, 300.0, DT);
    let drawn = ui.scene().texts().next().unwrap().shaped.clone();
    assert_eq!(starts(&wrapped), starts(&drawn));
    assert_eq!(wrapped.height, drawn.height);
}

#[test]
fn a_span_can_be_set_in_another_face() {
    let size = 13.0;
    let line = "iiii mmmm iiii";
    let plain = shape_rich_line(line, &[], Font::System, size, 400.0);
    let code = shape_rich_line(line, &[Span::new(5..9).font(Font::Mono)], Font::System, size, 400.0);
    let advance = mono_advance(size, 400.0).expect("a monospaced system font");
    let w = |s: &secant::text::ShapedText, a, b| caret_x(s, b) - caret_x(s, a);
    assert!((w(&code, 5, 9) - 4.0 * advance).abs() < 0.01, "the span is on the mono grid: {}", w(&code, 5, 9));
    assert!((w(&plain, 5, 9) - 4.0 * advance).abs() > 1.0, "the UI font is not");
    assert!((w(&code, 0, 4) - w(&plain, 0, 4)).abs() < 0.01, "the rest keeps its face");
    let runs: Vec<u32> = code.runs.iter().map(|r| r.style).collect();
    assert!(runs.contains(&1), "the span is its own run: {runs:?}");
    // Mono text with a mono span stays on the grid path; a system-face span
    // inside mono text does not.
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(rich_text("let a = 1;", vec![Span::new(0..3).font(Font::Mono)]).font(Font::Mono))
            .child(rich_text("let b = 2;", vec![Span::new(0..3).font(Font::System)]).font(Font::Mono))
    });
    ui.frame(300.0, 100.0, DT);
    assert_eq!(ui.stats().grid_shapes, 1, "{:?}", ui.stats());
}

fn decorated(spans: Vec<Span>) -> Ui {
    let mut ui = Ui::new(theme(), move |_| {
        stack().size(300.0, 40.0).fill(Tok::Surface).child(rich_text("read the docs now", spans.clone()).offset(10.0, 5.0))
    });
    ui.frame(300.0, 40.0, DT);
    ui
}

#[test]
fn underline_and_strikethrough_are_lines_at_the_fonts_positions() {
    let red = [1.0, 0.0, 0.0, 1.0];
    let green = [0.0, 1.0, 0.0, 1.0];
    let ui = decorated(vec![
        Span::new(5..8).underline(Paint::rgb8(255, 0, 0)),
        Span::new(13..17).ink(Paint::rgb8(0, 255, 0)).strikethrough(),
    ]);
    let scene = ui.scene();
    let shaped = shape_rich_line("read the docs now", &[], Font::System, 13.0, 400.0);
    let d = shaped.decorations[0];
    let under = scene.quads().find(|q| q.color == red).expect("the underline");
    assert_eq!(under.rect[0], 10.0 + caret_x(&shaped, 5));
    assert_eq!(under.rect[0] + under.rect[2], 10.0 + caret_x(&shaped, 8));
    assert!(under.rect[1] - 5.0 > d.baseline, "below the baseline: {} vs {}", under.rect[1] - 5.0, d.baseline);
    assert!(under.rect[1] - 5.0 < shaped.height, "inside the line");
    assert!(under.rect[3] > 0.0 && under.rect[3] < 3.0, "a thin line: {}", under.rect[3]);
    let strike = scene.quads().find(|q| q.color == green).expect("the strikethrough, in the span's ink");
    assert_eq!(strike.rect[0], 10.0 + caret_x(&shaped, 13));
    let y = strike.rect[1] - 5.0;
    assert!(y < d.baseline && y > d.baseline - 13.0 * 0.6, "through the lowercase: {y} vs baseline {}", d.baseline);
    let at = |color| scene.prims.iter().position(|p| matches!(p, Prim::Quad(q) if q.color == color));
    let text_at = scene.prims.iter().position(|p| matches!(p, Prim::Text(_)));
    assert!(at(green) > text_at, "a strikethrough goes over the glyphs");
}

#[test]
fn a_decoration_follows_its_span_across_lines() {
    let text = "one two three four five six seven";
    let mut ui = Ui::new(theme(), move |_| {
        column().child(rich_text(text, vec![Span::new(4..27).underline(Paint::rgb8(255, 0, 0))]).wrap().width(70.0))
    });
    ui.frame(300.0, 200.0, DT);
    let scene = ui.scene();
    let shaped = scene.texts().next().unwrap().shaped.clone();
    let lines: Vec<f32> = scene.quads().filter(|q| q.color == [1.0, 0.0, 0.0, 1.0]).map(|q| q.rect[1]).collect();
    assert!(shaped.lines.len() >= 3);
    assert!(lines.len() >= 3, "one underline per line the span is on: {lines:?}");
    assert!(lines.windows(2).all(|w| w[1] > w[0]), "each on its own line: {lines:?}");
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

/// The single underline of "docs" (bytes 9..13), and the pieces a styled
/// one draws there: quads and wave tiles (rect, clip).
type Tiles = Vec<([f32; 4], Option<[f32; 4]>)>;

fn styled(style: LineStyle) -> ([f32; 4], Vec<[f32; 4]>, Tiles) {
    let single = decorated(vec![Span::new(9..13).underline(Paint::rgb8(255, 0, 0))]);
    let line = single.scene().quads().find(|q| q.color == RED).unwrap().rect;
    let ui = decorated(vec![Span::new(9..13).underline_style(Paint::rgb8(255, 0, 0), style)]);
    let quads = ui.scene().quads().filter(|q| q.color == RED).map(|q| q.rect).collect();
    let waves = ui
        .scene()
        .prims
        .iter()
        .filter_map(|p| match p {
            Prim::Vector(v) if v.color == RED => Some((v.rect, v.clip.map(|c| c.rect))),
            _ => None,
        })
        .collect();
    (line, quads, waves)
}

#[test]
fn underlines_come_double_dotted_dashed_and_curly() {
    let (line, quads, waves) = styled(LineStyle::Single);
    assert_eq!((quads, waves.len()), (vec![line], 0));
    let [x, y, w, t] = line;
    let end = x + w;

    let (_, quads, _) = styled(LineStyle::Double);
    assert_eq!(quads, vec![line, [x, y + 2.0 * t, w, t]], "a second line a thickness below the gap");

    for (style, on, off) in [(LineStyle::Dotted, t, t), (LineStyle::Dashed, 3.0 * t, 2.0 * t)] {
        let (_, quads, waves) = styled(style);
        assert!(waves.is_empty());
        assert!(quads.len() >= 3, "{style:?}: {quads:?}");
        assert_eq!(quads[0][0], x, "{style:?} starts where the line does");
        for pair in quads.windows(2) {
            assert!((pair[1][0] - pair[0][0] - (on + off)).abs() < 1e-3, "{style:?}: evenly spaced");
        }
        for q in &quads[..quads.len() - 1] {
            assert!((q[2] - on).abs() < 1e-3 && q[1] == y && q[3] == t, "{style:?}: {q:?}");
        }
        let last = quads.last().unwrap();
        assert!(last[0] + last[2] <= end + 1e-3 && last[0] + on + off >= end - 1e-3, "{style:?} stops at the line's end: {last:?}");
    }

    let (_, quads, waves) = styled(LineStyle::Curly);
    assert!(quads.is_empty());
    assert!(waves.len() >= 2, "{waves:?}");
    assert_eq!(waves[0].0[0], x);
    let middle = y + t / 2.0;
    for (i, (tile, clip)) in waves.iter().enumerate() {
        // Thicknesses are kept to 1/64 px, so waves are shared.
        assert!((tile[2] - 6.0 * t).abs() < 0.05 && (tile[3] - 3.0 * t).abs() < 0.03, "a 6t period, 3t high: {tile:?} for {t}");
        assert!((tile[1] + tile[3] / 2.0 - middle).abs() < 1e-3, "centered on the line");
        if i > 0 {
            assert!((tile[0] - waves[i - 1].0[0] - tile[2]).abs() < 1e-3, "tiles touch");
        }
        let last = i + 1 == waves.len();
        assert!(tile[0] < end);
        if last {
            assert!(tile[0] + tile[2] > end - 1e-3);
            let clip = clip.expect("the last tile is cut");
            assert!((clip[0] + clip[2] - end).abs() < 1e-3 && clip[0] <= tile[0], "at the line's end: {clip:?}");
        } else {
            assert!(clip.is_none(), "whole tiles are not cut");
        }
    }
}

#[test]
fn a_line_element_draws_its_fill_as_a_styled_line() {
    let mut ui = Ui::new(theme(), |_| {
        stack()
            .size(200.0, 40.0)
            .child(el().size(100.0, 2.0).offset(10.0, 10.0).fill(Paint::rgb8(255, 0, 0)).line_style(LineStyle::Dashed))
            .child(el().size(100.0, 2.0).offset(10.0, 20.0).fill(Paint::rgb8(255, 0, 0)))
    });
    ui.frame(200.0, 40.0, DT);
    let quads: Vec<[f32; 4]> = ui.scene().quads().filter(|q| q.color == RED).map(|q| q.rect).collect();
    let dashes: Vec<_> = quads.iter().filter(|r| r[1] == 10.0).collect();
    assert_eq!(dashes.len(), 10, "6 on, 4 off across 100: {dashes:?}");
    assert_eq!(*dashes[1], [20.0, 10.0, 6.0, 2.0]);
    assert_eq!(quads.iter().filter(|r| r[1] == 20.0).collect::<Vec<_>>(), [&[10.0, 20.0, 100.0, 2.0]], "plain stays one quad");
}

#[cfg(feature = "gpu")]
#[test]
fn a_curly_line_waves_without_gaps_and_stops_at_its_end() {
    // 3 thick, so the wave is 18 long and swings 3 either side of y 31.5.
    let mut ui = Ui::new(theme(), |_| {
        stack()
            .size(200.0, 60.0)
            .child(el().size(200.0, 60.0).fill(Paint::rgb8(0, 0, 0)))
            .child(el().size(100.0, 3.0).offset(10.0, 30.0).fill(Paint::rgb8(255, 255, 255)).line_style(LineStyle::Curly))
    });
    ui.frame(200.0, 60.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 200.0, 60.0, 1.0).expect("a GPU is available");
    let lit = |x: u32, y: u32| image.pixel(x, y)[1] > 128;
    let column = |x: u32| (20..44).filter(|&y| lit(x, y)).collect::<Vec<u32>>();
    for x in 11..109 {
        assert!(!column(x).is_empty(), "no gap at x {x}");
    }
    let mean = |x: u32| {
        let c = column(x);
        c.iter().sum::<u32>() as f32 / c.len() as f32
    };
    // Crests a quarter period in (above) and three quarters (below).
    for period in 0..5 {
        let x0 = 10 + 18 * period;
        assert!(mean(x0 + 4) < 30.5, "period {period} rises: {}", mean(x0 + 4));
        assert!(mean(x0 + 13) > 32.5, "period {period} falls: {}", mean(x0 + 13));
    }
    for x in 111..130 {
        assert!(column(x).is_empty(), "nothing past the end at x {x}: {:?}", column(x));
    }
    for x in 0..9 {
        assert!(column(x).is_empty(), "nothing before the start");
    }
}

/// A curly line is one line: it is not thinner where its waves meet.
#[test]
fn a_curly_line_has_no_notches() {
    let mut gpu = secant::gpu::Headless::new().expect("a GPU is available");
    for (size, scale) in [(16.0f32, 3.0f32), (13.0, 2.0), (40.0, 2.0), (17.0, 1.5)] {
        let mut ui = Ui::new(theme(), move |_| {
            let line = Span::new(0..40).underline_style(Paint::white(1.0), secant::text::LineStyle::Curly);
            stack().fill_width().fill_height().fill(Paint::rgb8(0, 0, 0)).child(rich_text(" ".repeat(40), vec![line]).font(Font::Mono).font_size(size).offset(10.0, 10.0))
        });
        ui.frame(200.0, 80.0, DT);
        let image = gpu.render(ui.scene(), 200.0, 80.0, scale).unwrap();
        let column = |x: u32| (0..image.height).map(|y| image.pixel(x, y)[0] as f32 / 255.0).sum::<f32>();
        // It crosses its middle going up where two waves meet and going
        // down half way between: both are as thick.
        let wave = 6.0 * (ui.scene().texts().next().unwrap().shaped.decorations[0].underline[1] * 64.0).round() / 64.0;
        let thinnest = |x: f32| ((x * scale) as i32 - 2..=(x * scale) as i32 + 1).map(|x| column(x as u32)).fold(f32::INFINITY, f32::min);
        for k in 1..4 {
            let (up, down) = (thinnest(10.0 + k as f32 * wave), thinnest(10.0 + (k as f32 + 0.5) * wave));
            assert!(up > 0.88 * down, "{size} at {scale}x, wave {k}: {up} where two meet, {down} between");
        }
    }
}
