//! Borders and knockout shadows are drawn as rings around the inside they
//! leave as it is, so a large panel costs its edges and not its area. The
//! rings change no pixel: every shape, place, width, corner and transform
//! draws exactly what drawing each primitive's whole box draws, at every
//! scale, and so does the browser chrome. So does leaving undrawn the part
//! of a box an opaque box painted later covers.
#![cfg(feature = "gpu")]

#[path = "../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

use secant::gpu::{Headless, Image};
use secant::prelude::*;
use secant::scene::{Affine, BackdropFx, BorderPlace, Layer, Prim, Quad, Scene, ShadowFx, Span as Run};
use secant_kit::chrome::PALETTES;

fn same(scene: &Scene, w: f32, h: f32, scale: f32, what: &str) {
    let mut gpu = Headless::new().expect("gpu");
    let ring: Image = gpu.render(scene, w, h, scale).expect("render");
    gpu.draw_whole_boxes(true);
    let whole: Image = gpu.render(scene, w, h, scale).expect("render");
    let differ = ring.rgba.chunks(4).zip(whole.rgba.chunks(4)).enumerate().find(|(_, (a, b))| a != b);
    if let Some((i, (a, b))) = differ {
        let (x, y) = (i as u32 % ring.width, i as u32 / ring.width);
        panic!("{what} @{scale}x: ({x}, {y}) is {a:?} drawn as a ring, {b:?} drawn whole");
    }
}

/// A sheet of boxes: every border place, uneven widths, round and squircle
/// corners from none to more than the box can hold, hairlines, a rotated
/// and a scaled one; each also casting knockout shadows, sharp and soft,
/// spread both ways and offset.
fn sheet() -> Scene {
    let mut scene = Scene::default();
    scene.prims.push(Prim::Quad(Quad::new([0.0, 0.0, 640.0, 480.0], [0.2, 0.25, 0.3, 1.0])));
    let places = [BorderPlace::Inside, BorderPlace::Center, BorderPlace::Outside];
    let widths = [[1.0; 4], [3.0, 1.0, 6.0, 0.5], [12.0, 12.0, 12.0, 12.0], [0.0, 4.0, 0.0, 4.0]];
    let radii = [[0.0; 4], [6.0; 4], [24.0, 4.0, 0.0, 40.0], [200.0; 4]];
    let xfs = [Affine::IDENTITY, Affine([0.96, 0.28, -0.28, 0.96, 30.0, -20.0]), Affine([1.5, 0.0, 0.0, 1.5, -40.0, -30.0])];
    let mut n = 0;
    for (pi, place) in places.iter().enumerate() {
        for (wi, w) in widths.iter().enumerate() {
            for (ri, r) in radii.iter().enumerate() {
                let x = 12.0 + ((wi * 4 + ri) % 8) as f32 * 78.0;
                let y = 12.0 + (pi * 2 + (wi * 4 + ri) / 8) as f32 * 76.0;
                let mut q = Quad::new([x, y, 60.0 + (n % 3) as f32 * 4.5, 52.0], [0.9, 0.5, 0.2, 0.0]);
                q.radii = *r;
                q.squircle = n % 2 == 1;
                q.border_widths = *w;
                q.border_place = *place;
                q.hairline = n % 7 == 3;
                q.border_color = [0.8, 0.8, 0.9, 0.9];
                q.xf = xfs[n % xfs.len()];
                let start = scene.shadows.len() as u32;
                for (sigma, spread, offset) in [(0.0, 0.0, [0.0, 0.0]), (1.1, 0.0, [0.0, 1.1]), (7.75, 2.0, [3.0, 6.0]), (13.5, -1.5, [0.0, 2.4])] {
                    scene.shadows.push(ShadowFx {
                        offset,
                        sigma,
                        spread,
                        color: [0.0, 0.0, 0.0, 0.4],
                        inset: false,
                        knockout: true,
                        gpui: n % 5 == 4,
                    });
                }
                q.shadows = Run { start, len: 4 };
                scene.prims.push(Prim::Quad(q));
                n += 1;
            }
        }
    }
    scene
}

#[test]
fn rings_draw_what_whole_boxes_draw() {
    let scene = sheet();
    for scale in [1.0, 1.5, 2.0] {
        same(&scene, 640.0, 480.0, scale, "sheet");
    }
}

#[test]
fn the_chrome_drawn_with_rings_is_the_chrome_drawn_whole() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), view::browser);
    ui.provide(view::Browser::default());
    let scene = ui.frame(view::W, view::H, 1.0 / 120.0).clone();
    for scale in [1.0, 2.0] {
        same(&scene, view::W, view::H, scale, "chrome");
    }
}

