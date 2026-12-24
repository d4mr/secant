//! The kit gallery in a real window, over the system's blur.
//!
//!   cargo run -p secant-shell --example gallery
//!   cargo run -p secant-shell --example gallery -- --light --seed 2
//!   cargo run -p secant-shell --example gallery -- --capture out/kit
//!
//! Keys: Tab, arrows, Space and Enter drive the controls; typing goes to a
//! focused field. Elsewhere `d` switches light and dark, `s` cycles the
//! seed, `m` the system blur's material.

use secant::prelude::*;
use secant_kit::host_band;
use secant_shell::args::{Args, Flag};
use secant_shell::{AppearanceMode, Host, Script, Shell, SystemMaterial, Titlebar, Translucency, Window};

#[path = "../../kit/examples/common/gallery_view.rs"]
mod view;

const FLAGS: &[Flag] = &[
    Flag::switch("--light", "start light (the window follows the system otherwise)"),
    Flag::switch("--dark", "start dark"),
    Flag::value("--seed", "0..2", "which of the gallery's seeds"),
    Flag::value("--material", "name", "the system blur: hud, sidebar, popover, menu, window, under-window, or a number"),
    Flag::value("--capture", "DIR", "scripted: save light and dark PNGs for two seeds there, then exit"),
    Flag::switch("--onscreen", "scripted runs: open on the real screen instead of the off-screen display ($SECANT_OFFSCREEN_DISPLAY)"),
];

fn spec(seed: usize, appearance: Appearance) -> ThemeSpec {
    let (l, s, h) = view::SEEDS[seed % view::SEEDS.len()];
    ThemeSpec { seed: Seed::new(l, s, h), appearance }
}

/// Switch to seed `seed`, keeping the appearance.
fn reseed(host: &mut Host, seed: usize) {
    let appearance = host.ui().theme().spec.appearance;
    host.ui().set_theme(spec(seed, appearance));
}

fn seed_of(host: &mut Host) -> usize {
    let current = host.ui().theme().spec.seed;
    view::SEEDS.iter().position(|(l, s, h)| Seed::new(*l, *s, *h) == current).unwrap_or(0)
}

fn main() {
    let args = Args::from_env_or_exit("gallery", FLAGS);
    let fail = |message: String| -> ! {
        eprintln!("{message}");
        std::process::exit(64)
    };
    let seed = args.number::<usize>("--seed").unwrap_or_else(|e| fail(e)).unwrap_or(0);
    let material = match args.get("--material") {
        Some(name) => SystemMaterial::from_name(name).unwrap_or_else(|| fail(format!("gallery: no system material named `{name}`.\n\n{}", args.usage()))),
        None => SystemMaterial::HudWindow,
    };
    let appearance = if args.has("--light") {
        AppearanceMode::Light
    } else if args.has("--dark") {
        AppearanceMode::Dark
    } else {
        AppearanceMode::System
    };

    let window = Window::new("Secant Kit")
        .size(1220.0, 760.0)
        .min_size(900.0, 600.0)
        .titlebar(Titlebar::Transparent)
        .translucent(Translucency::SystemBlur)
        .material(material)
        .appearance(appearance)
        .host_band(host_band)
        .on_key(|host, press| {
            if !press.modifiers.is_empty() {
                return Handled::No;
            }
            match press.key {
                Key::Char('d') => {
                    let next = if host.dark() { AppearanceMode::Light } else { AppearanceMode::Dark };
                    host.set_appearance(next);
                }
                Key::Char('s') => {
                    let next = (seed_of(host) + 1) % view::SEEDS.len();
                    reseed(host, next);
                    eprintln!("gallery: seed {next}");
                }
                Key::Char('m') => {
                    let next = host.material().next();
                    host.set_material(next);
                    eprintln!("gallery: system material {}", next.name());
                }
                _ => return Handled::No,
            }
            Handled::Yes
        });
    // The gallery's bare background moves the window (its controls do not).
    let shell = Shell::new().window(window, spec(seed, Appearance::Dark), |cx| view::gallery(cx).window_drag());

    let Some(dir) = args.get("--capture") else {
        if let Err(problem) = shell.run() {
            eprintln!("gallery: {problem}");
            std::process::exit(1);
        }
        return;
    };
    // The gallery is heavy in a debug build: give it time.
    let mut script = Script::new().onscreen(args.has("--onscreen")).timeout(std::time::Duration::from_secs(90)).stage().frames(30);
    for seed in [0, 1] {
        for (dark, name) in [(true, "dark"), (false, "light")] {
            let mode = if dark { AppearanceMode::Dark } else { AppearanceMode::Light };
            script = script
                .with(move |host| {
                    reseed(host, seed);
                    host.set_appearance(mode);
                })
                .settle()
                .frames(6)
                .capture(format!("{dir}/gallery-shell-seed{seed}-{name}.png"));
        }
    }
    let script = script.target(0).tree(format!("{dir}/gallery-shell.json"));
    match shell.script(script).run() {
        Ok(outcome) => println!("gallery: {} captures on {}, {} frames", outcome.captures.len(), outcome.backend, outcome.frames),
        Err(problem) => {
            eprintln!("gallery: {problem}");
            std::process::exit(1);
        }
    }
}
