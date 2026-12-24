//! The kit gallery behind a C ABI, for the Objective-C host in
//! `kit/examples/gallery-mac/host.m`. The host puts the system's behind-window
//! blur under a transparent Metal layer; the gallery draws its busy
//! backdrop over that, and the system material cuts through it to the
//! host's blur.
//!
//!   kit/examples/gallery-mac/build.sh && target/gallery-host
//!
//! Keys: Tab, arrows, space and Enter drive the controls; typing goes to a
//! focused field. Elsewhere `d` switches light and dark and `s` cycles the
//! seed.

use std::ffi::c_void;

use secant::gpu::Surface;
use secant::prelude::*;
use secant_kit::host_band;

#[path = "common/gallery_view.rs"]
mod view;

pub struct Gallery {
    ui: Ui,
    surface: Surface,
    scale: f32,
    seed: usize,
    dark: bool,
}

fn spec(seed: usize, dark: bool) -> ThemeSpec {
    let (l, s, h) = view::SEEDS[seed];
    let appearance = if dark { Appearance::Dark } else { Appearance::Light };
    ThemeSpec { seed: Seed::new(l, s, h), appearance }
}

impl Gallery {
    fn retheme(&mut self) {
        self.ui.set_theme(spec(self.seed, self.dark));
        let (lo, hi) = host_band(self.dark);
        self.ui.set_host_backdrop(lo, hi);
    }
}

/// # Safety
/// `layer` must be a valid `CAMetalLayer` that outlives the returned value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_new(layer: *mut c_void, width: u32, height: u32, scale: f32, dark: bool) -> *mut Gallery {
    // Safety: forwarded from the caller.
    match unsafe { Surface::from_core_animation_layer(layer, width, height) } {
        Ok(surface) => {
            // The bare background moves the window; controls do not.
            let mut ui = Ui::new(spec(0, dark), |cx: &mut Cx| view::gallery(cx).window_drag());
            let (lo, hi) = host_band(dark);
            ui.set_host_backdrop(lo, hi);
            Box::into_raw(Box::new(Gallery { ui, surface, scale, seed: 0, dark }))
        }
        Err(problem) => {
            eprintln!("secant: {problem}");
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `gallery` must come from `gallery_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_resize(gallery: *mut Gallery, width: u32, height: u32, scale: f32) {
    // Safety: the caller guarantees the pointer.
    let Some(gallery) = (unsafe { gallery.as_mut() }) else { return };
    gallery.scale = scale;
    gallery.surface.resize(width, height);
}

/// Draw a frame `dt` seconds after the last. Returns whether anything is
/// still moving.
///
/// # Safety
/// `gallery` must come from `gallery_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_frame(gallery: *mut Gallery, dt: f32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(gallery) = (unsafe { gallery.as_mut() }) else { return false };
    let (width, height) = gallery.surface.size();
    let scene = gallery.ui.frame(width as f32 / gallery.scale, height as f32 / gallery.scale, dt.clamp(0.0, 0.1));
    gallery.surface.present(scene, gallery.scale);
    gallery.ui.animating()
}

/// The last frame's GPU cost: render passes, draw calls, instances, chains.
///
/// # Safety
/// `gallery` must come from `gallery_new`; `out` must hold four values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_stats(gallery: *mut Gallery, out: *mut u32) {
    // Safety: the caller guarantees both pointers.
    let (Some(gallery), false) = ((unsafe { gallery.as_mut() }), out.is_null()) else { return };
    let s = gallery.surface.stats();
    // Safety: the caller guarantees room for four.
    unsafe { std::ptr::copy_nonoverlapping([s.passes, s.draw_calls, s.instances, s.chains].as_ptr(), out, 4) };
}

/// `kind`: 0 move, 1 down, 2 up, 3 leave. Returns true when the point takes
/// a press, so the host should not start a window drag there.
///
/// # Safety
/// `gallery` must come from `gallery_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_pointer(gallery: *mut Gallery, kind: u32, x: f32, y: f32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(gallery) = (unsafe { gallery.as_mut() }) else { return false };
    let over_control = !gallery.ui.window_drag_at(x, y);
    gallery.ui.input(match kind {
        0 => Input::PointerMove { x, y },
        1 => Input::PointerDown { x, y },
        2 => Input::PointerUp { x, y },
        _ => Input::PointerLeave,
    });
    over_control
}

/// A key. `special`: 0 for a character (`ch`), else 1 Enter, 2 Tab,
/// 3 Escape, 4 Backspace, 5 Delete, 6 Left, 7 Right, 8 Up, 9 Down, 10 Home,
/// 11 End. Printable characters go to a focused field as text; otherwise the
/// controls get the key, and if none wants it, `d` switches light and dark
/// and `s` cycles the seed. Returns whether anything used the key.
///
/// # Safety
/// `gallery` must come from `gallery_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_key(gallery: *mut Gallery, special: u32, ch: u32, shift: bool, cmd: bool) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(gallery) = (unsafe { gallery.as_mut() }) else { return false };
    let key = match special {
        1 => Key::Enter,
        2 => Key::Tab,
        3 => Key::Escape,
        4 => Key::Backspace,
        5 => Key::Delete,
        6 => Key::Left,
        7 => Key::Right,
        8 => Key::Up,
        9 => Key::Down,
        10 => Key::Home,
        11 => Key::End,
        _ => match char::from_u32(ch) {
            Some(c) => Key::Char(c),
            None => return false,
        },
    };
    if let Key::Char(c) = key
        && !cmd
        && !c.is_control()
        && gallery.ui.text_input_rect().is_some()
    {
        gallery.ui.input(Input::Commit { text: c.to_string() });
        return true;
    }
    let modifiers = Modifiers { shift, cmd, ..Modifiers::NONE };
    if gallery.ui.input(Input::KeyDown { key, modifiers, repeat: false }).yes() {
        gallery.ui.input(Input::KeyUp { key, modifiers });
        return true;
    }
    match key {
        Key::Char('d') => gallery.dark = !gallery.dark,
        Key::Char('s') => gallery.seed = (gallery.seed + 1) % view::SEEDS.len(),
        _ => return false,
    }
    gallery.retheme();
    eprintln!("gallery: seed {} {}", gallery.seed, if gallery.dark { "dark" } else { "light" });
    true
}

/// Whether the gallery is dark, so the host can match its window appearance.
///
/// # Safety
/// `gallery` must come from `gallery_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_dark(gallery: *mut Gallery) -> bool {
    // Safety: the caller guarantees the pointer.
    unsafe { gallery.as_ref() }.is_some_and(|g| g.dark)
}

/// # Safety
/// `gallery` must come from `gallery_new`; it is invalid afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gallery_free(gallery: *mut Gallery) {
    if !gallery.is_null() {
        // Safety: the caller guarantees the pointer and gives up ownership.
        drop(unsafe { Box::from_raw(gallery) });
    }
}
