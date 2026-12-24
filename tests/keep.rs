//! Kept nodes: a memoized view that is reused keeps the nodes below its
//! root from the build before, with their layout and shaped text, instead
//! of having them made again from a copy of its elements.
//!
//! Keeping must not be seen. Every test here runs one view in two `Ui`s,
//! one that keeps and one told not to (`keep_memo_nodes(false)`), through
//! the same steps, and after each frame the two must show the same tree,
//! the same scene and the same diagnostics.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;
use secant::{Rounding, reorder};

const DT: f32 = 1.0 / 60.0;
const W: f32 = 320.0;
const H: f32 = 320.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

/// Read by the root view only: a change builds the root again and leaves
/// every memo as it was.
#[derive(Clone, Default, PartialEq)]
struct Knob(u32);

/// Read inside memos: a change runs them again.
#[derive(Clone, Default, PartialEq)]
struct Inner(u32);

#[derive(Clone, Default)]
struct Items(Vec<String>);

/// What a `Ui` drew, comparable between two of them: each has its own
/// copy of the fonts, so the fonts' identities are left out.
fn drawn(ui: &Ui) -> String {
    let scene = format!("{:?}", ui.scene());
    let mut out = String::with_capacity(scene.len());
    let mut rest = scene.as_str();
    while let Some(at) = rest.find("Blob { id: ") {
        let after = at + "Blob { id: ".len();
        out.push_str(&rest[..after]);
        rest = rest[after..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out.push_str(rest);
    out
}

/// The tree without its counters: those are what keeping changes.
fn seen(ui: &Ui) -> String {
    let mut tree = ui.tree_json();
    tree.as_object_mut().unwrap().remove("stats");
    secant::serde_json::to_string_pretty(&tree).unwrap()
}

/// Fail with the first place two long texts differ, not both in full.
fn assert_same(kept: &str, plain: &str, what: &str, of: &str) {
    if kept == plain {
        return;
    }
    let at = kept.bytes().zip(plain.bytes()).position(|(a, b)| a != b).unwrap_or(kept.len().min(plain.len()));
    let cut = |s: &str| {
        let from = (0..=at.saturating_sub(400)).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
        let to = (at + 400).min(s.len());
        let to = (to..=s.len()).find(|&i| s.is_char_boundary(i)).unwrap_or(s.len());
        s[from..to].to_string()
    };
    panic!("after `{what}` the {of} differs at byte {at}.\n--- kept ---\n{}\n--- rebuilt ---\n{}", cut(kept), cut(plain));
}

/// One view in two `Ui`s: `kept` keeps nodes, `plain` makes them again.
struct Pair {
    kept: Ui,
    plain: Ui,
    size: (f32, f32),
}

impl Pair {
    fn new<V: Fn(&mut Cx) -> El + 'static>(view: impl Fn() -> V) -> Self {
        Self::with(view, |_| {})
    }

    /// `setup` runs on each before its first frame.
    fn with<V: Fn(&mut Cx) -> El + 'static>(view: impl Fn() -> V, setup: impl Fn(&mut Ui)) -> Self {
        let mut kept = Ui::new(theme(), view());
        let mut plain = Ui::new(theme(), view());
        plain.keep_memo_nodes(false);
        setup(&mut kept);
        setup(&mut plain);
        let mut pair = Pair { kept, plain, size: (W, H) };
        pair.frames("first frame", 1, DT);
        pair
    }

    /// Do `step` to both, then a frame of each, and compare.
    fn go(&mut self, what: &str, step: impl Fn(&mut Ui)) {
        step(&mut self.kept);
        step(&mut self.plain);
        self.frames(what, 1, DT);
    }

    fn frames(&mut self, what: &str, count: usize, dt: f32) {
        for n in 0..count {
            self.kept.frame(self.size.0, self.size.1, dt);
            self.plain.frame(self.size.0, self.size.1, dt);
            self.same(&format!("{what} (frame {n})"));
        }
    }

    fn same(&self, what: &str) {
        assert_same(&seen(&self.kept), &seen(&self.plain), what, "tree");
        assert_same(&drawn(&self.kept), &drawn(&self.plain), what, "scene");
        assert_eq!(self.kept.diagnostics(), self.plain.diagnostics(), "after `{what}`");
        assert_eq!(self.kept.animating(), self.plain.animating(), "after `{what}`");
        assert_eq!(self.plain.stats().nodes_kept, 0, "the other one keeps nothing");
    }

    fn knob(&mut self, what: &str) {
        self.go(what, |ui| ui.update::<Knob>(|k| k.0 += 1));
    }

    fn inner(&mut self, what: &str) {
        self.go(what, |ui| ui.update::<Inner>(|k| k.0 += 1));
    }

    fn press(&mut self, label: &str) {
        self.go(&format!("press {label}"), |ui| {
            let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("no `{label}` in {}", ui.tree_json()));
            ui.input(Input::PointerDown { x, y });
            ui.input(Input::PointerUp { x, y });
        });
    }

    /// Nodes the keeping one kept in `step`.
    fn kept_in(&mut self, step: impl FnOnce(&mut Self)) -> u64 {
        let before = self.kept.stats().nodes_kept;
        step(self);
        self.kept.stats().nodes_kept - before
    }
}

