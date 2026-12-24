//! `Rounding::DevicePixels`: authored lengths are rounded before layout,
//! layout runs in device pixels, and absolute edges are rounded after it,
//! every midpoint toward zero. The default, `Rounding::AtPaint`, is
//! unchanged.

use secant::Rounding;
use secant::prelude::*;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn laid_out(rounding: Rounding, view: impl Fn(&mut Cx) -> El + 'static, w: f32, h: f32) -> Ui {
    let mut ui = Ui::new(theme(), view);
    ui.set_rounding(rounding);
    ui.frame(w, h, 0.0);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    ui
}

fn rect(ui: &Ui, path: &str) -> [f32; 4] {
    ui.rect_of(path).unwrap_or_else(|| panic!("no {path} in {}", ui.tree_json()))
}

fn device(scale: f32) -> Rounding {
    Rounding::DevicePixels { scale }
}

/// Device pixels of a rect in points at `scale`.
fn px(rect: [f32; 4], scale: f32) -> [f32; 4] {
    rect.map(|v| v * scale)
}

fn pinned(_: &mut Cx) -> El {
    stack().fill_width().fill_height().child(el().left(263.5).top(8.0).size(1008.5, 784.0))
}

/// A box with a half-point left edge.
#[test]
fn authored_lengths_round_to_device_pixels_midpoints_toward_zero() {
    // 2x: 527 px, already whole.
    let ui = laid_out(device(2.0), pinned, 1280.0, 800.0);
    assert_eq!(px(rect(&ui, "root/#0"), 2.0), [527.0, 16.0, 2017.0, 1568.0]);
    // 1x: 263.5 -> 263 and 1008.5 -> 1008, each on its own,
    // so the right edge is 1271, not 1272.
    let ui = laid_out(device(1.0), pinned, 1280.0, 800.0);
    assert_eq!(rect(&ui, "root/#0"), [263.0, 8.0, 1008.0, 784.0]);
    // 1.5x: 395.25 -> 395, 1512.75 -> 1513.
    let ui = laid_out(device(1.5), pinned, 1280.0, 800.0);
    let r = px(rect(&ui, "root/#0"), 1.5);
    assert!((r[0] - 395.0).abs() < 1e-3 && (r[2] - 1513.0).abs() < 1e-3, "{r:?}");
}

/// The default keeps layout in unrounded points (edges snap when painted).
#[test]
fn the_default_lays_out_in_unrounded_points() {
    let ui = laid_out(Rounding::AtPaint, pinned, 1280.0, 800.0);
    assert_eq!(rect(&ui, "root/#0"), [263.5, 8.0, 1008.5, 784.0]);
}

/// Flex shares are not authored: they land where layout puts them, and the
/// absolute edges round. Three equal shares of 100 px are 0, 33, 67, 100:
/// shared edges close, and the middle box is the one a pixel wider.
#[test]
fn flex_shares_round_by_absolute_edges_and_close() {
    let view = |_: &mut Cx| row().size(100.0, 10.0).children((0..3).map(|_| el().grow().fill_height()));
    let ui = laid_out(device(1.0), view, 100.0, 10.0);
    let rects: Vec<_> = (0..3).map(|i| rect(&ui, &format!("root/#{i}"))).collect();
    assert_eq!(rects.iter().map(|r| (r[0], r[2])).collect::<Vec<_>>(), [(0.0, 33.0), (33.0, 34.0), (67.0, 33.0)]);
}

