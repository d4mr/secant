//! Translucent browser frames in three windows over the system's
//! blur: Secant cuts through to the blur with the kit's system material,
//! lays a dark frame gradient over it, and draws the sidebar, tiles
//! and an opaque page on top. Drag a window around: the tint stays, the
//! color underneath changes.
//!
//!   cargo run -p secant-shell --example depth
//!   cargo run -p secant-shell --example depth -- --cover 0.5      less tint, more desktop
//!   cargo run -p secant-shell --example depth -- --glass deep     the frame in Secant's own deep glass
//!   cargo run -p secant-shell --example depth -- --seed 0.2,0.8,200
//!   cargo run -p secant-shell --example depth -- --material sidebar
//!   cargo run -p secant-shell --example depth -- --window glass   the system glass view, where the OS has it
//!   cargo run -p secant-shell --example depth -- --capture out    scripted: saves PNGs, then exits
//!
//! Keys: g cycles the frame material, h turns the hue, [ and ] change the
//! cover, m cycles the system blur's material.
//!
//! The view is the one `examples/depth_demo.rs` gives the Objective-C host
//! (which shows the C embedding path), here in plain Rust.

use std::rc::Rc;

use secant::prelude::*;
use secant_kit::prelude::*;
use secant_kit::{host_band, lifted};
use secant_shell::args::{Args, Flag};
use secant_shell::{AppearanceMode, Script, Shell, SystemMaterial, Titlebar, Translucency, Window};

const FLAGS: &[Flag] = &[
    Flag::value("--cover", "0..1", "how much of the frame's tint covers the desktop (0.62)"),
    Flag::value("--glass", "name", "the frame material: system, thin, regular, thick or deep"),
    Flag::value("--seed", "L,S,hue", "theme seed for every window"),
    Flag::value("--material", "name", "the system blur: hud, sidebar, popover, menu, window, under-window, or a number"),
    Flag::value("--window", "blur|glass", "the window's own translucency: the system blur, or the newer system glass"),
    Flag::value("--capture", "DIR", "scripted: save each window at two places on a stage, then exit"),
    Flag::value("--strip", "DIR", "scripted: record the update notice opening and closing, frame by frame, then exit"),
    Flag::switch("--onscreen", "scripted runs: open on the real screen instead of the off-screen display ($SECANT_OFFSCREEN_DISPLAY)"),
];

/// What the flags and the keys chose for this window.
#[derive(Clone)]
struct Frame {
    hue: f32,
    /// How much of the tint covers the backdrop, 0 to 1.
    cover: f32,
    glass: Material,
    favicons: Rc<Vec<Bitmap>>,
}

impl Default for Frame {
    fn default() -> Self {
        Frame { hue: 283.0, cover: 0.62, glass: Material::System, favicons: Rc::new(Vec::new()) }
    }
}

const SITES: [(&str, f32); 12] = [
    ("Calendar", 262.0),
    ("Notes", 85.0),
    ("Music", 15.0),
    ("Books", 45.0),
    ("Mail", 245.0),
    ("Mail 2", 225.0),
    ("Post", 0.0),
    ("Video", 28.0),
    ("Films", 330.0),
    ("Charts", 150.0),
    ("Chat", 277.0),
    ("News", 55.0),
];

/// A 64 px favicon: a rounded square in a gradient of `hue` with a simple
/// mark. No third-party artwork.
fn favicon(index: usize, hue: f32) -> Bitmap {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    let neutral = hue == 0.0;
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32);
            let (qx, qy) = ((u - 0.5).abs() - 0.5 + 0.22, (v - 0.5).abs() - 0.5 + 0.22);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 0.22;
            let body = (0.5 - outside * n as f32).clamp(0.0, 1.0);
            let l = if neutral { 0.97 - 0.06 * v } else { 0.78 - 0.22 * v };
            let c = if neutral { 0.0 } else { 0.17 };
            let (mut r, mut g, mut b) = Oklch::new(l, c, hue + 25.0 * u).to_srgb();
            let (dx, dy) = (u - 0.5, v - 0.5);
            let d = dx.hypot(dy);
            let mark = match index % 3 {
                0 => 0.5 - (d - 0.16) * n as f32,
                1 => 0.5 - ((dx.abs() - 0.20).max(dy.abs() - 0.07)) * n as f32,
                _ => 0.5 - ((d - 0.17).abs() - 0.05) * n as f32,
            }
            .clamp(0.0, 1.0);
            let ink = if neutral { 0.12 } else { 1.0 };
            r += (ink - r) * mark;
            g += (ink - g) * mark;
            b += (ink - b) * mark;
            let at = (y * n + x) * 4;
            rgba[at..at + 4].copy_from_slice(&[(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, (body * 255.0) as u8]);
        }
    }
    Bitmap::from_rgba(n as u32, n as u32, rgba).expect("a valid favicon")
}