fn card(n: u32, note: &str) -> El {
    row()
        .key(format!("card {n}"))
        .gap(6.0)
        .padding(4.0)
        .fill(Tok::Raised)
        .radius(6.0)
        .child(el().key("dot").size(8.0, 8.0).fill(Tok::Accent).radius(4.0))
        .child(text(format!("card {n} {note}")).key("title"))
}

/// A memoized panel of five cards, under a line the root writes.
fn panel_view(cx: &mut Cx) -> El {
    let knob = cx.read::<Knob>().0;
    let panel = cx.memo("panel", (), |cx, _| {
        let inner = cx.read::<Inner>().0;
        column().key("panel").gap(4.0).children((0..5).map(|n| card(n, &format!("v{inner}"))))
    });
    column().padding(8.0).gap(8.0).child(text(format!("knob {knob}")).label(format!("knob {knob}"))).child(panel)
}

#[test]
fn a_reused_memos_nodes_are_kept() {
    let mut pair = Pair::new(|| panel_view);
    let first = pair.kept.stats();
    assert_eq!(first.nodes_kept, 0, "nothing to keep in a first build");
    assert_eq!(first.nodes_built, 18, "root, line, panel, five cards of three");

    pair.knob("knob");
    let second = pair.kept.stats();
    assert_eq!(second.memo_reuses - first.memo_reuses, 1);
    assert_eq!(second.nodes_kept - first.nodes_kept, 15, "the five cards");
    assert_eq!(second.nodes_built - first.nodes_built, 3, "the root, its line and the panel's root");
    assert_eq!(second.shapes - first.shapes, 1, "only the line that changed is shaped");
    assert_eq!(second.layout_nodes, first.layout_nodes);

    // Kept again from nodes that were themselves kept.
    assert_eq!(pair.kept_in(|pair| pair.knob("knob again")), 15);
    // The view runs: nothing of it is kept.
    assert_eq!(pair.kept_in(|pair| pair.inner("inner")), 0);
    assert_eq!(pair.kept_in(|pair| pair.knob("knob after inner")), 15);
    // The other one made all of it each time.
    assert!(pair.plain.stats().nodes_built > pair.kept.stats().nodes_built + 40);
}

#[test]
fn a_frame_that_builds_nothing_keeps_nothing() {
    let mut pair = Pair::new(|| panel_view);
    let before = pair.kept.stats();
    pair.frames("idle", 3, DT);
    let after = pair.kept.stats();
    assert_eq!((after.builds, after.nodes_kept, after.nodes_built), (before.builds, before.nodes_kept, before.nodes_built));
}

/// An outer memo with two inner ones, each with its own count.
fn nested_view(cx: &mut Cx) -> El {
    let knob = cx.read::<Knob>().0;
    let outer = cx.memo("outer", (), |cx, _| {
        let counter = |cx: &mut Cx, name: &'static str| {
            cx.memo(name, (), move |cx, _| {
                let count = cx.state("count", || 0u32);
                let n = count.get(cx);
                column()
                    .key(name)
                    .child(text(format!("{name} {n}")))
                    .child(text(format!("bump {name}")).label(format!("bump {name}")).on_press(move |act| count.update(act, |c| *c += 1)))
                    .child(row().children((0..3).map(|i| el().key(format!("pip {i}")).size(6.0, 6.0).fill(Tok::Accent))))
            })
        };
        let (a, b) = (counter(cx, "a"), counter(cx, "b"));
        row().key("outer").gap(10.0).child(a).child(text("between")).child(b)
    });
    let mut root = column().gap(4.0);
    // A line above the memos comes and goes: where they are in the list
    // of nodes moves while they are kept.
    if knob % 3 == 1 {
        root = root.child(text("above").key("above"));
    }
    root.child(outer).child(text(format!("knob {knob}")))
}

#[test]
fn memos_inside_memos_are_kept_where_they_are_reused() {
    let mut pair = Pair::new(|| nested_view);
    // `a` runs, and so does `outer` around it; `b` is reused inside it.
    assert_eq!(pair.kept_in(|pair| pair.press("bump a")), 6, "b's six nodes below its root");
    // The whole of `outer` is reused: everything below its root is kept,
    // the inner memos' roots too.
    assert_eq!(pair.kept_in(|pair| pair.knob("knob 1, a line above")), 15);
    // After moving with their memo, the inner ones are still found.
    assert_eq!(pair.kept_in(|pair| pair.press("bump b")), 6, "a's six");
    assert_eq!(pair.kept_in(|pair| pair.knob("knob 2, the line gone")), 15);
    assert_eq!(pair.kept_in(|pair| pair.press("bump a")), 6);
    pair.press("bump b");
    pair.knob("knob 3");
    pair.knob("knob 4, the line back");
    pair.press("bump a");
    assert!(pair.kept.diagnostics().is_empty(), "{:?}", pair.kept.diagnostics());
}

/// A memo that is another memo's whole output.
#[test]
fn a_memo_returned_as_a_memos_root_is_kept() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let outer = cx.memo("outer", (), |cx, _| {
                // Read out here, so `outer` runs when it changes.
                let inner = cx.read::<Inner>().0;
                cx.memo("leaf", (), move |cx, _| {
                    let on = cx.state("on", || false);
                    let label = if on.get(cx) { "leaf on" } else { "leaf off" };
                    column()
                        .key("leaf")
                        .child(text(label).label(label).on_press(move |act| on.update(act, |on| *on = !*on)))
                        .child(text("second"))
                })
                .opacity(if inner % 2 == 0 { 1.0 } else { 0.5 })
            });
            column().child(text(format!("knob {knob}"))).child(outer)
        }
    });
    assert_eq!(pair.kept_in(|pair| pair.knob("knob")), 2);
    // `outer` runs and restyles the root `leaf` gave it; `leaf` is reused.
    assert_eq!(pair.kept_in(|pair| pair.inner("inner")), 2);
    pair.press("leaf off");
    pair.knob("knob");
    pair.inner("inner");
    pair.press("leaf on");
    pair.knob("knob");
}

