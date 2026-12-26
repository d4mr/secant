//! What Swift and Objective-C call: `include/secant_ios.h`, in Rust.
//!
//! Everything here runs on the main thread, as UIKit does; called from
//! another, it does nothing.

use std::ffi::{CStr, c_char, c_void};

use block2::Block;
use objc2::rc::Retained;
use objc2::{Encode, Encoding, MainThreadMarker, RefEncode};
use objc2_ui_kit::UIView;

use crate::view::{Options, SecantView};

/// A new [`SecantView`] for an app's own C function to return, retained:
/// declare that one `UIView *_Nonnull my_view(void) NS_RETURNS_RETAINED;`
/// and Swift takes it as a `UIView`.
///
/// # Panics
///
/// Off the main thread.
pub fn view(options: Options) -> *mut c_void {
    let mtm = MainThreadMarker::new().expect("a view is made on the main thread");
    Retained::into_raw(SecantView::new(options, mtm)).cast()
}

/// Set the GPU up on another thread, before the first view needs it. Call
/// it as the app starts.
pub fn prewarm() {
    std::thread::spawn(|| {
        let _ = crate::view::context();
    });
}

/// One element that reports itself, as C sees it.
#[repr(C)]
pub struct SecantPlace {
    /// Not terminated: `name_length` bytes of UTF-8, good during the call.
    name: *const c_char,
    name_length: usize,
    /// x, y, width, height in the view, points.
    rect: [f32; 4],
    /// Top left, top right, bottom right, bottom left.
    radii: [f32; 4],
    visible: bool,
    squircle: bool,
    /// The box before the element's transform.
    layout: [f32; 4],
    /// a, b, c, d, tx, ty.
    transform: [f32; 6],
}

// SAFETY: the struct in `include/secant_ios.h`, whose floats Clang encodes as
// arrays.
unsafe impl Encode for SecantPlace {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[
            Encoding::Pointer(&Encoding::Char),
            usize::ENCODING,
            Encoding::Array(4, &Encoding::Float),
            Encoding::Array(4, &Encoding::Float),
            Encoding::Bool,
            Encoding::Bool,
            Encoding::Array(4, &Encoding::Float),
            Encoding::Array(6, &Encoding::Float),
        ],
    );
}

// SAFETY: a plain pointer to the above.
unsafe impl RefEncode for SecantPlace {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

/// The view behind a pointer the host passes back, for an app's own C
/// functions. `None` for another kind of view, null, or off the main thread.
///
/// # Safety
///
/// `view` is null or points to a `UIView` that lives as long as the result.
pub unsafe fn view_at<'a>(view: *const c_void) -> Option<&'a SecantView> {
    MainThreadMarker::new()?;
    // SAFETY: the caller's word.
    unsafe { view.cast::<UIView>().as_ref() }?.downcast_ref()
}

#[unsafe(no_mangle)]
extern "C" fn secant_prewarm() {
    prewarm();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_wake(view: *const c_void) {
    // SAFETY: the header asks for a view.
    if let Some(view) = unsafe { view_at(view) } {
        view.wake();
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_place(view: *const c_void, name: *const c_char, placed: *const c_void) {
    // SAFETY: the header asks for a view, a string and a view.
    let (view, placed) = unsafe { (view_at(view), placed.cast::<UIView>().as_ref()) };
    if let (Some(view), Some(placed), false) = (view, placed, name.is_null()) {
        // SAFETY: as above.
        view.place(&unsafe { CStr::from_ptr(name) }.to_string_lossy(), placed);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_unplace(view: *const c_void, name: *const c_char) {
    // SAFETY: the header asks for a view and a string.
    if let (Some(view), false) = (unsafe { view_at(view) }, name.is_null()) {
        // SAFETY: as above.
        view.unplace(&unsafe { CStr::from_ptr(name) }.to_string_lossy());
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_on_places(view: *const c_void, hear: *const Block<dyn Fn(*const SecantPlace, usize)>) {
    // SAFETY: the header asks for a view and a block.
    let (view, hear) = unsafe { (view_at(view), hear.as_ref()) };
    if let (Some(view), Some(hear)) = (view, hear.map(Block::copy)) {
        view.on_places(move |reports| {
            let places: Vec<SecantPlace> = reports
                .iter()
                .map(|report| SecantPlace {
                    name: report.name.as_ptr().cast(),
                    name_length: report.name.len(),
                    rect: report.rect,
                    radii: report.radii,
                    visible: report.visible,
                    squircle: report.squircle,
                    layout: report.layout,
                    transform: report.transform.0,
                })
                .collect();
            hear.call((places.as_ptr(), places.len()));
        });
    }
}

/// A `UIRectEdge` of `[top, right, bottom, left]`.
fn rect_edge(edges: [bool; 4]) -> usize {
    edges.iter().zip([1, 8, 4, 2]).map(|(is, bit)| if *is { bit } else { 0 }).sum()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_gesture_edges(view: *const c_void) -> usize {
    // SAFETY: the header asks for a view.
    unsafe { view_at(view) }.map_or(0, |view| rect_edge(view.gesture_edges()))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_on_gesture_edges(view: *const c_void, hear: *const Block<dyn Fn(usize)>) {
    // SAFETY: the header asks for a view and a block.
    let (view, hear) = unsafe { (view_at(view), hear.as_ref()) };
    if let (Some(view), Some(hear)) = (view, hear.map(Block::copy)) {
        view.on_gesture_edges(move |edges| hear.call((rect_edge(edges),)));
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_ticking(view: *const c_void) -> bool {
    // SAFETY: the header asks for a view.
    unsafe { view_at(view) }.is_some_and(SecantView::ticking)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_measure(view: *const c_void, on: bool) {
    // SAFETY: the header asks for a view.
    if let Some(view) = unsafe { view_at(view) } {
        view.measure(on);
    }
}

/// Write the measurements as a line of text, terminated, cut to `size`.
/// Returns the length it needs without the terminator.
#[unsafe(no_mangle)]
unsafe extern "C" fn secant_view_frame_report(view: *const c_void, buffer: *mut c_char, size: usize) -> usize {
    // SAFETY: the header asks for a view.
    let Some(report) = (unsafe { view_at(view) }).and_then(SecantView::frame_report) else { return 0 };
    let line = report.to_string();
    if !buffer.is_null() && size > 0 {
        let n = line.len().min(size - 1);
        // SAFETY: the header asks for `size` writable bytes.
        unsafe {
            buffer.copy_from_nonoverlapping(line.as_ptr().cast(), n);
            *buffer.add(n) = 0;
        }
    }
    line.len()
}
