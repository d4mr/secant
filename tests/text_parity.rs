//! System-font text against CoreText (macOS only).
//!
//! The same strings are set by CoreText (the system font at the same size
//! and AppKit weight, drawn into an sRGB bitmap with grayscale
//! antialiasing) and by Secant, then compared:
//!
//! - advance width of each string, within half a pixel;
//! - the x of every glyph, within half a pixel;
//! - the ink each draws (mean |pixel - background|, a proxy for weight),
//!   within a few percent, light on dark and dark on light, at 1x and 2x.
//!
//! `SECANT_TEXT_SHEET=dir` also writes side-by-side PNG sheets there
//! (CoreText row above, Secant row below, per size and weight).

#![cfg(target_os = "macos")]

use core_foundation::attributed_string::CFMutableAttributedString;
use core_foundation::base::{CFRange, CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::base::kCGImageAlphaPremultipliedLast;
use core_graphics::color_space::{CGColorSpace, kCGColorSpaceSRGB};
use core_graphics::context::CGContext;
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use core_text::font::{CTFont, CTFontRef, kCTFontSystemFontType, new_ui_font_for_language};
use core_text::font_descriptor::{kCTFontTraitsAttribute, kCTFontWeightTrait};
use core_text::line::CTLine;
use core_text::string_attributes::{kCTFontAttributeName, kCTForegroundColorFromContextAttributeName};

use secant::gpu::{Headless, Image};
use secant::prelude::*;
use secant::text::{Font, shape_line_in};

unsafe extern "C" {
    fn CTFontCopyVariation(font: CTFontRef) -> CFDictionaryRef;
}

const SIZES: [f32; 7] = [11.0, 12.0, 13.0, 14.0, 15.0, 17.0, 22.0];
const WEIGHTS: [f32; 4] = [400.0, 500.0, 600.0, 700.0];
const STRINGS: [&str; 4] = ["New Tab", "Domains – Example", "is the library open now", "Hamburgefonstiv 0123"];
const MONO_STRINGS: [&str; 4] =
    ["fn main() {}", "let x = a != b && c;", "0O1lI| {}[]() ->", "Hamburgefonstiv 0123"];

/// The monospaced system font CoreText gives `monospacedSystemFontOfSize:weight:`.
fn mono_font(size: f32, weight: f32) -> CTFont {
    let name = match weight as u32 {
        0..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semibold",
        _ => "Bold",
    };
    core_text::font::new_from_name(&format!(".AppleSystemUIFontMonospaced-{name}"), size as f64).unwrap()
}

fn ct_font(font: Font, size: f32, weight: f32) -> CTFont {
    match font {
        Font::System => system_font(size, weight),
        Font::Mono => mono_font(size, weight),
        Font::Family(name) => core_text::font::new_from_name(name, size as f64).unwrap(),
    }
}

/// AppKit's weights (`NSFontWeight*`) for CSS-style numbers.
fn appkit_weight(weight: f32) -> f64 {
    match weight as u32 {
        0..=149 => -0.8,
        150..=249 => -0.6,
        250..=349 => -0.4,
        350..=449 => 0.0,
        450..=549 => 0.23,
        550..=649 => 0.3,
        650..=749 => 0.4,
        750..=849 => 0.56,
        _ => 0.62,
    }
}

/// The system font CoreText gives an AppKit app for `systemFontOfSize:weight:`.
fn system_font(size: f32, weight: f32) -> CTFont {
    let base = new_ui_font_for_language(kCTFontSystemFontType, size as f64, None);
    let traits: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[(
        unsafe { CFString::wrap_under_get_rule(kCTFontWeightTrait) },
        CFNumber::from(appkit_weight(weight)).as_CFType(),
    )]);
    let attributes: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[(
        unsafe { CFString::wrap_under_get_rule(kCTFontTraitsAttribute) },
        traits.as_CFType(),
    )]);
    let descriptor = base.copy_descriptor().create_copy_with_attributes(attributes.to_untyped()).unwrap();
    core_text::font::new_from_descriptor(&descriptor, size as f64)
}

