//! Text on iOS, where fonts are opened one by one and some glyphs are
//! CoreText's to draw. Runs in a simulator:
//!
//!   CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn booted" \\
//!     cargo test --target aarch64-apple-ios-sim --test ios_text
#![cfg(target_os = "ios")]

use secant::gpu::{Image, snapshot};
use secant::prelude::*;
use secant::text::{Font, shape_line, shape_line_in};

/// "Hamburgefonstiv 123" as CoreText sets it on iOS 27: size, its width in
/// SF Mono, and in SF at UIFont's nine weights, ultra light to black.
const CORETEXT: [(f32, f32, [f32; 9]); 5] = [
    (11.0, 129.2, [106.99, 108.07, 110.29, 111.99, 115.00, 117.20, 120.21, 124.60, 128.43]),
    (13.0, 152.69, [123.55, 124.82, 127.44, 129.45, 133.02, 135.61, 139.17, 144.36, 148.89]),
    (17.0, 199.67, [155.25, 156.92, 160.35, 162.98, 167.64, 171.03, 175.69, 182.46, 188.39]),
    (22.0, 258.39, [191.38, 194.13, 199.77, 204.10, 210.45, 215.07, 221.43, 230.67, 238.76]),
    (34.0, 399.33, [289.47, 294.54, 304.91, 312.89, 323.16, 330.63, 340.90, 355.83, 368.90]),
];

#[test]
fn text_is_as_wide_as_coretext_sets_it() {
    for (size, mono, widths) in CORETEXT {
        for (i, expected) in widths.into_iter().enumerate() {
            let weight = (i + 1) as f32 * 100.0;
            let width = shape_line("Hamburgefonstiv 123", size, weight).width;
            assert!((width - expected).abs() < expected * 0.002, "{size} pt at {weight}: {width}, CoreText {expected}");
            let width = shape_line_in("Hamburgefonstiv 123", Font::Mono, size, weight).width;
            assert!((width - mono).abs() < mono * 0.002, "mono {size} pt at {weight}: {width}, CoreText {mono}");
        }
    }
}

fn draw(what: &'static str) -> Image {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.0, 0.0), appearance: Appearance::Light }, move |_| {
        text(what).font_size(40.0).ink(Oklch::from_hex("#000000").unwrap())
    });
    ui.frame(120.0, 80.0, 0.0);
    snapshot(ui.scene(), 120.0, 80.0, 2.0).unwrap()
}

/// How many pixels have ink, and how many of those have a hue.
fn ink(image: &Image) -> (usize, usize) {
    let inked: Vec<&[u8]> = image.rgba.chunks_exact(4).filter(|p| p[3] > 128).collect();
    let coloured = inked.iter().filter(|p| p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap() > 40).count();
    (inked.len(), coloured)
}

#[test]
fn every_script_has_glyphs_and_ink() {
    // Not in SF: Han, kana, Hangul, Devanagari, Thai, Arabic.
    for word in ["世", "に", "안", "न", "ส", "م"] {
        let shaped = shape_line(word, 40.0, 400.0);
        assert!(shaped.runs.iter().flat_map(|run| &run.glyphs).all(|glyph| glyph.0 != 0), "{word} has no glyph");
        let (inked, coloured) = ink(&draw(word));
        assert!(inked > 150 && coloured == 0, "{word}: {inked} pixels, {coloured} coloured");
    }
}

#[test]
fn emoji_are_drawn_in_colour_and_the_right_way_up() {
    for emoji in ["🥐", "❤️", "🇵🇹", "👩🏽‍🚀", "✅"] {
        assert_eq!(shape_line(emoji, 40.0, 400.0).runs.iter().map(|run| run.glyphs.len()).sum::<usize>(), 1, "{emoji} is one glyph");
        let (inked, coloured) = ink(&draw(emoji));
        assert!(inked > 1500 && coloured > inked / 4, "{emoji}: {inked} pixels, {coloured} coloured");
    }
    // A heart is wide at the top and a point at the bottom.
    let heart = draw("❤️");
    let rows: Vec<usize> = heart.rgba.chunks_exact(heart.width as usize * 4).map(|row| row.chunks_exact(4).filter(|p| p[3] > 128).count()).collect();
    let (top, bottom) = (rows.iter().position(|n| *n > 0).unwrap(), rows.iter().rposition(|n| *n > 0).unwrap());
    let quarter = (bottom - top) / 4;
    assert!(rows[top + quarter] > 2 * rows[bottom - quarter], "{} at the top, {} at the bottom", rows[top + quarter], rows[bottom - quarter]);
}

#[test]
fn installed_families_are_found_by_name() {
    assert!(secant::text::has_family("Georgia"));
    assert!(!secant::text::has_family("No Such Face"));
    assert!(secant::text::families().iter().any(|name| name == "Avenir Next"));
    let (georgia, system) = (shape_line_in("Width", Font::Family("Georgia"), 40.0, 400.0).width, shape_line("Width", 40.0, 400.0).width);
    assert!((georgia - system).abs() > 1.0, "drawn in its own face");
}
