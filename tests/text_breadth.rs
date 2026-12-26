//! Text breadth: alignment, line height, letter spacing, named families,
//! line limits and emoji.

use secant::prelude::*;
use secant::scene::Text;
use secant::text::{Font, LINE_HEIGHT, ShapedText, TextAlign, caret_x, shape_line};

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Light }
}

/// Lay `view` out in a 400 x 300 surface and return its texts.
fn texts(view: impl Fn() -> El + 'static) -> (Ui, Vec<Text>) {
    let mut ui = Ui::new(theme(), move |_| column().size(400.0, 300.0).align(Align::Start).child(view()).key("root"));
    ui.frame(400.0, 300.0, DT);
    let texts = ui.scene().texts().cloned().collect();
    (ui, texts)
}

fn one(view: impl Fn() -> El + 'static) -> Text {
    let (_, mut texts) = texts(view);
    assert_eq!(texts.len(), 1);
    texts.remove(0)
}

/// Each line's first glyph x, in the text's own space.
fn line_starts(shaped: &ShapedText) -> Vec<f32> {
    shaped
        .lines
        .iter()
        .map(|&[top, height]| {
            shaped
                .runs
                .iter()
                .flat_map(|r| r.glyphs.iter())
                .filter(|g| g.2 > top && g.2 <= top + height)
                .map(|g| g.1)
                .fold(f32::INFINITY, f32::min)
        })
        .collect()
}

fn glyph_xs(shaped: &ShapedText) -> Vec<f32> {
    shaped.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| g.1)).collect()
}

#[test]
fn lines_align_across_the_box() {
    let natural = shape_line("Centered", 13.0, 400.0).width;
    for (align, expected) in [
        (TextAlign::Start, 0.0),
        (TextAlign::Center, (300.0 - natural) / 2.0),
        (TextAlign::End, 300.0 - natural),
    ] {
        let t = one(move || text("Centered").width(300.0).text_align(align));
        let start = line_starts(&t.shaped)[0];
        assert!((start - expected).abs() < 0.01, "{align:?}: first glyph at {start}, expected {expected}");
        // Carets move with the glyphs.
        assert!((caret_x(&t.shaped, 0) - expected).abs() < 0.01, "{align:?}: caret");
        assert!((caret_x(&t.shaped, 8) - (expected + natural)).abs() < 0.01, "{align:?}: end caret");
    }
    // A text as wide as itself has nowhere to move.
    let t = one(|| text("Centered").text_align(TextAlign::End));
    assert!(line_starts(&t.shaped)[0] < 1.0, "only the rounding of its box");
}

#[test]
fn one_ui_keeps_each_style_apart() {
    // The same text in one `Ui` (one shaping cache) in different styles.
    let (_, t) = texts(|| {
        column()
            .child(text("Same").width(200.0).text_align(TextAlign::Center))
            .child(text("Same").width(200.0).text_align(TextAlign::End))
            .child(text("Same\nSame").line_height(1.0))
            .child(text("Same\nSame").line_height(3.0))
            .child(text("Same").letter_spacing(1.0))
            .child(text("Same").letter_spacing(4.0))
            .child(text("one two three four").width(60.0).max_lines(1))
            .child(text("one two three four").width(60.0).max_lines(2))
    });
    assert!(line_starts(&t[1].shaped)[0] > line_starts(&t[0].shaped)[0] + 50.0, "end is right of center");
    assert!(t[3].shaped.height > t[2].shaped.height * 2.5);
    assert!(t[5].shaped.width > t[4].shaped.width + 11.0);
    assert_eq!((t[6].shaped.lines.len(), t[7].shaped.lines.len()), (1, 2));
}

#[test]
fn wrapped_lines_align_one_by_one() {
    let words = "one two three four five six seven eight nine ten eleven twelve";
    let t = one(move || text(words).wrap().width(150.0).text_align(TextAlign::Center));
    assert!(t.shaped.lines.len() >= 3, "{} lines", t.shaped.lines.len());
    let starts = line_starts(&t.shaped);
    let left = one(move || text(words).wrap().width(150.0));
    assert_eq!(left.shaped.lines.len(), t.shaped.lines.len(), "alignment does not change the breaks");
    for (i, start) in starts.iter().enumerate() {
        assert!(*start > 0.5, "line {i} is centered, not left: {start}");
        assert!(*start < 75.0, "line {i} starts in the left half: {start}");
    }
    let ends = one(move || text(words).wrap().width(150.0).text_align(TextAlign::End));
    for (i, (c, e)) in starts.iter().zip(line_starts(&ends.shaped)).enumerate() {
        assert!(e > *c, "line {i}: end-aligned is right of centered");
    }
}

