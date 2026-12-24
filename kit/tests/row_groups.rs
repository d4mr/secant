//! Layout continuity when a row list adopts the same keyed children.
use secant::prelude::*;
use secant_kit::chrome::spacing::{ROW_GAP, ROW_HEIGHT};
use secant_kit::chrome::{PALETTES, row_list, tab_row};

fn list() -> Ui {
    Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let grouped = *cx.read::<bool>();
        let mut list = row_list(cx, "Tabs").child(tab_row(cx, "Above").key("above"));
        let a = tab_row(cx, "A").key("a");
        let b = tab_row(cx, "B").key("b");
        if grouped {
            let pair = column()
                .key("pair")
                .fill_width()
                .gap(ROW_GAP)
                .child(tab_row(cx, "Pair").key("name"))
                .child(column().gap(ROW_GAP).child(a).child(b));
            list = list.child_sized(pair, 3.0 * ROW_HEIGHT + 2.0 * ROW_GAP);
        } else {
            list = list.child(a).child(b);
        }
        let list = list.child(tab_row(cx, "Below").key("below"));
        column().width(240.).child(list.motion(cx))
    })
}

fn at(ui: &mut Ui, grouped: bool, t: f64) -> f32 {
    ui.provide(grouped);
    ui.frame_at(240., 480., t);
    assert!(ui.rect_of_key("leaving-0").is_none());
    ui.rect_of_key("holding-below").unwrap()[1]
}

#[test]
fn anchor_the_header_and_only_open_the_extra_row() {
    let mut ui = list();
    let start = at(&mut ui, false, 0.);
    let anchor = ui.rect_of_key("holding-a").unwrap()[1];
    let mut prev = start;
    for i in 0..=40 {
        let y = at(&mut ui, true, 1. + i as f64 / 120.);
        assert!((ui.rect_of_key("name").unwrap()[1] - anchor).abs() < 0.1);
        assert!((prev - 0.01..prev + 2.1).contains(&y), "frame {i}: {prev} -> {y}");
        if i == 0 {
            assert!((y - start).abs() < 0.1);
        }
        prev = y;
    }
    assert!((prev - start - ROW_HEIGHT - ROW_GAP).abs() < 0.1);
}

#[test]
fn reversing_or_reducing_motion_clears_the_transition() {
    let mut ui = list();
    let start = at(&mut ui, false, 0.);
    at(&mut ui, true, 1.);
    let mid = at(&mut ui, true, 1.12);
    assert!(mid > start && mid < start + ROW_HEIGHT + ROW_GAP);
    assert_eq!(at(&mut ui, false, 1.13), start);
    at(&mut ui, true, 2.);
    ui.set_reduced_motion(true);
    assert_eq!(at(&mut ui, true, 2.05), start + ROW_HEIGHT + ROW_GAP);
    assert_eq!(at(&mut ui, false, 2.06), start);
    assert_eq!(at(&mut ui, true, 2.07), start + ROW_HEIGHT + ROW_GAP);
}

#[test]
fn an_unrelated_replacement_still_uses_the_regular_arrival() {
    // One previously visible key inside a different folder is not a join.
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let replace = *cx.read::<bool>();
        let mut rows = row_list(cx, "Tabs");
        if replace {
            let folder = column()
                .key("other")
                .fill_width()
                .child(tab_row(cx, "Other").key("title"))
                .child(tab_row(cx, "One").key("one"))
                .child(tab_row(cx, "New").key("new"));
            rows = rows.child_sized(folder, 3. * ROW_HEIGHT);
        } else {
            rows = rows.child(tab_row(cx, "One").key("one")).child(tab_row(cx, "Two").key("two"));
        }
        column().width(240.).child(rows.motion(cx))
    });
    ui.provide(false);
    ui.frame_at(240., 480., 0.);
    ui.provide(true);
    ui.frame_at(240., 480., 1.);
    assert!(ui.rect_of_key("leaving-0").is_some());
    assert!(ui.rect_of_key("holding-other").is_none_or(|r| r[3] < 1.0));
    ui.frame_at(240., 480., 1.2);
    assert!(ui.rect_of_key("leaving-0").is_none());
    assert_eq!(ui.rect_of_key("holding-other").unwrap()[3], 3. * ROW_HEIGHT);
}
