//! Vector paths and SVG icons: parsing, layout, ink, and real pixels.

use secant::prelude::*;
use secant::vector::{Cap, Draw, Join, Seg};

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

fn end(path: &Path) -> [f32; 2] {
    match path.segs().last().unwrap() {
        Seg::Move(p) | Seg::Line(p) | Seg::Quad(_, p) | Seg::Cubic(_, _, p) => *p,
        Seg::Close => panic!("ends in a close"),
    }
}

#[test]
fn path_data_parses_absolute_relative_and_compact_forms() {
    let p = Path::parse("M10 10h5v5H10z").unwrap();
    assert_eq!(
        p.segs(),
        &[Seg::Move([10.0, 10.0]), Seg::Line([15.0, 10.0]), Seg::Line([15.0, 15.0]), Seg::Line([10.0, 15.0]), Seg::Close]
    );
    // Separators are optional where a sign or a second dot starts a number,
    // and arguments repeat their command (after `m`, as `l`).
    let p = Path::parse("m1,1 2-1.5.5.5").unwrap();
    assert_eq!(p.segs(), &[Seg::Move([1.0, 1.0]), Seg::Line([3.0, -0.5]), Seg::Line([3.5, 0.0])]);
    let p = Path::parse("M0 0C1 2 3 4 5 6s1 1 2 2").unwrap();
    // The smooth curve's first control point mirrors the last one.
    assert_eq!(p.segs()[2], Seg::Cubic([7.0, 8.0], [6.0, 7.0], [7.0, 8.0]));
    let p = Path::parse("M0 0Q5 5 10 0T20 0").unwrap();
    assert_eq!(p.segs()[2], Seg::Quad([15.0, -5.0], [20.0, 0.0]));
    assert_eq!(end(&Path::parse("M1 2e1").unwrap()), [1.0, 20.0]);
}

#[test]
fn arcs_become_curves_on_the_ellipse() {
    // Flags need no separators: `a5 5 0 01 10 0`.
    let p = Path::parse("M0 0a5 5 0 0110 0").unwrap();
    assert_eq!(end(&p), [10.0, 0.0]);
    let cubics: Vec<_> = p.segs().iter().filter(|s| matches!(s, Seg::Cubic(..))).collect();
    assert_eq!(cubics.len(), 2, "a half circle in two quarter curves");
    // The midpoint of the half circle is 5 from the center (5, 0), above it
    // (sweep 1 goes clockwise on screen, through negative y).
    let Seg::Cubic(_, _, mid) = cubics[0] else { unreachable!() };
    assert!((mid[0] - 5.0).abs() < 1e-3 && (mid[1] + 5.0).abs() < 1e-3, "{mid:?}");
    // How far from the chord each arc bulges (at its curves' middles and ends).
    let bulge = |d: &str| {
        Path::parse(d)
            .unwrap()
            .segs()
            .windows(2)
            .filter_map(|w| match (w[0], w[1]) {
                (Seg::Move(p0) | Seg::Cubic(_, _, p0), Seg::Cubic(a, b, p)) => {
                    Some((0.125 * p0[1] + 0.375 * a[1] + 0.375 * b[1] + 0.125 * p[1]).abs().max(p[1].abs()))
                }
                _ => None,
            })
            .fold(0.0f32, f32::max)
    };
    // Radius 10 over a chord of 10: the small arc bulges 10 - 8.66, the
    // large one 10 + 8.66.
    assert!((bulge("M0 0A10 10 0 0 1 10 0") - 1.34).abs() < 0.05, "{}", bulge("M0 0A10 10 0 0 1 10 0"));
    assert!(bulge("M0 0A10 10 0 1 1 10 0") > 15.0, "{}", bulge("M0 0A10 10 0 1 1 10 0"));
    // Radii too small to reach are scaled up just enough: a half circle.
    assert_eq!(end(&Path::parse("M0 0A1 1 0 0 0 10 0").unwrap()), [10.0, 0.0]);
    assert!((bulge("M0 0A1 1 0 0 0 10 0") - 5.0).abs() < 0.05);
    assert_eq!(Path::parse("M0 0A0 1 0 0 0 10 0").unwrap().segs()[1], Seg::Line([10.0, 0.0]));
}