/// The variation CoreText actually uses, as `tag -> value`.
fn variation(font: &CTFont) -> Vec<(String, f64)> {
    let raw = unsafe { CTFontCopyVariation(font.as_concrete_TypeRef()) };
    if raw.is_null() {
        return Vec::new();
    }
    let dict: CFDictionary<CFNumber, CFNumber> = unsafe { CFDictionary::wrap_under_create_rule(raw) };
    let (keys, values) = dict.get_keys_and_values();
    let mut out: Vec<(String, f64)> = keys
        .iter()
        .zip(values.iter())
        .map(|(&k, &v)| {
            let tag = unsafe { CFNumber::wrap_under_get_rule(k as _) }.to_i64().unwrap_or(0) as u32;
            let value = unsafe { CFNumber::wrap_under_get_rule(v as _) }.to_f64().unwrap_or(0.0);
            (String::from_utf8_lossy(&tag.to_be_bytes()).into_owned(), value)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

struct CtLine {
    width: f32,
    glyphs: Vec<(u16, f32)>,
}

fn ct_line(text: &str, font: &CTFont) -> (CTLine, CtLine) {
    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(text), CFRange::init(0, 0));
    let length = string.char_len();
    unsafe {
        string.set_attribute(CFRange::init(0, length), kCTFontAttributeName, font);
        string.set_attribute(
            CFRange::init(0, length),
            kCTForegroundColorFromContextAttributeName,
            &core_foundation::boolean::CFBoolean::true_value(),
        );
    }
    let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
    let mut glyphs = Vec::new();
    for run in line.glyph_runs().iter() {
        for (g, p) in run.glyphs().iter().zip(run.positions().iter()) {
            glyphs.push((*g, p.x as f32));
        }
    }
    let width = line.get_typographic_bounds().width as f32;
    (line, CtLine { width, glyphs })
}

/// A rendered line: one gray value per device pixel (the green channel),
/// and where its baseline is, in device pixels from the top.
struct Raster {
    width: usize,
    height: usize,
    gray: Vec<u8>,
}

/// Canvas size in points for a line: room around the text.
fn canvas(width: f32, size: f32) -> (f32, f32) {
    ((width + 12.0).ceil(), (size * 1.3 + 12.0).ceil())
}

const PAD: f32 = 6.0;

/// Polarity: light text on dark, or dark on light.
#[derive(Clone, Copy, Debug)]
enum Polarity {
    LightOnDark,
    DarkOnLight,
}

impl Polarity {
    fn colors(self) -> (u8, u8) {
        match self {
            Polarity::LightOnDark => (20, 235),
            Polarity::DarkOnLight => (245, 25),
        }
    }
}

/// CoreText, grayscale antialiasing (font smoothing off: the modern
/// default), sRGB. `baseline` is in points from the top.
fn ct_raster(line: &CTLine, w: f32, h: f32, baseline: f32, scale: f32, polarity: Polarity) -> Raster {
    let (bg, fg) = polarity.colors();
    let (pw, ph) = ((w * scale).round() as usize, (h * scale).round() as usize);
    let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap();
    let mut ctx = CGContext::create_bitmap_context(None, pw, ph, 8, pw * 4, &space, kCGImageAlphaPremultipliedLast);
    let c = |v: u8| v as f64 / 255.0;
    ctx.set_rgb_fill_color(c(bg), c(bg), c(bg), 1.0);
    ctx.fill_rect(CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(pw as f64, ph as f64)));
    ctx.scale(scale as f64, scale as f64);
    ctx.set_should_smooth_fonts(false);
    ctx.set_should_antialias(true);
    ctx.set_rgb_fill_color(c(fg), c(fg), c(fg), 1.0);
    ctx.set_text_position(PAD as f64, (h - baseline) as f64);
    line.draw(&ctx);
    let data = ctx.data();
    let gray = (0..pw * ph).map(|i| data[i * 4 + 1]).collect();
    Raster { width: pw, height: ph, gray }
}

#[allow(clippy::too_many_arguments)]
fn secant_raster(
    target: &mut Headless,
    text_: &str,
    font: Font,
    size: f32,
    weight: f32,
    (w, h): (f32, f32),
    scale: f32,
    polarity: Polarity,
) -> (Raster, f32) {
    let (bg, fg) = polarity.colors();
    let owned = text_.to_string();
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }, move |_| {
        stack()
            .size(w, h)
            .fill(Paint::rgb8(bg, bg, bg))
            .child(text(owned.clone()).font(font).font_size(size).weight(weight).ink(Paint::rgb8(fg, fg, fg)).offset(PAD, PAD))
    });
    ui.frame(w, h, 1.0 / 60.0);
    let image: Image = target.render(ui.scene(), w, h, scale).unwrap();
    let shaped = shape_line_in(text_, font, size, weight);
    let baseline = PAD + shaped.runs.first().and_then(|r| r.glyphs.first()).map_or(0.0, |g| g.2);
    let gray = image.rgba.chunks(4).map(|p| p[1]).collect();
    (Raster { width: image.width as usize, height: image.height as usize, gray }, baseline)
}

/// Total ink (sum of |pixel - background|, in 0..1 per pixel) and the
/// ink's vertical centroid in device pixels.
fn ink(r: &Raster, bg: u8) -> (f64, f64) {
    let (mut total, mut moment) = (0.0, 0.0);
    for y in 0..r.height {
        for x in 0..r.width {
            let v = (r.gray[y * r.width + x] as f64 - bg as f64).abs() / 255.0;
            total += v;
            moment += v * y as f64;
        }
    }
    (total, if total > 0.0 { moment / total } else { 0.0 })
}

