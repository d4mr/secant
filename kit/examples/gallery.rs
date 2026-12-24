//! The kit gallery, headless: PNGs of every material, elevation, finish and
//! component, light and dark, for three seeds, at 1x and 2x.
//!
//!   cargo run -p secant-kit --example gallery            -> target/gallery/
//!   cargo run -p secant-kit --example gallery -- 0       just the first seed
//!
//! The system material cuts through Secant to the host's own blur. With no
//! host here, the gallery stands one in: the same busy backdrop rendered
//! by Secant under a full-window backdrop blur squeezed into the band the
//! host declares (`secant_kit::host_band`), and the gallery composited over
//! it, as a window server would.

use secant::gpu::{Headless, Image};
use secant::prelude::*;
use secant_kit::host_band;

#[path = "common/gallery_view.rs"]
mod view;

const W: f32 = 1220.0;
const H: f32 = 760.0;

fn host_glass(dark: bool) -> impl Fn(&mut Cx) -> El {
    move |_| {
        let (lo, hi) = host_band(dark);
        stack().fill_width().fill_height().child(view::busy()).child(
            el().fill_width().fill_height().backdrop(Backdrop::blur(30.0).saturate(1.8).lightness(lo, hi)),
        )
    }
}

/// `top` (straight alpha) over `bottom` (opaque).
fn over(top: &Image, bottom: &Image) -> Image {
    let mut rgba = bottom.rgba.clone();
    for (out, src) in rgba.chunks_exact_mut(4).zip(top.rgba.chunks_exact(4)) {
        let a = src[3] as f32 / 255.0;
        for c in 0..3 {
            out[c] = (src[c] as f32 * a + out[c] as f32 * (1.0 - a)).round() as u8;
        }
        out[3] = 255;
    }
    Image { width: bottom.width, height: bottom.height, rgba }
}

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/gallery");
    std::fs::create_dir_all(&dir).unwrap();
    let mut gpu = Headless::new().expect("a GPU");
    // `-- 0 2` renders just those seeds.
    let only: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    for (i, (l, s, h)) in view::SEEDS.into_iter().enumerate() {
        if !only.is_empty() && !only.contains(&i) {
            continue;
        }
        for (appearance, name) in [(Appearance::Dark, "dark"), (Appearance::Light, "light")] {
            let dark = appearance == Appearance::Dark;
            let spec = ThemeSpec { seed: Seed::new(l, s, h), appearance };
            let mut ui = Ui::new(spec, view::gallery);
            let (lo, hi) = host_band(dark);
            ui.set_host_backdrop(lo, hi);
            ui.frame(W, H, 0.0);
            let mut host = Ui::new(spec, host_glass(dark));
            host.frame(W, H, 0.0);
            for scale in [1.0f32, 2.0] {
                let under = gpu.render(host.scene(), W, H, scale).unwrap();
                let top = gpu.render(ui.scene(), W, H, scale).unwrap();
                let stats = gpu.stats();
                let path = dir.join(format!("gallery-{i}-{name}@{scale}x.png"));
                over(&top, &under).write_png(&path).unwrap();
                println!("{} ({stats:?})", path.display());
            }
            for d in ui.diagnostics() {
                println!("diagnostic: {d}");
            }

            // The primary button at rest, hovered and pressed, at 3x.
            if i == 0 {
                let rect = ui.rect_of("root/#1/#5/primary").or_else(|| find(&ui, "Primary")).expect("the primary button");
                let (cx, cy) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
                let mut strip = Vec::new();
                for state in ["rest", "hover", "pressed"] {
                    let mut ui = Ui::new(spec, view::gallery);
                    ui.set_host_backdrop(lo, hi);
                    ui.frame(W, H, 0.0);
                    match state {
                        "hover" => drop(ui.input(Input::PointerMove { x: cx, y: cy })),
                        "pressed" => {
                            ui.input(Input::PointerMove { x: cx, y: cy });
                            ui.input(Input::PointerDown { x: cx, y: cy });
                        }
                        _ => {}
                    }
                    ui.settle(W, H, 1.0 / 60.0, 120);
                    let top = gpu.render(ui.scene(), W, H, 3.0).unwrap();
                    strip.push(crop(&top, rect, 3.0, 24.0));
                }
                let path = dir.join(format!("states-{name}@3x.png"));
                hstack(&strip).write_png(&path).unwrap();
                println!("{}", path.display());
            }
        }
    }
}

fn find(ui: &Ui, label: &str) -> Option<[f32; 4]> {
    let (x, y) = ui.find_label(label)?;
    Some([x - 40.0, y - 15.0, 80.0, 30.0])
}

fn crop(image: &Image, rect: [f32; 4], scale: f32, margin: f32) -> Image {
    let x0 = ((rect[0] - margin) * scale).max(0.0) as u32;
    let y0 = ((rect[1] - margin) * scale).max(0.0) as u32;
    let w = ((rect[2] + 2.0 * margin) * scale) as u32;
    let h = ((rect[3] + 2.0 * margin) * scale) as u32;
    let mut rgba = Vec::new();
    for y in y0..(y0 + h).min(image.height) {
        for x in x0..(x0 + w).min(image.width) {
            let p = image.pixel(x, y);
            // Flatten over the dark gallery grey, so the PNG reads anywhere.
            let a = p[3] as f32 / 255.0;
            let bg = 40.0;
            rgba.extend((0..3).map(|c| (p[c] as f32 * a + bg * (1.0 - a)).round() as u8));
            rgba.push(255);
        }
    }
    Image { width: w.min(image.width - x0), height: h.min(image.height - y0), rgba }
}

fn hstack(images: &[Image]) -> Image {
    let width: u32 = images.iter().map(|i| i.width).sum();
    let height = images.iter().map(|i| i.height).max().unwrap_or(0);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let mut left = 0;
    for image in images {
        for y in 0..image.height {
            for x in 0..image.width {
                let to = (((y * width) + left + x) * 4) as usize;
                rgba[to..to + 4].copy_from_slice(&image.pixel(x, y));
            }
        }
        left += image.width;
    }
    Image { width, height, rgba }
}
