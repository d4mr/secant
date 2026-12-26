//! Clips in clips: what is inside is cut to every one of them, each with
//! its own corners.
#![cfg(feature = "gpu")]

use secant::gpu::{Image, snapshot};
use secant::prelude::*;
use secant::scene::shape_distance;

const WHITE: Paint = Paint::Rgba([1.0; 4]);

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

/// A clip: its box on the surface, its radius, and whether it is a squircle.
#[derive(Clone, Copy, Debug)]
struct Shape {
    rect: [f32; 4],
    radius: f32,
    squircle: bool,
}

fn shape(rect: [f32; 4], radius: f32) -> Shape {
    Shape { rect, radius, squircle: false }
}

/// White, seen through `shapes`, the first the outermost.
fn nested(shapes: Vec<Shape>) -> Ui {
    fn inside(shapes: &[Shape], origin: [f32; 2]) -> El {
        let Some((first, rest)) = shapes.split_first() else { return el().inset(0.0).fill(WHITE).on_press(|_| {}) };
        let [x, y, w, h] = first.rect;
        let clip = stack().left(x - origin[0]).top(y - origin[1]).size(w, h).radius(first.radius).clip();
        let clip = if first.squircle { clip.squircle() } else { clip };
        clip.child(inside(rest, [x, y]))
    }
    let mut ui = Ui::new(theme(), move |_| stack().fill_width().fill_height().child(inside(&shapes, [0.0; 2])));
    ui.frame(200.0, 200.0, 0.0);
    ui
}

fn distance(shape: &Shape, x: f32, y: f32) -> f32 {
    let [left, top, w, h] = shape.rect;
    let half = [w / 2.0, h / 2.0];
    shape_distance([x - left - half[0], y - top - half[1]], half, [shape.radius; 4], shape.squircle)
}

/// Every pixel a whole one away from every edge is there or not as the
/// shapes say, and a press lands there or not.
fn check(shapes: &[Shape], scale: f32) -> Image {
    let ui = nested(shapes.to_vec());
    let image = snapshot(ui.scene(), 200.0, 200.0, scale).expect("a GPU is available");
    let mut wrong = Vec::new();
    for py in 0..image.height {
        for px in 0..image.width {
            let (x, y) = ((px as f32 + 0.5) / scale, (py as f32 + 0.5) / scale);
            let d = shapes.iter().map(|s| distance(s, x, y)).fold(f32::MIN, f32::max);
            if d.abs() < 1.0 / scale {
                continue;
            }
            let alpha = image.pixel(px, py)[3];
            if alpha != if d < 0.0 { 255 } else { 0 } || ui.pressable_at(x, y) != (d < 0.0) {
                wrong.push((x, y, alpha));
            }
        }
    }
    assert!(wrong.is_empty(), "{} pixels wrong of {shapes:?} at {scale}x: {:?}..", wrong.len(), &wrong[..wrong.len().min(4)]);
    image
}

/// A square picture under a sheet's round corner, a round card half
/// scrolled out of a list, and a card under the corner of the sheet the
/// list is in.
#[test]
fn each_clip_keeps_its_own_corners() {
    let sheet = shape([10.0, 10.0, 180.0, 180.0], 40.0);
    check(&[sheet, shape([10.0, 10.0, 60.0, 60.0], 0.0)], 2.0);
    check(&[sheet, shape([12.0, 12.0, 60.0, 60.0], 8.0)], 3.0);
    let list = shape([20.0, 60.0, 160.0, 100.0], 0.0);
    check(&[list, shape([40.0, 50.0, 100.0, 40.0], 16.0)], 2.0);
    check(&[list, shape([40.0, 30.0, 100.0, 40.0], 16.0)], 2.0);
    let card = shape([14.0, 4.0, 100.0, 40.0], 14.0);
    check(&[sheet, shape([10.0, 10.0, 180.0, 120.0], 0.0), card], 2.0);
    check(&[sheet, card, shape([12.0, 2.0, 30.0, 30.0], 10.0)], 2.0);
}

/// Two to four clips in each other, of any size, corners, scale and turn:
/// a point is inside what `within` makes of them when it is inside each.
#[test]
fn any_nesting_of_clips_is_all_of_them() {
    use secant::scene::{Affine, Clip};
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = move |lo: f32, hi: f32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        lo + (hi - lo) * ((seed >> 40) as f32 / (1u64 << 24) as f32)
    };
    let (mut chained, mut inside) = (0, 0);
    for case in 0..20_000 {
        let depth = 2 + case % 3;
        let turned = case % 7 == 0;
        let moved = case % 3 == 0;
        let (mut kept, mut clips, mut around) = (Vec::new(), Vec::new(), None);
        for _ in 0..depth {
            // Edges on a coarse grid meet each other often.
            let grid = |v: f32| (v / 5.0).round() * 5.0;
            let rect = [grid(random(0.0, 40.0)), grid(random(0.0, 40.0)), grid(random(20.0, 90.0)), grid(random(20.0, 90.0))];
            let radius = grid(random(0.0, 30.0));
            let radii = if random(0.0, 1.0) < 0.5 { [radius; 4] } else { [radius, 0.0, grid(random(0.0, 30.0)), 0.0] };
            let xf = if turned {
                Affine::about([50.0, 50.0], [0.0, 0.0], [1.0, 1.0], random(-1.0, 1.0))
            } else if moved {
                Affine::about([50.0, 50.0], [random(-5.0, 5.0), 0.0], [random(0.5, 1.5); 2], 0.0)
            } else {
                Affine::IDENTITY
            };
            let own = Clip::new(rect, radii, random(0.0, 1.0) < 0.5, xf);
            kept.push(own);
            around = Some(own.within(around, &mut clips));
        }
        let made = around.unwrap();
        chained += (made.outer > 0) as u32;
        for _ in 0..40 {
            let (x, y) = (random(-10.0, 130.0), random(-10.0, 130.0));
            let near = |d: f32| kept.iter().any(|c| c.contains(x + d, y) != c.contains(x, y) || c.contains(x, y + d) != c.contains(x, y));
            if near(0.02) || near(-0.02) {
                // On an edge: rounding decides.
                continue;
            }
            let all = kept.iter().all(|c| c.contains(x, y));
            inside += all as u32;
            assert_eq!(made.contains_in(&clips, x, y), all, "case {case} at {x},{y}: {kept:#?}\nmade {made:#?}\nin {clips:#?}");
        }
    }
    assert!(chained > 2000 && inside > 20_000, "{chained} nestings took several shapes, {inside} points were inside");
}
