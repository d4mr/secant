//! Where the browser chrome's frame goes on the GPU: the divider-drag frame
//! drawn whole, timed with timestamp queries, then again with one part of
//! the scene left out at a time (backdrops, shadows, text, grain), and at
//! 1x against 2x. The difference each part makes is what it costs.
//!
//! The time is the driver's count of this process's own GPU time (what
//! the bench's "own gpu" reads) over frames submitted back to back, so the
//! GPU stays clocked up as it is through a drag.
//!
//! `cargo run --release -p secant-shell --example frame_cost`
//! (`SECANT_COST_FRAMES` frames per variant, default 120.)

#[path = "../../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

use secant::gpu::{GpuContext, Renderer, wgpu};
use secant::prelude::*;
use secant::scene::{Prim, Scene, Span as Run};
use secant_shell::gpu_load;
use secant_kit::chrome::PALETTES;

/// The drag: the same frames for every variant.
fn frames(n: usize) -> Vec<Scene> {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), view::browser);
    ui.provide(view::Browser::default());
    ui.frame(view::W, view::H, 1.0 / 120.0);
    (0..n)
        .map(|i| {
            ui.update::<view::Browser>(|b| b.split = 0.3 + 0.45 * ((i as f32 * 0.05).sin() * 0.5 + 0.5));
            ui.frame(view::W, view::H, 1.0 / 120.0).clone()
        })
        .collect()
}

fn variant(scene: &Scene, name: &str) -> Scene {
    let mut s = scene.clone();
    for prim in &mut s.prims {
        if let Prim::Quad(q) = prim {
            match name {
                "no backdrops" => q.backdrop = None,
                "no shadows" => q.shadows = Run { start: q.shadows.start, len: 0 },
                // The window's own shadows, then everything else's.
                "no window shadows" if q.rect[2] * q.rect[3] > 0.5 * view::W * view::H => q.shadows = Run { start: q.shadows.start, len: 0 },
                "no inner shadows" if q.rect[2] * q.rect[3] <= 0.5 * view::W * view::H => q.shadows = Run { start: q.shadows.start, len: 0 },
                "no grain" => q.grain = 0.0,
                "no refraction" => {
                    if let Some(b) = &mut q.backdrop {
                        b.refraction = 0.0
                    }
                }
                "half blur" => {
                    if let Some(b) = &mut q.backdrop {
                        b.sigma *= 0.5
                    }
                }
                "double blur" => {
                    if let Some(b) = &mut q.backdrop {
                        b.sigma *= 2.0
                    }
                }
                "no blur" => {
                    if let Some(b) = &mut q.backdrop {
                        b.sigma = 0.0
                    }
                }
                "plain glass" => {
                    // No lightness or saturation change: the composite's
                    // colour work skipped.
                    if let Some(b) = &mut q.backdrop {
                        b.saturation = 1.0;
                        b.brightness = 1.0;
                        b.lightness = [0.0, 1.0];
                    }
                }
                _ => {}
            }
        }
    }
    match name {
        "no text" => s.prims.retain(|p| !matches!(p, Prim::Text(_))),
        "empty" => s.prims.clear(),
        "one quad" => {
            s.prims.clear();
            s.prims.push(Prim::Quad(secant::scene::Quad::new([0.0, 0.0, view::W, view::H], [0.1, 0.1, 0.1, 1.0])));
        }
        _ => {}
    }
    s
}

