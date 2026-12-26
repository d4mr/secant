//! Redrawing only what changed: every frame a kept frame redraws in part
//! is the frame a full redraw makes, pixel for pixel.
#![cfg(feature = "gpu")]

use secant::gpu::{Drawn, Headless, Image, wgpu};
use secant::motion::Cycle;
use secant::prelude::*;

const W: f32 = 320.0;
const H: f32 = 200.0;
const DT: f32 = 1.0 / 120.0;

/// The frame drawn, for a caption that changes now and then.
static FRAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn theme(hue: f32) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, hue), appearance: Appearance::Dark }
}

fn hex(hex: &str) -> Paint {
    Paint::Raw(secant::color::Oklch::from_hex(hex).unwrap(), 1.0)
}

/// A spinner (a bar turning) at (x, y).
fn spinner(x: f32, y: f32) -> El {
    el().size(14.0, 4.0).offset(x, y).radius(2.0).fill(hex("#ffcc00")).cycle(Cycle::Spin { period: 0.9 })
}

/// Stripes, a glass tile with a backdrop, text, a hover button, and
/// spinners: one far from the glass, one near it, one under it (the
/// glass sees that one through its blur).
fn view(_: &mut Cx) -> El {
    let stripes = (0..20).map(|i| el().size(8.0, H).offset(16.0 * i as f32, 0.0).fill(hex(if i % 3 == 0 { "#ff4020" } else { "#2060ff" })));
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .children(stripes)
        .child(spinner(120.0, 120.0))
        .child(spinner(190.0, 130.0))
        .child(el().size(90.0, 50.0).offset(160.0, 110.0).radius(10.0).backdrop(Backdrop::blur(8.0)).fill(Paint::white(0.1)))
        .child(spinner(30.0, 140.0))
        .child(text(format!("Kept frame {}", FRAME.load(std::sync::atomic::Ordering::Relaxed) / 7)).offset(20.0, 160.0).font_size(18.0))
        .child(
            el().key("button")
                .size(80.0, 28.0)
                .offset(20.0, 60.0)
                .radius(8.0)
                .fill(hex("#303040"))
                .hover(|s| s.fill(hex("#a0a0c0")))
                .on_press(|_| {}),
        )
}

/// The HUD stand-in: a corner panel whose text changes every frame.
fn overlay(frame: usize) -> Ui {
    let mut ui = Ui::new(theme(265.0), move |_| {
        stack().fill_width().fill_height().child(
            el().size(110.0, 40.0).offset(W - 120.0, 8.0).radius(6.0).fill(Paint::black(0.6)).child(text(format!("frame {frame}")).font_size(13.0)),
        )
    });
    ui.frame(W, H, 0.0);
    ui
}

/// The two the same, to the last bit of rounding: a part is drawn with
/// its own view of the frame, so a vertex lands a hair apart and an
/// interpolated edge can round the other way. A stale or missing pixel is
/// far more than one step off.
fn same(a: &Image, b: &Image, what: &str) {
    assert_eq!((a.width, a.height), (b.width, b.height), "{what}");
    for y in 0..a.height {
        for x in 0..a.width {
            let (p, q) = (a.pixel(x, y), b.pixel(x, y));
            let off = p.iter().zip(q).map(|(p, q)| p.abs_diff(q)).max().unwrap_or(0);
            assert!(off <= 1, "{what}: at {x} {y}, {p:?} against {q:?}");
        }
    }
}