#[test]
fn line_height_sets_the_distance_between_baselines() {
    let words = "one two three four five six seven eight nine ten eleven twelve";
    let (ui, _) = texts(move || text(words).wrap().width(120.0).line_height(2.0).key("t"));
    let tall = ui.scene().texts().next().unwrap().shaped.clone();
    let lines = tall.lines.len();
    assert!(lines >= 3);
    for pair in tall.lines.windows(2) {
        assert!((pair[1][0] - pair[0][0] - 26.0).abs() < 0.01, "13pt at 2x: {pair:?}");
    }
    let rect = ui.rect_of("root/t").unwrap();
    assert_eq!(rect[3], (26.0 * lines as f32).ceil(), "the box is as tall as its lines");
    let plain = one(move || text(words).wrap().width(120.0));
    let step = plain.shaped.lines[1][0] - plain.shaped.lines[0][0];
    assert!((step - 13.0 * LINE_HEIGHT).abs() < 0.01, "default step {step}");
    // Hostile values keep the default.
    for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
        let t = one(move || text(words).wrap().width(120.0).line_height(bad));
        assert_eq!(t.shaped.lines, plain.shaped.lines, "line_height({bad})");
    }
}

#[test]
fn letter_spacing_adds_after_every_character() {
    let plain = one(|| text("abcd"));
    let spaced = one(|| text("abcd").letter_spacing(3.0));
    let (a, b) = (glyph_xs(&plain.shaped), glyph_xs(&spaced.shaped));
    for i in 1..4 {
        let gap = (b[i] - b[i - 1]) - (a[i] - a[i - 1]);
        assert!((gap - 3.0).abs() < 0.01, "gap {i}: {gap}");
    }
    assert!(spaced.shaped.width > plain.shaped.width + 8.9);
    // Mono with spacing leaves the grid for the shaper, which spaces it.
    let (ui, mono) = texts(|| text("abcd").font(Font::Mono).letter_spacing(2.0));
    assert_eq!(ui.stats().grid_shapes, 0, "spacing is not on the grid");
    let (_, grid) = texts(|| text("abcd").font(Font::Mono));
    let (m, g) = (glyph_xs(&mono[0].shaped), glyph_xs(&grid[0].shaped));
    assert!(((m[1] - m[0]) - (g[1] - g[0]) - 2.0).abs() < 0.01);
    let tight = one(|| text("abcd").letter_spacing(-1.0));
    assert!(tight.shaped.width < plain.shaped.width);
}

#[test]
fn a_named_family_is_used_and_a_missing_one_falls_back() {
    // One `Ui`, so one font context: the same font is the same blob.
    let face = |family: Option<&'static str>| match family {
        Some(name) => text("Handgloves").font(Font::Family(name)),
        None => text("Handgloves"),
    };
    let (_, t) = texts(move || {
        column().child(face(None)).child(face(Some("No Such Family 4f2a"))).child(face(Some("Georgia")))
    });
    let id = |t: &Text| t.shaped.runs[0].font.data.id();
    let (system, missing, georgia) = (&t[0], &t[1], &t[2]);
    assert_eq!(id(missing), id(system), "falls back to the UI font");
    assert_eq!(missing.shaped.width, system.shaped.width);
    if cfg!(target_os = "macos") {
        assert_ne!(id(georgia), id(system), "Georgia is its own font");
        assert_ne!(georgia.shaped.width, system.shaped.width);
        // Characters the family lacks still draw.
        let mixed = one(|| text("Ab \u{4e2d}\u{6587}").font(Font::Family("Georgia")));
        let glyphs: usize = mixed.shaped.runs.iter().map(|r| r.glyphs.len()).sum();
        assert!(mixed.shaped.runs.len() >= 2, "a fallback run for the CJK");
        assert!(mixed.shaped.runs.iter().all(|r| r.glyphs.iter().all(|g| g.0 != 0)), "no missing-glyph boxes");
        assert!(glyphs >= 5);
    }
}

