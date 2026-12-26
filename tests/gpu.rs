//! Pixels: what the renderer actually puts in the target.
#![cfg(feature = "gpu")]

use secant::prelude::*;

#[test]
fn fills_match_the_theme_and_cuts_are_transparent() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        stack()
            .fill_width()
            .fill_height()
            .child(el().fill(Tok::Surface))
            .child(el().size(40.0, 40.0).offset(30.0, 30.0).radius(12.0).cut())
    });
    ui.frame(100.0, 100.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, 2.0).expect("a GPU is available");
    assert_eq!((image.width, image.height), (200, 200));

    // Outside the hole: the theme's surface, exactly as the theme reports it.
    let [r, g, b, a] = image.pixel(10, 10);
    let surface = ui.theme().surface.to_hex();
    let got = format!("#{r:02x}{g:02x}{b:02x}");
    let channel = |hex: &str, i: usize| i16::from_str_radix(&hex[i..i + 2], 16).unwrap();
    for i in [1, 3, 5] {
        assert!((channel(&got, i) - channel(&surface, i)).abs() <= 1, "{got} != {surface}");
    }
    assert_eq!(a, 255);

    // The middle of the hole: nothing at all.
    assert_eq!(image.pixel(100, 100), [0, 0, 0, 0]);
    // The hole's very corner is outside its rounded shape: still surface.
    assert_eq!(image.pixel(61, 61)[3], 255);
    // Along the hole's straight edge the cut is antialiased, not a hard step:
    // the edge at x = 30 logical is exactly on a device pixel boundary, so the
    // pixels on either side are fully kept and fully erased.
    assert_eq!(image.pixel(59, 100)[3], 255);
    assert_eq!(image.pixel(60, 100)[3], 0);
    // On the rounded corner some pixel is partially covered.
    let partial = (60..84).any(|i| {
        let alpha = image.pixel(i, 144 - (i - 60))[3];
        alpha > 0 && alpha < 255
    });
    assert!(partial, "the rounded corner of a cut has an antialiased edge");
}

#[test]
fn over_a_host_a_cut_erases_only_secants_painting() {
    // With a group opacity in the scene too: wherever that layer is drawn,
    // the cut must not reach the host's pixels under Secant.
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        stack()
            .fill_width()
            .fill_height()
            .child(el().fill(Tok::Surface))
            .child(el().size(20.0, 20.0).offset(5.0, 5.0).opacity(0.5).child(el().size(20.0, 20.0).fill(Tok::Accent)))
            .child(el().size(40.0, 40.0).offset(40.0, 40.0).cut())
    });
    ui.frame(100.0, 100.0, 0.0);
    let mut headless = secant::gpu::Headless::new().expect("a GPU is available");
    let image = headless.render_over(ui.scene(), 100.0, 100.0, 1.0, [0.0, 1.0, 0.0, 1.0]).unwrap();
    assert_eq!(image.pixel(60, 60), [0, 255, 0, 255], "the host shows through the hole");
    assert_ne!(image.pixel(2, 2), [0, 255, 0, 255], "Secant's surface covers the rest");
}

#[test]
fn text_puts_ink_colored_pixels_inside_its_box_only() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        column().fill_width().fill_height().fill(Tok::Surface).padding(20.0).align(Align::Start).child(
            text("Hello").font_size(32.0).weight(700.0),
        )
    });
    ui.frame(200.0, 100.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 200.0, 100.0, 2.0).expect("a GPU is available");
    let [x, y, w, h] = ui.rect_of("root/#0").unwrap().map(|v| (v * 2.0) as u32);
    let surface = image.pixel(2, 2);
    let lightness = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;

    // Inside the text box some pixels are near the light ink, some are still
    // surface, and some are in between (antialiased glyph edges).
    let (mut ink, mut bare, mut edge) = (0, 0, 0);
    for py in y..y + h {
        for px in x..x + w {
            let p = image.pixel(px, py);
            if p == surface {
                bare += 1;
            } else if lightness(p) > 600 {
                ink += 1;
            } else {
                edge += 1;
            }
        }
    }
    assert!(ink > 200, "solid ink pixels: {ink}");
    assert!(bare > ink, "most of a text box is background: {bare}");
    assert!(edge > 50, "glyph edges are antialiased: {edge}");

    // Outside the box (with a small margin for overhang) nothing is drawn.
    for py in 0..image.height {
        for px in 0..image.width {
            let inside = px + 4 >= x && px < x + w + 4 && py + 4 >= y && py < y + h + 4;
            if !inside {
                assert_eq!(image.pixel(px, py), surface, "stray pixel at {px},{py}");
            }
        }
    }
}

