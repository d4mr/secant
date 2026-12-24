//! Layout breadth: pinned edges, limits, margins, per-side padding, flex
//! weights, wrap, aspect ratio, percentages, z order and overflow.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn laid_out(view: impl Fn(&mut Cx) -> El + 'static, w: f32, h: f32) -> Ui {
    let mut ui = Ui::new(theme(), view);
    ui.frame(w, h, DT);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    ui
}

fn rect(ui: &Ui, path: &str) -> [f32; 4] {
    ui.rect_of(path).unwrap_or_else(|| panic!("no {path} in {}", ui.tree_json()))
}

#[test]
fn pinned_edges_take_a_box_out_of_the_flow_in_any_parent() {
    let ui = laid_out(
        |_| {
            column()
                .size(200.0, 100.0)
                .child(el().right(10.0).bottom(5.0).size(30.0, 20.0))
                .child(el().left(10.0).right(10.0).top(0.0).height(10.0))
                .child(el().size(40.0, 40.0))
                .child(el().inset(4.0))
        },
        200.0,
        100.0,
    );
    assert_eq!(rect(&ui, "root/#0"), [160.0, 75.0, 30.0, 20.0]);
    assert_eq!(rect(&ui, "root/#1"), [10.0, 0.0, 180.0, 10.0], "pinned opposite edges stretch");
    assert_eq!(rect(&ui, "root/#2"), [0.0, 0.0, 40.0, 40.0], "the flow ignores pinned siblings");
    assert_eq!(rect(&ui, "root/#3"), [4.0, 4.0, 192.0, 92.0]);
}

#[test]
fn min_and_max_sizes_bound_growing_filling_and_fixed_boxes() {
    let ui = laid_out(
        |_| {
            column()
                .size(300.0, 100.0)
                .child(row().fill_width().height(10.0).child(el().grow().max_width(50.0)).child(el().width(10.0).min_width(80.0)))
                .child(el().fill_width().max_width(120.0).height(10.0))
                .child(el().width(10.0).height(500.0).max_height(30.0))
                .child(el().width(10.0).min_height(15.0))
        },
        300.0,
        100.0,
    );
    assert_eq!(rect(&ui, "root/#0/#0")[2], 50.0);
    assert_eq!(rect(&ui, "root/#0/#1")[2], 80.0);
    assert_eq!(rect(&ui, "root/#1")[2], 120.0);
    assert_eq!(rect(&ui, "root/#2")[3], 30.0);
    assert_eq!(rect(&ui, "root/#3")[3], 15.0);
}

#[test]
fn margins_space_siblings_and_push_takes_the_free_space() {
    let ui = laid_out(
        |_| {
            column()
                .size(100.0, 100.0)
                .child(row().child(el().size(10.0, 10.0).margin_sides([5.0, 0.0, 7.0, 0.0])).child(el().size(10.0, 10.0)))
                .child(row().fill_width().child(el().size(10.0, 10.0)).child(el().size(10.0, 10.0).push_left()))
                .child(el().size(10.0, 10.0).margin_xy(3.0, 6.0))
                .child(el().size(10.0, 10.0).margin(2.0))
                .child(el().size(10.0, 10.0).margin_sides([0.0, -4.0, 0.0, 0.0]))
        },
        100.0,
        100.0,
    );
    assert_eq!(rect(&ui, "root/#0/#0")[0], 5.0);
    assert_eq!(rect(&ui, "root/#0/#1")[0], 22.0);
    assert_eq!(rect(&ui, "root/#1/#1")[0], 90.0, "an automatic margin pushes to the far edge");
    assert_eq!(&rect(&ui, "root/#2")[..2], &[3.0, 26.0]);
    assert_eq!(&rect(&ui, "root/#3")[..2], &[2.0, 44.0]);
    assert_eq!(rect(&ui, "root/#4")[1], 52.0, "a negative margin overlaps the box above");
}

#[test]
fn padding_per_side() {
    let ui = laid_out(|_| column().size(100.0, 50.0).padding_sides([1.0, 2.0, 3.0, 4.0]).child(el().grow()), 100.0, 50.0);
    assert_eq!(rect(&ui, "root/#0"), [1.0, 2.0, 96.0, 44.0]);
}

