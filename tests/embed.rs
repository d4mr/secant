//! Embedding: shared models across roots, the host clock, fixed steps, one
//! device for many targets, and host textures as elements.

use secant::gpu::{GpuContext, Headless, wgpu};
use secant::motion::FixedStep;
use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

#[derive(Clone, Default)]
struct Window {
    width: f32,
    clicks: u32,
}

fn overlay(cx: &mut Cx) -> El {
    let clicks = cx.read::<Window>().clicks;
    el().size(100.0, 40.0)
        .label(format!("clicks {clicks}"))
        .fill(Tok::Raised)
        .on_press(|act| act.update::<Window>(|w| w.clicks += 1))
}

fn underlay(cx: &mut Cx) -> El {
    let w = cx.read::<Window>();
    el().size(w.width.max(1.0), 20.0).label(format!("under {}", w.clicks))
}

#[test]
fn two_roots_read_and_write_the_same_models() {
    let models = Models::default();
    models.provide(Window { width: 300.0, clicks: 0 });
    let mut over = Ui::new(theme(), overlay).with_models(&models);
    let mut under = Ui::new(theme(), underlay).with_models(&models);
    over.frame(400.0, 300.0, DT);
    under.frame(400.0, 300.0, DT);
    assert!(under.find_label("under 0").is_some());
    let builds = under.stats().builds;

    // A press in the overlay writes the shared model; the underlay picks it
    // up on its next frame without the host doing anything.
    let (x, y) = over.find_label("clicks 0").unwrap();
    over.input(Input::PointerDown { x, y });
    over.input(Input::PointerUp { x, y });
    over.frame(400.0, 300.0, DT);
    assert!(under.animating(), "a write elsewhere must wake the other root");
    under.frame(400.0, 300.0, DT);
    assert!(under.find_label("under 1").is_some(), "{}", under.tree_json());
    assert_eq!(under.stats().builds, builds + 1);

    // The host writes through the handle; both see it.
    models.update::<Window>(|w| w.width = 120.0);
    under.frame(400.0, 300.0, DT);
    assert_eq!(under.rect_of("root").unwrap()[2], 120.0);
    assert_eq!(over.read::<Window>().width, 120.0);

    // Nothing changed: no rebuild.
    let builds = under.stats().builds;
    under.frame(400.0, 300.0, DT);
    assert_eq!(under.stats().builds, builds);
}

#[derive(Clone, Default)]
struct Spin {
    on: bool,
}

fn spinner(cx: &mut Cx) -> El {
    let on = cx.read::<Spin>().on;
    let now = cx.now();
    cx.animate_while(on);
    el().size(20.0, 20.0).label(format!("t {:.3}", now)).rotate((now * 90.0) as f32)
}

#[test]
fn views_read_the_host_clock_and_ask_for_frames() {
    let mut ui = Ui::new(theme(), spinner);
    ui.frame_at(100.0, 100.0, 10.0);
    assert!(ui.find_label("t 10.000").is_some());
    // The clock alone does not rebuild: nothing asked for time.
    let builds = ui.stats().builds;
    ui.frame_at(100.0, 100.0, 10.5);
    assert_eq!(ui.stats().builds, builds);
    assert!(!ui.animating());

    ui.provide(Spin { on: true });
    ui.frame_at(100.0, 100.0, 11.0);
    assert!(ui.animating(), "a view that asked for a frame keeps the host ticking");
    assert_eq!(ui.wake_in(), Some(0.0));
    ui.frame_at(100.0, 100.0, 11.25);
    assert!(ui.find_label("t 11.250").is_some(), "the requested frame rebuilds at the new time");
    let builds = ui.stats().builds;
    ui.frame_at(100.0, 100.0, 11.5);
    assert_eq!(ui.stats().builds, builds + 1);

    ui.provide(Spin { on: false });
    ui.frame_at(100.0, 100.0, 12.0);
    ui.frame_at(100.0, 100.0, 12.5);
    assert!(!ui.animating(), "once no view asks, frames stop");
    // The clock never runs backwards.
    ui.frame_at(100.0, 100.0, 1.0);
    assert_eq!(ui.now(), 12.5);
}

fn later(cx: &mut Cx) -> El {
    el().size(40.0, 40.0).label("tick").on_press(|act| act.request_frame()).child(text(format!("{:.2}", cx.now())))
}

#[test]
fn a_handler_can_ask_for_a_frame_that_rebuilds() {
    let mut ui = Ui::new(theme(), later);
    ui.frame(100.0, 100.0, 0.5);
    let builds = ui.stats().builds;
    let (x, y) = ui.find_label("tick").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(100.0, 100.0, 0.25);
    ui.frame(100.0, 100.0, 0.25);
    assert!(ui.stats().builds > builds);
    assert!(ui.find_label("0.75").is_some() || ui.find_label("1.00").is_some(), "{}", ui.tree_json());
}

/// A swipe's settle: an explicit Euler spring on a 16 ms step.
fn settle(state: &mut (f32, f32), dt: f32) {
    let (p, v) = state;
    let accel = -16.0 * 16.0 * *p - 2.0 * 16.0 * *v;
    *v += accel * dt;
    *p += *v * dt;
}