#[derive(Default, Debug)]
struct Worst {
    advance: f32,
    glyph: f32,
    ink: f64,
    ink_where: String,
    centroid: f64,
}

fn write_sheet(dir: &str, name: &str, rows: &[(Raster, Raster)]) {
    let width = rows.iter().map(|(a, b)| a.width.max(b.width)).max().unwrap_or(1);
    let height: usize = rows.iter().map(|(a, b)| a.height + b.height + 2).sum();
    let mut px = vec![255u8; width * height * 4];
    let mut y0 = 0;
    for (a, b) in rows {
        for r in [a, b] {
            for y in 0..r.height {
                for x in 0..r.width {
                    let v = r.gray[y * r.width + x];
                    let i = ((y0 + y) * width + x) * 4;
                    px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
                }
            }
            y0 += r.height;
        }
        for x in 0..width {
            let i = (y0 * width + x) * 4;
            px[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
        y0 += 2;
    }
    let image = Image { width: width as u32, height: height as u32, rgba: px };
    std::fs::create_dir_all(dir).unwrap();
    image.write_png(format!("{dir}/{name}.png")).unwrap();
}

/// Compare everything; returns the worst differences.
fn compare(sheet: Option<&str>, face: Font) -> [Worst; 2] {
    let strings = if face == Font::Mono { MONO_STRINGS } else { STRINGS };
    let mut worsts = [Worst::default(), Worst::default()];
    let mut target = Headless::new().expect("a GPU");
    for scale in [1.0f32, 2.0] {
        let worst = &mut worsts[if scale == 1.0 { 0 } else { 1 }];
        for polarity in [Polarity::LightOnDark, Polarity::DarkOnLight] {
            let mut rows = Vec::new();
            for size in SIZES {
                for weight in WEIGHTS {
                    let font = ct_font(face, size, weight);
                    // The weight CoreText draws is the one Secant asks for.
                    let axes = variation(&font);
                    let axis = |name: &str, default: f32| axes.iter().find(|(tag, _)| tag == name).map_or(default, |v| v.1 as f32);
                    let wght = axis("wght", 400.0);
                    let asked = match face {
                        Font::System => secant::text::system_weight(weight),
                        Font::Mono => secant::text::mono_weight(weight).0,
                        Font::Family(_) => weight,
                    };
                    assert!((asked - wght).abs() < 0.01, "{face:?} {weight}: CoreText draws wght {wght}");
                    if face == Font::Mono {
                        let yaxs = axis("YAXS", 294.673);
                        assert!((secant::text::mono_weight(weight).1 - yaxs).abs() < 0.01, "{weight}: CoreText draws YAXS {yaxs}");
                    }
                    for s in strings {
                        let (line, ct) = ct_line(s, &font);
                        let ours = shape_line_in(s, face, size, weight);
                        worst.advance = worst.advance.max((ct.width - ours.width).abs());
                        let our_glyphs: Vec<(u32, f32)> =
                            ours.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| (g.0, g.1))).collect();
                        assert_eq!(
                            our_glyphs.iter().map(|g| g.0 as u16).collect::<Vec<_>>(),
                            ct.glyphs.iter().map(|g| g.0).collect::<Vec<_>>(),
                            "same glyphs for {s:?} at {size}/{weight}"
                        );
                        for (a, b) in our_glyphs.iter().zip(&ct.glyphs) {
                            worst.glyph = worst.glyph.max((a.1 - b.1).abs());
                        }
                        let (w, h) = canvas(ct.width.max(ours.width), size);
                        let (theirs, baseline) = {
                            let shaped = &ours;
                            let base = PAD + shaped.runs.first().and_then(|r| r.glyphs.first()).map_or(0.0, |g| g.2);
                            (base, base)
                        };
                        let _ = theirs;
                        let (mine, _) = secant_raster(&mut target, s, face, size, weight, (w, h), scale, polarity);
                        // Same baseline pixel row for both (Secant rounds it
                        // to a whole device pixel; CoreText would floor it
                        // in its y-up space): this compares the glyphs.
                        let row = (baseline * scale).round() / scale;
                        let reference = ct_raster(&line, w, h, row, scale, polarity);
                        let bg = polarity.colors().0;
                        let (ink_ct, cy_ct) = ink(&reference, bg);
                        let (ink_us, cy_us) = ink(&mine, bg);
                        let ratio = ink_us / ink_ct - 1.0;
                        if ratio.abs() > worst.ink.abs() {
                            worst.ink = ratio;
                            worst.ink_where = format!("{s:?} {size}px w{weight} {scale}x {polarity:?}");
                        }
                        worst.centroid = worst.centroid.max((cy_ct - cy_us).abs());
                        if std::env::var("SECANT_TEXT_VERBOSE").is_ok() && s == strings[1] {
                            println!(
                                "{scale}x {polarity:?} {size}px w{weight}: ink {:+.1}% centroid ct {cy_ct:.2} us {cy_us:.2}",
                                ratio * 100.0
                            );
                        }
                        if s == strings[1] {
                            rows.push((reference, mine));
                        }
                    }
                }
            }
            if let Some(dir) = sheet {
                let prefix = if face == Font::Mono { "Mono-" } else { "" };
                write_sheet(dir, &format!("{prefix}{polarity:?}-{scale}x"), &rows);
            }
        }
    }
    worsts
}

