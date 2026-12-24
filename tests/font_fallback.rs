//! macOS font coverage at the shaping, field and rendering boundaries.
#![cfg(target_os = "macos")]

use secant::prelude::*;
use secant::text::{Font, GlyphRun, ShapedText, Span, caret_x, shape_line, shape_rich_line};
use skrifa::{FontRef, MetadataProvider, string::StringId};

const TITLE: &str = "Sign in ・ Example Account";
const MIXED: &str = "Sign in ・ 漢あ العربية हिन्दी 😀 ❤️ e\u{301} ─ ╬";

fn face(run: &GlyphRun) -> FontRef<'_> {
    FontRef::from_index(run.font.data.data(), run.font.index).unwrap()
}

fn report(line: &ShapedText) -> bool {
    let mut covered = !line.runs.is_empty();
    for run in &line.runs {
        let name = face(run).localized_strings(StringId::FAMILY_NAME).english_or_first().unwrap().to_string();
        let ids: Vec<_> = run.glyphs.iter().map(|g| g.0).collect();
        eprintln!("{:?} {name} {ids:?}", line.shown);
        covered &= !ids.contains(&0);
    }
    covered
}

#[test]
fn system_fallback_covers_the_actual_cluster() {
    let mut covered = true;
    for s in [TITLE, "– · • |", "A「。漢あア」", "العربية", "हिन्दी", "😀", "❤️", "☺︎", "→ ⇧ ─ ╬ ✦", "e\u{301}", MIXED]
    {
        covered &= report(&shape_line(s, 12.0, 500.0));
    }
    let missing = shape_line("\u{10fffd}", 12.0, 500.0);
    assert!(!report(&missing), "retain the missing glyph for the renderer");
    assert!(covered, "some readable clusters reached the renderer as .notdef");

    let line = shape_line(TITLE, 12.0, 500.0);
    let prefix = shape_line("Sign in ", 12.0, 500.0);
    assert_eq!(line.shown, TITLE);
    // A fallback font can change the baseline of the entire line. The
    // original prefix must keep its glyphs and horizontal positions.
    let horizontal = |r: &GlyphRun| r.glyphs.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>();
    assert_eq!(horizontal(&line.runs[0]), horizontal(&prefix.runs[0]));
    let dot = line
        .runs
        .iter()
        .find(|r| face(r).charmap().map('・').is_some_and(|id| id.to_u32() != 0 && r.glyphs.iter().any(|g| g.0 == id.to_u32())))
        .expect("the chosen face maps the actual separator to the drawn glyph");
    assert!(face(&line.runs[0]).charmap().map('・').is_none_or(|id| id.to_u32() == 0));
    assert!(dot.glyphs.iter().all(|g| g.0 != 0));
    let rich = shape_rich_line(TITLE, &[Span::new(8..11).font(Font::Family("Georgia"))], Font::Mono, 12.0, 500.0);
    assert!(report(&rich));
    assert!(rich.runs.iter().any(|r| r.style == 1));
}

fn theme(appearance: Appearance) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance }
}

#[test]
fn field_and_label_agree_after_editing() {
    let mut ui = Ui::new(theme(Appearance::Light), |cx| {
        let value = cx.state("url", String::new);
        column().child(field(value).width(300.0).label("Address")).child(text(TITLE))
    });
    ui.frame(340.0, 90.0, 0.0);
    let (x, y) = ui.find_label("Address").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.input(Input::Commit { text: TITLE.into() });
    ui.frame(340.0, 90.0, 0.0);
    let mut count = 0;
    for t in ui.scene().texts().filter(|t| t.shaped.shown == TITLE) {
        assert!(report(&t.shaped));
        assert!((caret_x(&t.shaped, TITLE.len()) - t.shaped.width).abs() < 0.01);
        count += 1;
    }
    assert_eq!(count, 2);
}