/// What the caller does to a reused memo's root: restyle it, key it
/// anew, put it somewhere else, give it another child.
#[test]
fn a_caller_may_change_a_reused_memos_root() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let panel = cx.memo("panel", (), |_, _| {
                column().gap(2.0).child(text("first").key("first")).child(row().key("pair").child(text("left")).child(text("right")))
            });
            let line = text(format!("knob {knob}"));
            match knob {
                // Restyled: the nodes below are the same.
                1 => column().child(line).child(panel.fill(Tok::Raised).padding(6.0)),
                // A new key: every path below is another.
                2 => column().child(line).child(panel.key("renamed")),
                // Under another parent.
                3 => column().child(line).child(row().key("holder").child(panel)),
                // In a row now: the root lays its children out another way.
                4 => row().child(line).child(panel),
                // One more child than the view gave it.
                5 => column().child(line).child(panel.child(text("extra").key("extra"))),
                6 => column().child(line).child(panel.child(text("extra").key("extra"))),
                // Gone, and back.
                7 => column().child(line),
                // The root lets the pointer through, and so does all below.
                9 => column().child(line).child(panel.pass_through()),
                // Spaced another way.
                11 => column().child(line).child(panel.gap(12.0)),
                _ => column().child(line).child(panel),
            }
        }
    });
    let kept: Vec<u64> = (1..=13).map(|n| pair.kept_in(|pair| pair.knob(&format!("knob {n}")))).collect();
    // Kept whenever the nodes below are what they were made as: the same
    // place under the same kind of root, with nothing added. (8 comes
    // after the memo was gone, 10 after the pointer went through it.)
    assert_eq!(kept, [4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 4], "{kept:?}");
}

#[test]
fn caller_children_leave_a_memo_on_both_fresh_and_reused_roots() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let n = cx.read::<Knob>().0;
            let panel = cx.memo("panel", (), |_, _| column().child(text("base")));
            if n == 0 || n == 2 { panel.child(text("extra").label("extra")) } else { panel }
        }
    });
    pair.knob("remove from fresh root");
    pair.knob("extend reused root");
    pair.knob("remove from reused root");
    assert_eq!(pair.kept_in(|pair| pair.knob("reuse again")), 1);
}

#[test]
fn a_wrapper_keeps_its_own_additions_to_an_inner_memo() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            cx.read::<Knob>();
            cx.memo("outer", (), |cx, _| {
                cx.memo("inner", (), |_, _| column().child(text("base"))).child(text("extra").label("extra"))
            })
        }
    });
    pair.knob("reuse wrapper");
    assert!(pair.kept.find_label("extra").is_some());
}

/// The same memo's output placed twice, under two parents.
#[test]
fn a_memo_placed_twice_is_made_for_each_place() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let badge = cx.memo("badge", (), |_, _| row().key("badge").child(text("badge")).child(el().size(4.0, 4.0).fill(Tok::Accent)));
            column()
                .child(text(format!("knob {knob}")))
                .child(row().key("left").child(badge.clone()))
                .child(row().key("right").child(badge))
        }
    });
    pair.knob("knob 1");
    pair.knob("knob 2");
    pair.knob("knob 3");
    assert!(pair.kept.diagnostics().is_empty(), "{:?}", pair.kept.diagnostics());
}

/// A field in a memo changes size as it is typed in, with no view run.
#[test]
fn a_kept_field_is_measured_by_what_it_holds() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let form = cx.memo("form", (), |cx, _| {
                let note = cx.state("note", String::new);
                column()
                    .key("form")
                    .gap(4.0)
                    .child(field(note).key("note").label("note").placeholder("note").multiline().width(90.0))
                    .child(text("after").key("after"))
                    .child(row().key("notes").child(text("one")).child(text("two")))
            });
            column().child(text(format!("knob {knob}"))).child(form)
        }
    });
    pair.press("note");
    pair.go("type", |ui| {
        ui.input(Input::Commit { text: "one line".into() });
    });
    let after = |ui: &Ui| ui.rect_of_key("after").unwrap()[1];
    let typed = after(&pair.kept);
    // The root builds with the field's text as it is now.
    assert_eq!(pair.kept_in(|pair| pair.knob("knob with text")), 5);
    assert_eq!(after(&pair.kept), typed);
    pair.go("type more", |ui| {
        ui.input(Input::Commit { text: " and then enough more of it to fill three or four lines".into() });
    });
    pair.knob("knob with more");
    let grown = after(&pair.kept);
    assert!(grown > typed + 20.0, "the field grew and pushed what follows it: {typed} then {grown}");
    assert_eq!(pair.kept_in(|pair| pair.knob("knob with more, again")), 5);
    pair.go("delete", |ui| {
        for _ in 0..50 {
            ui.input(Input::KeyDown { key: Key::Backspace, modifiers: Modifiers::default(), repeat: false });
        }
    });
    pair.knob("knob with less");
    assert!(after(&pair.kept) < grown);
}