fn surface_like(p: [u8; 4], surface: [u8; 4]) -> bool {
    (0..4).all(|i| (p[i] as i16 - surface[i] as i16).abs() <= 1)
}

#[test]
fn clips_cut_quads_text_and_holes_to_a_rounded_rect() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        stack()
            .fill_width()
            .fill_height()
            .child(el().fill(Tok::Surface))
            // A fill twice the size of its rounded, clipping parent.
            .child(column().offset(20.0, 20.0).size(100.0, 100.0).radius(16.0).clip().child(
                el().size(200.0, 200.0).fill(Tok::Accent),
            ))
            // Text running out of a small clip.
            .child(column().offset(140.0, 20.0).size(40.0, 40.0).clip().child(
                text("WWWWWWWW").font_size(30.0).weight(800.0),
            ))
            // A hole larger than its clip erases only inside the clip.
            .child(column().offset(140.0, 80.0).size(40.0, 40.0).clip().child(el().size(100.0, 100.0).cut()))
    });
    ui.frame(240.0, 160.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 240.0, 160.0, 2.0).expect("a GPU is available");
    let surface = image.pixel(2, 2);
    let accent = image.pixel(140, 140);
    assert_ne!(accent, surface);

    // The fill stops at the clip's right and bottom edges.
    assert_eq!(image.pixel(238, 140), accent, "just inside the clip");
    assert!(surface_like(image.pixel(242, 140), surface), "just outside: {:?}", image.pixel(242, 140));
    assert!(surface_like(image.pixel(140, 242), surface));
    // The clip's corner is round: its very corner is outside, and along the
    // arc some pixel is partly covered.
    assert!(surface_like(image.pixel(41, 41), surface), "{:?}", image.pixel(41, 41));
    assert_eq!(image.pixel(41, 140), accent, "the straight edge is not rounded");
    let partial = (40..72).any(|i| {
        let p = image.pixel(i, i);
        p != accent && !surface_like(p, surface)
    });
    assert!(partial, "the rounded clip has an antialiased edge");

    // Text: ink inside the clip, nothing past its edges.
    let lightness = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
    let inked = (280..360).flat_map(|x| (40..120).map(move |y| (x, y))).filter(|&(x, y)| lightness(image.pixel(x, y)) > 600).count();
    assert!(inked > 100, "glyphs show inside the clip: {inked}");
    for x in 362..480 {
        for y in 30..124 {
            assert!(surface_like(image.pixel(x, y), surface), "glyph pixel outside its clip at {x},{y}");
        }
    }
    for y in 122..160 {
        for x in 280..360 {
            assert!(surface_like(image.pixel(x, y), surface), "glyph pixel below its clip at {x},{y}");
        }
    }

    // The hole: transparent inside its clip, untouched outside it.
    assert_eq!(image.pixel(300, 180)[3], 0);
    assert_eq!(image.pixel(366, 180)[3], 255, "the cut does not reach past its clip");
    assert_eq!(image.pixel(300, 244)[3], 255);
}

#[test]
fn scrolled_rows_are_drawn_shifted_and_clipped() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).child(
            column().key("list").height(60.0).scroll().children(
                (0..10).map(|i| el().height(20.0).key(i).fill(if i % 2 == 0 { Tok::Accent } else { Tok::Raised })),
            ),
        )
    });
    ui.frame(100.0, 100.0, 0.0);
    let before = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, 1.0).expect("a GPU is available");
    ui.input(Input::Scroll { x: 50.0, y: 30.0, dx: 0.0, dy: -20.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(100.0, 100.0, 0.0);
    let after = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, 1.0).expect("a GPU is available");
    // Row 0 (accent) was at the top; after one row of scroll, row 1 is.
    assert_eq!(after.pixel(50, 15), before.pixel(50, 35));
    assert_ne!(after.pixel(50, 15), before.pixel(50, 15));
    // Below the 60px viewport the surface shows, not row 3 of the list.
    assert_eq!(after.pixel(50, 75), before.pixel(50, 75));
    assert_eq!(after.pixel(50, 75), before.pixel(5, 95));
}