#[cfg(feature = "gpu")]
#[test]
fn narrow_mixed_title_draws_a_dot_and_measures_the_ellipsis() {
    let mut gpu = secant::gpu::Headless::new().expect("a GPU");
    for (appearance, bg, fg) in [(Appearance::Dark, 20, 235), (Appearance::Light, 245, 25)] {
        let mut ui = Ui::new(theme(appearance), move |_| {
            stack()
                .size(120.0, 36.0)
                .fill(Paint::rgb8(bg, bg, bg))
                .child(text(MIXED).font_size(12.0).weight(500.0).ink(Paint::rgb8(fg, fg, fg)).width(92.0).truncate().offset(4.0, 6.0))
        });
        ui.frame(120.0, 36.0, 0.0);
        let t = ui.scene().texts().next().unwrap();
        let s = &t.shaped;
        assert!(s.shown.starts_with("Sign in ・") && s.shown.ends_with('…'), "{}", s.shown);
        let covered = report(s);
        assert!(s.width <= 92.5);
        assert!((shape_line(&s.shown, 12.0, 500.0).width - s.width).abs() < 0.01);
        assert!((s.width - caret_x(s, s.shown.len())).abs() < 0.01);
        let ellipsis = shape_line("…", 12.0, 500.0);
        let &(id, x, _) = s.runs.last().unwrap().glyphs.last().unwrap();
        assert_eq!(id, ellipsis.runs[0].glyphs[0].0);
        assert!((x + ellipsis.width - s.width).abs() < 0.1, "drawn advance must end at the measured width");
        let image = gpu.render(ui.scene(), 120.0, 36.0, 2.0).unwrap();
        let at = |byte| ((t.origin[0] + caret_x(s, byte)) * 2.0).round() as usize;
        let rows = image
            .rgba
            .chunks_exact(image.width as usize * 4)
            .filter(|row| (at(8)..at(11)).any(|x| row[x * 4 + 1].abs_diff(bg) > 35))
            .count();
        assert!((1..=9).contains(&rows), "a small dot should cover a few rows at 2x, got {rows}");
        assert!(covered);
    }
}

#[cfg(feature = "gpu")]
#[test]
fn unsupported_character_leaves_a_quiet_hollow_box() {
    let mut gpu = secant::gpu::Headless::new().expect("a GPU");
    for (appearance, bg, fg) in [(Appearance::Dark, 0, 255), (Appearance::Light, 255, 0)] {
        let mut ui = Ui::new(theme(appearance), move |_| {
            stack()
                .size(60.0, 40.0)
                .fill(Paint::rgb8(bg, bg, bg))
                .child(text("\u{10fffd}").font_size(20.0).ink(Paint::rgb8(fg, fg, fg)).offset(5.0, 5.0))
        });
        ui.frame(60.0, 40.0, 0.0);
        let image = gpu.render(ui.scene(), 60.0, 40.0, 2.0).unwrap();
        let contrast = |x, y| image.pixel(x, y)[1].abs_diff(bg);
        let mut ink = Vec::new();
        for y in 0..image.height {
            for x in 0..image.width {
                if contrast(x, y) > 20 {
                    ink.push((x, y));
                }
            }
        }
        let &(left, top) = ink.first().expect("visible placeholder");
        let &(right, bottom) = ink.last().unwrap();
        assert!(right > left + 4 && bottom > top + 4);
        // A vertical cut through a hollow box crosses exactly two strokes.
        let middle = (left + right) / 2;
        let strokes = (top..=bottom).filter(|&y| contrast(middle, y) > 20 && (y == top || contrast(middle, y - 1) <= 20)).count();
        assert_eq!(strokes, 2, "striped missing glyph");
        assert!(ink.contains(&(middle, top)) && ink.contains(&(middle, bottom)));
        assert!(ink.contains(&(left, (top + bottom) / 2)) && ink.contains(&(right, (top + bottom) / 2)));
        assert!(!ink.contains(&(middle, (top + bottom) / 2)));
        assert!(ink.iter().all(|&(x, y)| contrast(x, y) < 220), "subdued ink");
    }
}

#[test]
fn identical_titles_do_not_repeat_fallback_on_rebuild() {
    #[derive(Clone, Default)]
    struct Tick(u32);
    let mut ui = Ui::new(theme(Appearance::Dark), |cx| {
        let _ = cx.read::<Tick>();
        column().child(text(TITLE).width(110.0).truncate())
    });
    ui.frame(120.0, 36.0, 0.0);
    let first = ui.scene().texts().next().unwrap().shaped.clone();
    let before = ui.stats();
    let start = std::time::Instant::now();
    for _ in 0..100 {
        ui.update::<Tick>(|t| t.0 += 1);
        ui.frame(120.0, 36.0, 0.0);
    }
    assert!(ui.stats().builds >= before.builds + 100);
    assert_eq!(ui.stats().shapes, before.shapes);
    eprintln!("100 warm rebuilds: {:?}", start.elapsed());
    let cached = &ui.scene().texts().next().unwrap().shaped;
    assert!(std::rc::Rc::ptr_eq(&first, cached));
    assert!(cached.shown.contains('・'));
    assert!(report(cached), "the cached line must keep the resolved separator");
}