/// A tooltip showing inside a memo is a layer made with its nodes.
#[test]
fn a_tooltip_inside_a_kept_memo_shows_and_hides() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let bar = cx.memo("bar", (), |_, _| {
                row()
                    .key("bar")
                    .gap(4.0)
                    .child(el().key("a").size(40.0, 40.0).fill(Tok::Raised).label("a").tooltip(|| text("tip a")))
                    .child(el().key("b").size(40.0, 40.0).fill(Tok::Raised).label("b").tooltip(|| text("tip b")))
                    .child(text("plain"))
            });
            column().child(bar).child(text(format!("knob {knob}")))
        }
    });
    let shows = |ui: &Ui, tip: &str| ui.tree_json()["nodes"].as_array().unwrap().iter().any(|n| n["text"] == tip);
    assert_eq!(pair.kept_in(|pair| pair.knob("before any tooltip")), 3);
    pair.go("hover a", |ui| {
        ui.input(Input::PointerMove { x: 20.0, y: 20.0 });
    });
    pair.frames("waiting on a", 6, 0.05);
    pair.knob("while waiting");
    pair.frames("waiting on a", 8, 0.05);
    assert!(shows(&pair.kept, "tip a"));
    // The root builds while the tooltip shows, and once more after.
    pair.knob("with the tooltip up");
    pair.knob("with the tooltip up, again");
    assert!(shows(&pair.kept, "tip a"));
    pair.go("hover b", |ui| {
        ui.input(Input::PointerMove { x: 64.0, y: 20.0 });
    });
    pair.frames("on b", 3, 0.05);
    pair.knob("with b's tooltip up");
    assert!(shows(&pair.kept, "tip b"));
    pair.go("leave", |ui| {
        ui.input(Input::PointerMove { x: 200.0, y: 200.0 });
    });
    pair.knob("the tooltip gone");
    pair.frames("after", 4, 0.05);
    assert!(!shows(&pair.kept, "tip b"));
    assert_eq!(pair.kept_in(|pair| pair.knob("long after")), 3);
}

/// A layer inside a memo is flattened apart from the nodes around it.
#[test]
fn a_layer_inside_a_reused_memo_is_as_it_was() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let menu = cx.memo("menu", (), |cx, _| {
                let open = cx.state("open", || false);
                let is_open = open.get(cx);
                let mut button = row()
                    .key("button")
                    .padding(4.0)
                    .fill(Tok::Raised)
                    .label("menu")
                    .on_press(move |act| open.update(act, |open| *open = !*open))
                    .child(text("menu"));
                if is_open {
                    button = button.child(
                        column()
                            .key("items")
                            .layer(Place::MENU)
                            .padding(4.0)
                            .fill(Tok::Raised)
                            .child(text("one").label("one"))
                            .child(text("two").label("two")),
                    );
                }
                row().key("menu").child(button).child(text("beside"))
            });
            column().child(text(format!("knob {knob}"))).child(menu).child(text("below"))
        }
    });
    assert_eq!(pair.kept_in(|pair| pair.knob("closed")), 3);
    pair.press("menu");
    assert!(pair.kept.find_label("one").is_some());
    // Open: the layer's nodes are not one run with the rest.
    assert_eq!(pair.kept_in(|pair| pair.knob("open")), 0);
    pair.knob("open, again");
    assert!(pair.kept.find_label("two").is_some());
    pair.press("menu");
    pair.knob("closed again");
    assert_eq!(pair.kept_in(|pair| pair.knob("closed, kept")), 3);
}

/// A scroll area inside a memo keeps its place while its nodes are kept.
#[test]
fn a_kept_scroll_area_scrolls() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let list = cx.memo("list", (), |_, _| {
                column().key("frame").padding(2.0).child(
                    column()
                        .key("list")
                        .size(120.0, 100.0)
                        .scroll()
                        .children((0..30).map(|n| text(format!("row {n}")).key(format!("row {n}")).label(format!("row {n}")))),
                )
            });
            column().child(text(format!("knob {knob}"))).child(list)
        }
    });
    let scroll = |dy: f32| Input::Scroll { x: 60.0, y: 60.0, dx: 0.0, dy, precise: true, phase: ScrollPhase::Wheel };
    pair.knob("at the top");
    pair.go("scroll", |ui| {
        ui.input(scroll(-140.0));
    });
    pair.frames("scrolled", 2, DT);
    assert_eq!(pair.kept_in(|pair| pair.knob("scrolled")), 31);
    pair.go("scroll on", |ui| {
        ui.input(scroll(-90.0));
    });
    pair.knob("scrolled on");
    pair.go("scroll back", |ui| {
        ui.input(scroll(60.0));
    });
    pair.frames("settling", 20, DT);
    pair.knob("settled");
    assert!(pair.kept.find_label("row 0").is_none() && pair.kept.find_label("row 12").is_some(), "{}", pair.kept.tree_json());
}

