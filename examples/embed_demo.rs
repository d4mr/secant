//! The demo app behind a C ABI, for a host that is not written in Rust.
//!
//! This is the shape of a real embedding: the host (see `examples/host`)
//! owns the window, the layer, the clock and the input, and reaches Secant
//! through a handful of C functions. Build with:
//!
//!   cargo build --example embed_demo

use std::ffi::{CStr, c_char, c_void};

use secant::gpu::Surface;
use secant::prelude::*;

#[path = "common/app.rs"]
mod demo;

pub struct Demo {
    ui: Ui,
    surface: Surface,
    scale: f32,
}

/// Start the demo on a `CAMetalLayer` owned by the host. Sizes are in device
/// pixels. Returns null on failure.
///
/// # Safety
/// `layer` must be a valid `CAMetalLayer` that outlives the returned demo.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_new(
    layer: *mut c_void,
    width: u32,
    height: u32,
    scale: f32,
    dark: bool,
    hue: f32,
) -> *mut Demo {
    let appearance = if dark { Appearance::Dark } else { Appearance::Light };
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, hue), appearance };
    // Safety: forwarded from the caller.
    match unsafe { Surface::from_core_animation_layer(layer, width, height) } {
        Ok(surface) => Box::into_raw(Box::new(Demo { ui: Ui::new(theme, demo::app), surface, scale })),
        Err(problem) => {
            eprintln!("secant: {problem}");
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_resize(demo: *mut Demo, width: u32, height: u32, scale: f32) {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_mut() }) else { return };
    demo.scale = scale;
    demo.surface.resize(width, height);
}

/// Advance and draw one frame. Returns true while anything is still moving,
/// so the host knows whether to keep its display link running.
///
/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_frame(demo: *mut Demo, dt: f32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_mut() }) else { return false };
    let (width, height) = demo.surface.size();
    let scene = demo.ui.frame(width as f32 / demo.scale, height as f32 / demo.scale, dt);
    demo.surface.present(scene, demo.scale);
    demo.ui.animating()
}

/// Pointer input in logical pixels from the top-left. `kind`: 0 move,
/// 1 down, 2 up, 3 leave. Returns false when the pointer is over a hole or
/// bare surface, where the host's own content should get it.
///
/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_pointer(demo: *mut Demo, kind: u32, x: f32, y: f32) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_mut() }) else { return false };
    demo.ui
        .input(match kind {
            0 => Input::PointerMove { x, y },
            1 => Input::PointerDown { x, y },
            2 => Input::PointerUp { x, y },
            _ => Input::PointerLeave,
        })
        .yes()
}

/// A wheel or trackpad scroll. `phase`: 0 wheel (no phase), 1 began,
/// 2 changed, 3 ended, 4 momentum, 5 momentum ended. Returns false when
/// nothing under the pointer scrolls: the host's content should get it.
///
/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_scroll(
    demo: *mut Demo,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    precise: bool,
    phase: u32,
) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_mut() }) else { return false };
    let phase = match phase {
        0 => ScrollPhase::Wheel,
        1 => ScrollPhase::Began,
        2 => ScrollPhase::Changed,
        3 => ScrollPhase::Ended,
        4 => ScrollPhase::Momentum,
        5 => ScrollPhase::MomentumEnded,
        other => {
            eprintln!("secant_demo_scroll: unknown phase {other}; the event was not used");
            return false;
        }
    };
    demo.ui.input(Input::Scroll { x, y, dx, dy, precise, phase }).yes()
}

/// A key going down or up. `code`: 0 a character (`ch`, a Unicode scalar),
/// 1 enter, 2 tab, 3 escape, 4 backspace, 5 forward delete, 6 left,
/// 7 right, 8 up, 9 down, 10 home, 11 end, 12 page up, 13 page down.
/// `modifiers`: 1 shift, 2 ctrl, 4 alt, 8 cmd. Returns false when Secant
/// had no use for the key: a browser forwards it to the page.
///
/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_key(
    demo: *mut Demo,
    down: bool,
    code: u32,
    ch: u32,
    modifiers: u32,
    repeat: bool,
) -> bool {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_mut() }) else { return false };
    let key = match code {
        0 => match char::from_u32(ch) {
            Some(c) => Key::Char(c),
            None => {
                eprintln!("secant_demo_key: {ch:#x} is not a Unicode scalar; the key was not used");
                return false;
            }
        },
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
        12 => Key::PageUp,
        13 => Key::PageDown,
        other => {
            eprintln!("secant_demo_key: unknown key code {other}; the key was not used");
            return false;
        }
    };
    let modifiers = Modifiers {
        shift: modifiers & 1 != 0,
        ctrl: modifiers & 2 != 0,
        alt: modifiers & 4 != 0,
        cmd: modifiers & 8 != 0,
    };
    let input = if down { Input::KeyDown { key, modifiers, repeat } } else { Input::KeyUp { key, modifiers } };
    demo.ui.input(input).yes()
}

