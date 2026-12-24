//! Elevation reads as height: each level up casts a shadow that reaches
//! visibly further, and on dark themes the surface itself is visibly
//! lighter. Measured on rendered pixels, not on the recipe.

use secant::prelude::*;
use secant_kit::chrome::*;
use secant_kit::prelude::*;
use secant_kit::lifted;

const DT: f32 = 1.0 / 60.0;
const W: f32 = 240.0;
const H: f32 = 240.0;

fn spec(dark: bool) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 250.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } }
}

fn luma(p: [u8; 4]) -> f32 {
    (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0
}

/// A 120 x 60 card at `level` on the theme's surface: how many pixels below
/// it the shadow still darkens the surface by more than 1.5/255, and the
/// card's own luma.
fn measure(level: u8, dark: bool) -> (u32, f32) {
    let mut ui = Ui::new(spec(dark), move |cx| {
        let theme = cx.kit_theme().clone();
        stack().fill_width().fill_height().fill(Tok::Surface).child(
            el().size(120.0, 60.0).offset(60.0, 40.0).radius(12.0).fill(lifted(&theme, level)).elevation(cx, level),
        )
    });
    ui.frame(W, H, DT);
    let image = secant::gpu::snapshot(ui.scene(), W, H, 1.0).expect("a GPU");
    let background = luma(image.pixel(5, 230));
    let below = (100..H as u32).take_while(|&y| background - luma(image.pixel(120, y)) > 1.5).count() as u32;
    (below, luma(image.pixel(120, 70)))
}

#[test]
fn each_level_casts_visibly_further_and_dark_surfaces_lighten() {
    for dark in [true, false] {
        let levels: Vec<(u32, f32)> = (0..=5).map(|n| measure(n, dark)).collect();
        let name = if dark { "dark" } else { "light" };
        for n in 0..5 {
            let ((reach, l), (next_reach, next_l)) = (levels[n], levels[n + 1]);
            assert!(
                next_reach >= reach + 3,
                "{name}: level {} reaches {next_reach} px below, level {n} {reach} px: adjacent levels should differ by 3 px or more ({levels:?})",
                n + 1
            );
            if dark {
                assert!(
                    next_l >= l + 4.0,
                    "dark: level {} is luma {next_l}, level {n} {l}: each level up should be visibly lighter ({levels:?})",
                    n + 1
                );
            }
        }
    }
}

/// Measure peak luminance along a 3-pixel band straddling each of the four
/// edges of `rect = [x, y, w, h]`, plus the interior center luma and the max
/// luma in a sample ring 4–10 px outside the rect (to detect shadow glow on
/// `#000`).
struct EdgeStats {
    top_max: f32,
    bottom_max: f32,
    left_max: f32,
    right_max: f32,
    top_diff: f32,
    bottom_diff: f32,
    left_diff: f32,
    right_diff: f32,
    interior: f32,
    outside_max: f32,
}

fn measure_edges(image: &secant::gpu::Image, rect: [f32; 4], bg_luma: f32) -> EdgeStats {
    let x0 = rect[0].round() as i32;
    let y0 = rect[1].round() as i32;
    let x1 = (rect[0] + rect[2]).round() as i32 - 1;
    let y1 = (rect[1] + rect[3]).round() as i32 - 1;
    let mx = (x0 + x1) / 2;
    let my = (y0 + y1) / 2;

    let sample_h = |y_center: i32| -> (f32, f32) {
        let mut hi = 0.0f32;
        let mut diff = 0.0f32;
        for dy in -2..=2 {
            let y = (y_center + dy).clamp(0, image.height as i32 - 1) as u32;
            for dx in -6..=6 {
                let x = (mx + dx).clamp(0, image.width as i32 - 1) as u32;
                let l = luma(image.pixel(x, y));
                hi = hi.max(l);
                diff = diff.max((l - bg_luma).abs());
            }
        }
        (hi, diff)
    };
    let sample_v = |x_center: i32| -> (f32, f32) {
        let mut hi = 0.0f32;
        let mut diff = 0.0f32;
        for dx in -2..=2 {
            let x = (x_center + dx).clamp(0, image.width as i32 - 1) as u32;
            for dy in -6..=6 {
                let y = (my + dy).clamp(0, image.height as i32 - 1) as u32;
                let l = luma(image.pixel(x, y));
                hi = hi.max(l);
                diff = diff.max((l - bg_luma).abs());
            }
        }
        (hi, diff)
    };

    let (top_max, top_diff) = sample_h(y0);
    let (bottom_max, bottom_diff) = sample_h(y1);
    let (left_max, left_diff) = sample_v(x0);
    let (right_max, right_diff) = sample_v(x1);

    // Interior sample: well away from edges and centered horizontally.
    let interior = luma(image.pixel(mx as u32, (y0 + 20).min(my) as u32));

    // Outside sample: 5..=10px outside the right and bottom edges (where a
    // Space-tinted `Paint::Shade` shadow previously produced a purple glow on
    // `#000`).
    let mut outside_max = 0.0f32;
    for d in 5..=10 {
        let rx = (x1 + d).clamp(0, image.width as i32 - 1) as u32;
        let by = (y1 + d).clamp(0, image.height as i32 - 1) as u32;
        outside_max = outside_max.max(luma(image.pixel(rx, my as u32)));
        outside_max = outside_max.max(luma(image.pixel(mx as u32, by)));
    }

    EdgeStats { top_max, bottom_max, left_max, right_max, top_diff, bottom_diff, left_diff, right_diff, interior, outside_max }
}

/// Floating glass panels must hold a crisp, visible perimeter on all four sides
/// over pure black (`#000`), mid-grey (`#808080`), and pure white (`#fff`)
/// backdrops, without casting a colored shadow glow onto `#000`.
#[test]
fn floating_panels_separate_on_all_four_edges_over_black_grey_and_white() {
    let backdrops: [(&str, Paint, f32); 3] = [
        ("black", Paint::black(1.0), 0.0),
        ("grey", Paint::Raw(Oklch::new(0.60, 0.0, 0.0), 1.0), 128.0),
        ("white", Paint::white(1.0), 255.0),
    ];

    // 1. Generic Material::Thick + .floating(cx, 3) across Dark & Light.
    for dark in [true, false] {
        let mode = if dark { "dark" } else { "light" };
        for (bg_name, bg_paint, expected_bg) in &backdrops {
            let bg_clone = bg_paint.clone();
            let mut ui = Ui::new(
                ThemeSpec { seed: Seed::new(0.18, 0.55, 325.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } },
                move |cx| {
                    stack()
                        .fill_width()
                        .fill_height()
                        .fill(bg_clone.clone())
                        .child(
                            el().key("card")
                                .size(140.0, 100.0)
                                .offset(50.0, 70.0)
                                .radius(14.0)
                                .squircle()
                                .material(cx, Material::Thick)
                                .floating(cx, 3),
                        )
                },
            );
            ui.frame(W, H, DT);
            let rect = ui.rect_of_key("card").expect("card rect");
            let image = secant::gpu::snapshot(ui.scene(), W, H, 1.0).expect("a GPU");
            let bg_luma = luma(image.pixel(4, 4));
            let s = measure_edges(&image, rect, bg_luma);

            if dark && *bg_name == "black" {
                assert!(s.interior >= 22.0, "{mode}/{bg_name}: dark thick glass floor too black ({:.1})", s.interior);
                assert!(s.top_max >= 42.0, "{mode}/{bg_name}: top rim too dim ({:.1})", s.top_max);
                assert!(s.left_max >= 32.0, "{mode}/{bg_name}: left rim too dim ({:.1})", s.left_max);
                assert!(s.right_max >= 32.0, "{mode}/{bg_name}: right rim too dim ({:.1})", s.right_max);
                assert!(s.bottom_max >= 32.0, "{mode}/{bg_name}: bottom rim too dim ({:.1})", s.bottom_max);
                assert!(
                    s.bottom_max > s.interior + 4.0,
                    "{mode}/{bg_name}: bottom rim ({:.1}) must be brighter than interior ({:.1})",
                    s.bottom_max,
                    s.interior
                );
                assert!(s.outside_max <= 2.0, "{mode}/{bg_name}: shadow cast a glow over #000 ({:.1})", s.outside_max);
            } else {
                let min_step = 18.0;
                assert!(s.top_diff >= min_step, "{mode}/{bg_name}: top edge step {:.1} < {min_step} (bg {bg_luma:.1}, expected {expected_bg})", s.top_diff);
                assert!(s.bottom_diff >= min_step, "{mode}/{bg_name}: bottom edge step {:.1} < {min_step} (bg {bg_luma:.1})", s.bottom_diff);
                assert!(s.left_diff >= min_step, "{mode}/{bg_name}: left edge step {:.1} < {min_step} (bg {bg_luma:.1})", s.left_diff);
                assert!(s.right_diff >= min_step, "{mode}/{bg_name}: right edge step {:.1} < {min_step} (bg {bg_luma:.1})", s.right_diff);
            }
        }
    }

    // 2. CommandBar (scrollable: 10 rows -> 7 visible + bottom fade) over #000 in dark mode.
    {
        let (cw, ch) = (760.0, 520.0);
        let mut ui = Ui::new(
            ThemeSpec { seed: Seed::new(0.18, 0.55, 325.0), appearance: Appearance::Dark },
            move |cx| {
                let q = cx.state("q", String::new);
                let rows = (0..10).map(|i| command_row(cx, CommandKind::History, format!("Result {i}")).detail("example.com"));
                stack()
                    .fill_width()
                    .fill_height()
                    .fill(Paint::black(1.0))
                    .child(
                        column()
                            .fill_width()
                            .padding_sides([0.0, 40.0, 0.0, 0.0])
                            .align(Align::Center)
                            .child(command_bar(cx, q).window_width(cw).rows(rows)),
                    )
            },
        );
        ui.frame(cw, ch, DT);
        let rect = ui.rect_of_key("palette").expect("palette rect");
        let image = secant::gpu::snapshot(ui.scene(), cw, ch, 1.0).expect("a GPU");
        let s = measure_edges(&image, rect, 0.0);
        assert!(s.top_max >= 42.0, "command_bar/black: top rim too dim ({:.1})", s.top_max);
        assert!(s.left_max >= 32.0, "command_bar/black: left rim too dim ({:.1})", s.left_max);
        assert!(s.right_max >= 32.0, "command_bar/black: right rim too dim ({:.1})", s.right_max);
        assert!(s.bottom_max >= 32.0, "command_bar/black: bottom rim erased or too dim under fade ({:.1})", s.bottom_max);
        assert!(s.outside_max <= 2.0, "command_bar/black: shadow glow outside panel over #000 ({:.1})", s.outside_max);
    }

    // 3. SiteMenu over #000 in dark mode.
    {
        let (sw, sh) = (400.0, 480.0);
        let mut ui = Ui::new(
            ThemeSpec { seed: Seed::new(0.18, 0.55, 325.0), appearance: Appearance::Dark },
            move |cx| {
                stack()
                    .fill_width()
                    .fill_height()
                    .fill(Paint::black(1.0))
                    .child(
                        el().offset(40.0, 30.0).child(
                            site_menu(cx)
                                .site("example.com")
                                .security(SiteSecurity::Secure)
                                .zoom(100)
                                .on_settings(|_| {}),
                        ),
                    )
            },
        );
        ui.frame(sw, sh, DT);
        let rect = ui.rect_of_key(SITE_MENU_GLASS).expect("site-menu glass rect");
        let image = secant::gpu::snapshot(ui.scene(), sw, sh, 1.0).expect("a GPU");
        let s = measure_edges(&image, rect, 0.0);
        assert!(s.top_max >= 42.0, "site_menu/black: top rim too dim ({:.1})", s.top_max);
        assert!(s.left_max >= 32.0, "site_menu/black: left rim too dim ({:.1})", s.left_max);
        assert!(s.right_max >= 32.0, "site_menu/black: right rim too dim ({:.1})", s.right_max);
        assert!(s.bottom_max >= 32.0, "site_menu/black: bottom rim too dim ({:.1})", s.bottom_max);
        assert!(s.outside_max <= 2.0, "site_menu/black: shadow glow outside panel over #000 ({:.1})", s.outside_max);
    }
}

/// The popover crosses from sidebar to page. Both backgrounds should still
/// influence its glass while staying within the light or dark ink's range.
#[test]
fn site_menu_glass_transmits_the_backdrop_in_both_appearances() {
    for dark in [true, false] {
        let mut ui = Ui::new(spec(dark), |cx| {
            stack().fill_width().fill_height().fill(Paint::black(1.0))
                .child(el().size(200.0, 360.0).offset(180.0, 0.0).fill(Paint::white(1.0)))
                .child(El::from(site_menu(cx).tip(150.0).site("example.com")).offset(20.0, 20.0))
        });
        ui.frame(380.0, 360.0, DT);
        let image = secant::gpu::snapshot(ui.scene(), 380.0, 360.0, 1.0).expect("a GPU");
        // Just below the tip, above the controls.
        let sample = |x: u32| (0..12).map(|i| luma(image.pixel(x + i, 34))).sum::<f32>() / 12.0;
        let (left, right) = (sample(83), sample(256));
        assert!(right - left > 15.0, "dark={dark}, left={left}, right={right}");
        assert!(if dark { right < 105.0 } else { left > 155.0 }, "dark={dark}, left={left}, right={right}");
    }
}

/// Exercise the real menu, including secondary text, the pin and the settings
/// glyph. The glass can straddle the window frame and arbitrary page content.
#[test]
fn site_menu_contrast_across_palettes_and_pages() {
    use secant::color::{self, Oklch};
    let mut gpu = secant::gpu::Headless::new().expect("a GPU");
    let output = std::env::var_os("SECANT_SITE_MENU_DIR").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    for palette in PALETTES {
        for appearance in [Appearance::Dark, Appearance::Light] {
            for page in ["black", "white", "color", "text", "fallback"] {
                let at = format!("{} {appearance:?} {page}", palette.name);
                let mut ui = Ui::new(palette.spec(appearance), move |cx| {
                    let mut bg = stack().fill_width().fill_height().fill(if page == "black" { Paint::black(1.0) } else { Paint::white(1.0) });
                    if page == "color" {
                        for (i, hex) in ["#ff0077", "#00ff00", "#4100ff", "#ffff00"].into_iter().enumerate() {
                            bg = bg.child(el().size(90.0, 400.0).offset(i as f32 * 90.0, 0.0).fill(Paint::Raw(Oklch::from_hex(hex).unwrap(), 1.0)));
                        }
                    } else if matches!(page, "text" | "fallback") {
                        for i in 0..21 {
                            bg = bg.child(text("A busy page with contrasting text behind the menu").font_size(16.0).weight(700.0).offset(0.0, i as f32 * 19.0));
                        }
                    }
                    let menu = site_menu(cx).tip(150.0).site("example.com")
                        .extension(site_extension("vault", "Vault").pinned(true))
                        .setting(site_setting("camera", Glyph::Camera, "Camera", "Allowed").switch(true).in_use(HUE_CAMERA))
                        .setting(site_setting("mic", Glyph::Mic, "Microphone", "Ask").switch(false))
                        .security(SiteSecurity::Warning);
                    bg.child(El::from(menu).offset(24.0, 20.0))
                });
                ui.set_host_backdrop(0.0, 1.0);
                ui.set_backdrop_opaque_fallback(page == "fallback");
                ui.provide(secant_kit::FrostFallback(page == "fallback"));
                ui.frame(360.0, 400.0, DT);
                let rendered = gpu.render(ui.scene(), 360.0, 400.0, 2.0).unwrap();
                if let Some(dir) = &output {
                    rendered.write_png(&dir.join(format!("{}-{appearance:?}-{page}.png", palette.name))).unwrap();
                }
                let tree = ui.tree_json();
                let mut checked = Vec::new();
                let lightness = |x, y| {
                    let [r, g, b, _] = rendered.pixel(x, y);
                    Oklch::from_srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0).l
                };
                for node in tree["nodes"].as_array().unwrap() {
                    let Some(text) = node["text"].as_str() else { continue };
                    if !node["path"].as_str().unwrap().contains("site-menu") || text.is_empty() { continue }
                    let ink = Oklch::from_hex(node["ink"].as_str().unwrap()).unwrap();
                    let band = &node["under"];
                    let lc = color::lc_over_range(ink.l, band[0].as_f64().unwrap() as f32, band[1].as_f64().unwrap() as f32);
                    // Tree values round ink to 8 bits and the background to two decimals.
                    assert!(lc + 1.5 >= color::LC_TEXT, "{at}: {text} reached Lc {lc} on {band}");
                    // Sample actual glass just above the section heading. The
                    // background can change within the width of a single label.
                    if text == "Extensions" {
                        let rect = &node["rect"];
                        let x = (2.0 * rect[0].as_f64().unwrap()) as u32;
                        let y = (2.0 * rect[1].as_f64().unwrap()) as u32 - 2;
                        for dx in (0..120).step_by(6) {
                            let measured = color::lc(ink.l, lightness(x + dx, y)).abs();
                            assert!(measured >= color::LC_QUIET, "{at}: header at {dx} blends into page (Lc {measured})");
                        }
                    }
                    checked.push(text);
                }
                for label in ["Extensions", "Manage", "example.com", "Camera", "Allowed", "Microphone", "Ask", "Zoom", "Default", "Not secure"] {
                    assert!(checked.contains(&label), "{at}: missing {label} from {checked:?}");
                }
                // Check the rendered marks themselves inside their button rims.
                for key in SiteKey::ALL.map(|action| action.key()).into_iter().chain([
                    "site-settings", "site-ext-vault", "site-ext-pin-vault", "site-ext-add", "site-zoom-out", "site-zoom-in",
                ]) {
                    let [x, y, w, h] = ui.rect_of_key(key).unwrap_or_else(|| panic!("missing {key}"));
                    let (cx, cy) = ((2.0 * x + w).round() as u32, (2.0 * y + h).round() as u32);
                    let (mut lo, mut hi) = (1.0_f32, 0.0_f32);
                    let inset = if key == "site-ext-pin-vault" { 7 } else { 12 };
                    for y in cy - inset..cy + inset {
                        for x in cx - inset..cx + inset {
                            let l = lightness(x, y);
                            lo = lo.min(l);
                            hi = hi.max(l);
                        }
                    }
                    assert!(color::lc(lo, hi) >= color::LC_UI, "{at}: {key} blends into its button ({lo}..{hi})");
                }
            }
        }
    }
}
