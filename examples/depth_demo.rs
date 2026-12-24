//! A translucent browser frame: the host (examples/depth) owns
//! each window and puts the system's behind-window blur under a transparent
//! Metal layer; Secant cuts through to that blur with the kit's system
//! material and lays a dark frame gradient over it, then draws the
//! sidebar, the tiles and an opaque page on top.
//!
//!   examples/depth/build.sh && target/depth
//!   target/depth --cover 0.5           less tint, more desktop
//!   target/depth --glass deep          the frame in Secant's own deep glass
//!   target/depth --seed 0.2,0.8,200    another theme seed (L, S, hue)
//!   target/depth --capture out         scripted: saves PNGs, then exits
//!
//! Live keys: g cycles the frame material, h turns the hue, [ and ] change
//! the cover, m (in the host) cycles the system blur material.

use std::ffi::c_void;
use std::rc::Rc;

use secant::gpu::Surface;
use secant::prelude::*;
use secant_kit::prelude::*;
use secant_kit::{host_band, lifted};

/// What the host and the keys chose for this window.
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

/// A 64 px favicon, drawn here and encoded as PNG so it goes through the
/// same decoder a host's real favicons would: a rounded square in a
/// gradient of `hue` with a simple mark. No third-party artwork.
fn favicon(index: usize, hue: f32) -> Bitmap {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    let neutral = hue == 0.0;
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32);
            // Rounded square, antialiased by distance.
            let (qx, qy) = ((u - 0.5).abs() - 0.5 + 0.22, (v - 0.5).abs() - 0.5 + 0.22);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 0.22;
            let body = (0.5 - outside * n as f32).clamp(0.0, 1.0);
            let l = if neutral { 0.97 - 0.06 * v } else { 0.78 - 0.22 * v };
            let c = if neutral { 0.0 } else { 0.17 };
            let (mut r, mut g, mut b) = Oklch::new(l, c, hue + 25.0 * u).to_srgb();
            // The mark: one of a dot, a bar or a ring, in white (or ink on
            // the neutral tiles).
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
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, n as u32, n as u32);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(&rgba).expect("png data");
    }
    Bitmap::from_png(&png_bytes).expect("our own PNG decodes")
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
    // The system material is a cut with a tint: the tint becomes the
    // frame's gradient. Secant's own glass keeps its recipe, tinted the same way.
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
    // The selected tile glows: a soft light around it, kept out from under
    // its translucent body.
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
        El::from(
            list_row(cx, *title)
                .key(i)
                .icon(&frame.favicons[*icon])
                .selected(i == open_tab)
                .on_press(move |act| tab.set(act, i)),
        )
    }));

    column()
        .width(326.0)
        .fill_height()
        .padding_xy(7.0, 7.0)
        .child(el().height(34.0))
        .child(grid)
        .child(
            row().height(46.0).padding_xy(13.0, 0.0).gap(12.0).align(Align::Center).children([
                text("\u{203A}").font_size(17.0).ink(Ink::Quiet),
                text("Personal").font_size(13.5).weight(600.0).ink(Ink::Quiet),
            ]),
        )
        .child(row().padding_xy(10.0, 0.0).child(divider(cx)))
        .child(
            row().height(44.0).padding_xy(11.0, 0.0).gap(12.0).align(Align::Center).children([
                text("+").font_size(18.0).ink(Ink::Quiet),
                text("New Tab").font_size(13.5).ink(Ink::Quiet),
            ]),
        )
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
        .child(El::from(button(cx, "Restart and Update").variant(Variant::Positive).lit_by(NOTICE_GROUP).inert(!open).on_press(|_| {})).fill_width())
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
            .child(
                column().padding(26.0).gap(12.0).children([
                    text("An opaque page").font_size(22.0).weight(600.0),
                    text(about)
                        .font_size(13.5)
                        .ink(Ink::Quiet)
                        .wrap(),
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
                ]),
            ),
    )
}

pub struct Depth {
    ui: Ui,
    surface: Surface,
    scale: f32,
}

fn glass_from(code: u32) -> Material {
    Material::ALL.get(code as usize).copied().unwrap_or(Material::System)
}