/// An edge exactly halfway between two pixels rounds toward zero: two equal
/// shares of 3 px meet at 1.5 -> 1.
#[test]
fn a_layout_midpoint_rounds_toward_zero() {
    let view = |_: &mut Cx| row().size(3.0, 1.0).children((0..2).map(|_| el().grow().fill_height()));
    let ui = laid_out(device(1.0), view, 3.0, 1.0);
    assert_eq!(rect(&ui, "root/#0"), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(rect(&ui, "root/#1"), [1.0, 0.0, 2.0, 1.0]);
}

/// Children place from the parent's unrounded origin, not its rounded one
/// that it shows. The third of three shares of
/// 100 px starts at 66.67 (rounded, 67); a 10 px box centred in it is 11.67
/// further in: 78.33 from the unrounded origin rounds to 78, while 67 +
/// 11.67 = 78.67 would round to 79.
#[test]
fn children_place_from_unrounded_parent_origins() {
    let view = |_: &mut Cx| {
        row().size(100.0, 10.0).children((0..3).map(|_| {
            row().grow().fill_height().justify(Justify::Center).child(el().width(10.0).height(5.0))
        }))
    };
    let ui = laid_out(device(1.0), view, 100.0, 10.0);
    assert_eq!(rect(&ui, "root/#2")[0], 67.0);
    assert_eq!(rect(&ui, "root/#2/#0")[0], 78.0);
}

/// A measured leaf rounds its size up to whole device pixels, not to whole
/// points: always a whole number of device pixels, and for these strings not the whole-point
/// size.
#[test]
fn measured_text_rounds_up_to_device_pixels() {
    let mut differ = 0;
    for content in ["Measured at one and a half", "Tabs", "Downloads", "Spaces overview", "A", "Mixed widths 0123"] {
        let content = content.to_string();
        let label = content.clone();
        let view = move |_: &mut Cx| row().child(text(label.clone()));
        let points = laid_out(Rounding::AtPaint, view.clone(), 400.0, 100.0);
        let device = laid_out(device(1.5), view, 400.0, 100.0);
        let (p, d) = (rect(&points, "root/#0"), rect(&device, "root/#0"));
        assert_eq!(p[2], p[2].ceil(), "the default measures in whole points");
        for v in [d[2], d[3]] {
            let pixels = v * 1.5;
            assert!((pixels - pixels.round()).abs() < 1e-3, "whole device pixels: {pixels}");
        }
        // Up to the next device pixel: within a point of the whole-point
        // size either way (67 pt is 100.5 px at 1.5x, so 101 px: 67.33 pt).
        assert!((p[2] - d[2]).abs() < 1.0, "{d:?} vs {p:?}");
        differ += usize::from(d[2] != p[2]);
    }
    assert!(differ > 0, "device-pixel sizes are not whole-point sizes");
}

/// Changing the mode (or the scale) lays the surface out again.
#[test]
fn changing_the_rounding_lays_out_again() {
    let mut ui = Ui::new(theme(), pinned);
    ui.frame(1280.0, 800.0, 0.0);
    assert_eq!(rect(&ui, "root/#0")[0], 263.5);
    ui.set_rounding(device(1.0));
    ui.frame(1280.0, 800.0, 0.0);
    assert_eq!(rect(&ui, "root/#0")[0], 263.0);
    ui.set_rounding(device(2.0));
    ui.frame(1280.0, 800.0, 0.0);
    assert_eq!(rect(&ui, "root/#0")[0], 263.5);
}

/// Switching rounding on a `Ui` that already laid out (its layout tree is
/// kept between builds) lays out as a `Ui` that started with it.
#[test]
fn changing_rounding_lays_out_as_from_scratch() {
    let view = |_: &mut Cx| {
        column().padding(3.25).gap(1.25).child(text("a line of text at 13 points")).child(text("another").font_size(11.5)).child(el().size(10.25, 4.75))
            .child(row().gap(2.5).child(text("one")).child(text("two words").grow()).child(text("3")))
            .child(stack().child(row().left(5.5).top(1.25).child(text("floating"))))
    };
    for (from, to) in [(Rounding::AtPaint, device(1.5)), (device(1.5), device(2.0)), (device(2.0), Rounding::AtPaint)] {
        let mut ui = laid_out(from, view, 300.0, 200.0);
        ui.set_rounding(to);
        ui.frame(300.0, 200.0, 0.0);
        let fresh = laid_out(to, view, 300.0, 200.0);
        for path in ["root", "root/#0", "root/#1", "root/#2", "root/#3", "root/#3/#0", "root/#3/#1", "root/#3/#2", "root/#4/#0", "root/#4/#0/#0"] {
            assert_eq!(rect(&ui, path), rect(&fresh, path), "{path}: {from:?} -> {to:?}");
        }
    }
}