fn trace(frames: impl Iterator<Item = f64>) -> Vec<(f32, f32)> {
    let mut clock = FixedStep::new(0.016);
    let mut state = (1.0f32, 0.0f32);
    let mut out = Vec::new();
    for dt in frames {
        clock.run(dt, |h| {
            settle(&mut state, h);
            out.push(state);
        });
    }
    out
}

#[test]
fn fixed_steps_are_bit_identical_at_any_refresh_rate() {
    let at = |hz: f64, seconds: f64| trace(std::iter::repeat_n(1.0 / hz, (hz * seconds) as usize));
    let reference: Vec<(f32, f32)> = {
        let mut state = (1.0f32, 0.0f32);
        (0..62).map(|_| {
            settle(&mut state, 0.016);
            state
        })
        .collect()
    };
    let sixty = at(60.0, 1.0);
    let one_twenty = at(120.0, 1.0);
    let one_forty_four = at(144.0, 1.0);
    // Uneven frames: 4 to 21 ms.
    let jitter = trace((0..100).map(|i| 0.004 + (i * 7 % 18) as f64 * 0.001).chain(std::iter::once(0.0)));
    assert_eq!(sixty, reference);
    assert_eq!(one_twenty, reference);
    assert_eq!(one_forty_four, reference);
    let n = jitter.len().min(reference.len());
    assert!(n > 40);
    assert_eq!(&jitter[..n], &reference[..n], "every step is the same step, whatever the frames");
}

#[test]
fn fixed_steps_follow_the_host_clock_and_cap_a_stall() {
    let mut clock = FixedStep::new(0.016).max_steps(3);
    assert_eq!(clock.advance_to(100.0), 0, "the first reading only sets the epoch");
    assert_eq!(clock.advance_to(100.0161), 1);
    assert_eq!(clock.advance_to(100.03), 0);
    assert!(clock.alpha() > 0.8);
    assert_eq!(clock.advance_to(102.0), 3, "a two-second stall runs at most the cap");
    assert_eq!(clock.alpha(), 0.0);
    assert_eq!(clock.advance(f64::NAN), 0);
    assert_eq!(clock.advance(-1.0), 0);
}

fn solid_texture(context: &GpuContext, width: u32, height: u32, rgba: [u8; 4]) -> wgpu::TextureView {
    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("host page"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            // Left half the given color, right half black: something for a
            // blur to mix.
            let black = [0, 0, 0, rgba[3]];
            pixels.extend_from_slice(if x < width / 2 { &rgba } else { &black });
            let _ = y;
        }
    }
    context.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    texture.create_view(&Default::default())
}

#[derive(Clone, Default)]
struct Page {
    texture: Option<ExternalTexture>,
    glass: bool,
}

fn page(cx: &mut Cx) -> El {
    let page = cx.read::<Page>();
    let Some(texture) = page.texture else { return el() };
    stack().size(80.0, 40.0).child(texture_el(&texture)).child(if page.glass {
        el().offset(20.0, 0.0).size(40.0, 40.0).backdrop(Backdrop::blur(8.0))
    } else {
        el()
    })
}

fn texture_el(t: &ExternalTexture) -> El {
    texture(t).size(80.0, 40.0).fit(Fit::Stretch)
}

#[test]
fn one_device_draws_host_textures_into_every_target() {
    let context = GpuContext::new().expect("a GPU");
    let mut first = Headless::with_context(&context);
    let mut second = Headless::with_context(&context);
    assert!(first.context().same_device(second.context()));

    let page_texture = ExternalTexture::new(8, 4).opaque();
    let view = solid_texture(&context, 8, 4, [255, 0, 0, 0]);
    let mut ui = Ui::new(theme(), page);
    ui.provide(Page { texture: Some(page_texture), glass: false });
    ui.frame(80.0, 40.0, DT);

    // Without a view the element draws nothing, and the renderer says so.
    let image = first.render(ui.scene(), 80.0, 40.0, 1.0).unwrap();
    assert_eq!(image.pixel(5, 20)[3], 0);
    assert_eq!(first.stats().missing_textures, 1);

    // A texture made on the shared device draws in both targets; `opaque`
    // ignores its (zero) alpha.
    first.set_texture(&page_texture, &view);
    second.set_texture(&page_texture, &view);
    for target in [&mut first, &mut second] {
        let image = target.render(ui.scene(), 80.0, 40.0, 1.0).unwrap();
        assert_eq!(image.pixel(5, 20), [255, 0, 0, 255]);
        assert_eq!(image.pixel(75, 20), [0, 0, 0, 255]);
        assert_eq!(target.stats().missing_textures, 0);
    }

    // A backdrop above it blurs it: the seam at x = 40 becomes a ramp.
    ui.provide(Page { texture: Some(page_texture), glass: true });
    ui.frame(80.0, 40.0, DT);
    let image = first.render(ui.scene(), 80.0, 40.0, 1.0).unwrap();
    let left = image.pixel(36, 20)[0];
    let right = image.pixel(44, 20)[0];
    assert!(left > 128 && left < 255, "blurred red near the seam: {left}");
    assert!(right > 0 && right < 128, "blurred red past the seam: {right}");
    assert_eq!(image.pixel(5, 20), [255, 0, 0, 255], "outside the glass it is sharp");
}