#[test]
fn max_lines_cuts_with_an_ellipsis() {
    let words = "one two three four five six seven eight nine ten eleven twelve thirteen";
    let (ui, t) = texts(move || text(words).width(120.0).max_lines(2).key("t"));
    let shaped = &t[0].shaped;
    assert_eq!(shaped.lines.len(), 2);
    assert!(shaped.shown.ends_with('…'), "{:?}", shaped.shown);
    let kept = shaped.shown.trim_end_matches('…');
    assert!(words.starts_with(kept), "a prefix of the text: {kept:?}");
    let full = one(move || text(words).wrap().width(120.0));
    assert!(full.shaped.lines.len() > 2);
    assert_eq!(ui.rect_of("root/t").unwrap()[3], (shaped.lines[1][0] + shaped.lines[1][1]).ceil(), "two lines tall");
    // As much as fits: one more word would take a third line.
    let next = words[kept.len()..].split_whitespace().next().unwrap();
    let longer = format!("{kept} {next}…");
    let over = one(move || text(longer.clone()).wrap().width(120.0));
    assert!(over.shaped.lines.len() > 2 || kept.len() + 1 + next.len() > words.len(), "nothing more fits");

    let token = one(|| text("UnbrokenLongTitle".repeat(10)).width(92.).max_lines(3).text_align(TextAlign::Center));
    assert_eq!(token.shaped.lines.len(), 3);
    assert!(token.shaped.shown.ends_with('…'));
    assert!(token.shaped.width <= 92.);

    // Text within the limit is untouched.
    let short = one(|| text("one two").width(120.0).max_lines(2));
    assert_eq!(short.shaped.shown, "one two");
    // Hard line breaks count as lines.
    let broken = one(|| text("first\nsecond\nthird").max_lines(2));
    assert_eq!(broken.shaped.lines.len(), 2);
    assert_eq!(broken.shaped.shown, "first\nsecond…");
    // 0 is no limit.
    let open = one(move || text(words).width(120.0).max_lines(0).wrap());
    assert_eq!(open.shaped.lines.len(), full.shaped.lines.len());
    // Aligned and clamped together.
    let both = one(move || text(words).width(120.0).max_lines(1).text_align(TextAlign::End));
    assert_eq!(both.shaped.lines.len(), 1);
    let end = both.shaped.edges.iter().map(|e| e.x).fold(0.0, f32::max);
    assert!((end - 120.0).abs() < 1.0, "the cut line ends at the right edge: {end}");
}

#[test]
fn emoji_draw_in_color() {
    let t = one(|| text("ok \u{1F600}").font_size(24.0));
    let glyphs: Vec<_> = t.shaped.runs.iter().flat_map(|r| r.glyphs.iter()).collect();
    assert_eq!(glyphs.len(), 4, "the emoji is one glyph");
    assert!(t.shaped.runs.len() >= 2, "the emoji comes from its own font");
    if !cfg!(target_os = "macos") {
        return;
    }
    for scale in [1.0, 2.0] {
        for opacity in [1.0, 0.5] {
            let mut ui = Ui::new(theme(), move |_| {
                stack()
                    .fill_width()
                    .fill_height()
                    .fill(Paint::rgb8(255, 255, 255))
                    .child(text("ok \u{1F600}").font_size(24.0).ink(Paint::rgb8(0, 0, 0)).opacity(opacity).offset(4.0, 4.0))
            });
            ui.frame(100.0, 40.0, DT);
            let image = secant::gpu::snapshot(ui.scene(), 100.0, 40.0, scale).expect("a GPU is available");
            // The grin is yellow: no black ink and no white page makes it.
            let mut yellow = 0;
            let mut strongest = 0;
            for y in 0..image.height {
                for x in 0..image.width {
                    let [r, g, b, _] = image.pixel(x, y);
                    let chroma = r.max(g).max(b) as i32 - r.min(g).min(b) as i32;
                    strongest = strongest.max(chroma);
                    if r > 150 && g > 100 && (b as i32) < r as i32 - 80 {
                        yellow += 1;
                    }
                }
            }
            let face = (24.0 * scale) as i32;
            assert!(yellow > face * face / 4, "{scale}x at {opacity}: {yellow} yellow pixels");
            if opacity < 1.0 {
                assert!(strongest < 180, "half opacity lets the white through: chroma {strongest}");
            } else {
                assert!(strongest > 180, "full color: chroma {strongest}");
            }
        }
    }
}