#[test]
fn a_frame_redrawn_in_part_is_the_frame_drawn_whole() {
    let mut ui = Ui::new(theme(265.0), view);
    let mut kept = Headless::new().expect("a GPU");
    let mut whole = Headless::with_context(kept.context());
    let (mut w, mut h) = (W, H);
    let mut parts = 0;
    let mut alls = 0;
    for frame in 0..90 {
        match frame {
            // Hover the button, then leave: its fill fades out over frames.
            10 => drop(ui.input(Input::PointerMove { x: 50.0, y: 70.0 })),
            30 => drop(ui.input(Input::PointerMove { x: 300.0, y: 190.0 })),
            // Resize, and back.
            50 => (w, h) = (W - 20.0, H + 10.0),
            55 => (w, h) = (W, H),
            // A new theme.
            65 => ui.set_theme(theme(140.0)),
            _ => {}
        }
        FRAME.store(frame, std::sync::atomic::Ordering::Relaxed);
        ui.frame(w, h, DT);
        let hud = overlay(frame);
        let (image, drawn) = kept.redraw(ui.scene(), w, h, 2.0, (frame >= 40).then(|| hud.scene())).unwrap();
        // The same, drawn whole.
        whole.forget();
        let (reference, all) = whole.redraw(ui.scene(), w, h, 2.0, (frame >= 40).then(|| hud.scene())).unwrap();
        assert_eq!(all, Drawn::All);
        same(&image, &reference, &format!("frame {frame} ({drawn:?})"));
        match drawn {
            Drawn::Part(_) => parts += 1,
            Drawn::All => alls += 1,
            Drawn::Nothing => {}
        }
    }
    // Spinners turn every frame: most frames are drawn in part.
    assert!(parts >= 70, "{parts} in part, {alls} whole");
}

/// The frame number a scenario's view draws, provided to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tick(usize);

/// Static stripes to show any stale pixel.
fn stripes() -> impl Iterator<Item = El> {
    (0..20).map(|i| el().size(8.0, H).offset(16.0 * i as f32, 0.0).fill(hex(if i % 3 == 0 { "#ff4020" } else { "#2060ff" })))
}

/// `frames` frames of `view` drawn in part against drawn whole, the same
/// each time; at least `parts` of them drawn in part. Returns the largest
/// share of the frame a part-drawn frame took.
fn scenario(what: &str, frames: usize, parts: usize, view: impl Fn(&mut Cx, usize) -> El + 'static) -> f32 {
    let mut ui = Ui::new(theme(265.0), move |cx| {
        let n = cx.read::<Tick>().0;
        view(cx, n)
    });
    let mut kept = Headless::new().expect("a GPU");
    let mut whole = Headless::with_context(kept.context());
    let mut drawn_in_part = 0;
    let mut most = 0.0f32;
    for n in 0..frames {
        ui.provide(Tick(n));
        ui.frame(W, H, DT);
        let (image, drawn) = kept.redraw(ui.scene(), W, H, 2.0, None).unwrap();
        whole.forget();
        let (reference, _) = whole.redraw(ui.scene(), W, H, 2.0, None).unwrap();
        same(&image, &reference, &format!("{what}: frame {n} ({drawn:?})"));
        if matches!(drawn, Drawn::Part(_)) {
            drawn_in_part += 1;
            most = most.max(kept.stats().pixels as f32 / (W * H * 4.0));
        }
    }
    assert!(drawn_in_part >= parts, "{what}: {drawn_in_part} of {frames} drawn in part");
    most
}

/// A box that moves leaves nothing behind where it was.
#[test]
fn a_moving_box_leaves_nothing_where_it_was() {
    scenario("moving", 12, 10, |_, n| {
        stack().fill_width().fill_height().fill(Tok::Surface).children(stripes()).child(
            el().size(30.0, 20.0).offset(20.0 + 13.37 * n as f32, 40.3 + 3.1 * n as f32).radius(6.0).rotate(7.0 * n as f32).fill(hex("#ffffff")),
        )
    });
}

/// Italic glyphs reach past their line's box; a change of ink alone (no
/// other part of the text changes) is still a change.
#[test]
fn text_whose_ink_changes_is_drawn_again_to_the_tips_of_its_glyphs() {
    scenario("ink", 6, 5, |_, n| {
        let ink = if n % 2 == 0 { hex("#ffffff") } else { hex("#20ff60") };
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .children(stripes())
            .child(rich_text("ffjfy", vec![secant::text::Span::new(0..5).ink(ink).italic()]).font_size(56.0).offset(40.0, 40.0))
    });
}