/// A sortable list inside a memo: the dragged row is drawn above the rest
/// and the others spring out of its way.
#[test]
fn a_drag_inside_a_memo_is_as_it_was() {
    let mut pair = Pair::with(
        || {
            |cx: &mut Cx| {
                let knob = cx.read::<Knob>().0;
                let list = cx.memo("list", (), |cx, _| {
                    let items = cx.read::<Items>().0.clone();
                    let shown = reorder(&items, cx.sorting("items"));
                    let rows = each(cx, shown, |s| s.clone(), |_, s| {
                        el().height(20.0).fill_width().fill(Tok::Raised).label(s).animate(motion::SNAPPY).child(el().size(5.0, 5.0))
                    });
                    column().key("list").size(100.0, 120.0).sortable("items").children(rows).on_reorder(|act, from, to| {
                        act.update::<Items>(|i| {
                            let moved = i.0.remove(from);
                            i.0.insert(to, moved);
                        })
                    })
                });
                row().child(list).child(text(format!("knob {knob}")))
            }
        },
        |ui| ui.provide(Items((0..5).map(|i| format!("item {i}")).collect())),
    );
    assert_eq!(pair.kept_in(|pair| pair.knob("before")), 10);
    pair.go("down", |ui| {
        ui.input(Input::PointerDown { x: 50.0, y: 10.0 });
    });
    for (n, y) in [20.0, 40.0, 65.0, 65.0, 66.0].into_iter().enumerate() {
        pair.go(&format!("move {n}"), move |ui| {
            ui.input(Input::PointerMove { x: 50.0, y });
        });
        // The root builds in the middle of the drag.
        pair.knob(&format!("dragging {n}"));
    }
    pair.frames("dragging", 10, DT);
    pair.go("up", |ui| {
        ui.input(Input::PointerUp { x: 50.0, y: 66.0 });
    });
    pair.knob("dropped");
    pair.frames("springing home", 60, DT);
    pair.knob("home");
    assert_eq!(pair.kept.read::<Items>().0[..3], ["item 1", "item 2", "item 0"]);
    assert_eq!(pair.kept_in(|pair| pair.knob("after")), 10);
}

/// A new theme runs every memo; kept nodes are the old theme's no longer.
#[test]
fn a_new_theme_is_seen_in_what_was_kept() {
    let mut pair = Pair::new(|| panel_view);
    pair.knob("dark");
    let light = ThemeSpec { seed: Seed::new(0.9, 0.3, 80.0), appearance: Appearance::Light };
    assert_eq!(pair.kept_in(|pair| pair.go("light", |ui| ui.set_theme(light))), 0);
    assert_eq!(pair.kept_in(|pair| pair.knob("light, kept")), 15);
    pair.go("dark again", |ui| ui.set_theme(theme()));
    pair.knob("dark, kept");
}

/// A memo in a part of the tree with a theme of its own.
#[test]
fn a_kept_memo_under_its_own_theme() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let spec = ThemeSpec { seed: Seed::new(0.8, 0.4, (knob / 3) as f32 * 90.0), appearance: Appearance::Light };
            let theme = secant::theme::Theme::resolve(spec);
            let panel = cx.themed(&theme, |cx| {
                cx.memo("panel", (), |_, _| {
                    column().key("panel").fill(Tok::Surface).child(text("one").fill(Tok::Raised)).child(text("two").ink(Ink::Accent))
                })
            });
            column().child(text(format!("knob {knob}"))).child(panel)
        }
    });
    for n in 1..=7 {
        pair.knob(&format!("knob {n}"));
    }
    assert!(pair.kept.stats().nodes_kept > 0);
}

/// Elements that leave with an exit look, and elements with springs,
/// among kept nodes and around them.
#[test]
fn transitions_run_among_kept_nodes() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let panel = cx.memo("panel", (), |cx, _| {
                let inner = cx.read::<Inner>().0;
                let mut panel = column().key("panel").gap(2.0).child(text("always").key("always").animate(motion::SMOOTH));
                if inner % 2 == 0 {
                    panel = panel.child(
                        row().key("guest").enter(|el| el.opacity(0.0)).exit(|el| el.opacity(0.0)).child(text("guest")).child(el().size(6.0, 6.0)),
                    );
                }
                panel.child(el().key("moves").shared("hero").size(20.0, 20.0).fill(Tok::Accent)).child(text("last").key("last").animate(motion::SMOOTH))
            });
            let mut root = column().gap(4.0).child(text(format!("knob {knob}")));
            // A banner above the panel that leaves slowly: what is kept
            // below it moves, with springs of its own.
            if knob % 2 == 1 {
                root = root.child(el().key("banner").size(100.0, 30.0).fill(Tok::Raised).exit(|el| el.opacity(0.0).scale(0.9)));
            }
            root.child(panel)
        }
    });
    pair.knob("banner in");
    pair.frames("banner in", 5, DT);
    pair.knob("banner leaving");
    pair.frames("banner leaving", 5, DT);
    pair.inner("guest leaving, banner still leaving");
    pair.frames("both leaving", 4, DT);
    pair.knob("banner back while the guest leaves");
    pair.frames("guest leaving", 40, DT);
    pair.inner("guest entering");
    pair.frames("guest entering", 3, DT);
    pair.knob("kept while entering");
    pair.frames("entered", 40, DT);
    pair.knob("at rest");
    assert!(pair.kept.stats().nodes_kept > 0);
}