/// Translucent grainy stripes with borders over a moved opaque floor, under
/// two opaque panes: one round squircle, one moved, with an opaque badge on
/// it. Glass painted before the first pane reads what is under it, so
/// nothing beneath that pane may go undrawn; glass after the badge reads
/// the panes themselves. A turned opaque box, a small one, one in a
/// translucent group and a translucent scrim cover nothing, and a group
/// under the moved pane keeps its box.
fn panes() -> Scene {
    let glass = |rect: [f32; 4], sigma: f32| {
        let mut q = Quad::new(rect, [0.0; 4]);
        q.backdrop = Some(BackdropFx { sigma, saturation: 1.4, brightness: 1.0, lightness: [0.0, 1.0], tint: [0.05, 0.05, 0.08, 0.1], refraction: 0.0, under: [0.0; 4] });
        Prim::Quad(q)
    };
    let mut scene = Scene::default();
    let mut floor = Quad::new([-10.0, -5.0, 650.0, 490.0], [0.0, 0.0, 0.0, 1.0]);
    floor.xf = Affine([1.0, 0.0, 0.0, 1.0, 10.0, 5.0]);
    scene.prims.push(Prim::Quad(floor));
    for i in 0..8 {
        let a = 0.62;
        let mut q = Quad::new([i as f32 * 80.0, 0.0, 80.0, 480.0], [0.9 * a, (0.2 + i as f32 * 0.1) * a, 0.5 * a, a]);
        q.grain = 0.05;
        q.border_widths = [0.0, 1.0, 0.0, 0.0];
        q.border_color = [0.3, 0.3, 0.3, 0.5];
        scene.prims.push(Prim::Quad(q));
    }
    scene.prims.push(glass([40.0, 40.0, 160.0, 50.0], 4.0));
    scene.prims.push(Prim::Layer(Layer { opacity: 0.5, mask: None, bounds: [470.0, 120.0, 90.0, 90.0] }));
    scene.prims.push(Prim::Quad(Quad::new([470.0, 120.0, 90.0, 90.0], [0.2, 0.7, 0.7, 0.8])));
    scene.prims.push(Prim::EndLayer);
    let mut a = Quad::new([60.0, 100.0, 240.0, 300.0], [0.12, 0.12, 0.14, 1.0]);
    a.radii = [12.0; 4];
    a.squircle = true;
    scene.prims.push(Prim::Quad(a));
    let mut b = Quad::new([400.0, 60.0, 220.0, 400.0], [0.16, 0.15, 0.13, 1.0]);
    b.radii = [24.0, 24.0, 0.0, 24.0];
    b.squircle = true;
    b.xf = Affine([1.0, 0.0, 0.0, 1.0, 10.0, 5.0]);
    scene.prims.push(Prim::Quad(b));
    let mut turned = Quad::new([200.0, 400.0, 150.0, 60.0], [0.3, 0.2, 0.1, 1.0]);
    turned.xf = Affine([0.96, 0.28, -0.28, 0.96, 30.0, -20.0]);
    scene.prims.push(Prim::Quad(turned));
    scene.prims.push(Prim::Quad(Quad::new([10.0, 420.0, 50.0, 50.0], [0.4, 0.4, 0.4, 1.0])));
    // A translucent scrim covers what is under it only partly.
    scene.prims.push(Prim::Quad(Quad::new([100.0, 400.0, 200.0, 70.0], [0.0, 0.0, 0.0, 0.7])));
    scene.prims.push(Prim::Layer(Layer { opacity: 0.5, mask: None, bounds: [320.0, 380.0, 70.0, 90.0] }));
    scene.prims.push(Prim::Quad(Quad::new([320.0, 380.0, 70.0, 90.0], [0.7, 0.7, 0.2, 1.0])));
    scene.prims.push(Prim::EndLayer);
    // Off the pixel grid with barely rounded corners: those cover partly.
    let mut badge = Quad::new([450.3, 330.6, 80.0, 80.0], [0.5, 0.1, 0.1, 1.0]);
    badge.radii = [0.4; 4];
    scene.prims.push(Prim::Quad(badge));
    scene.prims.push(glass([420.0, 200.0, 100.0, 60.0], 10.0));
    scene
}

#[test]
fn what_an_opaque_box_covers_goes_undrawn_and_changes_no_pixel() {
    let scene = panes();
    for scale in [1.0, 1.5, 2.0] {
        same(&scene, 640.0, 480.0, scale, "panes");
        let mut gpu = Headless::new().expect("gpu");
        gpu.render(&scene, 640.0, 480.0, scale).expect("render");
        // The floor and the three stripes under the moved pane, and that
        // pane under the badge; nothing under the first pane, which the
        // glass before it reads.
        assert_eq!(gpu.stats().holes, 5, "@{scale}x");
        // And they are left undrawn: without the panes over them, the
        // floor and stripes show nothing deep inside the moved pane.
        gpu.leave_out_covers(true);
        let shown = gpu.render(&scene, 640.0, 480.0, scale).expect("render");
        let at = |x: f32, y: f32| ((y * scale) as u32 * shown.width + (x * scale) as u32) as usize * 4;
        assert_eq!(shown.rgba[at(570.0, 280.0) + 3], 0, "@{scale}x: a hole");
        assert!(shown.rgba[at(380.0, 150.0) + 3] > 0, "@{scale}x: no hole beside the pane");
        gpu.draw_whole_boxes(true);
        let whole = gpu.render(&scene, 640.0, 480.0, scale).expect("render");
        assert_eq!(gpu.stats().holes, 0, "@{scale}x: drawn whole");
        assert!(whole.rgba[at(570.0, 280.0) + 3] > 0, "@{scale}x: drawn whole, no hole");
    }
}