/// A shadow whose color changes alone (the box does not) is a change, to
/// the shadow's edge.
#[test]
fn a_shadow_that_changes_alone_is_drawn_again() {
    scenario("shadow", 6, 5, |_, n| {
        let color = if n % 2 == 0 { Paint::black(0.9) } else { hex("#40ff40") };
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .children(stripes())
            .child(el().size(60.0, 40.0).offset(120.0, 60.0).radius(8.0).fill(hex("#303040")).shadow(Shadow::drop(6.0, 24.0).paint(color)))
    });
}

/// Glass shows what is under it and near it, blurred: a block moving
/// beside it and then under it changes all of it.
#[test]
fn glass_is_drawn_again_when_what_it_sees_changes() {
    scenario("glass", 14, 6, |_, n| {
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .children(stripes())
            .child(el().size(16.0, 16.0).offset(30.0 + 8.0 * n as f32, 90.0).fill(hex("#ffff00")))
            .child(el().size(120.0, 80.0).offset(150.0, 60.0).radius(12.0).backdrop(Backdrop::blur(16.0)).fill(Paint::white(0.05)))
    });
}

/// A host texture's pixels change without the scene changing: every frame
/// draws its own box again, what glass shows of it, and nothing else.
#[test]
fn a_host_texture_is_drawn_again_in_its_own_box() {
    const SIDE: u32 = 32;
    for (what, glass, most) in [("alone", false, 0.05), ("under glass", true, 0.30)] {
        let page = ExternalTexture::new(SIDE, SIDE).opaque();
        let shown = page.clone();
        let mut ui = Ui::new(theme(265.0), move |_| {
            let bar = el().size(60.0, 60.0).offset(30.0, 30.0).radius(12.0).backdrop(Backdrop::blur(4.0)).fill(Paint::white(0.05));
            stack()
                .fill_width()
                .fill_height()
                .fill(Tok::Surface)
                .children(stripes())
                .child(texture(&shown).size(40.0, 40.0).offset(10.0, 10.0).radius(8.0))
                .children(glass.then_some(bar))
        });
        let mut kept = Headless::new().expect("a GPU");
        let mut whole = Headless::with_context(kept.context());
        let context = kept.context().clone();
        let host = context.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = host.create_view(&Default::default());
        kept.set_texture(&page, &view);
        whole.set_texture(&page, &view);
        ui.frame(W, H, DT);
        for n in 0..4u8 {
            // The host draws; the scene is the same one.
            let pixels: Vec<u8> = (0..SIDE * SIDE).flat_map(|_| [60 * n, 255 - 60 * n, 128, 255]).collect();
            let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE * 4), rows_per_image: None };
            context.queue.write_texture(host.as_image_copy(), &pixels, layout, host.size());
            let (image, drawn) = kept.redraw(ui.scene(), W, H, 2.0, None).unwrap();
            whole.forget();
            let (reference, _) = whole.redraw(ui.scene(), W, H, 2.0, None).unwrap();
            same(&image, &reference, &format!("{what}: frame {n} ({drawn:?})"));
            if n > 0 {
                assert!(matches!(drawn, Drawn::Part(_)), "{what}: frame {n} drew {drawn:?}");
                let share = kept.stats().pixels as f32 / (W * H * 4.0);
                assert!(share < most, "{what}: {share} of the frame");
            }
        }
    }
}

/// The same scene over another clear color is another frame.
#[test]
fn another_clear_color_draws_the_whole_frame() {
    let mut ui = Ui::new(theme(265.0), |_| stack().fill_width().fill_height().child(el().size(20.0, 20.0).fill(hex("#ffffff"))));
    ui.frame(W, H, DT);
    let headless = Headless::new().expect("a GPU");
    let context = headless.context();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = secant::gpu::Renderer::new(&context.device, format);
    let mut redraw = secant::gpu::Redraw::new(format);
    let mut draw = |clear| {
        let mut encoder = context.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let drawn = redraw.draw(&context.device, &context.queue, &mut encoder, &mut renderer, (64, 64), 2.0, ui.scene(), Some(clear));
        context.queue.submit([encoder.finish()]);
        drawn
    };
    assert_eq!(draw([0.0; 4]), Drawn::All);
    assert_eq!(draw([0.0; 4]), Drawn::Nothing);
    assert_eq!(draw([0.2, 0.0, 0.0, 1.0]), Drawn::All);
}