/// A shared element inside a kept memo hands its place to one outside.
#[test]
fn a_shared_element_leaves_a_memo_for_another_place() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let grid = cx.memo("grid", knob % 4 == 2, |_, away| {
                let mut grid = row().key("grid").gap(4.0).child(text("grid"));
                if !*away {
                    grid = grid.child(el().key("thumb").shared("photo").size(20.0, 20.0).fill(Tok::Accent));
                }
                grid.child(text("end"))
            });
            let mut root = column().gap(30.0).child(text(format!("knob {knob}"))).child(grid);
            if knob % 4 == 2 {
                root = root.child(el().key("full").shared("photo").size(120.0, 120.0).fill(Tok::Accent));
            }
            root
        }
    });
    for n in 1..=6 {
        pair.knob(&format!("knob {n}"));
        pair.frames(&format!("after knob {n}"), 6, DT);
    }
    pair.frames("rest", 60, DT);
}

/// A memo that flattening had something to say about says it again.
#[test]
fn a_kept_memo_reports_its_problems_again() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let list = cx.memo("list", (), |_, _| {
                // The scroll area is two levels down: its problem is
                // found while flattening what is kept.
                column().key("holder").child(column().key("wrap").child(column().key("list").scroll().child(text("row"))))
            });
            column().child(text(format!("knob {knob}"))).child(list)
        }
    });
    let said = pair.kept.diagnostics().to_vec();
    assert!(said.iter().any(|d| d.contains("no bounded height")), "{said:?}");
    assert!(pair.kept_in(|pair| pair.knob("knob")) > 0);
    assert_eq!(pair.kept.diagnostics(), said);
    pair.knob("knob again");
    assert_eq!(pair.kept.diagnostics(), said);
}

/// Truncated text in a kept memo is cut for the width it has now, and is
/// not shaped while that stays the same.
#[test]
fn kept_text_is_shaped_again_only_for_a_new_width() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let rows = cx.memo("rows", (), |cx, _| {
                // Read, and not shown: the view runs and builds the same.
                let _ = cx.read::<Inner>();
                column().key("rows").children((0..4).map(|n| {
                    row()
                        .key(format!("row {n}"))
                        .child(text(format!("row {n} with a title too long for the width it is given")).key("title").truncate().grow())
                        .child(text("fixed").key("fixed"))
                }))
            });
            let width = if knob < 3 { 200.0 } else { 140.0 };
            column().width(width).child(text(format!("knob {knob}"))).child(rows)
        }
    });
    let shapes = |pair: &Pair| (pair.kept.stats().shapes, pair.plain.stats().shapes);
    let before = shapes(&pair);
    pair.knob("knob 1");
    pair.knob("knob 2");
    assert_eq!(shapes(&pair).0 - before.0, 2, "only the line that changed, twice");
    // Narrower: the kept titles are cut again for the width they have.
    let before = shapes(&pair);
    assert_eq!(pair.kept_in(|pair| pair.knob("knob 3, narrower")), 12);
    let after = shapes(&pair);
    assert!(after.0 - before.0 <= after.1 - before.1, "no more than making them again: {before:?} {after:?}");
    let title = |ui: &Ui| {
        let tree = ui.tree_json();
        let node = tree["nodes"].as_array().unwrap().iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("row 0/title"))).unwrap();
        node["text"].as_str().unwrap().to_string()
    };
    assert!(title(&pair.kept).ends_with('…') && title(&pair.kept).len() < 30, "{}", title(&pair.kept));
    // Many builds later the kept texts are still held: nothing but the
    // root's line is shaped in any of them,
    let before = shapes(&pair);
    for n in 4..44 {
        pair.knob(&format!("knob {n}"));
    }
    assert_eq!(shapes(&pair).0 - before.0, 40);
    // and when the view at last runs, it finds what it shaped before.
    let before = shapes(&pair);
    assert_eq!(pair.kept_in(|pair| pair.inner("the view runs")), 0);
    assert_eq!(shapes(&pair).0 - before.0, 0, "its texts were held all along");
}

/// The surface changes size, and the grid lengths are rounded to.
#[test]
fn kept_nodes_follow_the_surface_and_its_grid() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let panel = cx.memo("panel", (), |_, _| {
                row().key("panel").gap(3.3).padding(2.7).child(text("left").grow()).child(el().key("box").size(33.3, 11.1).fill(Tok::Accent)).child(text("right"))
            });
            column().fill_width().child(text(format!("knob {knob}"))).child(panel)
        }
    });
    pair.knob("knob");
    pair.size = (211.0, 180.0);
    pair.frames("smaller", 2, DT);
    pair.knob("smaller, kept");
    pair.go("rounded to device pixels", |ui| ui.set_rounding(Rounding::DevicePixels { scale: 1.5 }));
    pair.knob("rounded, kept");
    pair.go("a 1.5x display", |ui| ui.set_pixel_scale(1.5));
    pair.knob("scaled");
    pair.knob("scaled, kept");
    pair.go("back", |ui| {
        ui.set_rounding(Rounding::AtPaint);
        ui.set_pixel_scale(2.0);
    });
    pair.knob("back, kept");
}