#[test]
fn flex_weights_bases_and_shrink() {
    let ui = laid_out(
        |_| {
            column()
                .size(300.0, 100.0)
                .child(row().fill_width().child(el().grow_by(1.0)).child(el().grow_by(2.0)))
                .child(
                    row()
                        .width(100.0)
                        .child(el().basis(80.0).shrink(1.0).height(5.0))
                        .child(el().basis(80.0).shrink(3.0).height(5.0)),
                )
                .child(row().width(100.0).child(el().basis(30.0).height(5.0)).child(el().grow().height(5.0)))
        },
        300.0,
        100.0,
    );
    assert_eq!(rect(&ui, "root/#0/#0")[2], 100.0);
    assert_eq!(rect(&ui, "root/#0/#1")[2], 200.0);
    assert_eq!(rect(&ui, "root/#1/#0")[2], 65.0, "60 too wide, shared 1:3");
    assert_eq!(rect(&ui, "root/#1/#1")[2], 35.0);
    assert_eq!(rect(&ui, "root/#2/#0")[2], 30.0);
    assert_eq!(rect(&ui, "root/#2/#1")[2], 70.0);
}

/// A growing box that may not shrink fills the leftover space, but its
/// content is its least size: in a scroll area it scrolls instead of
/// squeezing its children.
#[test]
fn a_growing_box_that_may_not_shrink_keeps_its_content() {
    let ui = laid_out(
        |_| {
            let items = || (0..5).map(|_| el().fill_width().height(30.0).clip());
            column()
                .size(100.0, 100.0)
                .scroll()
                .child(el().height(20.0))
                .child(column().fill_width().grow().children(items()))
                .child(column().fill_width().grow().shrink(0.0).children(items()))
        },
        100.0,
        100.0,
    );
    assert!(rect(&ui, "root/#1")[3] < 150.0, "a plain grower shrinks below its content");
    assert_eq!(rect(&ui, "root/#2")[3], 150.0, "one that may not shrink keeps it");
    let short = laid_out(|_| column().size(100.0, 100.0).child(column().fill_width().grow().shrink(0.0).child(el().height(10.0))), 100.0, 100.0);
    assert_eq!(rect(&short, "root/#0")[3], 100.0, "and still grows into the space left");
}

#[test]
fn rows_wrap_onto_new_lines() {
    let ui = laid_out(
        |_| {
            let mut r = row().width(100.0).wrap().gap(2.0);
            for _ in 0..5 {
                r = r.child(el().size(30.0, 10.0));
            }
            r
        },
        200.0,
        100.0,
    );
    assert_eq!(&rect(&ui, "root/#2")[..2], &[64.0, 0.0]);
    assert_eq!(&rect(&ui, "root/#3")[..2], &[0.0, 12.0], "the fourth starts a new line");
    assert_eq!(rect(&ui, "root")[3], 22.0, "two lines tall");
}

#[test]
fn aspect_ratio_and_percentages() {
    let ui = laid_out(
        |_| {
            column()
                .size(200.0, 100.0)
                .align(Align::Start)
                .child(el().width(80.0).aspect(2.0))
                .child(el().fill_width().aspect(4.0))
                .child(el().width_pct(25.0).height_pct(10.0))
                .child(el().width(10.0).aspect(f32::NAN))
        },
        200.0,
        100.0,
    );
    assert_eq!(rect(&ui, "root/#0")[2..], [80.0, 40.0]);
    assert_eq!(rect(&ui, "root/#1")[2..], [200.0, 50.0]);
    assert_eq!(rect(&ui, "root/#2")[2..], [50.0, 10.0]);
    assert_eq!(rect(&ui, "root/#3")[2..], [10.0, 0.0], "a bad ratio is ignored");
}