/// A clip inside a translated column is cut by the clip around the column:
/// nothing of it paints past the outer edge.
#[test]
fn a_clip_inside_a_translated_column_is_cut_by_the_clip_around_it() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        stack().fill_width().fill_height().fill(Tok::Surface).child(
            stack().size(100.0, 40.0).clip().child(
                column().size(100.0, 40.0).translate(60.0, 0.0).child(
                    column().size(100.0, 40.0).clip().child(el().size(100.0, 40.0).fill(Tok::Accent)),
                ),
            ),
        )
    });
    ui.frame(200.0, 60.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 200.0, 60.0, 1.0).expect("a GPU is available");
    let surface = image.pixel(190, 50);
    assert_eq!(image.pixel(30, 20), surface, "left of the moved column");
    assert_ne!(image.pixel(80, 20), surface, "the part inside both clips");
    assert_eq!(image.pixel(110, 20), surface, "past the outer clip");
}

/// A line that fits its box but reaches into a `fade_end_inset` is drawn to
/// nothing by the inset: no ink at all in the inset, ink before the fade.
#[test]
fn an_inset_fade_is_gone_before_the_inset() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let line = "Hamburgefonstiv";
    let mut probe = Ui::new(theme, move |_| column().width(380.0).child(text(line).font_size(16.0).weight(600.0)));
    probe.frame(400.0, 60.0, 0.0);
    let width = probe.scene().prims.iter().find_map(|p| match p {
        secant::scene::Prim::Text(t) => Some(t.shaped.width),
        _ => None,
    }).unwrap();
    let box_width = (width + 10.0).ceil();
    let mut ui = Ui::new(theme, move |_| {
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).align(Align::Start).child(
            row().width(box_width).height(24.0).child(text(line).font_size(16.0).weight(600.0).fade_end_inset(16.0, 40.0).grow()),
        )
    });
    ui.frame(400.0, 60.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 400.0, 60.0, 2.0).expect("a GPU is available");
    let surface = image.pixel(2, 2);
    let ink = |x0: f32, x1: f32| -> u32 {
        let mut sum = 0;
        for y in 20..68 {
            for x in (2.0 * x0) as u32..(2.0 * x1) as u32 {
                let p = image.pixel(x, y);
                sum += (0..3).map(|c| (p[c] as i32 - surface[c] as i32).unsigned_abs()).sum::<u32>();
            }
        }
        sum
    };
    let end = 10.0 + box_width - 40.0;
    assert!(ink(10.0, end - 16.0) > 0, "ink before the fade");
    assert_eq!(ink(end, 10.0 + box_width), 0, "none in the inset");
}

/// Hebrew begins at the right, so a line too long for its box keeps its right
/// end and fades at the left.
#[test]
fn a_line_that_reads_from_right_to_left_keeps_its_beginning() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        column().fill_width().fill_height().fill(Tok::Surface).padding_xy(30.0, 10.0).align(Align::Start)
            .child(row().width(160.0).height(24.0).child(text("שלום עולם ".repeat(6)).font_size(16.0).weight(600.0).fade_end(40.0).grow()))
    });
    ui.frame(220.0, 60.0, 0.0);
    let line = ui.scene().texts().next().unwrap();
    assert_eq!(line.origin[0] + line.shaped.width, 190.0);
    assert_eq!(line.fade, Some([70.0, 30.0]));
    let image = secant::gpu::snapshot(ui.scene(), 220.0, 60.0, 2.0).expect("a GPU is available");
    let surface = image.pixel(2, 2);
    let ink = |x: std::ops::Range<u32>| -> u32 {
        x.flat_map(|x| (20..68).map(move |y| (x, y))).map(|(x, y)| (0..3).map(|c| image.pixel(x, y)[c].abs_diff(surface[c]) as u32).sum::<u32>()).sum()
    };
    let (beyond, fading, before) = (ink(0..60), ink(60..140), ink(300..380));
    assert_eq!(beyond, 0, "nothing past the box");
    assert!(fading > 0 && fading < before * 7 / 10, "it fades at the left: {fading} of {before}");
}

