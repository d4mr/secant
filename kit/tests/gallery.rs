//! The gallery as a whole: it builds without diagnostics in every seed and
//! appearance, its floating parts sit on core's layers, and a control
//! changing rebuilds without running the memoized sections again.

use secant::prelude::*;

#[path = "../examples/common/gallery_view.rs"]
#[allow(dead_code)]
mod view;

const W: f32 = 1220.0;
const H: f32 = 760.0;

#[test]
fn the_gallery_builds_cleanly_and_reuses_its_static_sections() {
    for (l, s, h) in view::SEEDS {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let mut ui = Ui::new(ThemeSpec { seed: Seed::new(l, s, h), appearance }, view::gallery);
            ui.frame(W, H, 0.0);
            assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
            for label in ["Copy", "Downloaded", "Reload this page"] {
                assert!(ui.find_label(label).is_some(), "{label} is on screen");
            }
            let before = ui.stats();
            ui.update::<view::Controls>(|c| c.toggle = !c.toggle);
            ui.frame(W, H, 1.0 / 60.0);
            let after = ui.stats();
            assert!(after.builds > before.builds, "the toggle rebuilt the view");
            assert_eq!(after.memo_runs, before.memo_runs, "the static sections did not run again");
            assert!(after.memo_reuses >= before.memo_reuses + 2, "both were reused");
        }
    }
}
