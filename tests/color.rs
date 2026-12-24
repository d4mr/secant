//! The color guarantees, proven over the whole manifold rather than on a
//! handful of hand-picked themes.

use secant::color::{self, Oklch, Seed};
use secant::theme::{Appearance, AuditRow, Ink, Theme, ThemeSpec, Tok};

/// Every seed the manifold can express, at a resolution fine enough to cross
/// every anchor of the budget curves.
fn every_spec() -> Vec<ThemeSpec> {
    let mut specs = Vec::new();
    for hue in (0..360).step_by(5) {
        for l_step in 0..=19 {
            let l = color::SEED_L_MIN + (color::SEED_L_MAX - color::SEED_L_MIN) * l_step as f32 / 19.0;
            for s in [0.0, 0.25, 0.5, 0.75, 1.0, color::LIGHT_FULL] {
                for appearance in [Appearance::Light, Appearance::Dark] {
                    specs.push(ThemeSpec { seed: Seed::new(l, s, hue as f32), appearance });
                }
            }
        }
    }
    specs
}

#[test]
fn every_theme_is_legible_and_in_gamut() {
    let specs = every_spec();
    assert!(specs.len() > 10_000);
    for spec in specs {
        let theme = Theme::resolve(spec);
        for row in theme.audit() {
            assert!(
                row.passes(),
                "{spec:?}: {:?} on {:?} reaches Lc {:.1}, needs {:.0} (in gamut: {})",
                row.ink,
                row.surface,
                row.lc,
                row.required,
                row.in_gamut
            );
        }
    }
}

#[test]
fn the_audit_can_fail() {
    // A gate that cannot fail proves nothing: a row below its requirement,
    // or out of gamut, must be reported as failing.
    let low = AuditRow { surface: Tok::Surface, ink: Ink::Primary, lc: 41.0, required: 60.0, in_gamut: true };
    let out = AuditRow { surface: Tok::Surface, ink: Ink::Primary, lc: 90.0, required: 60.0, in_gamut: false };
    assert!(!low.passes());
    assert!(!out.passes());
    // And an ink solved for the wrong background really is illegible: the
    // contrast comes from resolving against the actual surface.
    let theme = Theme::resolve(ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark });
    let ink_for_dark = theme.ink(Ink::Primary, theme.surface.l).color;
    assert!(color::lc(ink_for_dark.l, 0.93).abs() < color::LC_UI);
}

#[test]
fn surfaces_are_distinct_and_the_accent_stands_out() {
    for spec in every_spec() {
        let theme = Theme::resolve(spec);
        assert!(theme.raised.l > theme.surface.l + 0.015, "{spec:?}: raised does not lift");
        assert!(theme.sunken.l < theme.surface.l - 0.015, "{spec:?}: sunken does not sink");
        let accent_lc = color::lc(theme.accent.l, theme.surface.l).abs();
        assert!(accent_lc >= color::LC_UI, "{spec:?}: accent Lc {accent_lc:.1} on the surface");
    }
}

#[test]
fn nothing_goes_neon() {
    // Every tone stays within what a seed may take at its own lightness: the
    // aesthetic budget, or more of it for a light tone.
    for spec in every_spec() {
        let theme = Theme::resolve(spec);
        for tone in [theme.surface, theme.raised, theme.sunken] {
            let l = tone.l.min(color::L_MAX);
            let ceiling = color::constrain(l, color::full(l), tone.h_deg).c;
            assert!(tone.c <= ceiling + 1e-3, "{spec:?}: chroma {} over budget {ceiling}", tone.c);
        }
    }
}

#[test]
fn appearance_keeps_the_hue_and_flips_the_band() {
    let seed = Seed::new(0.26, 0.7, 265.0);
    let dark = Theme::resolve(ThemeSpec { seed, appearance: Appearance::Dark });
    let light = Theme::resolve(ThemeSpec { seed, appearance: Appearance::Light });
    assert!(dark.dark && !light.dark);
    assert!(light.surface.l >= color::LIGHT_BAND.0);
    assert!(color::hue_delta(dark.surface.h_deg, light.surface.h_deg).abs() < 0.01);
    // Light and dark of the same seed are the same theme, not two themes.
    assert_eq!(dark.seed().s, light.seed().s);
}

#[test]
fn deepest_seeds_flip_to_light_and_back_without_losing_depth() {
    for l in [color::SEED_L_MIN, 0.10, 0.16, 0.17] {
        let seed = Seed::new(l, 0.7, 265.0);
        let light = Theme::resolve(ThemeSpec { seed, appearance: Appearance::Light });
        assert!(!light.dark && light.surface.l >= color::LIGHT_BAND.0);
        let dark = Theme::resolve(ThemeSpec { seed: light.seed(), appearance: Appearance::Dark });
        assert!(dark.dark && (dark.surface.l - l).abs() < 1e-5);
        assert!(dark.sunken.l < dark.surface.l - 0.015);
    }
}

