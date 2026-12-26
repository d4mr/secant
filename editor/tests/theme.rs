//! Syntax inks are legible on every theme: a sweep of the seed manifold
//! (lightness, saturation, hue, both appearances) on every surface an
//! editor sits on, and under the washes text can sit under.

#![allow(clippy::single_range_in_vec_init)]

use secant::color::{self, Seed};
use secant::theme::{Appearance, Theme, ThemeSpec};
use secant_editor::theme::{SyntaxInk, Wash, ink_on, washed_l};

fn themes() -> Vec<Theme> {
    let mut out = Vec::new();
    for appearance in [Appearance::Light, Appearance::Dark] {
        for li in 0..=8 {
            let l = color::SEED_L_MIN + (color::SEED_L_MAX - color::SEED_L_MIN) * li as f32 / 8.0;
            for s in [0.0, 0.4, 1.0] {
                for h in (0..360).step_by(30) {
                    out.push(Theme::resolve(ThemeSpec { seed: Seed::new(l, s, h as f32), appearance }));
                }
            }
        }
    }
    out
}

#[test]
fn every_role_reaches_its_contrast_on_every_surface() {
    let mut worst: Vec<(f32, String)> = Vec::new();
    for theme in themes() {
        for (name, bg) in [("surface", theme.surface), ("raised", theme.raised), ("sunken", theme.sunken)] {
            for ink in SyntaxInk::ALL {
                let c = ink_on(&theme, ink, bg.l);
                let lc = color::lc(c.l, bg.l).abs();
                if lc < ink.guaranteed_lc() {
                    worst.push((lc, format!("{ink:?} on {name} L={:.3} (seed {:?}): Lc {lc:.1} < {:.1}", bg.l, theme.seed(), ink.guaranteed_lc())));
                }
                assert!(c.c <= color::gamut_max_chroma(c.l, c.h_deg) + 1e-4, "{ink:?} is out of gamut on {name}");
            }
        }
    }
    worst.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(worst.is_empty(), "{} failures, worst:\n{}", worst.len(), worst.iter().take(10).map(|w| w.1.clone()).collect::<Vec<_>>().join("\n"));
}

#[test]
fn washes_keep_text_legible() {
    // Inks are solved against the surface; a wash moves the lightness under
    // them a little. Every role keeps its guarantee even so.
    for theme in themes() {
        for bg in [theme.surface, theme.raised, theme.sunken] {
            for wash in [Wash::Selection, Wash::CurrentLine, Wash::Match, Wash::CurrentMatch, Wash::Inserted, Wash::Deleted] {
                let under = washed_l(&theme, wash, bg.l);
                for ink in SyntaxInk::ALL {
                    let c = ink_on(&theme, ink, bg.l);
                    let lc = color::lc(c.l, under).abs();
                    let floor = ink.guaranteed_lc();
                    assert!(
                        lc >= floor,
                        "{ink:?} under {wash:?} on L={:.3} (seed {:?}): Lc {lc:.1} < {floor:.1}",
                        bg.l,
                        theme.seed()
                    );
                }
            }
        }
    }
}

#[test]
fn hued_roles_are_told_apart_by_color() {
    // Keywords, strings, numbers.. must differ from plain text by more than
    // lightness: each carries real chroma on every theme.
    let hued = [SyntaxInk::Keyword, SyntaxInk::Type, SyntaxInk::Function, SyntaxInk::String, SyntaxInk::Number, SyntaxInk::Constant];
    for theme in themes() {
        for ink in hued {
            let c = ink_on(&theme, ink, theme.surface.l);
            // On mid-lightness surfaces the ink sits near white or black,
            // where no color has much chroma: hold it to half of what the
            // gamut allows there.
            let floor = 0.03_f32.min(0.5 * color::gamut_max_chroma(c.l, c.h_deg));
            assert!(c.c >= floor, "{ink:?} is nearly grey (C {:.3} < {floor:.3}) on seed {:?}", c.c, theme.seed());
        }
    }
}

#[test]
fn markdown_inks_stay_legible_under_chips_selections_and_diff_washes() {
    use secant::theme::Ink;
    for theme in themes() {
        for bg in [theme.surface, theme.sunken] {
            // Inline code sits on a chip: the inactive-selection wash.
            let chip = washed_l(&theme, Wash::InactiveSelection, bg.l);
            let selection = washed_l(&theme, Wash::Selection, bg.l);
            for ink in [Ink::Primary, Ink::Quiet, Ink::Faint, Ink::Accent] {
                let l = theme.ink(ink, bg.l).color.l;
                // Inline code is always primary ink.
                let chips: &[(&str, f32)] = if ink == Ink::Primary { &[("code chip", chip)] } else { &[] };
                for &(what, under) in [("surface", bg.l), ("selection", selection)].iter().chain(chips) {
                    let lc = color::lc(l, under).abs();
                    // A selection is transient: it costs an ink at most a
                    // quarter of its guaranteed contrast. The chip costs none.
                    let floor = match what {
                        "selection" => 0.75 * ink.guaranteed_lc(),
                        _ => ink.guaranteed_lc(),
                    };
                    assert!(lc >= floor, "{ink:?} over {what} on L={:.3} (seed {:?}): Lc {lc:.1} < {floor:.1}", bg.l, theme.seed());
                }
            }
        }
        // Diff lines in a markdown code block: inserted/deleted ink over the
        // wash drawn at 60% on the sunken well.
        let bg = theme.sunken.l;
        for (ink, wash) in [(SyntaxInk::Inserted, Wash::Inserted), (SyntaxInk::Deleted, Wash::Deleted), (SyntaxInk::Plain, Wash::Inserted)] {
            let under = bg + (washed_l(&theme, wash, bg) - bg) * 0.6;
            let lc = color::lc(ink_on(&theme, ink, bg).l, under).abs();
            assert!(lc >= ink.guaranteed_lc(), "{ink:?} over {wash:?} (seed {:?}): Lc {lc:.1}", theme.seed());
        }
    }
}