/// Focus, hover and press looks of kept nodes are painted from now.
#[test]
fn kept_nodes_show_hover_focus_and_press() {
    let mut pair = Pair::new(|| {
        |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let bar = cx.memo("bar", (), |cx, _| {
                let count = cx.state("count", || 0u32);
                let n = count.get(cx);
                row().key("bar").gap(4.0).children((0..3).map(|i| {
                    el()
                        .key(format!("b{i}"))
                        .size(40.0, 24.0)
                        .fill(Tok::Raised)
                        .hover(|el| el.fill(Tok::Accent))
                        .pressed(|el| el.opacity(0.6))
                        .focused(|el| el.border(2.0, Tok::Accent))
                        .focusable()
                        .label(format!("b{i}"))
                        .on_press(move |act| count.update(act, |c| *c += 1))
                        .child(text(format!("{n}")))
                }))
            });
            column().child(text(format!("knob {knob}"))).child(bar)
        }
    });
    pair.go("hover b1", |ui| {
        let (x, y) = ui.find_label("b1").unwrap();
        ui.input(Input::PointerMove { x, y });
    });
    assert!(pair.kept_in(|pair| pair.knob("hovered")) > 0);
    pair.go("press b1", |ui| {
        let (x, y) = ui.find_label("b1").unwrap();
        ui.input(Input::PointerDown { x, y });
    });
    pair.knob("held");
    pair.go("release", |ui| {
        let (x, y) = ui.find_label("b1").unwrap();
        ui.input(Input::PointerUp { x, y });
    });
    pair.knob("counted");
    pair.go("tab", |ui| {
        ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::default(), repeat: false });
    });
    pair.knob("focused");
    pair.go("tab", |ui| {
        ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::default(), repeat: false });
    });
    pair.knob("focused on");
    pair.go("leave", |ui| {
        ui.input(Input::PointerLeave);
    });
    pair.knob("left");
    pair.frames("rest", 30, DT);
}

/// A small generator, so a failing run can be run again.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// What the random view is built from: every part of it a memo reads or
/// the root arranges.
#[derive(Clone, Default, PartialEq)]
struct Shape {
    /// Which sections are there, in which order.
    order: Vec<u8>,
    /// Bumped to run one section's memo.
    rev: [u32; 4],
    /// The root's own line.
    line: u32,
    /// Whether each section sits in a holder of its own.
    held: [bool; 4],
    wide: bool,
}

fn section(cx: &mut Cx, which: u8) -> El {
    let name = ["alpha", "beta", "gamma", "delta"][which as usize];
    cx.scope(name, |cx| {
        cx.memo("section", which, |cx, &which| {
            let rev = cx.select::<Shape, _>(move |shape| shape.rev[which as usize]);
            let open = cx.state("open", || false);
            let is_open = open.get(cx);
            let toggle = format!("toggle {which}");
            let mut body = column().key("body").gap(2.0).padding(3.0).fill(Tok::Raised).child(
                row()
                    .key("head")
                    .gap(4.0)
                    .child(text(format!("section {which} rev {rev}")).key("title").truncate().grow())
                    .child(text(toggle.clone()).key("toggle").label(toggle).on_press(move |act| open.update(act, |open| *open = !*open))),
            );
            if is_open {
                // A memo inside, with a list that grows with the revision.
                let detail = cx.memo("detail", rev % 3, |_, &rows| {
                    column().key("detail").children((0..=rows).map(|n| {
                        row().key(format!("line {n}")).gap(2.0).child(el().size(4.0, 4.0).fill(Tok::Accent)).child(text(format!("line {n}")))
                    }))
                });
                body = body.child(detail);
            }
            if which == 2 && rev % 2 == 1 {
                body = body.child(el().key("mark").size(10.0, 10.0).fill(Tok::Accent).exit(|el| el.opacity(0.0)));
            }
            body
        })
    })
}

fn random_view(cx: &mut Cx) -> El {
    let shape = cx.read::<Shape>();
    let mut root = column().gap(4.0).padding(4.0).width(if shape.wide { 300.0 } else { 180.0 }).child(text(format!("line {}", shape.line)));
    for &which in &shape.order {
        let part = section(cx, which);
        root = root.child(if shape.held[which as usize] { row().key(format!("holder {which}")).child(part) } else { part });
    }
    root
}

/// Many random steps: sections come, go, move and run again, their inner
/// memos open and close, the pointer wanders and presses, frames of
/// different lengths pass.
#[test]
fn random_steps_show_the_same_with_and_without_keeping() {
    for seed in [1u64, 7, 42, 2026, 90210, 0xDEAD_BEEF] {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut pair = Pair::with(
            || random_view,
            |ui| ui.provide(Shape { order: vec![0, 1, 2], ..Shape::default() }),
        );
        for step in 0..220 {
            let what = format!("seed {seed} step {step}");
            match rng.below(12) {
                0 | 1 => pair.go(&what, |ui| ui.update::<Shape>(|shape| shape.line += 1)),
                2 => {
                    let which = rng.below(4) as usize;
                    pair.go(&what, move |ui| ui.update::<Shape>(|shape| shape.rev[which] += 1));
                }
                3 => {
                    let which = rng.below(4) as u8;
                    pair.go(&what, move |ui| {
                        ui.update::<Shape>(|shape| match shape.order.iter().position(|&w| w == which) {
                            Some(at) => drop(shape.order.remove(at)),
                            None => shape.order.push(which),
                        })
                    });
                }
                4 => {
                    let (a, b) = (rng.below(4) as usize, rng.below(4) as usize);
                    pair.go(&what, move |ui| {
                        ui.update::<Shape>(|shape| {
                            if a < shape.order.len() && b < shape.order.len() {
                                shape.order.swap(a, b);
                            }
                        })
                    });
                }
                5 => {
                    let which = rng.below(4) as usize;
                    pair.go(&what, move |ui| ui.update::<Shape>(|shape| shape.held[which] = !shape.held[which]));
                }
                6 => pair.go(&what, |ui| ui.update::<Shape>(|shape| shape.wide = !shape.wide)),
                7 | 8 => {
                    let label = format!("toggle {}", rng.below(4));
                    if pair.kept.find_label(&label).is_some() {
                        pair.press(&label);
                    }
                }
                9 => {
                    let (x, y) = (rng.below(300) as f32, rng.below(300) as f32);
                    pair.go(&what, move |ui| {
                        ui.input(Input::PointerMove { x, y });
                    });
                }
                10 => pair.frames(&what, 1 + rng.below(4) as usize, 0.05),
                _ => {
                    // Two changes before one frame.
                    let which = rng.below(4) as usize;
                    pair.go(&what, move |ui| {
                        ui.update::<Shape>(|shape| {
                            shape.line += 1;
                            shape.rev[which] += 1;
                        })
                    });
                }
            }
        }
        let (kept, plain) = (pair.kept.stats(), pair.plain.stats());
        assert!(kept.nodes_kept > 500, "seed {seed}: it kept nodes along the way: {kept:?}");
        assert!(kept.shapes <= plain.shapes, "seed {seed}: and shaped no more text than making them again does");
    }
}

