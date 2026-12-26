//! A real `IOSurface` through Metal: its pixels drawn directly and blurred
//! by glass, read back from the GPU; written in place without a copy;
//! replaced and removed without keeping a reference to it.

#![cfg(all(any(target_os = "macos", target_os = "ios"), feature = "gpu"))]

use std::ffi::c_void;

use core_foundation::base::{CFRelease, CFRetain, CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use secant::gpu::{Headless, Image, Surface, wgpu};
use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 80.0;
const H: f32 = 40.0;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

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
    fn IOSurfaceGetBytesPerRow(surface: *mut c_void) -> usize;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetRetainCount(object: CFTypeRef) -> isize;
}

/// One reference to a real surface.
struct Io {
    raw: *mut c_void,
    width: usize,
    height: usize,
    /// Which bytes of a pixel are red, green and blue.
    order: [usize; 3],
}

impl Io {
    fn new(width: usize, height: usize, format: &[u8; 4]) -> Io {
        let number = |n: i64| CFNumber::from(n).as_CFType();
        // Safety: the framework's constant keys, valid for the process.
        let key = |k: &CFStringRef| unsafe { CFString::wrap_under_get_rule(*k) };
        let properties: CFDictionary<CFString, CFType> = unsafe {
            CFDictionary::from_CFType_pairs(&[
                (key(&kIOSurfaceWidth), number(width as i64)),
                (key(&kIOSurfaceHeight), number(height as i64)),
                (key(&kIOSurfaceBytesPerElement), number(4)),
                (key(&kIOSurfacePixelFormat), number(u32::from_be_bytes(*format) as i64)),
            ])
        };
        // Safety: a dictionary of the keys IOSurface documents.
        let raw = unsafe { IOSurfaceCreate(properties.as_concrete_TypeRef().cast()) };
        assert!(!raw.is_null(), "IOSurfaceCreate failed");
        let order = if format == b"BGRA" { [2, 1, 0] } else { [0, 1, 2] };
        Io { raw, width, height, order }
    }

    /// Write straight into the surface's memory, as a producer does.
    fn paint(&self, color: impl Fn(usize) -> [u8; 4]) {
        // Safety: locked for the writes, which stay inside the surface's
        // rows (`width` 4-byte pixels each).
        unsafe {
            assert_eq!(IOSurfaceLock(self.raw, 0, std::ptr::null_mut()), 0, "lock");
            let base = IOSurfaceGetBaseAddress(self.raw);
            let stride = IOSurfaceGetBytesPerRow(self.raw);
            for y in 0..self.height {
                let row = std::slice::from_raw_parts_mut(base.add(y * stride), self.width * 4);
                for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                    let [r, g, b, a] = color(x);
                    pixel[self.order[0]] = r;
                    pixel[self.order[1]] = g;
                    pixel[self.order[2]] = b;
                    pixel[3] = a;
                }
            }
            assert_eq!(IOSurfaceUnlock(self.raw, 0, std::ptr::null_mut()), 0, "unlock");
        }
    }

    /// Red on the left half, blue on the right.
    fn halves(&self) {
        let middle = self.width / 2;
        self.paint(|x| if x < middle { RED } else { BLUE });
    }

    fn references(&self) -> isize {
        // Safety: this holds a reference, so the surface is alive.
        unsafe { CFGetRetainCount(self.raw as CFTypeRef) }
    }
}

impl Clone for Io {
    fn clone(&self) -> Io {
        // Safety: alive, as above; the clone's drop releases this.
        unsafe { CFRetain(self.raw as CFTypeRef) };
        Io { raw: self.raw, width: self.width, height: self.height, order: self.order }
    }
}

impl Drop for Io {
    fn drop(&mut self) {
        // Safety: this value's own reference.
        unsafe { CFRelease(self.raw as CFTypeRef) };
    }
}

#[derive(Clone, Default)]
struct Page {
    texture: Option<ExternalTexture>,
    glass: bool,
}

fn page(cx: &mut Cx) -> El {
    let page = cx.read::<Page>();
    let Some(shown) = page.texture else { return el() };
    stack().size(W, H).child(texture(&shown).size(W, H).fit(Fit::Stretch)).child(if page.glass {
        el().offset(20.0, 0.0).size(40.0, 40.0).backdrop(Backdrop::blur(8.0))
    } else {
        el()
    })
}

fn ui(texture: ExternalTexture, glass: bool) -> Ui {
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, page);
    ui.provide(Page { texture: Some(texture), glass });
    ui.frame(W, H, DT);
    ui
}

fn draw(gpu: &mut Headless, ui: &Ui) -> Image {
    gpu.render(ui.scene(), W, H, 1.0).expect("a frame")
}

