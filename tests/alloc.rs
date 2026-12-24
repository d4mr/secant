//! A steady frame allocates the same amount whether it draws forty
//! elements or four hundred: everything that grows with the scene lives in
//! buffers kept between frames.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use secant::gpu::Headless;
use secant::prelude::*;

struct Counting;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

// Safety: forwards to the system allocator, only counting.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // Safety: forwarded.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // Safety: forwarded.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // Safety: forwarded.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[derive(Clone, Default)]
struct Count(usize);

/// `n` tiles with everything that costs: shadows, gradients, text, and a
/// few backdrops between them so the planner tracks what each one sees.
fn tiles(cx: &mut Cx) -> El {
    let n = cx.read::<Count>().0;
    let tile = |i: usize| {
        let el = el()
            .size(36.0, 24.0)
            .radius(6.0)
            .squircle()
            .fill(Gradient::vertical().stop(0.0, Paint::white(0.3)).stop(1.0, Paint::white(0.1)))
            .shadow(Shadow::drop(1.0, 3.0).paint(Paint::black(0.4)))
            .child(text(format!("{}", i % 10)).font_size(11.0));
        if i == 25 || i == 30 { el.backdrop(Backdrop::blur(8.0)) } else { el }
    };
    row().wrap().fill_width().fill_height().gap(2.0).fill(Tok::Surface).children((0..n).map(tile))
}

fn steady_frame_allocations(gpu: &mut Headless, n: usize) -> usize {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }, tiles);
    ui.provide(Count(n));
    // Warm up: the first frames build, shape, upload and grow buffers.
    for _ in 0..3 {
        ui.frame(800.0, 800.0, 1.0 / 60.0);
        gpu.render(ui.scene(), 800.0, 800.0, 1.0).unwrap();
    }
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    ui.frame(800.0, 800.0, 1.0 / 60.0);
    gpu.render(ui.scene(), 800.0, 800.0, 1.0).unwrap();
    ALLOCATIONS.load(Ordering::Relaxed) - before
}

#[test]
fn a_steady_frame_allocates_the_same_for_ten_times_the_elements() {
    let mut small = Headless::new().expect("a GPU");
    let mut large = Headless::new().expect("a GPU");
    let few = steady_frame_allocations(&mut small, 40);
    let many = steady_frame_allocations(&mut large, 400);
    eprintln!("allocations in a steady frame: {few} for 40 tiles, {many} for 400");
    // The GPU driver and the readback allocate per frame and per pass on
    // their own, the same for both; nothing may scale with the element count.
    assert!(many <= few, "{many} allocations for 400 tiles against {few} for 40");
}
