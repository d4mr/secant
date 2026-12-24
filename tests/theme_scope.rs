//! `.theme(&Theme)` on an element: its subtree paints in that theme, its
//! surfaces, accents and inks (solved against what they sit on), exactly as
//! a `Ui` of that theme paints it; a theme inside it rules its own subtree
//! in turn, and everything outside keeps the `Ui`'s. For a window frame
//! whose sidebar travels with a space switch's theme.

use secant::prelude::*;
use secant::scene::{Prim, Scene};
use secant::theme::Theme;

fn spec(h: f32, appearance: Appearance) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, h), appearance }
}

/// A panel with a card, an accent mark and two inks of text.
fn panel() -> El {
    column()
        .size(160.0, 120.0)
        .padding(8.0)
        .gap(4.0)
        .fill(Tok::Raised)
        .child(text("Title").ink(Ink::Primary))
        .child(el().size(40.0, 12.0).fill(Tok::Accent).radius(4.0))
        .child(column().fill(Tok::Sunken).padding(4.0).child(text("Muted").ink(Ink::Faint)))
}

fn scene(theme: ThemeSpec, root: impl Fn(&mut Cx) -> El + 'static) -> Scene {
    let mut ui = Ui::new(theme, root);
    ui.frame(400.0, 300.0, 0.0);
    ui.scene().clone()
}

/// The color of every quad and run of text, in paint order.
fn colors(scene: &Scene) -> Vec<[u32; 4]> {
    let bits = |c: [f32; 4]| c.map(f32::to_bits);
    scene
        .prims
        .iter()
        .filter_map(|p| match p {
            Prim::Quad(q) => Some(bits(q.color)),
            Prim::Text(t) => Some(bits(t.color)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_subtree_paints_in_its_own_theme_as_a_ui_of_that_theme_does() {
    let (light, dark) = (spec(265.0, Appearance::Light), spec(25.0, Appearance::Dark));
    let scoped = Theme::resolve(dark);
    let inside = scene(light, move |_| panel().theme(&scoped));
    let alone = scene(dark, |_| panel());
    assert_eq!(colors(&inside), colors(&alone));
    assert_ne!(colors(&inside), colors(&scene(light, |_| panel())), "not the Ui's theme");
}

#[test]
fn a_theme_rules_only_its_subtree_and_an_inner_one_rules_its_own() {
    let (light, dark) = (spec(265.0, Appearance::Light), spec(25.0, Appearance::Dark));
    let (l, d) = (Theme::resolve(light), Theme::resolve(dark));
    let mixed = scene(light, move |_| {
        row().child(panel()).child(panel().theme(&d).child(panel().theme(&l))).child(panel())
    });
    let plain = |theme| colors(&scene(theme, |_| panel()));
    let (lp, dp) = (plain(light), plain(dark));
    let all = colors(&mixed);
    let n = lp.len();
    assert_eq!(&all[..n], &lp[..], "before the scope: the Ui's theme");
    assert_eq!(&all[n..2 * n], &dp[..], "inside: its theme");
    assert_eq!(&all[2 * n..3 * n], &lp[..], "a theme inside it: that one");
    assert_eq!(&all[3 * n..], &lp[..], "after the scope: the Ui's again");
}

/// Views built inside `cx.themed(&theme, ..)` read that theme from
/// `cx.theme()` (a part that computes its colors from it gets the scoped
/// ones), and what they return paints in it. A memoized view inside builds
/// again when the scoped theme changes, and only then.
#[test]
fn views_built_in_a_scoped_theme_read_it_and_memos_follow_it() {
    #[derive(Clone, Default)]
    struct Hue(f32);
    #[derive(Clone, Default)]
    struct Runs(std::rc::Rc<std::cell::Cell<u32>>);
    let light = spec(265.0, Appearance::Light);
    let runs = Runs::default();
    let counted = runs.0.clone();
    let mut ui = Ui::new(light, move |cx| {
        let hue = cx.read::<Hue>().0;
        let scoped = Theme::resolve(spec(hue, Appearance::Dark));
        let counted = counted.clone();
        let outside = cx.theme().accent;
        column().child(el().size(10.0, 10.0).label("outside").fill(Paint::Raw(outside, 1.0))).child(cx.themed(&scoped, move |cx| {
            let accent = cx.theme().accent;
            cx.memo("inner", (), move |cx, _| {
                counted.set(counted.get() + 1);
                column()
                    .child(el().size(10.0, 10.0).label("read in a memo").fill(Paint::Raw(cx.theme().accent, 1.0)))
                    .child(el().size(10.0, 10.0).label("a role").fill(Tok::Accent))
            })
            .child(el().size(10.0, 10.0).label("read").fill(Paint::Raw(accent, 1.0)))
        }))
    });
    ui.provide(Hue(25.0));
    ui.frame(400.0, 300.0, 0.0);
    let fill = |ui: &Ui, label: &str| -> String {
        let tree = ui.tree_json();
        let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).cloned();
        node.and_then(|n| n.get("fill").map(|f| f.as_str().unwrap().to_string())).unwrap_or_else(|| panic!("no fill on {label}"))
    };
    let dark25 = Theme::resolve(spec(25.0, Appearance::Dark)).accent.to_hex();
    assert_eq!(fill(&ui, "outside"), Theme::resolve(light).accent.to_hex(), "outside: the Ui's theme");
    assert_eq!(fill(&ui, "read"), dark25, "inside, cx.theme() is the scoped theme");
    assert_eq!(fill(&ui, "read in a memo"), dark25, "in a memo inside too");
    assert_eq!(fill(&ui, "a role"), dark25, "a theme role paints in the scoped theme");
    assert_eq!(runs.0.get(), 1);
    ui.update::<Hue>(|_| {});
    ui.frame(400.0, 300.0, 0.0);
    assert_eq!(runs.0.get(), 1, "the same scoped theme: the memo is reused");
    ui.update::<Hue>(|h| h.0 = 140.0);
    ui.frame(400.0, 300.0, 0.0);
    assert_eq!(runs.0.get(), 2, "another scoped theme: the memo builds again");
    let dark140 = Theme::resolve(spec(140.0, Appearance::Dark)).accent.to_hex();
    assert_eq!(fill(&ui, "read in a memo"), dark140);
    assert_eq!(fill(&ui, "a role"), dark140);
}
