//! The kit's browser chrome in a real window, over the system's blur.
//!
//!   cargo run --release -p secant-shell --example chrome
//!
//! `SECANT_BENCH=pacing` runs the pacing benchmark on it: the split's
//! divider sweeps by itself through each configuration, one line each with
//! its frame rate, waits and input-to-glass latency, then the window closes.
//!
//! Keys (with nothing focused): `d` light/dark, `p` next palette, `m` the
//! system blur's material.

use secant::prelude::*;
use secant_kit::chrome::PALETTES;
use secant_kit::host_band;
use secant_shell::{AppearanceMode, Shell, Titlebar, Translucency, Window};

#[path = "../../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

fn main() {
    let palette = std::cell::Cell::new(0usize);
    let window = Window::new("Secant browser chrome")
        .size(view::W as f64, view::H as f64)
        .min_size(900.0, 600.0)
        .titlebar(Titlebar::Transparent)
        .traffic_lights_centered(secant_kit::chrome::TRAFFIC_LIGHTS_X as f64, secant_kit::chrome::CONTROL_AXIS as f64)
        .translucent(Translucency::SystemBlur)
        .appearance(AppearanceMode::Dark)
        .host_band(host_band)
        .setup(|ui| ui.provide(view::Browser::default()))
        // `SECANT_BENCH=pacing`: the split's divider sweeps by itself.
        .bench_motion(|ui, phase| ui.update::<view::Browser>(|b| b.split = 0.3 + 0.45 * phase))
        .on_key(move |host, press| {
            if !press.modifiers.is_empty() {
                return Handled::No;
            }
            match press.key {
                Key::Char('d') => {
                    let next = if host.dark() { AppearanceMode::Light } else { AppearanceMode::Dark };
                    host.set_appearance(next);
                }
                Key::Char('p') => {
                    palette.set((palette.get() + 1) % PALETTES.len());
                    let appearance = host.ui().theme().spec.appearance;
                    let next = &PALETTES[palette.get()];
                    host.ui().set_theme(next.spec(appearance));
                    eprintln!("chrome: palette {}", next.name);
                }
                Key::Char('m') => {
                    let next = host.material().next();
                    host.set_material(next);
                }
                _ => return Handled::No,
            }
            Handled::Yes
        });
    if let Err(problem) = Shell::new().window(window, PALETTES[0].spec(Appearance::Dark), view::browser).run() {
        eprintln!("chrome: {problem}");
        std::process::exit(1);
    }
}
