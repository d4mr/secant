//! Changed text is drawn again where its glyphs are, however it is aligned
//! in its box: otherwise the old words stay on screen.

use secant::damage::{Damage, damage};
use secant::prelude::*;
use secant::scene::Prim;

const DT: f32 = 1.0 / 120.0;

/// Every glyph of the scene's texts, on the target.
fn glyphs(scene: &secant::scene::Scene) -> Vec<[f32; 2]> {
    scene
        .prims
        .iter()
        .filter_map(|p| if let Prim::Text(t) = p { Some(t) } else { None })
        .flat_map(|t| t.shaped.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| [t.origin[0] + g.1, t.origin[1] + g.2]).collect::<Vec<_>>())
        .collect()
}

fn check(name: &str, from: &'static str, to: &'static str, style: impl Fn(El) -> El + 'static) {
    let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, move |cx| {
        let words = if *cx.read::<bool>() { to } else { from };
        stack().size(300.0, 120.0).child(style(text(words).font_size(14.0)))
    });
    ui.frame(300.0, 120.0, DT);
    let before = ui.scene().clone();
    ui.provide(true);
    ui.frame(300.0, 120.0, DT);
    let after = ui.scene().clone();
    let rects = match damage(&before, &after) {
        Damage::Rects(rects) => rects,
        Damage::All => return,
        Damage::None => panic!("{name}: the words changed"),
    };
    for (when, scene) in [("old", &before), ("new", &after)] {
        let all = glyphs(scene);
        assert!(!all.is_empty(), "{name}: {when} words are drawn");
        for [x, y] in all {
            assert!(
                rects.iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]),
                "{name}: the {when} glyph at {x}, {y} is outside what is drawn again: {rects:?}"
            );
        }
    }
}

#[test]
fn changed_text_is_drawn_again_where_it_was_and_where_it_is() {
    check("start", "0", "1", |t| t.width(240.0));
    check("centered", "0", "1", |t| t.width(240.0).text_align(TextAlign::Center));
    check("end", "0", "1", |t| t.width(240.0).text_align(TextAlign::End));
    check("wrapped and centered", "One line and then another one that is short", "A line and then another one that is long", |t| {
        t.width(160.0).wrap().text_align(TextAlign::Center)
    });
    check("right to left", "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}", "\u{5e2}\u{5d5}\u{5dc}\u{5dd}", |t| t.width(240.0).wrap());
}

/// A group fades as one layer, whose bounds are its contents': centered
/// words in it are not cut off.
#[test]
fn a_group_holds_the_whole_of_its_centered_text() {
    let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, |_| {
        stack().size(300.0, 120.0).child(
            column().size(240.0, 60.0).opacity(0.5)
                .child(text("0").width(240.0).text_align(TextAlign::Center))
                .child(text("1").width(240.0).text_align(TextAlign::End)),
        )
    });
    ui.frame(300.0, 120.0, DT);
    let scene = ui.scene();
    let layer = scene.prims.iter().find_map(|p| if let Prim::Layer(l) = p { Some(l.bounds) } else { None }).expect("a faded group is a layer");
    for [x, _] in glyphs(scene) {
        assert!(x >= layer[0] && x < layer[0] + layer[2], "a glyph at {x} is outside its group: {layer:?}");
    }
}