#[test]
fn bad_path_data_says_where() {
    let err = Path::parse("M10 X").unwrap_err();
    assert!(err.contains("byte 4"), "{err}");
    assert!(Path::parse("M1e99 0").unwrap_err().contains("number"), "non-finite numbers are refused");
    assert!(Path::parse("M0 0 A1 1 0 2 0 5 5").unwrap_err().contains("arc flag"));
    assert!(Path::parse("0 0").is_err(), "data must start with a command");
    assert!(Path::parse("M0 0 R1 1").unwrap_err().contains("`R`"));
    assert!(Path::parse("").unwrap().segs().is_empty());
}

const CHECK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"
    stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
  <!-- lucide: check -->
  <path d="M20 6 9 17l-5-5"/>
</svg>"#;

#[test]
fn svg_icons_read_shapes_and_inherited_paint() {
    let check = Icon::from_svg(CHECK).unwrap();
    assert_eq!(check.view(), [0.0, 0.0, 24.0, 24.0]);
    assert_eq!(check.shapes().len(), 1, "fill=none: only the stroke");
    assert_eq!(check.shapes()[0].draw, Draw::Stroke { width: 2.0, cap: Cap::Round, join: Join::Round });
    assert_eq!(check.shapes()[0].segs.len(), 3);

    let mixed = Icon::from_svg(
        r##"<svg viewBox="0,0,10,10"><g stroke="black" stroke-width="1.5" fill="none"><circle cx="5" cy="5" r="4"/>
           <line x1="0" y1="0" x2="10" y2="10"/></g><rect x="1" y="1" width="2" height="2" rx="0.5" fill-rule="evenodd"/>
           <polygon points="0,0 1,0 1,1"/><polyline points="0 0 2 2" fill="none" stroke="#fff"/><title>x</title></svg>"##,
    )
    .unwrap();
    let draws: Vec<_> = mixed.shapes().iter().map(|s| s.draw).collect();
    assert_eq!(
        draws,
        vec![
            Draw::Stroke { width: 1.5, cap: Cap::Butt, join: Join::Miter },
            Draw::Stroke { width: 1.5, cap: Cap::Butt, join: Join::Miter },
            Draw::Fill { even_odd: true },
            Draw::Fill { even_odd: false },
            Draw::Stroke { width: 1.0, cap: Cap::Butt, join: Join::Miter },
        ],
        "the group's paint ends with the group; a plain shape fills"
    );
    assert_eq!(Icon::from_svg(r#"<svg width="16" height="8"><path d="M0 0h1"/></svg>"#).unwrap().view(), [0.0, 0.0, 16.0, 8.0]);
}

#[test]
fn unsupported_or_broken_svg_says_what() {
    let err = Icon::from_svg(r#"<svg viewBox="0 0 1 1"><g transform="scale(2)"><path d="M0 0h1"/></g></svg>"#).unwrap_err();
    assert!(err.contains("transform"), "{err}");
    assert!(Icon::from_svg(r#"<svg viewBox="0 0 1"></svg>"#).unwrap_err().contains("four numbers"));
    assert!(Icon::from_svg(r#"<svg viewBox="0 0 0 5"></svg>"#).unwrap_err().contains("empty"));
    assert!(Icon::from_svg("<path d='M0 0'/>").unwrap_err().contains("viewBox"));
    assert!(Icon::from_svg(r#"<svg viewBox="0 0 1 1"><path d="M0 0 Q"/></svg>"#).unwrap_err().contains("<path d>"));
}

#[test]
fn an_icon_is_sized_by_its_view_box_and_drawn_in_its_ink() {
    let check = Icon::from_svg(CHECK).unwrap();
    let wide = Icon::new([0.0, 0.0, 40.0, 10.0], vec![Path::rect(0.0, 0.0, 40.0, 10.0, 0.0).fill()]);
    let mut ui = Ui::new(theme(), move |_| {
        // (A column stretches its children across, as it does images.)
        column()
            .align(Align::Start)
            .child(icon(&check).label("natural"))
            .child(icon(&wide).width(20.0).label("half"))
            .child(icon(&check).size(16.0, 16.0).ink(Ink::Accent).label("accent"))
    });
    ui.frame(200.0, 200.0, 0.0);
    let tree = ui.tree_json();
    let rect = |label: &str| {
        let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap().clone();
        assert_eq!(n["role"], "image");
        std::array::from_fn::<f64, 4, _>(|i| n["rect"][i].as_f64().unwrap())
    };
    assert_eq!(rect("natural"), [0.0, 0.0, 24.0, 24.0]);
    assert_eq!(rect("half"), [0.0, 24.0, 20.0, 5.0], "the view box's aspect ratio");
    let vectors: Vec<_> = ui
        .scene()
        .prims
        .iter()
        .filter_map(|p| match p {
            secant::scene::Prim::Vector(v) => Some(v.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(vectors.len(), 3);
    assert_ne!(vectors[0].color, vectors[2].color, "the ink is the element's");
    let accent = ui.theme().accent;
    let _ = accent;
    assert!(vectors[2].color[3] > 0.99);
    // The same icon twice is one icon to the renderer.
    assert_eq!(vectors[0].icon, vectors[2].icon);
}

#[test]
fn hostile_vectors_do_not_panic() {
    for svg in [
        "",
        "<",
        "<svg",
        "<svg viewBox='nan nan nan nan'>",
        "<svg viewBox=\"0 0 1e40 1\"><path d=\"M0 0\"/></svg>",
        "<svg viewBox=\"0 0 1 1\"><path d=\"M0 0 a1 1 0 1 1 0 0 a1e30 1e-30 400 1 0 1 1 z z z\"/></svg>",
        "<svg viewBox=\"0 0 1 1\"><circle r=\"-5\"/><rect width=\"-1\" height=\"nan\" rx=\"1e30\"/><polygon points=\"1 2 3\"/></svg>",
        "<svg viewBox=\"0 0 1 1\"><g><g></svg></g></g></g>",
        "<svg viewBox=\"0 0 1 1\"><path d=\"\u{1F600}\"/></svg>",
    ] {
        let _ = Icon::from_svg(svg);
    }
    let _ = Path::parse("M.....");
    let _ = Path::parse("M 1 1 S S S");
    let _ = Path::new().move_to(f32::NAN, f32::INFINITY).arc_to(f32::NAN, 1.0, f32::NAN, true, true, 1.0, 1.0).close();
    let _ = Path::rect(0.0, 0.0, f32::NAN, -5.0, f32::INFINITY);
    let weird = Icon::new([f32::NAN, 0.0, -1.0, 0.0], vec![Path::circle(0.0, 0.0, 1e30).stroke(f32::INFINITY)]);
    assert_eq!(weird.view(), [0.0, 0.0, 1.0, 1.0], "an unusable view box becomes a unit square");
    let mut ui = Ui::new(theme(), move |_| {
        column()
            .child(icon(&weird).size(1e7, 1e7))
            .child(icon(&weird).size(0.0, f32::NAN))
            .child(icon(&weird))
    });
    ui.frame(100.0, 100.0, 0.0);
    #[cfg(feature = "gpu")]
    {
        let _ = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, 2.0);
    }
}

#[cfg(feature = "gpu")]
#[test]
fn icons_land_on_whole_device_pixels_at_any_scale() {
    // A 16x16 square inside a 24x24 view box, so its edges are at 4 and 20.
    let square = Icon::from_svg(r#"<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4z"/></svg>"#).unwrap();
    let check = Icon::from_svg(CHECK).unwrap();
    // Layout puts boxes on whole points; a transform moves them off the
    // pixel grid, and the icon is put back on it.
    for (scale, at, nudge) in [(1.0f32, 10.0f32, 0.3f32), (2.0, 10.0, 0.3), (2.0, 7.0, 0.0), (3.0, 7.0, 0.45)] {
        let (square, check) = (square.clone(), check.clone());
        let mut ui = Ui::new(theme(), move |_| {
            stack()
                .fill_width()
                .fill_height()
                .child(el().fill(Tok::Surface))
                .child(icon(&square).offset(at, at).translate(nudge, nudge).ink(Ink::Accent))
                .child(icon(&check).offset(40.0, 0.0).size(48.0, 48.0))
        });
        ui.frame(100.0, 100.0, 0.0);
        let image = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, scale).expect("a GPU is available");
        let px = |x: f32, y: f32| image.pixel(x as u32, y as u32);
        let origin = ((at + nudge) * scale).round();
        let (inner, outer) = (origin + 4.0 * scale, origin + 20.0 * scale);
        let surface = px(1.0, 1.0);
        let mid = (inner + outer) / 2.0;
        assert_ne!(px(mid, mid), surface, "filled in the ink at {scale}x");
        // The square's edges are whole device pixels: full on one side,
        // untouched on the other, with nothing in between.
        assert_eq!(px(inner, mid), px(mid, mid), "{scale}x at {at}+{nudge}: first column fully covered");
        assert_eq!(px(inner - 1.0, mid), surface, "{scale}x at {at}+{nudge}: the column before untouched");
        assert_eq!(px(outer - 1.0, mid), px(mid, mid));
        assert_eq!(px(outer, mid), surface);
        // The stroked check draws along its path: its corner at (9, 17) of
        // 24, scaled to 48 points at x = 40.
        let (cx, cy) = ((40.0 + 18.0) * scale, 34.0 * scale);
        assert_ne!(px(cx, cy), surface, "the stroke is drawn");
        assert_eq!(px((40.0 + 2.0) * scale, 46.0 * scale), surface, "away from the stroke, nothing");
    }
}

#[cfg(feature = "gpu")]
#[test]
fn shapes_add_up_and_view_boxes_need_not_start_at_zero() {
    // Two squares in a view box from (10, 10): one at its left, one at its right.
    let two = Icon::from_svg(r#"<svg viewBox="10 10 20 10"><path d="M10 10h5v5h-5z"/><rect x="25" y="10" width="5" height="5"/></svg>"#)
        .unwrap();
    let mut ui = Ui::new(theme(), move |_| {
        stack().fill_width().fill_height().child(el().fill(Tok::Surface)).child(icon(&two).size(80.0, 40.0).ink(Ink::Accent))
    });
    ui.frame(100.0, 100.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, 1.0).expect("a GPU is available");
    let surface = image.pixel(90, 90);
    assert_ne!(image.pixel(5, 5), surface, "the first square, at the view box's corner");
    assert_ne!(image.pixel(75, 5), surface, "and the second");
    assert_eq!(image.pixel(40, 5), surface, "nothing between them");
    assert_eq!(image.pixel(5, 30), surface, "nothing below them");
}

#[cfg(feature = "gpu")]
#[test]
fn a_large_icon_is_scaled_up_whole() {
    // Only the right half is filled; drawn larger than the renderer
    // rasterizes, from a smaller mask stretched over the whole box.
    let half = Icon::from_svg(r#"<svg viewBox="0 0 10 10"><path d="M5 0h5v10H5z"/></svg>"#).unwrap();
    let mut ui = Ui::new(theme(), move |_| {
        stack().fill_width().fill_height().child(el().fill(Tok::Surface)).child(icon(&half).size(400.0, 400.0).ink(Ink::Accent))
    });
    ui.frame(400.0, 400.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 400.0, 400.0, 2.0).expect("a GPU is available");
    let surface = image.pixel(100, 400);
    assert_ne!(image.pixel(700, 400), surface, "the right half, far into it");
    assert_ne!(image.pixel(790, 790), surface);
    assert_eq!(image.pixel(300, 400), surface, "the left half is empty");
}

#[cfg(feature = "gpu")]
#[test]
fn a_huge_icon_still_draws() {
    let square = Icon::from_svg(r#"<svg viewBox="0 0 10 10"><path d="M0 0h10v10H0z"/></svg>"#).unwrap();
    let mut ui = Ui::new(theme(), move |_| stack().child(icon(&square).size(3000.0, 3000.0).ink(Ink::Accent)));
    ui.frame(100.0, 100.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 100.0, 100.0, 2.0).expect("a GPU is available");
    assert!(image.pixel(100, 100)[3] > 250, "drawn, from a smaller mask: {:?}", image.pixel(100, 100));
}

/// An icon that fills its view box covers the pixels a filled box in the
/// same place does, so what is drawn as shapes meets what is drawn as boxes.
#[test]
fn icons_share_their_edges_with_boxes() {
    let mut gpu = secant::gpu::Headless::new().expect("a GPU is available");
    let whole = Icon::new([0.0, 0.0, 10.0, 10.0], vec![Path::rect(0.0, 0.0, 10.0, 10.0, 0.0).fill()]);
    let mut off = Vec::new();
    for scale in [1.0f32, 1.25, 1.5, 2.0, 3.0] {
        for (at, size) in [(10.0f32, 9.0f32), (10.0, 7.5), (10.5, 9.0), (11.0, 9.0), (10.3, 8.4), (10.7, 5.0)] {
            let shape = whole.clone();
            let picture = |whole: Option<Icon>, gpu: &mut secant::gpu::Headless| {
                let mut ui = Ui::new(theme(), move |_| {
                    let shape = match &whole {
                        Some(whole) => icon(whole).size(size, size).ink(Ink::Primary),
                        None => el().size(size, size).fill(Ink::Primary),
                    };
                    stack().fill_width().fill_height().fill(Tok::Surface).child(shape.offset(at.floor(), at.floor()).translate(at.fract(), at.fract()))
                });
                ui.frame(40.0, 40.0, 1.0 / 60.0);
                gpu.render(ui.scene(), 40.0, 40.0, scale).unwrap()
            };
            let (a, b) = (picture(Some(shape), &mut gpu), picture(None, &mut gpu));
            let differ = a.rgba.chunks(4).zip(b.rgba.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 8)).count();
            if differ > 0 {
                off.push(format!("{size} at {at}, {scale}x: {differ} pixels"));
            }
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}

/// A frame of straight bars and drawn corners, as a terminal's box drawing
/// is: each corner's ends carry on into the bars. Pictures of it, with
/// `SECANT_PICTURES` set, at 1.5x and 3x.
#[test]
fn drawn_corners_meet_straight_bars() {
    let mut gpu = secant::gpu::Headless::new().expect("a GPU is available");
    // A 2-point line along two edges of a 9-point cell, turning.
    let turn = |x: f32, y: f32| {
        let (cx, cy) = (if x > 0.0 { 1.0 } else { 8.0 }, if y > 0.0 { 1.0 } else { 8.0 });
        let line = Path::new().move_to(x, cy).quad_to(cx, cy, cx, y).stroke(2.0);
        Icon::new([0.0, 0.0, 9.0, 9.0], vec![line])
    };
    let corners = [(0.0, 0.0, turn(9.0, 9.0)), (27.0, 0.0, turn(0.0, 9.0)), (0.0, 27.0, turn(9.0, 0.0)), (27.0, 27.0, turn(0.0, 0.0))];
    for scale in [1.5f32, 3.0] {
        let corners = corners.clone();
        let mut ui = Ui::new(theme(), move |_| {
            let frame = corners.iter().map(|(x, y, corner)| icon(corner).size(9.0, 9.0).offset(11.0 + x, 11.0 + y).ink(Ink::Primary));
            let bar = |x: f32, y: f32, w: f32, h: f32| el().size(w, h).fill(Ink::Primary).offset(11.0 + x, 11.0 + y);
            stack().fill_width().fill_height().fill(Tok::Surface).children(frame).children([
                bar(9.0, 0.0, 18.0, 2.0),
                bar(9.0, 34.0, 18.0, 2.0),
                bar(0.0, 9.0, 2.0, 18.0),
                bar(34.0, 9.0, 2.0, 18.0),
            ])
        });
        ui.frame(58.0, 58.0, 1.0 / 60.0);
        let image = gpu.render(ui.scene(), 58.0, 58.0, scale).unwrap();
        if let Some(out) = std::env::var_os("SECANT_PICTURES") {
            image.write_png(&std::path::Path::new(&out).join(format!("corners_{scale}x.png"))).unwrap();
        }
        // Along the top bar's rows, from the corner into the bar, nothing
        // changes: the seam cannot be found.
        let px = |x: u32, y: u32| image.pixel(x, y);
        let (left, seam) = (px(0, 0), (20.0 * scale).round() as u32);
        let rows = |x: u32| (0..(24.0 * scale) as u32).filter(|&y| px(x, y)[0].abs_diff(left[0]) > 40).collect::<Vec<_>>();
        assert!(!rows(seam + 2).is_empty());
        assert_eq!(rows(seam - 1), rows(seam + 1), "{scale}x");
    }
}