/// A frame that builds twice (the root reads its size, and it changed)
/// keeps the second time from nodes the first one kept or made.
#[test]
fn a_second_build_in_one_frame_keeps_from_the_first() {
    let runs = Rc::new(Cell::new(0u32));
    let mut pair = Pair::new(|| {
        let runs = runs.clone();
        move |cx: &mut Cx| {
            runs.set(runs.get() + 1);
            let knob = cx.read::<Knob>().0;
            // The root reads its own size: a change of width builds twice
            // in one frame, the second time from kept nodes of the first.
            let wide = cx.size().is_some_and(|(w, _)| w > 250.0);
            let panel = cx.memo("panel", (), |_, _| column().key("panel").child(text("one")).child(text("two")).child(text("three")));
            column().fill_width().child(text(format!("knob {knob} {}", if wide { "wide" } else { "narrow" }))).child(panel)
        }
    });
    pair.knob("knob");
    pair.size = (200.0, 200.0);
    pair.frames("narrow", 2, DT);
    pair.knob("narrow, kept");
    pair.size = (300.0, 200.0);
    pair.frames("wide", 2, DT);
    assert_eq!(pair.kept_in(|pair| pair.knob("wide, kept")), 3);
    assert!(runs.get() > 8);
}

/// A reused memo's output held past the memo itself: there is nothing left
/// to show below its root, and the tree says so.
#[test]
fn a_reused_output_held_past_its_memo_is_reported() {
    let mut pair = Pair::new(|| {
        let held: Rc<std::cell::RefCell<Option<El>>> = Rc::default();
        move |cx: &mut Cx| {
            let knob = cx.read::<Knob>().0;
            let line = text(format!("knob {knob}"));
            if knob >= 3 {
                // The memo is not asked for any more; its last output is.
                let stale = held.borrow().clone().unwrap_or_else(el);
                return column().child(line).child(stale);
            }
            let panel = cx.memo("panel", (), |_, _| column().key("panel").child(text("one")).child(text("two")));
            *held.borrow_mut() = Some(panel.clone());
            column().child(line).child(panel)
        }
    });
    pair.knob("knob 1");
    pair.knob("knob 2");
    assert!(pair.kept.diagnostics().is_empty());
    // Still there in the build that stops asking: the memo goes after it.
    pair.knob("knob 3");
    pair.knob("knob 4");
    let said = pair.kept.diagnostics();
    assert!(said.iter().any(|d| d.contains("memoized view") && d.contains("no longer in the tree")), "{said:?}");
}

/// A menu that opens a second time, a list that comes back: its texts are
/// still shaped from before. What piles up past the spare room goes.
#[test]
fn texts_that_come_back_are_not_shaped_again() {
    #[derive(Clone, PartialEq, Default)]
    struct Page(usize);
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }, |cx| {
        let page = cx.read::<Page>().0;
        column().children((0..20).map(|i| text(format!("Row {i} of page {page}"))))
    });
    let mut show = |page: usize| {
        ui.provide(Page(page));
        let before = ui.stats().shapes;
        ui.frame(400.0, 600.0, 1.0 / 120.0);
        ui.stats().shapes - before
    };
    assert_eq!(show(0), 20);
    assert_eq!(show(1), 20);
    assert_eq!(show(0), 0, "still shaped");
    assert_eq!(show(1), 0);
    for page in 2..100 {
        show(page);
    }
    assert_eq!(show(0), 20, "a long time ago: its room went to others");
}

/// Loading a font for a symbol the text's own fonts lack takes milliseconds.
/// Asked for ahead, no frame does it.
#[cfg(target_os = "macos")]
#[test]
fn fonts_loaded_ahead_are_not_loaded_in_a_frame() {
    let show = |ahead: bool| {
        let mut ui = Ui::new(theme(), |_| column().child(text("⌃⇥")));
        if ahead {
            ui.load_fonts_for("⌃⇥");
        }
        let before = ui.stats().fonts_loaded;
        ui.frame(W, H, DT);
        ui.stats().fonts_loaded - before
    };
    assert!(show(false) > 0, "the symbols came with the text's fonts: use others here");
    assert_eq!(show(true), 0);
}