/// The frame's tint: a near-black blue at the top (L 0.158, C 0.039, h 283 by
/// default) drifting 17 degrees warmer and a little lighter to the bottom.
/// Laid over the host's blur at `cover`.
fn frame_gradient(hue: f32, cover: f32) -> Gradient {
    Gradient::vertical()
        .stop(0.0, Paint::Raw(Oklch::new(0.158, 0.039, hue), cover))
        .stop(1.0, Paint::Raw(Oklch::new(0.170, 0.040, hue + 17.0), cover))
}

fn app(cx: &mut Cx) -> El {
    let frame = cx.read::<Frame>();
    let backdrop = el().fill_width().fill_height().material(cx, frame.glass);
    let backdrop = match frame.glass {
        Material::System => backdrop.fill(frame_gradient(frame.hue, frame.cover)),
        _ => backdrop.fill(frame_gradient(frame.hue, frame.cover * 0.5)),
    };
    stack()
        .fill_width()
        .fill_height()
        .child(backdrop)
        .child(row().fill_width().fill_height().child(cx.scope("side", sidebar)).child(page(cx)))
}

fn tile(index: usize, name: &str, icon: &Bitmap, on: bool, pick: impl Fn(&mut Act) + 'static) -> El {
    let dark_rim = Gradient::vertical().stop(0.0, Paint::white(0.16)).stop(0.45, Paint::white(0.0)).stop(1.0, Paint::white(0.03));
    let lit_rim = Gradient::vertical().stop(0.0, Paint::white(0.50)).stop(0.6, Paint::white(0.22)).stop(1.0, Paint::white(0.30));
    let contact = Shadow::drop(1.0, 2.0).paint(Paint::black(0.28));
    let glow = |alpha: f32| Shadow::drop(0.0, 16.0).spread(1.0).paint(Paint::white(alpha));
    let base = row()
        .key(index)
        .grow()
        .height(44.0)
        .radius(11.0)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .role(Role::Button)
        .label(name)
        .selected(on)
        .focusable()
        .focus_ring(false)
        .cursor(Cursor::Pointer)
        .on_press(pick)
        .child(image(icon).size(16.0, 16.0));
    let styled = if on {
        base.fill(Paint::white(0.225)).hairline(lit_rim).shadows([contact, glow(0.10)])
    } else {
        base.fill(Paint::white(0.10))
            .hairline(dark_rim)
            .shadows([contact, glow(0.0)])
            .hover(|s| s.fill(Paint::white(0.14)))
            .pressed(|s| s.fill(Paint::white(0.08)).scale(0.97))
    };
    styled.animate(motion::SNAPPY)
}

fn sidebar(cx: &mut Cx) -> El {
    let frame = cx.read::<Frame>();
    let selected = cx.state("selected", || 5usize);
    let tab = cx.state("tab", || 0usize);
    let chosen = selected.get(cx);
    let open_tab = tab.get(cx);

    let mut grid = column().gap(7.0);
    for (r, chunk) in SITES.chunks(4).enumerate() {
        let mut line = row().gap(7.0);
        for (c, (name, _)) in chunk.iter().enumerate() {
            let index = r * 4 + c;
            let icon = &frame.favicons[index];
            line = line.child(tile(index, name, icon, index == chosen, move |act| selected.set(act, index)));
        }
        grid = grid.child(line);
    }

    let tabs = [("Secant \u{00B7} a line that cuts a circle", 10), ("Oklab, a perceptual color space", 4), ("Release notes", 9)];
    let tab_rows = column().gap(2.0).children(tabs.iter().enumerate().map(|(i, (title, icon))| {
        El::from(list_row(cx, *title).key(i).icon(&frame.favicons[*icon]).selected(i == open_tab).on_press(move |act| tab.set(act, i)))
    }));

    column()
        .width(326.0)
        .fill_height()
        .padding_xy(7.0, 7.0)
        .child(el().height(34.0))
        .child(grid)
        .child(row().height(46.0).padding_xy(13.0, 0.0).gap(12.0).align(Align::Center).children([
            text("\u{203A}").font_size(17.0).ink(Ink::Quiet),
            text("Personal").font_size(13.5).weight(600.0).ink(Ink::Quiet),
        ]))
        .child(row().padding_xy(10.0, 0.0).child(divider(cx)))
        .child(row().height(44.0).padding_xy(11.0, 0.0).gap(12.0).align(Align::Center).children([
            text("+").font_size(18.0).ink(Ink::Quiet),
            text("New Tab").font_size(13.5).ink(Ink::Quiet),
        ]))
        .child(tab_rows)
        .child(el().grow())
        .child(row().padding_xy(5.0, 0.0).child(cx.scope("update", update)))
        .child(el().height(30.0))
}

