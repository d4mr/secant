//! Ink on every material, in light and dark, across every theme: solved
//! against the worst backdrop the material can show.

use secant::color::{self, Oklch};
use secant::prelude::*;
use secant::theme::{Theme, Under};
use secant_kit::prelude::*;
use secant_kit::{elevation_shadows, host_band, lifted};

/// 14,400 themes: the seeds core's sweep uses, up to the full share of color.
fn every_spec() -> Vec<ThemeSpec> {
    let mut specs = Vec::new();
    for hue in (0..360).step_by(5) {
        for l_step in 0..=19 {
            let l = color::SEED_L_MIN + (color::SEED_L_MAX - color::SEED_L_MIN) * l_step as f32 / 19.0;
            for s in [0.0, 0.25, 0.5, 0.75, 1.0] {
                for appearance in [Appearance::Light, Appearance::Dark] {
                    specs.push(ThemeSpec { seed: Seed::new(l, s, hue as f32), appearance });
                }
            }
        }
    }
    specs
}

/// What a material can have behind it: for Secant's own glass, anything
/// from black to white; for the system material, whatever the host's blur
/// shows in that appearance.
fn worst_backdrop(theme: &Theme, material: Material) -> Under {
    let (lo, hi) = match material {
        Material::System => host_band(theme.dark),
        _ => (0.0, 1.0),
    };
    Under { lo, hi, color: Oklch::new((lo + hi) * 0.5, theme.surface.c, theme.surface.h_deg) }
}

#[test]
fn every_ink_is_legible_on_every_material_in_every_theme() {
    let specs = every_spec();
    assert_eq!(specs.len(), 14_400);
    let mut checked = 0;
    let mut tightest = f32::MAX;
    for spec in specs {
        let theme = Theme::resolve(spec);
        for material in Material::ALL {
            let pane = el().material(&theme, material);
            let band = pane.surface_under(&theme, worst_backdrop(&theme, material));
            for ink in [Ink::Primary, Ink::Quiet, Ink::Faint] {
                let resolved = theme.ink_over(ink, band.lo, band.hi);
                let lc = color::lc_over_range(resolved.color.l, band.lo, band.hi);
                tightest = tightest.min(lc - ink.guaranteed_lc());
                assert!(
                    lc + 0.5 >= ink.guaranteed_lc(),
                    "{spec:?}: {ink:?} on {} glass over L {:.2}..{:.2} reaches Lc {lc:.1}, needs {:.0}",
                    material.name(),
                    band.lo,
                    band.hi,
                    ink.guaranteed_lc()
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 14_400 * 5 * 3);
    eprintln!("tightest margin over the guarantee: Lc {tightest:.1}");
}

#[test]
fn lifted_surfaces_and_their_shadows_keep_text_legible() {
    for spec in every_spec().into_iter().step_by(7) {
        let theme = Theme::resolve(spec);
        for level in 0..=5 {
            let card = el().fill(lifted(&theme, level)).shadows(elevation_shadows(&theme, level));
            let band = card.surface_under(&theme, Under::solid(theme.surface));
            for ink in [Ink::Primary, Ink::Quiet, Ink::Faint] {
                let l = theme.ink_over(ink, band.lo, band.hi).color.l;
                let lc = color::lc_over_range(l, band.lo, band.hi);
                assert!(lc + 0.5 >= ink.guaranteed_lc(), "{spec:?} level {level}: {ink:?} Lc {lc:.1}");
            }
        }
    }
}