/// Byte offset in `text` of a UTF-16 offset (what AppKit ranges count).
fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        if units >= utf16 {
            return index;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// # Safety
/// `text` must be null or a NUL-terminated string.
unsafe fn string(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // Safety: forwarded from the caller.
    Some(unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
}

/// An input method's marked text, UTF-8. `sel_start` and `sel_len` are the
/// selection within it in UTF-16 units, as `setMarkedText:selectedRange:`
/// gives them; a negative `sel_start` hides the caret. An empty text ends
/// the composition.
///
/// # Safety
/// `demo` must be valid and `text` a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_compose(demo: *mut Demo, text: *const c_char, sel_start: i64, sel_len: i64) -> bool {
    // Safety: the caller guarantees the pointers.
    let (Some(demo), Some(text)) = (unsafe { demo.as_mut() }, unsafe { string(text) }) else { return false };
    let selection = (sel_start >= 0).then(|| {
        let start = utf16_to_byte(&text, sel_start as usize);
        let end = utf16_to_byte(&text, (sel_start + sel_len.max(0)) as usize);
        (start, end)
    });
    demo.ui.input(Input::Compose { text, selection }).yes()
}

/// Final text from the keyboard or an input method, UTF-8.
///
/// # Safety
/// `demo` must be valid and `text` a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_commit(demo: *mut Demo, text: *const c_char) -> bool {
    // Safety: the caller guarantees the pointers.
    let (Some(demo), Some(text)) = (unsafe { demo.as_mut() }, unsafe { string(text) }) else { return false };
    demo.ui.input(Input::Commit { text }).yes()
}

/// Where the input method's candidate window should go, in logical pixels
/// from the top-left: `out` receives x, y, width, height. Returns false when
/// no field has focus, and then key events should not go through the input
/// method at all.
///
/// # Safety
/// `demo` must be valid and `out` point to four floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_text_input_rect(demo: *mut Demo, out: *mut f32) -> bool {
    // Safety: the caller guarantees the pointers.
    unsafe {
        let Some(demo) = demo.as_ref() else { return false };
        match demo.ui.text_input_rect() {
            Some(rect) if !out.is_null() => {
                std::ptr::copy_nonoverlapping(rect.as_ptr(), out, 4);
                true
            }
            _ => false,
        }
    }
}

/// The pointer shape to show: 0 arrow, 1 pointing hand, 2 I-beam,
/// 3 open hand, 4 closed hand, 5 not allowed, 6 resize left-right,
/// 7 resize up-down, 8 crosshair.
///
/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_cursor(demo: *mut Demo) -> u32 {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_ref() }) else { return 0 };
    match demo.ui.cursor() {
        Cursor::Default => 0,
        Cursor::Pointer => 1,
        Cursor::Text => 2,
        Cursor::Grab => 3,
        Cursor::Grabbing => 4,
        Cursor::NotAllowed => 5,
        Cursor::ResizeColumn => 6,
        Cursor::ResizeRow => 7,
        Cursor::Crosshair => 8,
    }
}

/// The host's pasteboard, as two callbacks. `read` copies up to `cap` bytes
/// of UTF-8 into `buf` and returns the full length (or -1 if empty); it is
/// called first with a null `buf` to learn the length. `write` receives
/// UTF-8 bytes.
pub struct HostClipboard {
    ctx: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i64,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize),
}

impl secant::Clipboard for HostClipboard {
    fn read(&mut self) -> Option<String> {
        // Safety: the host registered these with a context they accept.
        unsafe {
            let len = (self.read)(self.ctx, std::ptr::null_mut(), 0);
            if len < 0 {
                return None;
            }
            let mut buf = vec![0u8; len as usize];
            let got = (self.read)(self.ctx, buf.as_mut_ptr(), buf.len());
            buf.truncate(got.clamp(0, len) as usize);
            String::from_utf8(buf).ok()
        }
    }

    fn write(&mut self, text: String) {
        // Safety: as above.
        unsafe { (self.write)(self.ctx, text.as_ptr(), text.len()) }
    }
}

/// Connect copy and paste to the host's pasteboard.
///
/// # Safety
/// `demo` must be valid; the callbacks must accept `ctx` for as long as the
/// demo lives.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_set_clipboard(
    demo: *mut Demo,
    ctx: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i64,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_mut() }) else { return };
    demo.ui.set_clipboard(HostClipboard { ctx, read, write });
}

/// Print what an agent checks after a scripted run: focus, the address
/// field, the history list's scroll, and any diagnostics.
///
/// # Safety
/// `demo` must come from `secant_demo_new` and not have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_report(demo: *mut Demo) {
    // Safety: the caller guarantees the pointer.
    let Some(demo) = (unsafe { demo.as_ref() }) else { return };
    let tree = demo.ui.tree_json();
    let nodes = tree["nodes"].as_array().cloned().unwrap_or_default();
    let by_label = |label: &str| nodes.iter().find(|n| n["label"] == label).cloned().unwrap_or_default();
    let address = by_label("Address");
    let history = by_label("History");
    let tabs = by_label("Tabs");

    println!(
        "secant: focused {} | address {} selection {} | history scroll {} of {} | tabs scroll {} | cursor {} | stats {} | diagnostics {}",
        tree["focused"], address["value"], address["selection"], history["scroll"]["offset"][1],
        history["scroll"]["max"], tabs["scroll"]["offset"][1], tree["cursor"], tree["stats"], tree["diagnostics"]
    );
}

/// The center of the element with this label, for scripted input. Returns
/// false if there is none.
///
/// # Safety
/// `demo` must be valid; `label` a NUL-terminated string; `x` and `y` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_find(
    demo: *mut Demo,
    label: *const std::ffi::c_char,
    x: *mut f32,
    y: *mut f32,
) -> bool {
    // Safety: the caller guarantees the pointers.
    unsafe {
        let Some(demo) = demo.as_ref() else { return false };
        let Ok(label) = std::ffi::CStr::from_ptr(label).to_str() else { return false };
        match demo.ui.find_label(label) {
            Some((cx, cy)) => {
                *x = cx;
                *y = cy;
                true
            }
            None => false,
        }
    }
}

/// # Safety
/// `demo` must come from `secant_demo_new`; it is invalid afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secant_demo_free(demo: *mut Demo) {
    if !demo.is_null() {
        // Safety: the caller guarantees the pointer and gives up ownership.
        drop(unsafe { Box::from_raw(demo) });
    }
}
