//! Waking the UI from another thread.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use secant::Waker;
use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

/// A UI with two memoized views, one that rebuilds on wake and one that
/// does not; their build counts.
fn ui() -> (Ui, Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let (woken, plain) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (w, p) = (woken.clone(), plain.clone());
    let ui = Ui::new(theme(), move |cx| {
        let (w, p) = (w.clone(), p.clone());
        column()
            .child(cx.memo("woken", (), move |cx, _| {
                w.set(w.get() + 1);
                cx.rebuild_on_wake();
                text("woken")
            }))
            .child(cx.memo("plain", (), move |_, _| {
                p.set(p.get() + 1);
                text("plain")
            }))
    });
    (ui, woken, plain)
}

fn settle(ui: &mut Ui) {
    for _ in 0..3 {
        ui.frame(200.0, 100.0, DT);
    }
}

#[test]
fn a_waker_is_send_sync_and_clone() {
    fn check<T: Send + Sync + Clone + 'static>() {}
    check::<Waker>();
}

#[test]
fn a_wake_from_another_thread_rebuilds_the_views_that_asked() {
    let (mut ui, woken, plain) = ui();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    ui.set_wake_host(move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    settle(&mut ui);
    assert!(!ui.animating(), "an idle UI stops");
    let (w0, p0) = (woken.get(), plain.get());
    settle(&mut ui);
    assert_eq!(woken.get(), w0, "no wake, no rebuild");

    // Three wakes from another thread before the next frame: one host call.
    let waker = ui.waker();
    std::thread::spawn(move || {
        for _ in 0..3 {
            waker.wake();
        }
    })
    .join()
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1, "wakes before a frame join");
    assert!(ui.animating(), "a pending wake keeps the host ticking");
    ui.frame(200.0, 100.0, DT);
    assert_eq!(woken.get(), w0 + 1, "the view that asked rebuilt once");
    assert_eq!(plain.get(), p0, "the other did not");
    assert!(!ui.animating(), "the wake was taken");
    settle(&mut ui);
    assert_eq!(woken.get(), w0 + 1);

    // After the frame took it, the next wake calls the host again.
    ui.waker().wake();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    ui.frame(200.0, 100.0, DT);
    assert_eq!(woken.get(), w0 + 2);
}

#[test]
fn a_wake_before_the_host_is_set_is_passed_on() {
    let (mut ui, _, _) = ui();
    settle(&mut ui);
    ui.waker().wake();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    ui.set_wake_host(move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn every_clone_is_the_same_waker() {
    let (ui, _, _) = ui();
    let other = Ui::new(theme(), |_| el());
    assert_eq!(ui.waker(), ui.waker());
    assert_ne!(ui.waker(), other.waker());
}
