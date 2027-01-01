//! Frames handed to a window from another thread, as a camera's are: real
//! `IOSurface`s, headless, read back from the pixels.

#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::path::Path;

use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use secant::prelude::*;
use secant_shell::{Feed, Script, Shell, Window};

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    static kIOSurfaceWidth: CFStringRef;
    static kIOSurfaceHeight: CFStringRef;
    static kIOSurfaceBytesPerElement: CFStringRef;
    static kIOSurfacePixelFormat: CFStringRef;
    fn IOSurfaceCreate(properties: *const c_void) -> *mut c_void;
    fn IOSurfaceLock(surface: *mut c_void, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(surface: *mut c_void, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(surface: *mut c_void) -> *mut u8;
    fn IOSurfaceGetAllocSize(surface: *mut c_void) -> usize;
}

struct Held(#[allow(dead_code)] CFType);

// SAFETY: an IOSurface may be let go of on any thread.
unsafe impl Send for Held {}

/// Show a frame of one BGRA colour.
fn show(feed: &Feed, width: i64, height: i64, bgra: [u8; 4]) {
    let number = |n: i64| CFNumber::from(n).as_CFType();
    // SAFETY: the framework's constant keys; a dictionary of what they ask
    // for; writes inside the surface while it is locked; and `Held` keeps
    // it alive for the feed.
    unsafe {
        let key = |k: CFStringRef| CFString::wrap_under_get_rule(k);
        let properties: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[
            (key(kIOSurfaceWidth), number(width)),
            (key(kIOSurfaceHeight), number(height)),
            (key(kIOSurfaceBytesPerElement), number(4)),
            (key(kIOSurfacePixelFormat), number(u32::from_be_bytes(*b"BGRA") as i64)),
        ]);
        let surface = IOSurfaceCreate(properties.as_concrete_TypeRef().cast());
        assert!(!surface.is_null());
        IOSurfaceLock(surface, 0, std::ptr::null_mut());
        std::slice::from_raw_parts_mut(IOSurfaceGetBaseAddress(surface), IOSurfaceGetAllocSize(surface)).chunks_exact_mut(4).for_each(|pixel| pixel.copy_from_slice(&bgra));
        IOSurfaceUnlock(surface, 0, std::ptr::null_mut());
        feed.show_io_surface(surface, Held(CFType::wrap_under_create_rule(surface as CFTypeRef)));
    }
}

fn middle(png: &Path) -> [u8; 3] {
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(png).unwrap())).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let at = info.line_size * (info.height as usize / 2) + info.color_type.samples() * (info.width as usize / 2);
    pixels[at..at + 3].try_into().unwrap()
}

#[test]
fn the_latest_frame_is_what_the_window_shows() {
    let dir = std::env::temp_dir().join(format!("secant-feed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (feed, shown) = (Feed::new(), Feed::clone);
    let (first, second, last, seen) = (shown(&feed), shown(&feed), shown(&feed), shown(&feed));
    let view = move |cx: &mut Cx| {
        cx.rebuild_on_wake();
        let picture = seen.texture().map(|picture| texture(&picture).fill_width().fill_height().label(format!("{} wide", picture.width())));
        column().fill_width().fill_height().fill(Paint::rgb8(0, 0, 0)).children(picture)
    };
    let shot = |name: &str| dir.join(name);
    let script = Script::new()
        .frames(3)
        .capture(shot("none.png"))
        .with(move |_| {
            // The first is passed before it is drawn.
            show(&first, 64, 48, [0, 255, 0, 255]);
            let other = first.clone();
            // Its alpha is not to be believed.
            std::thread::spawn(move || show(&other, 64, 48, [0, 0, 255, 0])).join().unwrap();
        })
        .frames(3)
        .move_over("64 wide", 0.0, 0.0)
        .capture(shot("red.png"))
        .with(move |_| show(&second, 80, 48, [255, 0, 0, 255]))
        .frames(3)
        .move_over("80 wide", 0.0, 0.0)
        .capture(shot("blue.png"))
        .with(move |_| last.clear())
        .frames(3)
        .capture(shot("cleared.png"));
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    Shell::new().window(Window::new("Feed").size(160.0, 120.0).feed(&feed), theme, view).script(script).headless().run().expect("the script runs");
    let colours = ["none.png", "red.png", "blue.png", "cleared.png"].map(|name| middle(&shot(name)));
    assert_eq!(colours, [[0, 0, 0], [255, 0, 0], [0, 0, 255], [0, 0, 0]]);
    let _ = std::fs::remove_dir_all(&dir);
}