/// The update notice at the foot of the sidebar: a flat pill in the frame
/// that grows into a panel while the pointer is on it.
fn update(cx: &mut Cx) -> El {
    let auto = cx.state("auto", || false);
    let on = auto.get(cx);
    let notice = notice(cx, "open", UPDATE).focus_first("Automatic Updates");
    let open = notice.is_open();
    notice
        .child(checkbox(cx, "Automatic Updates", on, move |act, on| auto.set(act, on)).disabled(!open))
        .child(El::from(button(cx, "Restart and Update").size(Size::Small).variant(Variant::Positive).lit_by(NOTICE_GROUP).inert(!open).on_press(|_| {})).fill_width())
        .into()
}

const UPDATE: &str = "New Secant Version Available";

/// The page: black and opaque, on its own elevation, so the translucent
/// frame around it reads as depth.
fn page(cx: &mut Cx) -> El {
    let theme = cx.theme().clone();
    let glass = cx.read::<Frame>().glass;
    let about = match glass {
        Material::System => "The frame around it is the system's blur of the desktop, tinted with the frame's gradient.".to_string(),
        other => format!("The frame around it is Secant's own {} glass over the desktop.", other.name()),
    };
    let black = Paint::Raw(Oklch::new(0.0, 0.0, 0.0), 1.0);
    let bar = Paint::Raw(Oklch::new(0.075, 0.004, 283.0), 1.0);
    el().grow().fill_height().padding(8.0).child(
        column()
            .fill_width()
            .fill_height()
            .radius(10.0)
            .squircle()
            .clip()
            .fill(black)
            .elevation(cx, 3)
            .child(
                row()
                    .height(44.0)
                    .padding_xy(18.0, 0.0)
                    .gap(22.0)
                    .align(Align::Center)
                    .fill(bar)
                    .hairline_sides([false, false, true, false], Paint::white(0.06))
                    .children([text("\u{2190}").font_size(16.0).ink(Ink::Faint), text("\u{2192}").font_size(16.0).ink(Ink::Quiet)]),
            )
            .child(column().padding(26.0).gap(12.0).children([
                text("An opaque page").font_size(22.0).weight(600.0),
                text(about).font_size(13.5).ink(Ink::Quiet).wrap(),
                row().gap(10.0).children([
                    El::from(button(cx, "Primary").primary()),
                    button(cx, "Secondary").into(),
                    button(cx, "Ghost").variant(Variant::Ghost).into(),
                ]),
                el().height(8.0),
                card(cx).fill(lifted(&theme, 1)).width(300.0).children([
                    text("A card on the page").font_size(14.0).weight(600.0),
                    text("Elevation 2: contact, key and ambient shadows under one light.").font_size(12.5).ink(Ink::Quiet).wrap(),
                ]),
            ])),
    )
}