/// A knockout shadow is the shadow where its shape does not cover: at the
/// shape's antialiased edge, the shadow times what the shape leaves
/// uncovered (and nothing where it covers whole, which the shader skips).
#[test]
fn a_knockout_shadow_shows_through_its_shapes_soft_edge() {
    let shape = |knockout: Option<bool>| {
        let mut scene = Scene::default();
        let mut q = Quad::new([40.0, 30.0, 120.0, 70.0], [1.0, 1.0, 1.0, if knockout.is_none() { 1.0 } else { 0.0 }]);
        q.radii = [18.0, 4.0, 30.0, 0.0];
        q.xf = Affine([0.96, 0.28, -0.28, 0.96, 20.0, -10.0]);
        if let Some(knockout) = knockout {
            scene.shadows.push(ShadowFx {
                offset: [0.0, 2.0],
                sigma: 6.0,
                spread: 0.0,
                color: [0.0, 0.0, 0.0, 0.8],
                inset: false,
                knockout,
                gpui: false,
            });
            q.shadows = Run { start: 0, len: 1 };
        }
        scene.prims.push(Prim::Quad(q));
        scene
    };
    let mut gpu = Headless::new().expect("gpu");
    let render = |gpu: &mut Headless, s: &Scene| gpu.render(s, 220.0, 160.0, 2.0).expect("render");
    let (kept, all, cover) = (render(&mut gpu, &shape(Some(true))), render(&mut gpu, &shape(Some(false))), render(&mut gpu, &shape(None)));
    let mut edge = 0;
    for i in 0..kept.rgba.len() / 4 {
        let c = cover.rgba[i * 4 + 3] as f32 / 255.0;
        let want = all.rgba[i * 4 + 3] as f32 * (1.0 - c);
        let got = kept.rgba[i * 4 + 3] as f32;
        if c > 0.0 && c < 1.0 && want > 4.0 {
            edge += 1;
        }
        assert!((got - want).abs() <= 2.0, "pixel {i}: alpha {got}, the shadow {} times {:.3} uncovered is {want:.1}", all.rgba[i * 4 + 3], 1.0 - c);
    }
    assert!(edge > 50, "the edge has shadow showing through it ({edge} pixels)");
}

/// On a transparent overlay layer where left is transparent (host underlay)
/// and right is opaque white (captured web page), a glass panel straddling the
/// seam with `under` set must seal to full opacity (alpha 255) everywhere
/// inside the panel and blur continuously across the seam with zero hard step.
#[test]
fn backdrop_under_seals_transparent_opaque_seams() {
    let mut scene = Scene::default();
    // Right half: opaque bright white captured page starting at x = 200.
    scene.prims.push(Prim::Quad(Quad::new([200.0, 0.0, 200.0, 200.0], [1.0, 1.0, 1.0, 1.0])));
    // Glass panel straddling x = 200 (100..300) with dark purple host base.
    let mut glass = Quad::new([100.0, 40.0, 200.0, 120.0], [0.0; 4]);
    glass.radii = [16.0; 4];
    glass.squircle = true;
    glass.backdrop = Some(BackdropFx {
        sigma: 22.0,
        saturation: 1.2,
        brightness: 1.0,
        lightness: [0.14, 0.72],
        tint: [0.06, 0.04, 0.08, 0.50],
        refraction: 0.0,
        under: [0.08, 0.04, 0.10, 1.0],
    });
    scene.prims.push(Prim::Quad(glass));

    let mut gpu = Headless::new().expect("gpu");
    let img = gpu.render(&scene, 400.0, 200.0, 1.0).expect("render");
    let y = 100u32;
    let mut max_step = 0u8;
    for x in 120..280u32 {
        let p = img.pixel(x, y);
        assert_eq!(p[3], 255, "interior glass pixel ({x}, {y}) must be sealed opaque, got {p:?}");
        if x > 120 {
            let prev = img.pixel(x - 1, y);
            for c in 0..3 {
                max_step = max_step.max(p[c].abs_diff(prev[c]));
            }
        }
    }
    // Smooth Gaussian gradient across the seam: no 1-pixel cliff.
    assert!(max_step <= 4, "hard seam detected across x=200 boundary: max adjacent channel step = {max_step}");
    // Confirm the blur actually transitioned from dark (left) to brighter (right).
    let left = img.pixel(125, y);
    let right = img.pixel(275, y);
    assert!(right[0] > left[0] + 15, "expected smooth transition from dark base ({left:?}) to blurred white ({right:?})");
}
