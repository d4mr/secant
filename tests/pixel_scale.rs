//! Views read the device scale while building, and build again when it
//! changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use secant::Rounding;
use secant::prelude::*;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

#[test]
fn views_read_the_pixel_scale_and_rebuild_when_it_changes() {
    let seen: Rc<RefCell<Vec<f32>>> = Rc::default();
    let other = Rc::new(Cell::new(0));
    let (s, o) = (seen.clone(), other.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let s = s.clone();
        let o = o.clone();
        let lines = cx.memo("lines", (), move |cx, _| {
            let scale = cx.pixel_scale();
            s.borrow_mut().push(scale);
            // A one-device-pixel line.
            el().size(100.0, 1.0 / scale).fill(Tok::Accent)
        });
        let plain = cx.memo("plain", (), move |_, _| {
            o.set(o.get() + 1);
            el().size(10.0, 10.0)
        });
        column().child(lines).child(plain)
    });
    ui.frame(200.0, 100.0, 0.0);
    ui.frame(200.0, 100.0, 0.0);
    assert_eq!(*seen.borrow(), [1.0], "1 until the host says");
    ui.set_pixel_scale(1.5);
    ui.frame(200.0, 100.0, 0.0);
    ui.set_pixel_scale(1.5);
    ui.frame(200.0, 100.0, 0.0);
    ui.set_pixel_scale(f32::NAN);
    ui.set_pixel_scale(0.0);
    ui.frame(200.0, 100.0, 0.0);
    assert_eq!(*seen.borrow(), [1.0, 1.5], "rebuilt once, for the change");
    assert_eq!(other.get(), 1, "views that do not read it are not rebuilt");
    // Rounding to device pixels says the scale too.
    ui.set_rounding(Rounding::DevicePixels { scale: 2.0 });
    ui.frame(200.0, 100.0, 0.0);
    assert_eq!(seen.borrow().last(), Some(&2.0));
}