fn main() {
    let count = std::env::var("SECANT_COST_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    let cx = GpuContext::new().expect("gpu");
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let scenes = frames(count);
    let census = |s: &Scene| {
        let mut k = [0usize; 5];
        for p in &s.prims {
            match p {
                Prim::Quad(q) if q.backdrop.is_some() => k[0] += 1,
                Prim::Quad(q) if q.shadows.len > 0 => k[1] += 1,
                Prim::Quad(_) => k[2] += 1,
                Prim::Text(_) => k[3] += 1,
                _ => k[4] += 1,
            }
        }
        k
    };
    let k = census(&scenes[0]);
    println!("scene: {} backdrops, {} shadowed quads, {} quads, {} texts, {} other", k[0], k[1], k[2], k[3], k[4]);
    if std::env::var("SECANT_COST_LIST").is_ok() {
        for p in &scenes[0].prims {
            if let Prim::Quad(q) = p {
                for fx in &scenes[0].shadows[q.shadows.range()] {
                    println!("shadow under {:?} color a {:.2} radii {:?}: {:?}", q.rect, q.color[3], q.radii, fx);
                }
                if q.rect[2] * q.rect[3] > 0.05 * view::W * view::H {
                    println!(
                        "big quad {:?} color {:?} gradient {} border {:?} grain {} clip {} xf {:?}",
                        q.rect,
                        q.color,
                        q.gradient.is_some(),
                        q.border_widths,
                        q.grain,
                        q.clip.is_some(),
                        q.xf
                    );
                }
                if let Some(b) = q.backdrop {
                    println!("backdrop {:?}: {:?}", q.rect, b);
                }
            }
        }
    }
    if std::env::var("SECANT_COST_PACED").is_ok() {
        paced(&cx, &scenes);
        return;
    }
    let names = ["whole", "empty", "whole again", "one quad", "no backdrops", "no shadows", "no text", "no grain", "no refraction", "half blur"];
    for scale in [2.0f32, 1.0] {
        let px = ((view::W * scale) as u32, (view::H * scale) as u32);
        let texture = cx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: px.0, height: px.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut renderer = Renderer::new(&cx.device, format);
        let mut whole = 0.0;
        for name in names {
            let run: Vec<Scene> = scenes.iter().map(|s| variant(s, name)).collect();
            let mut draw = |scene: &Scene| {
                let mut encoder = cx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                renderer.render(&cx.device, &cx.queue, &mut encoder, &target, (view::W, view::H), scale, scene, Some([0.0; 4]));
                cx.queue.submit([encoder.finish()]);
            };
            let settle = || {
                let _ = cx.device.poll(wgpu::PollType::wait_indefinitely());
            };
            for scene in run.iter().take(20) {
                draw(scene);
            }
            settle();
            // Five rounds; the least is the one least disturbed.
            let mut rounds = Vec::new();
            for _ in 0..5 {
                let before = gpu_load::sample().expect("the driver reports our GPU time").own_ns;
                let started = std::time::Instant::now();
                for scene in &run {
                    draw(scene);
                }
                settle();
                let own = (gpu_load::sample().expect("gpu time").own_ns - before) as f64 / 1e6 / run.len() as f64;
                rounds.push((own, started.elapsed().as_secs_f64() * 1e3 / run.len() as f64));
            }
            rounds.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (median, wall) = rounds[0];
            let p90 = rounds[4].0;
            if name == "whole" {
                whole = median;
            }
            let st = renderer.stats();
            println!(
                "@{scale}x {name:<14} own {median:6.3} ms (worst round {p90:6.3}, wall {wall:6.3})  saves {:6.3}  passes {:2} chains {} draws {:3} insts {}",
                whole - median,
                st.passes,
                st.chains,
                st.draw_calls,
                st.instances
            );
        }
    }
}

/// `SECANT_COST_PACED=1`: frames 16.7 ms apart, as on a 60 Hz display, so the
/// GPU idles between them as it does live; each variant adds one piece of
/// what a live frame submits, from nothing at all to the whole drag frame.
fn paced(cx: &GpuContext, scenes: &[Scene]) {
    use secant::gpu::Redraw;
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let px = ((view::W * 2.0) as u32, (view::H * 2.0) as u32);
    let texture = |label| {
        cx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: px.0, height: px.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    };
    let drawable = texture("drawable");
    let marker = cx
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let mark = |encoder: &mut wgpu::CommandEncoder| {
        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &marker,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    };
    // A spinner-only change: the first frame of the drag, its spinner turned.
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), view::browser);
    ui.provide(view::Browser { loading: true, ..view::Browser::default() });
    let spinner: Vec<Scene> = (0..120).map(|_| ui.frame(view::W, view::H, 1.0 / 60.0).clone()).collect();
    if std::env::var("SECANT_COST_DRAWN").is_ok() {
        for w in spinner.windows(2).take(4) {
            eprintln!("damage {:?}", secant::damage::damage(&w[0], &w[1]));
        }
        let mut drag = scenes.windows(2);
        for w in drag.by_ref().take(3) {
            eprintln!("drag damage {:?}", secant::damage::damage(&w[0], &w[1]));
        }
    }
    let variants = [
        "idle (nothing submitted)",
        "empty command buffer",
        "two empty buffers",
        "marker passes",
        "1 pass",
        "4 passes",
        "8 passes",
        "8 passes, 8 buffers",
        "spinner part",
        "spinner part, no backdrops",
        "spinner part, half blur",
        "spinner part, double blur",
        "spinner part, no blur",
        "spinner part, no refraction",
        "spinner part, plain glass",
        "drag whole",
        "drag whole, no backdrops",
        "drag whole, no grain",
        "drag whole, no shadows",
        "drag whole, no text",
        "drag whole, no window shadows",
        "drag whole, no inner shadows",
        "drag whole, half blur",
        "drag whole, double blur",
        "drag whole, no blur",
        "spinner part + copy",
        "spinner part + copy, 2 buffers",
        "drag whole + copy, 2 buffers",
    ];
    // SECANT_COST_ONLY: a semicolon-separated list of variants to run.
    let only = std::env::var("SECANT_COST_ONLY").ok();
    // SECANT_COST_ROUNDS: the list again, so drift shows (default 1).
    let rounds = std::env::var("SECANT_COST_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    for name in (0..rounds).flat_map(|_| variants) {
        if only.as_ref().is_some_and(|o| !o.split(';').any(|v| v == name)) {
            continue;
        }
        let mut redraw = Redraw::new(format);
        let mut renderer = Renderer::new(&cx.device, format);
        let plain: Vec<Scene>;
        let mut frames: &[Scene] = if name.starts_with("drag") { scenes } else { &spinner };
        // "<frames>, <variant>" draws the frames changed as `variant` does.
        if let Some(changed) = name.split_once(", ").map(|(_, v)| v) {
            plain = frames.iter().map(|s| variant(s, changed)).collect();
            frames = &plain;
        }
        let mut run = |n: usize| {
            for i in 0..n {
                let t = std::time::Instant::now();
                let scene = &frames[i % frames.len()];
                let submit = |encoder: wgpu::CommandEncoder| {
                    cx.queue.submit([encoder.finish()]);
                };
                let mut encoder = cx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                match name {
                    "idle (nothing submitted)" => {}
                    "empty command buffer" => submit(encoder),
                    "two empty buffers" => {
                        submit(encoder);
                        submit(cx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default()));
                    }
                    "marker passes" => {
                        mark(&mut encoder);
                        mark(&mut encoder);
                        submit(encoder);
                    }
                    "1 pass" | "4 passes" | "8 passes" => {
                        let n: usize = name.split(' ').next().unwrap().parse().unwrap();
                        for _ in 0..n {
                            mark(&mut encoder);
                        }
                        submit(encoder);
                    }
                    "8 passes, 8 buffers" => {
                        mark(&mut encoder);
                        submit(encoder);
                        for _ in 0..7 {
                            let mut e = cx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                            mark(&mut e);
                            submit(e);
                        }
                    }
                    _ => {
                        let drawn = redraw.draw(&cx.device, &cx.queue, &mut encoder, &mut renderer, px, 2.0, scene, Some([0.0; 4]));
                        if std::env::var("SECANT_COST_DRAWN").is_ok() && i < 6 {
                            eprintln!("{name}: frame {i} drew {drawn:?}");
                        }
                        let copy = name.contains("copy");
                        let rect = match drawn {
                            secant::gpu::Drawn::Part(r) => r,
                            secant::gpu::Drawn::All => [0, 0, px.0, px.1],
                            secant::gpu::Drawn::Nothing => [0, 0, 0, 0],
                        };
                        let blit = |encoder: &mut wgpu::CommandEncoder| {
                            if copy && rect[2] > 0 && rect[3] > 0 {
                                let origin = wgpu::Origin3d { x: rect[0], y: rect[1], z: 0 };
                                encoder.copy_texture_to_texture(
                                    wgpu::TexelCopyTextureInfo { texture: redraw.frame().unwrap(), mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                                    wgpu::TexelCopyTextureInfo { texture: &drawable, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                                    wgpu::Extent3d { width: rect[2], height: rect[3], depth_or_array_layers: 1 },
                                );
                            }
                        };
                        if name.contains("2 buffers") {
                            submit(encoder);
                            let mut second = cx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                            blit(&mut second);
                            submit(second);
                        } else {
                            blit(&mut encoder);
                            submit(encoder);
                        }
                    }
                }
                let _ = cx.device.poll(wgpu::PollType::Poll);
                let spent = t.elapsed();
                std::thread::sleep(std::time::Duration::from_secs_f64(1.0 / 60.0).saturating_sub(spent));
            }
            let _ = cx.device.poll(wgpu::PollType::wait_indefinitely());
        };
        run(30);
        let before = gpu_load::sample().expect("gpu time").own_ns;
        let n = 180;
        run(n);
        let own = (gpu_load::sample().expect("gpu time").own_ns - before) as f64 / 1e6 / n as f64;
        println!("paced {name:<34} own {own:6.3} ms/frame");
    }
}
