//! Mono text stays upright at every weight: macOS's italic
//! SF Mono file lacks the italic bit, so a weight above 500 in `Font::Mono`
//! matched SF Mono Italic.
#![cfg(target_os = "macos")]

use secant::prelude::*;
use secant::text::{Font, Span};

const DT: f32 = 1.0 / 60.0;
const ITALIC: &str = "/System/Library/Fonts/SFNSMonoItalic.ttf";

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Light }
}

/// The italic face file, by size: the upright and italic SF Mono are
/// separate files on macOS.
fn italic_len() -> Option<usize> {
    std::fs::metadata(ITALIC).ok().map(|m| m.len() as usize)
}

#[test]
fn bold_mono_is_shaped_in_the_upright_face() {
    let Some(italic) = italic_len() else { return };
    for weight in [600.0, 700.0] {
        let mut ui = Ui::new(theme(), move |_| {
            column()
                .child(rich_text("bold first", vec![Span::new(0..4).weight(weight)]).font(Font::Mono))
                .child(text("weight").font(Font::Mono).weight(weight))
                .child(text("test plain mono text").font(Font::Mono))
        });
        ui.frame(300.0, 80.0, DT);
        for t in ui.scene().texts() {
            for run in &t.shaped.runs {
                assert_ne!(run.font.data.data().len(), italic, "weight {weight}: `{}` was shaped in SF Mono Italic", t.shaped.shown);
            }
        }
    }
}

#[test]
fn italic_mono_is_shaped_in_the_italic_face() {
    let Some(italic) = italic_len() else { return };
    for weight in [400.0, 700.0] {
        let mut ui = Ui::new(theme(), move |_| text("slanted").font(Font::Mono).weight(weight).italic());
        ui.frame(300.0, 80.0, DT);
        let runs: Vec<_> = ui.scene().texts().flat_map(|t| t.shaped.runs.iter()).collect();
        assert!(!runs.is_empty());
        for run in runs {
            assert_eq!(run.font.data.data().len(), italic, "weight {weight}: italic mono drew another face");
        }
    }
}
