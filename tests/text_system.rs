//! Text sizes by kind, and layout for languages read from right to left.

use secant::{Preferences, TextKind};
use secant::prelude::*;

fn ui(root: impl Fn(&mut Cx) -> El + 'static) -> Ui {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Light }, root);
    ui.frame(400.0, 800.0, 0.0);
    ui
}

#[test]
fn each_kind_of_text_has_its_own_size() {
    let mut ui = ui(|cx| {
        column()
            .child(el().size(cx.font_size(TextKind::LargeTitle), 1.0).key("title"))
            .child(el().size(cx.font_size(TextKind::Caption2), 1.0).key("caption"))
            .child(el().size(cx.scaled(TextKind::Caption2, 22.0), 1.0).key("own"))
    });
    let widths = |ui: &Ui| ["title", "caption", "own"].map(|key| ui.rect_of_key(key).unwrap()[2]);
    assert_eq!(widths(&ui), [34.0, 11.0, 22.0]);
    // One factor for all, from a host that knows no more.
    ui.set_text_scale(2.0);
    ui.frame(400.0, 800.0, 0.1);
    assert_eq!(widths(&ui), [68.0, 22.0, 44.0]);
    let mut sizes = TextKind::ALL.map(TextKind::size);
    (sizes[0], sizes[10]) = (44.0, 20.0);
    ui.set_text_sizes(sizes);
    ui.frame(400.0, 800.0, 0.2);
    assert_eq!(widths(&ui), [44.0, 20.0, 40.0]);
}

#[test]
fn an_app_read_from_the_right_starts_there() {
    let mut ui = ui(|cx| {
        column()
            .fill_width()
            .fill_height()
            .child(row().fill_width().gap(10.0).child(el().size(40.0, 20.0).key("first")).child(el().size(60.0, 20.0).key("second")))
            .child(el().size(50.0, 20.0).key("start"))
            .child(row().fill_width().mirrored(false).child(el().size(40.0, 20.0).key("play")))
            .child(row().width(200.0).height(20.0).scroll().key("strip").child(el().size(300.0, 20.0).key("wide")))
            .child(stack().size(400.0, 20.0).child(el().size(30.0, 20.0).key("badge")).child(el().size(30.0, 20.0).left(5.0).key("pinned")))
            .child(cx.memo("bar", (), |_, _| row().fill_width().child(el().size(70.0, 20.0).key("kept"))))
    });
    let left = |ui: &Ui, key: &str| ui.rect_of_key(key).unwrap()[0];
    for key in ["first", "start", "play", "badge", "kept"] {
        assert_eq!(left(&ui, key), 0.0, "{key}");
    }
    let mut preferences = Preferences::default();
    preferences.right_to_left = true;
    ui.set_preferences(preferences);
    ui.frame(400.0, 800.0, 0.1);
    ui.frame(400.0, 800.0, 5.0);
    let expected = [("first", 360.0), ("second", 290.0), ("start", 350.0), ("play", 0.0), ("strip", 200.0), ("wide", 200.0), ("badge", 370.0), ("pinned", 5.0), ("kept", 330.0)];
    for (key, x) in expected {
        assert_eq!(left(&ui, key), x, "{key}");
    }
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}