/// A line too long for its box, set with `fade_end`, runs to the box's end
/// and fades out over its last points: ink at full strength before the
/// fade, none at the very end, and less ink across the fade than before it.
/// A line that fits draws exactly as plain text.
#[test]
fn a_faded_line_fades_to_nothing_at_its_box_end() {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let long = "Secant is a line that cuts a circle in two places";
    let mut ui = Ui::new(theme, move |_| {
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).gap(10.0).align(Align::Start).children([
            row().width(160.0).height(24.0).child(text(long).font_size(16.0).weight(600.0).fade_end(40.0).grow()),
            row().width(160.0).height(24.0).child(text("Short").font_size(16.0).weight(600.0).fade_end(40.0).grow()),
            row().width(160.0).height(24.0).child(text("Short").font_size(16.0).weight(600.0).grow()),
        ])
    });
    ui.frame(200.0, 120.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 200.0, 120.0, 2.0).expect("a GPU is available");
    let surface = image.pixel(2, 2);
    let ink = |x0: u32, x1: u32, y0: u32, y1: u32| -> u32 {
        let mut sum = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let p = image.pixel(x, y);
                sum += (0..3).map(|c| (p[c] as i32 - surface[c] as i32).unsigned_abs()).sum::<u32>();
            }
        }
        sum
    };
    // The first row's box spans x 10..170, y 10..34 (logical); at 2x:
    let (y0, y1) = (20, 68);
    let before = ink(2 * 90, 2 * 130, y0, y1);
    let fading = ink(2 * 130, 2 * 170, y0, y1);
    let last = ink(2 * 167, 2 * 170, y0, y1);
    let beyond = ink(2 * 170, 2 * 190, y0, y1);
    assert!(before > 0, "ink before the fade");
    assert!(fading < before * 6 / 10, "the fade has less ink ({fading}) than the same width before it ({before})");
    assert!(fading > 0, "the fade is a fade, not a cut");
    assert!(last < before / 100 + 50, "nothing at the very end ({last})");
    assert_eq!(beyond, 0, "nothing past the box");
    // A line that fits is drawn as plain text (rows at y 44 and 78).
    for y in 0..48 {
        for x in 20..340 {
            assert_eq!(image.pixel(x, 88 + y), image.pixel(x, 156 + y), "a fitting faded line is plain text at ({x}, {y})");
        }
    }
}

#[test]
fn edge_mask_fades_the_composited_group_in_its_own_coordinates() {
    // The overlapping siblings must fade exactly like the single child.
    // A nested layer forces the canvas path instead of the layer sheet.
    for nested in [false, true] {
        let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
        let mut ui = Ui::new(theme, move |_| {
            let mut group = stack().size(80.0, 80.0).top(8.0).left(10.0).translate(0.0, 12.0)
                .opacity_mask(OpacityMask::bottom(20.0, 40.0))
                .child(el().inset(0.0).fill(Paint::white(1.0)))
                .child(el().size(40.0, 80.0).fill(Paint::white(1.0)));
            if nested {
                group = group.child(stack().size(6.0, 6.0).opacity(0.5).child(el().inset(0.0).fill(Tok::Accent)));
            }
            stack().fill_width().fill_height().child(group)
        });
        ui.frame(120.0, 120.0, 0.0);
        let image = secant::gpu::snapshot(ui.scene(), 120.0, 120.0, 2.0).unwrap();
        for x in [48, 140] {
            assert_eq!(image.pixel(x, 62)[3], 255);
            assert!((123..=130).contains(&image.pixel(x, 120)[3]));
            assert_eq!(image.pixel(x, 180)[3], 0);
        }
    }
}