fn set(gpu: &mut Headless, texture: &ExternalTexture, io: &Io) -> ExternalTexture {
    // Safety: `io` holds a live surface.
    unsafe { gpu.set_io_surface(texture, io.raw) }.expect("imported")
}

/// Wait for the GPU to let go: wgpu frees a texture once the work that
/// used it is done, and Metal then drops its reference.
fn settles_at(gpu: &Headless, io: &Io, references: isize) {
    for _ in 0..200 {
        gpu.context().device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        if io.references() == references {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(io.references(), references, "the surface is still referenced");
}

#[test]
fn a_surface_draws_directly_and_blurs_through_glass() {
    let mut gpu = Headless::new().expect("a GPU");
    let io = Io::new(64, 32, b"BGRA");
    io.halves();
    let page = ExternalTexture::new(1, 1).opaque();
    let page = set(&mut gpu, &page, &io);
    assert_eq!((page.width(), page.height()), (64, 32), "the surface's size comes back");

    let direct = draw(&mut gpu, &ui(page, false));
    assert_eq!(gpu.stats().missing_textures, 0);
    assert_eq!(direct.pixel(5, 20), RED);
    assert_eq!(direct.pixel(35, 20), RED);
    assert_eq!(direct.pixel(45, 20), BLUE);
    assert_eq!(direct.pixel(75, 20), BLUE);

    let glass = draw(&mut gpu, &ui(page, true));
    let (left, right) = (glass.pixel(36, 20), glass.pixel(44, 20));
    eprintln!("through the glass: x=36 {left:?}, x=44 {right:?}");
    assert!(left[0] > 128 && left[0] < 255 && left[2] > 0, "mostly red, some blue: {left:?}");
    assert!(right[2] > 128 && right[2] < 255 && right[0] > 0, "mostly blue, some red: {right:?}");
    assert_eq!(glass.pixel(5, 20), RED, "outside the glass it is sharp");
    assert_eq!(glass.pixel(75, 20), BLUE, "outside the glass it is sharp");
}

#[test]
fn rgba_surfaces_keep_their_channels() {
    let mut gpu = Headless::new().expect("a GPU");
    let io = Io::new(16, 8, b"RGBA");
    io.halves();
    let page = set(&mut gpu, &ExternalTexture::new(1, 1).opaque(), &io);
    let image = draw(&mut gpu, &ui(page, false));
    assert_eq!(image.pixel(5, 20), RED);
    assert_eq!(image.pixel(75, 20), BLUE);
}

/// No copy: pixels written into the surface after the import are what the
/// next frame shows, and setting the same surface again makes no texture.
#[test]
fn pixels_written_into_the_surface_show_without_a_call() {
    let mut gpu = Headless::new().expect("a GPU");
    let io = Io::new(32, 16, b"BGRA");
    io.halves();
    let page = set(&mut gpu, &ExternalTexture::new(1, 1).opaque(), &io);
    let ui = ui(page, false);
    assert_eq!(draw(&mut gpu, &ui).pixel(5, 20), RED);

    io.paint(|_| GREEN);
    let image = draw(&mut gpu, &ui);
    assert_eq!(image.pixel(5, 20), GREEN);
    assert_eq!(image.pixel(75, 20), GREEN);
    assert_eq!(gpu.io_surface_imports(), 1);

    set(&mut gpu, &page, &io);
    set(&mut gpu, &page, &io);
    assert_eq!(gpu.io_surface_imports(), 1, "the same surface is not imported again");
}

/// A producer of frames draws into a few surfaces in turn: each is imported
/// once, and what is drawn is always the one set last, with its new pixels.
#[test]
fn surfaces_that_take_turns_are_imported_once() {
    let mut gpu = Headless::new().expect("a GPU");
    let turns = [Io::new(32, 16, b"BGRA"), Io::new(32, 16, b"BGRA"), Io::new(32, 16, b"BGRA")];
    let alone = turns.each_ref().map(|io| io.references());
    let page = ExternalTexture::new(32, 16).opaque();
    let ui = ui(page.clone(), false);
    for frame in 0..12 {
        let io = &turns[frame % turns.len()];
        let color = [RED, GREEN, BLUE, RED, BLUE][frame % 5];
        io.paint(|_| color);
        set(&mut gpu, &page, io);
        assert_eq!(draw(&mut gpu, &ui).pixel(40, 20), color, "frame {frame}");
    }
    assert_eq!(gpu.io_surface_imports(), 3, "one import for each surface, not for each frame");

    // A producer that never repeats itself doesn't pile up.
    let others: Vec<Io> = (0..6).map(|_| Io::new(32, 16, b"BGRA")).collect();
    let other_alone = others[0].references();
    for io in &others {
        set(&mut gpu, &page, io);
        draw(&mut gpu, &ui);
    }
    for (io, alone) in turns.iter().zip(alone) {
        settles_at(&gpu, io, alone);
    }
    settles_at(&gpu, &others[0], other_alone);

    gpu.remove_texture(&page);
    settles_at(&gpu, &others[5], other_alone);
}

#[test]
fn replacing_and_removing_let_go_of_the_surface() {
    let mut gpu = Headless::new().expect("a GPU");
    let first = Io::new(32, 16, b"BGRA");
    let second = Io::new(48, 24, b"BGRA");
    first.paint(|_| RED);
    second.paint(|_| BLUE);
    let (first_alone, second_alone) = (first.references(), second.references());

    let page = set(&mut gpu, &ExternalTexture::new(1, 1).opaque(), &first);
    assert!(first.references() > first_alone, "the texture holds the surface");
    let ui = ui(page, false);
    assert_eq!(draw(&mut gpu, &ui).pixel(40, 20), RED);

    let resized = set(&mut gpu, &page, &second);
    assert_eq!(resized.id(), page.id(), "the same texture identity");
    assert_eq!((resized.width(), resized.height()), (48, 24));
    assert!(resized.is_opaque());
    assert_eq!(draw(&mut gpu, &ui).pixel(40, 20), BLUE);
    assert_eq!(gpu.io_surface_imports(), 2);
    settles_at(&gpu, &first, first_alone);

    gpu.remove_texture(&page);
    let image = draw(&mut gpu, &ui);
    assert_eq!(image.pixel(40, 20)[3], 0, "a removed texture draws nothing");
    assert_eq!(gpu.stats().missing_textures, 1);
    settles_at(&gpu, &second, second_alone);

    // Set again after removal: imported afresh, not skipped as "the same".
    set(&mut gpu, &page, &second);
    assert_eq!(draw(&mut gpu, &ui).pixel(40, 20), BLUE);
    assert_eq!(gpu.io_surface_imports(), 3);
}

#[test]
fn the_host_may_release_its_reference_at_once() {
    let mut gpu = Headless::new().expect("a GPU");
    let io = Io::new(32, 16, b"BGRA");
    io.paint(|_| GREEN);
    let page = set(&mut gpu, &ExternalTexture::new(1, 1).opaque(), &io);
    drop(io);
    let image = draw(&mut gpu, &ui(page, false));
    assert_eq!(image.pixel(40, 20), GREEN);
}

#[test]
fn a_surface_it_cannot_show_is_an_error_and_changes_nothing() {
    let mut gpu = Headless::new().expect("a GPU");
    let good = Io::new(32, 16, b"BGRA");
    good.paint(|_| GREEN);
    let page = set(&mut gpu, &ExternalTexture::new(1, 1).opaque(), &good);

    // Safety: null is documented to be an error.
    let null = unsafe { gpu.set_io_surface(&page, std::ptr::null_mut()) }.unwrap_err();
    assert!(null.contains("null"), "{null}");

    let float = Io::new(16, 8, b"RGfA");
    // Safety: a live surface.
    let wrong = unsafe { gpu.set_io_surface(&page, float.raw) }.unwrap_err();
    assert!(wrong.contains("RGfA"), "names the format: {wrong}");

    assert_eq!(draw(&mut gpu, &ui(page, false)).pixel(40, 20), GREEN, "still the last good surface");
}

/// The path a window takes: on a real `CAMetalLayer`, through `Surface`.
#[test]
fn a_window_surface_presents_an_io_surface() {
    let layer = objc2_quartz_core::CAMetalLayer::new();
    let raw = objc2::rc::Retained::as_ptr(&layer) as *mut c_void;
    // Safety: `layer` is a CAMetalLayer and outlives `surface`.
    let mut surface = unsafe { Surface::from_core_animation_layer(raw, 80, 40) }.expect("a surface");
    let io = Io::new(32, 16, b"BGRA");
    io.halves();
    // Safety: a live surface.
    let page = unsafe { surface.set_io_surface(&ExternalTexture::new(1, 1).opaque(), io.raw) }.expect("imported");
    let ui = ui(page, true);
    assert!(surface.present(ui.scene(), 1.0), "a frame was presented");
    assert_eq!(surface.stats().missing_textures, 0);
    surface.remove_texture(&page);
    assert!(surface.present(ui.scene(), 1.0));
    assert_eq!(surface.stats().missing_textures, 1);
}