/// Gradients, shadows and rich text in both: drawn as one scene (the
/// overlay appended) they are what the frame and an overlay pass over it
/// draw.
#[test]
fn an_overlay_appended_to_the_scene_draws_as_an_overlay_pass_does() {
    fn decorated(x: f32, a: &'static str, b: &'static str) -> El {
        stack().fill_width().fill_height().children([
            el().size(80.0, 50.0).offset(x, 20.0).radius(8.0).fill(Gradient::horizontal().stop(0.0, hex(a)).stop(1.0, hex(b))).shadow(Shadow::drop(4.0, 12.0).paint(hex(b))),
            rich_text("rich ink", vec![secant::text::Span::new(0..4).ink(hex(a)), secant::text::Span::new(5..8).ink(hex(b))]).font_size(20.0).offset(x, 100.0),
        ])
    }
    let mut under = Ui::new(theme(265.0), |_| stack().fill_width().fill_height().fill(Tok::Surface).children(stripes()).child(decorated(20.0, "#ff00ff", "#00ffff")));
    let mut over = Ui::new(theme(140.0), |_| decorated(180.0, "#ffff00", "#40ff40"));
    under.frame(W, H, DT);
    over.frame(W, H, DT);
    let mut merged = under.scene().clone();
    merged.append(over.scene());
    let mut one = Headless::new().expect("a GPU");
    let mut two = Headless::with_context(one.context());
    let (image, _) = one.redraw(&merged, W, H, 2.0, None).unwrap();
    let (reference, _) = two.redraw(under.scene(), W, H, 2.0, Some(over.scene())).unwrap();
    same(&image, &reference, "appended");
}

/// Changes far apart are drawn as parts of their own, not the frame
/// around both (here most of it).
#[test]
fn changes_in_opposite_corners_are_drawn_as_two_parts() {
    scenario("corners", 6, 5, |_, n| {
        let paint = |k| hex(if (n + k) % 2 == 0 { "#ffffff" } else { "#ff00ff" });
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .children(stripes())
            .child(el().size(20.0, 20.0).offset(6.0, 6.0).radius(4.0).fill(paint(0)))
            .child(el().size(20.0, 20.0).offset(W - 26.0, H - 26.0).radius(4.0).fill(paint(1)))
    });
}

/// Two changes with still things between them in paint order are two
/// parts: what lies between is not drawn again.
#[test]
fn changes_far_apart_in_paint_order_leave_what_is_between_alone() {
    let between = |n: usize| {
        let paint = |k: usize| hex(if (n + k).is_multiple_of(2) { "#ffffff" } else { "#ff00ff" });
        stack()
            .fill_width()
            .fill_height()
            .fill(Tok::Surface)
            .child(el().size(20.0, 20.0).offset(6.0, 6.0).fill(paint(0)))
            .children(stripes())
            .child(el().size(20.0, 20.0).offset(W - 26.0, H - 26.0).fill(paint(1)))
    };
    scenario("between", 6, 5, move |_, n| between(n));
}

/// A window's page card: a shadow on a clear box, an opaque box over it, a
/// border, and an inner shadow, on a grainy gradient.
fn card(x: f32, y: f32, w: f32, h: f32) -> [El; 3] {
    let at = move || el().left(x).top(y).size(w, h);
    [
        at().radius(9.0).fill(Paint::Clear).shadows([
            Shadow::drop(3.0, 8.0).x(1.5).spread(-1.0).paint(Paint::black(0.6)).falloff(Falloff::Gpui).show_under(),
            Shadow::drop(0.0, 2.0).spread(0.5).paint(hex("#ffee00")),
        ]),
        at().radius(12.0).squircle().fill(hex("#205040")),
        at().radius(9.0).border(1.5, hex("#ff80c0")).shadows([Shadow::inner(2.0, 6.0).paint(Paint::white(0.7))]),
    ]
}

fn ground() -> El {
    let blend = Gradient::linear(130.0).stop(0.0, hex("#803010")).stop(1.0, hex("#102080"));
    stack().fill_width().fill_height().child(el().inset(0.0).fill(blend).grain(0.4))
}