#[test]
fn ink_is_solved_per_surface() {
    let theme = Theme::resolve(ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark });
    let on_surface = theme.ink(Ink::Primary, theme.surface.l).color;
    let on_accent = theme.ink(Ink::Primary, theme.accent.l).color;
    // Light ink on the dark surface, dark ink on the bright accent.
    assert!(on_surface.l > 0.8);
    assert!(on_accent.l < 0.4);
    // Quiet ink is quieter than primary on the same surface, and still legible.
    let quiet = theme.ink(Ink::Quiet, theme.surface.l).color;
    assert!(quiet.l < on_surface.l);
    assert!(color::lc(quiet.l, theme.surface.l).abs() >= color::LC_TEXT - 0.5);
}

#[test]
fn hex_round_trips() {
    for hex in ["#132245", "#ffffff", "#000000", "#b48d8c", "#3b5289"] {
        let color = Oklch::from_hex(hex).unwrap();
        assert_eq!(color.to_hex(), hex);
    }
    assert!(Oklch::from_hex("#12345").is_none());
    assert!(Oklch::from_hex("not a color").is_none());
}

#[test]
fn constrained_colors_are_always_in_gamut() {
    for hue in (0..360).step_by(3) {
        for l_step in 0..=40 {
            let l = l_step as f32 / 40.0;
            let color = color::constrain(l, 1.0, hue as f32);
            assert!(color::in_gamut(color.l, color.c, color.h_deg), "{color:?}");
        }
    }
}

#[test]
fn blends_stay_in_gamut_and_skip_grey_hues() {
    // Dark green to dark red crosses dark yellow, whose gamut dips below both.
    let green = color::constrain(0.3, 1.0, 145.0);
    let red = color::constrain(0.3, 1.0, 25.0);
    for step in 0..=20 {
        let mid = color::lerp(green, red, step as f32 / 20.0);
        assert!(color::in_gamut(mid.l, mid.c, mid.h_deg), "{mid:?}");
    }
    // A grey fading toward a color takes the color's hue the whole way.
    let grey = Oklch::grey(0.5);
    assert_eq!(color::lerp(grey, red, 0.5).h_deg, red.h_deg);
}

#[test]
fn harmony_snaps_arrangements_into_legal_intervals() {
    assert_eq!(color::snap_harmony_step(30.0), 30.0);
    assert_eq!(color::snap_harmony_step(10.0), 25.0);
    assert_eq!(color::snap_harmony_step(-100.0), -145.0);
    assert_eq!(color::snap_harmony_step(180.0), 170.0);

    let mut seeds = [Seed::new(0.3, 0.7, 200.0), Seed::new(0.9, 0.1, 290.0), Seed::new(0.5, 1.0, 10.0)];
    color::harmonize(&mut seeds, 1);
    let step = color::hue_delta(seeds[1].h_deg, seeds[0].h_deg);
    assert!((25.0..=45.0).contains(&step.abs()) || (145.0..=170.0).contains(&step.abs()));
    assert!((color::hue_delta(seeds[2].h_deg, seeds[1].h_deg) - step).abs() < 0.01);
    for seed in &seeds[1..] {
        assert!((seed.l - seeds[0].l).abs() <= color::HARMONY_L_BAND + 1e-6);
        assert!((seed.s - seeds[0].s).abs() <= color::HARMONY_S_BAND + 1e-6);
    }
    let next = color::next_harmonic(&seeds).unwrap();
    assert!((color::hue_delta(next.h_deg, seeds[2].h_deg) - step).abs() < 0.01);
}

/// Light colors go on past the budget and dark ones never do, and a color
/// reads back as what made it.
#[test]
fn only_light_colors_go_past_the_budget() {
    use secant::color::{LIGHT_FULL, c_max, constrain, dial, full};
    for h in (0..360).step_by(5).map(|h| h as f32) {
        for l in [0.1, 0.3, 0.5, 0.62] {
            assert_eq!(constrain(l, 9.0, h), constrain(l, 1.0, h));
        }
        for l in [0.72, 0.76, 0.80] {
            let strong = constrain(l, LIGHT_FULL, h);
            assert!((strong.c - LIGHT_FULL * c_max(l, h)).abs() < 1e-4, "L {l} hue {h}");
        }
        for l in [0.3, 0.72, 0.80] {
            for s in [0.0, 0.4, 1.0, full(l)] {
                let color = constrain(l, s, h);
                assert!((dial(l, color.c, h) - s).abs() < 1e-3, "L {l} s {s} hue {h}");
            }
        }
    }
}
