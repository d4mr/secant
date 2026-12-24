//! What changed between two frames of the browser chrome is worked out in
//! well under a millisecond, whatever changes: the split dragged, a
//! spinner turning, the command bar's glass opened over the tabs, the
//! folder toggled, find and a menu shown. And it always ends.
#![cfg(feature = "gpu")]

#[path = "../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

use secant::damage::{Damage, damage};
use secant::prelude::*;
use secant_kit::chrome::PALETTES;

#[test]
fn damage_on_the_chrome_is_quick_and_always_ends() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), view::browser);
    ui.provide(view::Browser::default());
    ui.frame(view::W, view::H, 1.0 / 120.0);
    let mut before = ui.scene().clone();
    let mut slowest = std::time::Duration::ZERO;
    let mut parts = 0;
    for n in 0..240 {
        // A change every few frames on top of the split moving.
        ui.update::<view::Browser>(|b| {
            b.split = 0.3 + 0.45 * ((n as f32 * 0.05).sin() * 0.5 + 0.5);
            match n % 40 {
                5 => b.command = !b.command,
                12 => b.folder_open = !b.folder_open,
                20 => b.find = !b.find,
                28 => b.menu = if b.menu.is_some() { None } else { Some((view::Menu::Space(0), 400.0, 300.0)) },
                33 => b.loading = !b.loading,
                _ => {}
            }
        });
        ui.frame(view::W, view::H, 1.0 / 120.0);
        let after = ui.scene();
        let started = std::time::Instant::now();
        let d = damage(&before, after);
        slowest = slowest.max(started.elapsed());
        if let Damage::Rects(rects) = &d {
            parts += 1;
            assert!(rects.len() <= secant::damage::MOST_RECTS, "{rects:?}");
        }
        before.clone_from(after);
    }
    assert!(slowest < std::time::Duration::from_millis(if cfg!(debug_assertions) { 20 } else { 2 }), "slowest {slowest:?}");
    assert!(parts > 0, "some frames change in parts");
}
