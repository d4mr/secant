//! The browser chrome, headless: PNGs of a whole browser window and of every
//! chrome part in its states, for each of the kit's palettes, light and
//! dark, at 2x, into `out/kit/chrome/`.
//!
//!   cargo run -p secant-kit --example chrome            every palette
//!   cargo run -p secant-kit --example chrome -- pine    just that one
//!
//! The frame cuts through to the host's blur. With no host here, the
//! example stands one in, as the gallery does: a desktop rendered by Secant
//! under a full-window blur squeezed into the band the host declares, and
//! the window composited over it.

use secant::gpu::{Headless, Image};
use secant::prelude::*;
use secant_kit::chrome::PALETTES;
use secant_kit::host_band;

#[path = "common/chrome_view.rs"]
mod view;

fn host_glass(dark: bool) -> impl Fn(&mut Cx) -> El {
    move |_| {
        let (lo, hi) = host_band(dark);
        stack().fill_width().fill_height().child(view::wallpaper()).child(
            el().fill_width().fill_height().backdrop(Backdrop::blur(40.0).saturate(1.6).lightness(lo, hi)),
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

/// The part of `image` (rendered at `scale`) inside the rect, in points.
fn crop(image: &Image, scale: f32, [x, y, w, h]: [f32; 4]) -> Image {
    let (x, y) = ((x * scale) as u32, (y * scale) as u32);
    let w = ((w * scale) as u32).min(image.width - x);
    let h = ((h * scale) as u32).min(image.height - y);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let start = ((row * image.width + x) * 4) as usize;
        rgba.extend_from_slice(&image.rgba[start..start + (w * 4) as usize]);
    }
    Image { width: w, height: h, rgba }
}

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../out/kit/chrome");
    std::fs::create_dir_all(&dir).unwrap();
    let mut gpu = Headless::new().expect("a GPU");
    let only: Vec<String> = std::env::args().skip(1).collect();
    let still = std::env::var("SECANT_REDUCE_MOTION").is_ok_and(|v| v == "1");
    for palette in PALETTES {
        if !only.is_empty() && !only.iter().any(|o| o == palette.name) {
            continue;
        }
        for (appearance, name) in [(Appearance::Dark, "dark"), (Appearance::Light, "light")] {
            let dark = appearance == Appearance::Dark;
            let spec = palette.spec(appearance);
            let (lo, hi) = host_band(dark);
            for (page, w, h) in [("browser", view::W, view::H), ("parts", 1700.0f32, 1000.0f32), ("favicons", 1150.0f32, 130.0f32)] {
                let mut ui = match page {
                    "browser" => Ui::new(spec, view::browser),
                    "parts" => Ui::new(spec, view::parts),
                    _ => Ui::new(spec, view::favicons),
                };
                ui.set_reduced_motion(still);
                ui.set_host_backdrop(lo, hi);
                ui.provide(view::Browser::default());
                ui.frame(w, h, 0.0);
                if page == "parts" {
                    // Open the context menu's submenu, as the pointer would.
                    if let Some((x, y)) = ui.find_label("Share") {
                        ui.input(Input::PointerMove { x, y });
                    }
                }
                ui.settle(w, h, 1.0 / 60.0, 240);
                let mut host = Ui::new(spec, host_glass(dark));
                host.frame(w, h, 0.0);
                let under = gpu.render(host.scene(), w, h, 2.0).unwrap();
                let top = gpu.render(ui.scene(), w, h, 2.0).unwrap();
                let path = dir.join(format!("{page}-{}-{name}.png", palette.name));
                let whole = over(&top, &under);
                whole.write_png(&path).unwrap();
                println!("{}", path.display());
                for d in ui.diagnostics() {
                    println!("diagnostic: {d}");
                }
                if page == "browser" {
                    // The sidebar alone, then with the update notice open
                    // (the pointer on it).
                    let side = [0.0, 0.0, 224.0, h];
                    let path = dir.join(format!("sidebar-{}-{name}.png", palette.name));
                    crop(&whole, 2.0, side).write_png(&path).unwrap();
                    println!("{}", path.display());
                    if let Some((x, y)) = ui.find_label(view::UPDATE) {
                        ui.input(Input::PointerMove { x, y });
                        if std::env::var("CHROME_CLICK_UPDATER").is_ok() {
                            ui.input(Input::PointerDown { x, y });
                            ui.input(Input::PointerUp { x, y });
                        }
                        ui.settle(w, h, 1.0 / 60.0, 240);
                        let top = gpu.render(ui.scene(), w, h, 2.0).unwrap();
                        let path = dir.join(format!("updater-{}-{name}.png", palette.name));
                        crop(&over(&top, &under), 2.0, [0.0, h - 260.0, 224.0, 260.0]).write_png(&path).unwrap();
                        println!("{}", path.display());
                    }
                    // A tab lifted mid-drag: over Today (a row ghost, a room
                    // open where it would land, its seat folded), then over
                    // the favourites (a tile).
                    if let (Some(from), Some(over_row), Some(tile)) =
                        (ui.find_label("Late night radio, live"), ui.find_label("Loading a page"), ui.find_label("Calendar"))
                    {
                        ui.input(Input::PointerMove { x: from.0, y: from.1 });
                        ui.input(Input::PointerDown { x: from.0, y: from.1 });
                        ui.frame(w, h, 1.0 / 60.0);
                        for (stop, to) in [("row", (from.0 + 20.0, over_row.1 + 6.0)), ("tile", tile)] {
                            for _ in 0..40 {
                                ui.input(Input::PointerMove { x: to.0, y: to.1 });
                                ui.frame(w, h, 1.0 / 60.0);
                            }
                            let top = gpu.render(ui.scene(), w, h, 2.0).unwrap();
                            let path = dir.join(format!("drag-{stop}-{}-{name}.png", palette.name));
                            crop(&over(&top, &under), 2.0, side).write_png(&path).unwrap();
                            println!("{}", path.display());
                        }
                        ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
                    }
                    // The context menus, each opened where it opens: the
                    // space's (from its header, its profile submenu open),
                    // a Today tab's and the folder's.
                    let fresh = || {
                        let mut ui = Ui::new(spec, view::browser);
                        ui.set_reduced_motion(still);
                        ui.set_host_backdrop(lo, hi);
                        ui.provide(view::Browser::default());
                        ui.frame(w, h, 0.0);
                        ui.settle(w, h, 1.0 / 60.0, 240);
                        ui
                    };
                    let shoot = |gpu: &mut Headless, ui: &Ui, stop: &str, rect: [f32; 4]| {
                        let top = gpu.render(ui.scene(), w, h, 2.0).unwrap();
                        let path = dir.join(format!("{stop}-{}-{name}.png", palette.name));
                        crop(&over(&top, &under), 2.0, rect).write_png(&path).unwrap();
                        println!("{}", path.display());
                    };
                    let secondary = |ui: &mut Ui, (x, y): (f32, f32)| {
                        ui.input(Input::PointerMove { x, y });
                        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
                        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
                        ui.settle(w, h, 1.0 / 60.0, 240);
                    };
                    let menu_area = [0.0, 0.0, 560.0, h];
                    // The header under the pointer: its chevron and "…".
                    let mut ui = fresh();
                    if let Some(at) = ui.find_label("Personal").filter(|_| true) {
                        let header = ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/space-header"))).cloned();
                        let at = header.and_then(|n| ui.rect_of(n["path"].as_str().unwrap())).map_or(at, |r| (r[0] + r[2] * 0.4, r[1] + r[3] / 2.0));
                        ui.input(Input::PointerMove { x: at.0, y: at.1 });
                        ui.settle(w, h, 1.0 / 60.0, 240);
                        shoot(&mut gpu, &ui, "header-hover", side);
                        secondary(&mut ui, at);
                        if let Some(p) = ui.find_label("Change Profile") {
                            ui.input(Input::PointerMove { x: p.0, y: p.1 });
                            ui.settle(w, h, 1.0 / 60.0, 240);
                        }
                        shoot(&mut gpu, &ui, "menu-space", menu_area);
                    }
                    let mut ui = fresh();
                    if let Some(at) = ui.find_label("Release notes") {
                        secondary(&mut ui, at);
                        shoot(&mut gpu, &ui, "menu-tab", menu_area);
                    }
                    let mut ui = fresh();
                    if let Some(at) = ui.find_label("Reading") {
                        secondary(&mut ui, at);
                        shoot(&mut gpu, &ui, "menu-folder", menu_area);
                    }
                    // The site menu, from the top bar's sliders button.
                    let mut ui = fresh();
                    if let Some((x, y)) = ui.find_label("Site settings") {
                        // The host's part: where the button is.
                        let tip = ui.rect_of_key("site-settings").map(|r| r[0] + r[2] / 2.0);
                        ui.update::<view::Browser>(|b| b.site_tip = tip);
                        ui.input(Input::PointerMove { x, y });
                        ui.input(Input::PointerDown { x, y });
                        ui.input(Input::PointerUp { x, y });
                        ui.input(Input::PointerMove { x: w - 200.0, y: h - 20.0 });
                        ui.settle(w, h, 1.0 / 60.0, 240);
                        shoot(&mut gpu, &ui, "site-menu", [w - 420.0, 0.0, 420.0, h]);
                    }
                    // Library · Spaces, then a Personal tab dragged over Work
                    // (its column lit) and on over Research (another
                    // profile: nothing lights).
                    let mut ui = fresh();
                    ui.update::<view::Browser>(|b| b.overview = true);
                    ui.settle(w, h, 1.0 / 60.0, 240);
                    shoot(&mut gpu, &ui, "overview", [0.0, 0.0, w, h]);
                    let at = |ui: &Ui, end: &str| {
                        let n = ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().is_some_and(|p| p.contains("/spaces-overview/") && p.ends_with(end))).cloned()?;
                        let r = ui.rect_of(n["path"].as_str().unwrap())?;
                        Some((r[0] + r[2] / 2.0, r[1] + r[3] / 2.0))
                    };
                    if let (Some(from), Some(work), Some(research)) = (at(&ui, "/column-0/card/content/rows/row-4"), at(&ui, "/column-1/card"), at(&ui, "/column-2/card")) {
                        ui.input(Input::PointerMove { x: from.0, y: from.1 });
                        ui.input(Input::PointerDown { x: from.0, y: from.1 });
                        ui.frame(w, h, 1.0 / 60.0);
                        for (stop, to) in [("overview-drag-work", work), ("overview-drag-research", research)] {
                            for i in 1..=20 {
                                let t = (i as f32 / 10.0).min(1.0);
                                ui.input(Input::PointerMove { x: from.0 + (to.0 - from.0) * t, y: from.1 + (to.1 - from.1) * t });
                                ui.frame(w, h, 1.0 / 60.0);
                            }
                            shoot(&mut gpu, &ui, stop, [0.0, 0.0, w, h]);
                        }
                    }
                }
            }
        }
    }
}