fn main() {
    let args = Args::from_env_or_exit("depth", FLAGS);
    let fail = |message: String| -> ! {
        eprintln!("{message}");
        std::process::exit(64)
    };
    let cover = args.number::<f32>("--cover").unwrap_or_else(|e| fail(e)).unwrap_or(0.62).clamp(0.0, 1.0);
    let glass = match args.get("--glass") {
        Some(name) => Material::from_name(name).unwrap_or_else(|| fail(format!("depth: `--glass {name}`: use system, thin, regular, thick or deep.\n\n{}", args.usage()))),
        None => Material::System,
    };
    let seed = args.numbers::<3>("--seed").unwrap_or_else(|e| fail(e));
    let material = match args.get("--material") {
        Some(name) => SystemMaterial::from_name(name).unwrap_or_else(|| fail(format!("depth: no system material named `{name}`.\n\n{}", args.usage()))),
        None => SystemMaterial::HudWindow,
    };
    let translucency = match args.get("--window") {
        None | Some("blur") => Translucency::SystemBlur,
        Some("glass") => Translucency::Glass,
        Some(other) => fail(format!("depth: `--window {other}`: use blur or glass.\n\n{}", args.usage())),
    };

    let favicons: Rc<Vec<Bitmap>> = Rc::new(SITES.iter().enumerate().map(|(i, (_, hue))| favicon(i, *hue)).collect());
    let mut shell = Shell::new();
    for (i, (name, hue)) in [("indigo", 283.0f32), ("wine", 5.0), ("forest", 165.0)].into_iter().enumerate() {
        let hue = seed.map_or(hue, |[_, _, h]| h);
        let [l, s] = seed.map_or([0.2, 0.8], |[l, s, _]| [l, s]);
        let theme = ThemeSpec { seed: Seed::new(l, s, hue), appearance: Appearance::Dark };
        let favicons = favicons.clone();
        let window = Window::new(format!("Depth \u{00B7} {name}"))
            .size(900.0, 700.0)
            .min_size(640.0, 420.0)
            .at(30.0 + 300.0 * i as f64, 20.0 + 30.0 * i as f64)
            .titlebar(Titlebar::Transparent)
            .traffic_lights(16.0, 17.0)
            .translucent(translucency)
            .material(material)
            .appearance(AppearanceMode::Dark)
            .host_band(host_band)
            .setup(move |ui| ui.provide(Frame { hue, cover, glass, favicons }))
            .on_key(|host, press| {
                if !press.modifiers.is_empty() {
                    return Handled::No;
                }
                let ui = host.ui();
                match press.key {
                    Key::Char('g') => ui.update::<Frame>(|f| {
                        let next = Material::ALL.iter().position(|m| *m == f.glass).map_or(0, |i| (i + 1) % Material::ALL.len());
                        f.glass = Material::ALL[next];
                        eprintln!("depth: frame glass {}", f.glass.name());
                    }),
                    Key::Char('h') => {
                        let mut spec = ui.theme().spec;
                        spec.seed.h_deg = (spec.seed.h_deg + 30.0).rem_euclid(360.0);
                        ui.set_theme(spec);
                        ui.update::<Frame>(|f| f.hue = spec.seed.h_deg);
                        eprintln!("depth: hue {}", spec.seed.h_deg);
                    }
                    Key::Char(c @ ('[' | ']')) => ui.update::<Frame>(|f| {
                        f.cover = (f.cover + if c == ']' { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                        eprintln!("depth: cover {:.2}", f.cover);
                    }),
                    Key::Char('m') => {
                        let next = host.material().next();
                        host.set_material(next);
                        eprintln!("depth: system material {}", next.name());
                    }
                    _ => return Handled::No,
                }
                Handled::Yes
            });
        // The bare frame moves the window; controls do not.
        shell = shell.window(window, theme, |cx| app(cx).window_drag());
    }

    if let Some(dir) = args.get("--strip") {
        let pad = [8.0, 100.0, 8.0, 10.0];
        let script = Script::new().onscreen(args.has("--onscreen"))
            .stage()
            .target(0)
            .solo()
            .place(0.04, 0.06)
            .settle()
            .hover(UPDATE)
            .settle()
            .record(UPDATE, pad, 6, format!("{dir}/notice-open.png"))
            .frames(4)
            .click(UPDATE)
            .frames(26)
            .stop_record()
            .settle()
            .record(UPDATE, pad, 6, format!("{dir}/notice-close.png"))
            .frames(2)
            .move_to(600.0, 400.0)
            .frames(28)
            .stop_record()
            .tree(format!("{dir}/notice.json"));
        match shell.script(script).run() {
            Ok(outcome) => println!("depth: {} sheets on {}", outcome.captures.len(), outcome.backend),
            Err(problem) => {
                eprintln!("depth: {problem}");
                std::process::exit(1);
            }
        }
        return;
    }
    let Some(dir) = args.get("--capture") else {
        if let Err(problem) = shell.run() {
            eprintln!("depth: {problem}");
            std::process::exit(1);
        }
        return;
    };
    // One window at a time, at two places on the stage: same tint,
    // different color, because the color comes from what is behind.
    let mut script = Script::new().onscreen(args.has("--onscreen")).stage().frames(10);
    for (i, name) in ["indigo", "wine", "forest"].into_iter().enumerate() {
        for (place, (x, y)) in [("a", (0.04, 0.06)), ("b", (0.96, 0.94))] {
            script = script.target(i).solo().place(x, y).settle().frames(20).capture_with_margin(format!("{dir}/depth-{name}-{place}.png"), 60.0);
        }
        script = script.tree(format!("{dir}/depth-{name}.json"));
    }
    match shell.script(script).run() {
        Ok(outcome) => println!("depth: {} captures on {}, {} frames", outcome.captures.len(), outcome.backend, outcome.frames),
        Err(problem) => {
            eprintln!("depth: {problem}");
            std::process::exit(1);
        }
    }
}
