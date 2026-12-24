//! Private-use glyphs resolve through the symbol fallback wherever text is
//! drawn. Its own test binary: the fallback is global.

use secant::prelude::*;
use secant::text::{Font, families, set_symbol_fallback, shape_line_in, symbol_fallback_families};

/// A Nerd Font icon (nf-oct-git_branch's neighbour, U+F43A).
const ICON: &str = "\u{F43A}";

fn glyphs(font: Font) -> Vec<u32> {
    shape_line_in(ICON, font, 13.0, 400.0).runs.iter().flat_map(|r| r.glyphs.iter().map(|g| g.0)).collect()
}

#[test]
fn private_use_icons_come_from_the_symbol_fallback() {
    let nerd = families().into_iter().find(|n| n.contains("Nerd Font"));
    let Some(nerd) = nerd else {
        // Nothing to fall back to: the default is empty.
        assert!(symbol_fallback_families().is_empty());
        eprintln!("no Nerd Font installed; only the empty default is checked");
        return;
    };
    let default = symbol_fallback_families();
    assert_eq!(default.len(), 1, "an installed Nerd Font is the default: {default:?}");
    assert!(default[0].contains("Nerd Font"));
    for font in [Font::System, Font::Mono, Font::Family("Georgia")] {
        assert!(glyphs(font).iter().all(|&g| g != 0) && !glyphs(font).is_empty(), "{font:?} draws the icon: {:?}", glyphs(font));
    }
    // A Ui shapes it the same, and shapes it again when the fallback
    // changes (its cache does not keep the old fonts).
    #[derive(Clone, Default)]
    struct Builds(u32);
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }, |cx| {
        let _ = cx.read::<Builds>();
        column().child(text(ICON))
    });
    ui.frame(100.0, 40.0, 0.0);
    let drawn = |ui: &Ui| -> Vec<u32> { ui.scene().texts().flat_map(|t| t.shaped.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| g.0))).collect() };
    assert!(!drawn(&ui).contains(&0), "{:?}", drawn(&ui));

    // Off: the icon is the missing glyph again.
    set_symbol_fallback(&[]);
    assert!(glyphs(Font::System).contains(&0), "without a fallback nothing has it");
    ui.update::<Builds>(|b| b.0 += 1);
    ui.frame(100.0, 40.0, 0.0);
    assert!(drawn(&ui).contains(&0), "the Ui shaped it again: {:?}", drawn(&ui));
    // Named explicitly.
    set_symbol_fallback(&[nerd.as_str()]);
    assert!(glyphs(Font::Mono).iter().all(|&g| g != 0));
    assert_eq!(symbol_fallback_families(), [nerd.as_str()]);
}