#[derive(Clone, Default)]
struct Hits(Vec<&'static str>);

fn press(ui: &mut Ui, x: f32, y: f32) {
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(200.0, 200.0, DT);
}

fn tap(name: &'static str) -> impl Fn(&mut Act) + 'static {
    move |act: &mut Act| act.update::<Hits>(|h| h.0.push(name))
}

#[test]
fn z_orders_paint_and_hits_without_moving_layout() {
    let mut ui = laid_out(
        |_| {
            stack()
                .size(100.0, 100.0)
                .child(el().z(2).label("top").fill(Tok::Raised).on_press(tap("top")))
                .child(el().label("under").fill(Tok::Sunken).on_press(tap("under")))
        },
        200.0,
        200.0,
    );
    press(&mut ui, 50.0, 50.0);
    assert_eq!(ui.read::<Hits>().0, vec!["top"], "the higher z is on top though written first");
    let ui = laid_out(|_| row().child(el().z(5).size(10.0, 10.0)).child(el().size(10.0, 10.0)), 100.0, 100.0);
    assert_eq!(rect(&ui, "root/#0")[0], 0.0, "z does not reorder the flow");
    assert_eq!(rect(&ui, "root/#1")[0], 10.0);
}

fn overflowing(clip: bool) -> El {
    let inner = el().size(100.0, 100.0).label("big").on_press(tap("big"));
    let outer = column().size(50.0, 50.0).child(inner);
    stack().child(if clip { outer.clip() } else { outer })
}

#[test]
fn overflow_is_visible_and_reachable_unless_clipped() {
    let mut ui = laid_out(|_| overflowing(false), 200.0, 200.0);
    press(&mut ui, 75.0, 75.0);
    assert_eq!(ui.read::<Hits>().0, vec!["big"], "overflow is visible by default");
    let mut ui = laid_out(|_| overflowing(true), 200.0, 200.0);
    press(&mut ui, 75.0, 75.0);
    assert!(ui.read::<Hits>().0.is_empty(), "clipped overflow cannot be reached");
    press(&mut ui, 25.0, 25.0);
    assert_eq!(ui.read::<Hits>().0, vec!["big"]);

    // A clipped box may shrink below its content; an unclipped one may not.
    let squeeze = |clip: bool| {
        move |_: &mut Cx| {
            let inner = el().shrink(1.0).child(el().size(200.0, 10.0));
            row().width(100.0).child(if clip { inner.clip() } else { inner })
        }
    };
    assert_eq!(rect(&laid_out(squeeze(true), 300.0, 100.0), "root/#0")[2], 100.0);
    assert_eq!(rect(&laid_out(squeeze(false), 300.0, 100.0), "root/#0")[2], 200.0);
}

#[test]
fn hostile_lengths_lay_out_as_nothing() {
    let ui = laid_out(
        |_| {
            column()
                .child(el().size(f32::NAN, f32::INFINITY))
                .child(el().size(-5.0, 10.0).margin(f32::NAN).padding(f32::NEG_INFINITY))
                .child(el().width_pct(f32::NAN).min_width(f32::NAN).max_height(-1.0).grow_by(f32::INFINITY))
                .child(el().left(f32::NAN).basis(f32::NAN).shrink(-2.0))
        },
        100.0,
        100.0,
    );
    assert_eq!(rect(&ui, "root/#0")[2..], [0.0, 0.0]);
    assert_eq!(rect(&ui, "root/#1")[2..], [0.0, 10.0]);
    for path in ["root/#2", "root/#3"] {
        assert!(rect(&ui, path).iter().all(|v| v.is_finite()), "{path}");
    }
}

/// The tree says which words are drawn past their box, over what is beside
/// them. Wrapped, cut and fading ones are not.
#[test]
fn the_tree_names_text_that_leaves_its_box() {
    let words = "Words that are wider than their room";
    let ui = laid_out(
        move |_| {
            column()
                .size(80.0, 200.0)
                .child(text(words).key("plain").width(80.0))
                .child(text(words).key("wrapped").width(80.0).wrap())
                .child(text(words).key("cut").width(80.0).truncate())
                .child(text("Short").key("short").width(80.0))
        },
        200.0,
        200.0,
    );
    let tree = ui.tree_json();
    let spilling: Vec<&str> =
        tree["nodes"].as_array().unwrap().iter().filter(|node| node["spills"] == true).map(|node| node["path"].as_str().unwrap()).collect();
    assert_eq!(spilling, ["root/plain"]);
}