#[test]
fn hostile_styles_do_not_panic() {
    let long = "x".repeat(3000);
    for (i, view) in [
        Box::new(|_: &mut Cx| text("").text_align(TextAlign::Center).width(100.0)) as Box<dyn Fn(&mut Cx) -> El>,
        Box::new(|_: &mut Cx| text("abc").letter_spacing(f32::INFINITY)),
        Box::new(|_: &mut Cx| text("abc").letter_spacing(-1e9)),
        Box::new(|_: &mut Cx| text("abc").letter_spacing(1e30).wrap()),
        Box::new(|_: &mut Cx| text("abc").line_height(1e30)),
        Box::new(|_: &mut Cx| text("abc").max_lines(u32::MAX)),
        Box::new(|_: &mut Cx| text("\n\n\n\n").max_lines(1)),
        Box::new(|_: &mut Cx| text("…").max_lines(1).width(0.0)),
        Box::new(move |_: &mut Cx| text(long.clone()).max_lines(3).width(1.0)),
        Box::new(|_: &mut Cx| text("abc").font(Font::Family(""))),
        Box::new(|_: &mut Cx| text("abc").font(Font::Family("\0\u{FFFF}"))),
        Box::new(|_: &mut Cx| text("e\u{301}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} ok").max_lines(1).width(10.0).text_align(TextAlign::End)),
        Box::new(|_: &mut Cx| text("abc").truncate().text_align(TextAlign::Center).width(1e9)),
        Box::new(|cx: &mut Cx| field(cx.state("v", String::new)).line_height(f32::NAN).letter_spacing(f32::NAN)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut ui = Ui::new(theme(), move |cx| column().size(400.0, 300.0).child(view(cx)));
        ui.frame(400.0, 300.0, DT);
        ui.frame(400.0, 300.0, DT);
        let _ = i;
    }
}


/// Justified lines end at the width, the last of a paragraph where its
/// words do, and carets stand between the words as drawn.
#[test]
fn justified_lines_fill_the_width() {
    const WORDS: &str = "The quick brown fox jumps over the lazy dog and runs through the wood\nThen it rests";
    let view = |align: TextAlign| {
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Light }, move |_| {
            column().padding(10.0).child(text(WORDS).wrap().width(180.0).text_align(align))
        });
        ui.frame(200.0, 160.0, 0.016);
        if let (Some(out), TextAlign::Justify) = (std::env::var_os("SECANT_PICTURES"), align) {
            secant::gpu::snapshot(ui.scene(), 200.0, 160.0, 2.0).unwrap().write_png(std::path::Path::new(&out).join("justified.png")).unwrap();
        }
        ui.scene().texts().next().unwrap().shaped.clone()
    };
    let (start, full) = (view(TextAlign::Start), view(TextAlign::Justify));
    assert_eq!(start.lines, full.lines, "it breaks where it would");
    let right = |shaped: &secant::text::ShapedText, line: usize| {
        let mut end = 0.0_f32;
        // Without the space the line broke at, which hangs.
        let text = shaped.shown.trim_end();
        for (at, c) in text.char_indices().filter(|(_, c)| !c.is_whitespace()) {
            shaped.range_rects(at..at + c.len_utf8(), |on, r| if on == line { end = end.max(r[0] + r[2]) });
        }
        end
    };
    let lines = full.lines.len();
    assert!(lines >= 4);
    let ends_paragraph = |line| line == lines - 1 || line == lines - 2;
    for line in 0..lines {
        let (was, is) = (right(&start, line), right(&full, line));
        if ends_paragraph(line) {
            assert!((was - is).abs() < 0.01, "line {line} ends its paragraph: {was} and {is}");
        } else {
            assert!(was < 179.0 && (is - 180.0).abs() < 0.6, "line {line} reaches {is}, was {was}");
        }
    }
    // The glyphs are where the carets say: the first line's last letter is
    // near the width (the space it broke at hangs past it).
    let letters = full.runs.iter().flat_map(|r| r.glyphs.iter()).filter(|g| g.2 < full.lines[0][1] && g.1 < 179.0);
    let last = letters.map(|g| g.1).fold(0.0, f32::max);
    assert!(last > right(&start, 0).max(165.0), "{last}");
}