/// A box as large as the window whose edges move is drawn again along
/// those edges, and looks as if drawn whole: one edge (a sidebar dragged
/// wider), a gap between two (a split divided anew), all four (a page
/// stepping back), and the clip on what is inside it.
#[test]
fn a_large_box_whose_edges_move_is_drawn_again_along_them() {
    let one = scenario("one edge", 14, 13, |_, n| ground().children(card(20.0 + 1.37 * n as f32, 20.0, 280.0 - 1.37 * n as f32, 160.0)));
    assert!(one < 0.35, "one edge took {one}");
    let gap = scenario("two edges", 14, 13, |_, n| {
        let at = 140.0 + 2.6 * n as f32;
        ground().children(card(-40.0, 8.0, at + 36.0, 230.0)).children(card(at + 4.0, 8.0, 400.0 - at, 230.0))
    });
    assert!(gap < 0.45, "two edges took {gap}");
    scenario("four edges", 14, 0, |_, n| {
        let by = 0.4 * n as f32;
        ground().children(card(12.0 + by, 12.0 + by, 296.0 - 2.0 * by, 176.0 - 2.0 * by))
    });
    let clip = scenario("clip", 14, 13, |_, n| {
        ground().child(
            stack().left(10.0).top(10.0).size(300.0 - 3.3 * n as f32, 180.0).radius(14.0).clip().child(el().inset(0.0).fill(hex("#30a0ff"))).children(stripes()),
        )
    });
    assert!(clip < 0.35, "the clip took {clip}");
}

/// A ground that changes under an opaque box standing still is drawn again
/// around the box only, and looks as if drawn whole: a theme fading behind
/// a page. Not where the box lets it through (translucent, in a faded
/// group, clipped), where glass looks under it, or where the box changes.
#[test]
fn a_ground_that_changes_is_drawn_again_around_the_box_over_it() {
    fn ground(n: usize) -> El {
        let blend = Gradient::linear(130.0 + n as f32).stop(0.0, hex("#803010")).stop(1.0, Paint::hsla(0.05 * n as f32, 0.6, 0.3, 1.0));
        stack().fill_width().fill_height().child(el().inset(0.0).fill(blend).grain(0.4))
    }
    let around = scenario("under a card", 10, 9, |_, n| ground(n).children(card(30.0, 10.0, 286.0, 180.0)));
    assert!(around < 0.5, "it took {around}");
    // Something on the card and something beside it move as well.
    scenario("things move too", 10, 0, |_, n| {
        let dot = |x: f32, y: f32| el().left(x + 2.3 * n as f32).top(y).size(9.0, 9.0).radius(4.5).fill(hex("#ffffff"));
        ground(n).child(dot(2.0, 60.0)).children(card(30.0, 10.0, 286.0, 180.0)).child(dot(80.0, 90.0))
    });
    let through = |what: &str, over: fn(usize) -> El| scenario(what, 6, 0, move |_, n| ground(n).child(over(n)));
    through("translucent", |_| el().left(30.0).top(10.0).size(286.0, 180.0).fill(Paint::black(0.6)));
    through("a faded group", |_| stack().left(30.0).top(10.0).size(286.0, 180.0).opacity(0.5).child(el().inset(0.0).fill(hex("#205040"))).child(el().size(20.0, 20.0).fill(hex("#ffffff"))));
    through("a clip", |_| stack().left(30.0).top(10.0).size(286.0, 180.0).radius(60.0).clip().child(el().inset(0.0).fill(hex("#205040"))));
    through("a box that fades", |n| el().left(30.0).top(10.0).size(286.0, 180.0).fill(Paint::hsla(0.4, 0.5, 0.05 * n as f32, 1.0)));
    through("glass over a box", |_| {
        stack().inset(0.0).child(el().left(30.0).top(10.0).size(286.0, 180.0).fill(hex("#205040"))).child(el().left(4.0).top(40.0).size(120.0, 60.0).backdrop(Backdrop::blur(12.0)))
    });
}