/// Thresholds. Advances and glyph positions are the same numbers CoreText
/// computes (opsz and AppKit's weights are applied). Ink at 2x (Retina) is
/// within 2.5%. At 1x CoreText grid-fits vertical metrics (the x-height
/// lands on a whole pixel) and Secant draws
/// the unhinted outline, so ink differs by up to ~6% at sizes whose
/// x-height falls just past a pixel (12 px, 14 px); the 1x bound is set
/// there, not hidden.
fn check(face: Font, bounds: [(f64, f64); 2]) {
    let sheet = std::env::var("SECANT_TEXT_SHEET").ok();
    let worsts = compare(sheet.as_deref(), face);
    for (scale, worst) in [1, 2].iter().zip(&worsts) {
        println!(
            "{face:?} {scale}x worst: advance {:.3} px, glyph x {:.3} px, ink {:+.1}% ({}), ink centroid {:.3} device px",
            worst.advance,
            worst.glyph,
            worst.ink * 100.0,
            worst.ink_where,
            worst.centroid
        );
    }
    for ((scale, worst), (ink, centroid)) in [1, 2].iter().zip(&worsts).zip(bounds) {
        assert!(worst.advance <= 0.5, "{scale}x: advance widths differ by {} px", worst.advance);
        assert!(worst.glyph <= 0.5, "{scale}x: glyph positions differ by {} px", worst.glyph);
        assert!(worst.ink.abs() <= ink, "{scale}x: ink differs by {:+.1}% at {}", worst.ink * 100.0, worst.ink_where);
        assert!(worst.centroid <= centroid, "{scale}x: ink sits {} device px off CoreText's", worst.centroid);
    }
}

/// Thresholds. Advances and glyph positions are the same numbers CoreText
/// computes (opsz and AppKit's weights are applied). Ink at 2x (Retina) is
/// within 2.5%. At 1x CoreText grid-fits vertical metrics (the x-height
/// lands on a whole pixel) and Secant draws
/// the unhinted outline, so ink differs by up to ~6% at sizes whose
/// x-height falls just past a pixel (12 px, 14 px); the 1x bound is set
/// there, not hidden.
#[test]
fn system_text_matches_coretext() {
    check(Font::System, [(0.07, 0.45), (0.025, 0.2)]);
}

/// The same for the monospaced face (SF Mono, with AppKit's weights and
/// its hidden YAXS axis), on code-like strings.
#[test]
fn mono_text_matches_coretext() {
    check(Font::Mono, [(0.07, 0.45), (0.025, 0.2)]);
}

/// Small chrome text (the zoom chip's caption, the URL) shapes as wide as
/// CoreText sets it (`CTLine` typographic width, the AppKit system font),
/// within half a point at 9 to 13 pt; laid out, a text leaf is that width
/// rounded up to the layout grid (whole points here, whole device pixels
/// on a pixel grid), never narrower.
#[test]
fn small_chrome_text_measures_as_coretext() {
    const SMALL: [&str; 4] = ["110%", "100%", "example.com", "docs.example.com/guides/getting-started?ref=nav"];
    let mut worst: Vec<String> = Vec::new();
    for size in [9.0f32, 10.0, 11.0, 12.0, 13.0] {
        for s in SMALL {
            let ct = ct_line(s, &system_font(size, 400.0)).1.width;
            let shaped = shape_line_in(s, Font::System, size, 400.0).width;
            let owned = s.to_string();
            let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }, move |_| {
                row().child(text(owned.clone()).font_size(size).key("t"))
            });
            ui.frame(800.0, 100.0, 0.0);
            let laid = ui.rect_of_key("t").unwrap()[2];
            if (shaped - ct).abs() > 0.5 || laid != shaped.ceil() {
                worst.push(format!("{size} {s:?}: coretext {ct:.2}, shaped {shaped:.2}, laid out {laid:.2}"));
            }
        }
    }
    assert!(worst.is_empty(), "{worst:#?}");
}