/// `glass`: 0 system, 1 thin, 2 regular, 3 thick, 4 deep. `seed_l` and
/// `seed_s` of 0 keep the defaults.
///
/// # Safety
/// `layer` must be a valid `CAMetalLayer` that outlives the returned value.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn depth_new(
    layer: *mut c_void,
    width: u32,
    height: u32,
    scale: f32,
    hue: f32,
    cover: f32,
    glass: u32,
    seed_l: f32,
    seed_s: f32,
) -> *mut Depth {
    let l = if seed_l > 0.0 { seed_l } else { 0.2 };
    let s = if seed_s > 0.0 { seed_s } else { 0.8 };
    let theme = ThemeSpec { seed: Seed::new(l, s, hue), appearance: Appearance::Dark };
    // Safety: forwarded from the caller.
    match unsafe { Surface::from_core_animation_layer(layer, width, height) } {
        Ok(surface) => {
            // The bare frame moves the window; controls do not.
            let mut ui = Ui::new(theme, |cx: &mut Cx| app(cx).window_drag());
            let (lo, hi) = host_band(true);
            ui.set_host_backdrop(lo, hi);
            let favicons = SITES.iter().enumerate().map(|(i, (_, hue))| favicon(i, *hue)).collect();
            ui.provide(Frame { hue, cover: cover.clamp(0.0, 1.0), glass: glass_from(glass), favicons: Rc::new(favicons) });
            Box::into_raw(Box::new(Depth { ui, surface, scale }))
        }
        Err(problem) => {
            eprintln!("secant: {problem}");
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `depth` must come from `depth_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn depth_resize(depth: *mut Depth, width: u32, height: u32, scale: f32) {
    // Safety: the caller guarantees the pointer.
    let Some(depth) = (unsafe { depth.as_mut() }) else { return };
    depth.scale = scale;
    depth.surface.resize(width, height);
}

/// # Safety
/// `depth` must come from `depth_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn depth_frame(depth: *mut Depth, dt: f32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(depth) = (unsafe { depth.as_mut() }) else { return false };
    let (width, height) = depth.surface.size();
    let scene = depth.ui.frame(width as f32 / depth.scale, height as f32 / depth.scale, dt);
    depth.surface.present(scene, depth.scale);
    depth.ui.animating()
}

/// The last frame's GPU cost: render passes, draw calls and instances.
///
/// # Safety
/// `depth` must come from `depth_new`; `out` must hold three values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn depth_stats(depth: *mut Depth, out: *mut u32) {
    // Safety: the caller guarantees both pointers.
    let (Some(depth), false) = ((unsafe { depth.as_mut() }), out.is_null()) else { return };
    let stats = depth.surface.stats();
    // Safety: the caller guarantees room for three.
    unsafe { std::ptr::copy_nonoverlapping([stats.passes, stats.draw_calls, stats.instances].as_ptr(), out, 3) };
}

/// A typed character: g cycles the frame material, h turns the hue, [ and ]
/// change the cover. Returns true when it was one of those.
///
/// # Safety
/// `depth` must come from `depth_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn depth_key(depth: *mut Depth, ch: u32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(depth) = (unsafe { depth.as_mut() }) else { return false };
    let Some(ch) = char::from_u32(ch) else { return false };
    let mut spec = depth.ui.theme().spec;
    match ch {
        'g' => depth.ui.update::<Frame>(|f| {
            let next = Material::ALL.iter().position(|m| *m == f.glass).map_or(0, |i| (i + 1) % Material::ALL.len());
            f.glass = Material::ALL[next];
            eprintln!("depth: frame glass {}", f.glass.name());
        }),
        'h' => {
            spec.seed.h_deg = (spec.seed.h_deg + 30.0).rem_euclid(360.0);
            depth.ui.set_theme(spec);
            depth.ui.update::<Frame>(|f| f.hue = spec.seed.h_deg);
            eprintln!("depth: hue {}", spec.seed.h_deg);
        }
        '[' | ']' => depth.ui.update::<Frame>(|f| {
            f.cover = (f.cover + if ch == ']' { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
            eprintln!("depth: cover {:.2}", f.cover);
        }),
        _ => return false,
    }
    true
}

/// `kind`: 0 move, 1 down, 2 up, 3 leave. Returns true when the pointer is
/// over something that takes a press, so the host should not drag the window.
///
/// # Safety
/// `depth` must come from `depth_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn depth_pointer(depth: *mut Depth, kind: u32, x: f32, y: f32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(depth) = (unsafe { depth.as_mut() }) else { return false };
    let over_control = !depth.ui.window_drag_at(x, y);
    depth.ui.input(match kind {
        0 => Input::PointerMove { x, y },
        1 => Input::PointerDown { x, y },
        2 => Input::PointerUp { x, y },
        _ => Input::PointerLeave,
    });
    over_control
}

/// # Safety
/// `depth` must come from `depth_new`; it is invalid afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn depth_free(depth: *mut Depth) {
    if !depth.is_null() {
        // Safety: the caller guarantees the pointer and gives up ownership.
        drop(unsafe { Box::from_raw(depth) });
    }
}
