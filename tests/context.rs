//! What a view is given and what it picks: context provided to a subtree
//! (`cx.provide`, `cx.context`), more than one instance of a model
//! (`ModelHandle`, `cx.model`), and a slice of a model (`cx.select`). A
//! memoized view runs again exactly when what it read of them changes.

use std::cell::Cell;
use std::rc::Rc;

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn frame(ui: &mut Ui) {
    ui.frame(400.0, 400.0, DT);
}

fn press(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("no `{label}` in {}", ui.tree_json()));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    frame(ui);
}

fn shows(ui: &Ui, label: &str) -> bool {
    ui.find_label(label).is_some()
}

/// Times a view function ran.
#[derive(Clone, Default)]
struct Runs(Rc<Cell<u32>>);

impl Runs {
    fn bump(&self) {
        self.0.set(self.0.get() + 1);
    }
    fn get(&self) -> u32 {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Density {
    #[default]
    Regular,
    Compact,
}

/// A text that says which density it was built in.
fn says(cx: &Cx, name: &str) -> El {
    let label = format!("{name} {:?}", *cx.context::<Density>());
    text(label.clone()).label(label)
}

#[test]
fn a_view_reads_the_nearest_value_provided_around_it() {
    let mut ui = Ui::new(theme(), |cx| {
        let before = says(cx, "before");
        let inside = cx.provide(Density::Compact, |cx| {
            let inside = says(cx, "inside");
            let nested = cx.provide(Density::Regular, |cx| says(cx, "nested"));
            // The inner provider is gone again here.
            column().child(inside).child(nested).child(says(cx, "after nested"))
        });
        column().child(before).child(inside).child(says(cx, "after"))
    });
    frame(&mut ui);
    for label in ["before Regular", "inside Compact", "nested Regular", "after nested Compact", "after Regular"] {
        assert!(shows(&ui, label), "no `{label}` in {}", ui.tree_json());
    }
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

#[test]
fn a_context_with_no_default_is_none_until_provided() {
    struct Session(u32);
    impl PartialEq for Session {
        fn eq(&self, other: &Session) -> bool {
            self.0 == other.0
        }
    }
    let said = |cx: &Cx, name: &str| {
        let label = format!("{name} {:?}", cx.try_context::<Session>().map(|session| session.0));
        text(label.clone()).label(label)
    };
    let mut ui = Ui::new(theme(), move |cx| {
        let outside = said(cx, "outside");
        column().child(outside).child(cx.provide(Session(7), |cx| said(cx, "inside")))
    });
    frame(&mut ui);
    assert!(shows(&ui, "outside None"), "{}", ui.tree_json());
    assert!(shows(&ui, "inside Some(7)"), "{}", ui.tree_json());
}

#[test]
fn a_theme_scope_keeps_the_context_around_it() {
    let mut ui = Ui::new(theme(), |cx| {
        let other = cx.theme().clone();
        cx.provide(Density::Compact, |cx| {
            let themed = cx.themed(&other, |cx| says(cx, "themed"));
            column().child(themed).child(says(cx, "after"))
        })
    });
    frame(&mut ui);
    assert!(shows(&ui, "themed Compact"), "{}", ui.tree_json());
    assert!(shows(&ui, "after Compact"), "{}", ui.tree_json());
}

#[derive(Clone, Default)]
struct Chosen(Density);

#[derive(Clone, Default)]
struct Unrelated(u32);

#[test]
fn a_memo_runs_again_when_the_context_it_read_changes() {
    let (reader, bystander) = (Runs::default(), Runs::default());
    let (r, b) = (reader.clone(), bystander.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let chosen = cx.read::<Chosen>().0;
        cx.read::<Unrelated>();
        let (r, b) = (r.clone(), b.clone());
        cx.provide(chosen, move |cx| {
            let reader = cx.memo("reader", (), move |cx, _| {
                r.bump();
                says(cx, "reader")
            });
            let bystander = cx.memo("bystander", (), move |_, _| {
                b.bump();
                text("bystander")
            });
            column().child(reader).child(bystander)
        })
    });
    frame(&mut ui);
    assert_eq!((reader.get(), bystander.get()), (1, 1));
    // The same value provided again by a new build is not a change.
    ui.update::<Unrelated>(|u| u.0 += 1);
    frame(&mut ui);
    assert_eq!((reader.get(), bystander.get()), (1, 1), "an equal value keeps the memo");
    ui.provide(Chosen(Density::Compact));
    frame(&mut ui);
    assert_eq!((reader.get(), bystander.get()), (2, 1), "only the view that read the context runs");
    assert!(shows(&ui, "reader Compact"), "{}", ui.tree_json());
}

#[test]
fn a_memo_gaining_or_losing_its_provider_runs_again() {
    #[derive(Clone, Default)]
    struct Provide(bool);
    let runs = Runs::default();
    let r = runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let r = r.clone();
        let reader = move |cx: &mut Cx| {
            cx.memo("reader", (), move |cx, _| {
                r.bump();
                says(cx, "reader")
            })
        };
        if cx.read::<Provide>().0 { cx.provide(Density::Regular, reader) } else { reader(cx) }
    });
    frame(&mut ui);
    assert_eq!(runs.get(), 1);
    // The default and a provided value equal to it are told apart: a view
    // may ask which it has with `try_context`.
    ui.provide(Provide(true));
    frame(&mut ui);
    assert_eq!(runs.get(), 2);
    ui.provide(Provide(false));
    frame(&mut ui);
    assert_eq!(runs.get(), 3);
    assert!(shows(&ui, "reader Regular"));
}

/// A context a memoized view provides to its own children is not something
/// that view depends on: a change around it does not run it again.
#[test]
fn a_memo_is_not_stale_for_a_context_provided_inside_it() {
    let (outer, inner) = (Runs::default(), Runs::default());
    let (o, i) = (outer.clone(), inner.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let chosen = cx.read::<Chosen>().0;
        let (o, i) = (o.clone(), i.clone());
        cx.provide(chosen, move |cx| {
            cx.memo("outer", (), move |cx, _| {
                o.bump();
                let i = i.clone();
                cx.provide(Density::Compact, move |cx| {
                    cx.memo("inner", (), move |cx, _| {
                        i.bump();
                        says(cx, "inner")
                    })
                })
            })
        })
    });
    frame(&mut ui);
    assert_eq!((outer.get(), inner.get()), (1, 1));
    ui.provide(Chosen(Density::Compact));
    frame(&mut ui);
    ui.provide(Chosen(Density::Regular));
    frame(&mut ui);
    assert_eq!((outer.get(), inner.get()), (1, 1), "neither read what the root provides");
    assert!(shows(&ui, "inner Compact"), "{}", ui.tree_json());
}

/// An outer memo holds its inner memo's output, so it depends on the
/// context the inner one read, also in a run where the inner was reused.
#[test]
fn a_reused_inner_memo_carries_its_context_to_the_memo_around_it() {
    let (outer, inner) = (Runs::default(), Runs::default());
    let (o, i) = (outer.clone(), inner.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let chosen = cx.read::<Chosen>().0;
        let (o, i) = (o.clone(), i.clone());
        cx.provide(chosen, move |cx| {
            cx.memo("outer", (), move |cx, _| {
                o.bump();
                let own = cx.state("own", || 0u32);
                let n = own.get(cx);
                let i = i.clone();
                let inner = cx.memo("inner", (), move |cx, _| {
                    i.bump();
                    says(cx, "inner")
                });
                column().child(inner).child(text(format!("own {n}")).label("bump").on_press(move |act| own.update(act, |n| *n += 1)))
            })
        })
    });
    frame(&mut ui);
    // The outer runs alone: the inner one is reused inside it.
    press(&mut ui, "bump");
    assert_eq!((outer.get(), inner.get()), (2, 1));
    ui.provide(Chosen(Density::Compact));
    frame(&mut ui);
    assert_eq!((outer.get(), inner.get()), (3, 2), "the outer memo ran again for what its inner one read");
    assert!(shows(&ui, "inner Compact"), "{}", ui.tree_json());
}

// More than one instance of a model.

#[derive(Clone, Default)]
struct Panel {
    count: u32,
}

/// A counter over whichever `Panel` its subtree was given.
fn panel(cx: &mut Cx) -> El {
    let name = *cx.context::<&'static str>();
    let model = cx.model::<Panel>();
    let count = model.read(cx).count;
    let label = format!("{name} {count}");
    text(label.clone()).label(label).on_press(move |act| model.update(act, |panel| panel.count += 1))
}

fn named(cx: &mut Cx, name: &'static str) -> El {
    cx.provide(name, panel).key(name)
}

#[test]
fn two_subtrees_each_have_their_own_instance() {
    let (left, right) = (ModelHandle::<Panel>::named("left"), ModelHandle::<Panel>::named("right"));
    let mut ui = Ui::new(theme(), move |cx| {
        let l = cx.provide(left, |cx| named(cx, "left"));
        let r = cx.provide(right, |cx| named(cx, "right"));
        // Given nothing, a view reads the instance shared by type.
        column().child(l).child(r).child(named(cx, "shared"))
    });
    frame(&mut ui);
    press(&mut ui, "left 0");
    press(&mut ui, "left 1");
    press(&mut ui, "right 0");
    assert!(shows(&ui, "left 2") && shows(&ui, "right 1") && shows(&ui, "shared 0"), "{}", ui.tree_json());
    // `ui.update::<T>` and `cx.read::<T>` are the shared instance.
    ui.update::<Panel>(|panel| panel.count = 9);
    frame(&mut ui);
    assert!(shows(&ui, "left 2") && shows(&ui, "right 1") && shows(&ui, "shared 9"), "{}", ui.tree_json());
    assert_eq!(ui.read::<Panel>().count, 9);
    // The host reads and writes an instance through its handle.
    assert_eq!(left.read(&ui).count, 2);
    right.set(&mut ui, Panel { count: 40 });
    frame(&mut ui);
    assert!(shows(&ui, "right 40"), "{}", ui.tree_json());
    assert_eq!(ModelHandle::<Panel>::named("left"), left, "a name is one instance wherever it is written");
    assert_ne!(left, right);
    assert_eq!(ModelHandle::<Panel>::default(), ModelHandle::shared());
}

#[test]
fn a_write_to_one_instance_reruns_only_its_readers() {
    let (left, right) = (ModelHandle::<Panel>::named("left"), ModelHandle::<Panel>::named("right"));
    let (l, r) = (Runs::default(), Runs::default());
    let (lr, rr) = (l.clone(), r.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let (lr, rr) = (lr.clone(), rr.clone());
        let a = cx.memo("left", left, move |cx, model| {
            lr.bump();
            text(format!("left {}", model.read(cx).count))
        });
        let b = cx.memo("right", right, move |cx, model| {
            rr.bump();
            text(format!("right {}", model.read(cx).count))
        });
        column().child(a).child(b)
    });
    frame(&mut ui);
    left.update(&mut ui, |panel| panel.count += 1);
    frame(&mut ui);
    assert_eq!((l.get(), r.get()), (2, 1));
    // Nor does the shared instance of the same type touch either.
    ui.update::<Panel>(|panel| panel.count += 1);
    frame(&mut ui);
    assert_eq!((l.get(), r.get()), (2, 1));
    assert!(shows(&ui, "left 1"), "{}", ui.tree_json());
}

#[test]
fn instances_are_shared_by_every_ui_on_the_same_models() {
    let side = ModelHandle::<Panel>::named("side");
    let models = secant::Models::default();
    let view = move |cx: &mut Cx| {
        let label = format!("side {}", side.read(cx).count);
        text(label.clone()).label(label)
    };
    let mut under = Ui::new(theme(), view).with_models(&models);
    let mut over = Ui::new(theme(), view).with_models(&models);
    frame(&mut under);
    frame(&mut over);
    models.update_in(side, |panel| panel.count = 3);
    assert!(under.animating() && over.animating(), "a write to the models asks both for a frame");
    frame(&mut under);
    frame(&mut over);
    assert!(shows(&under, "side 3") && shows(&over, "side 3"));
    side.update(&mut over, |panel| panel.count += 1);
    frame(&mut under);
    assert!(shows(&under, "side 4"), "{}", under.tree_json());
    assert_eq!(models.read_in(side).count, 4);
    assert_eq!(models.read::<Panel>().count, 0, "the shared instance is another");
    models.provide_in(side, Panel { count: 0 });
    assert_eq!(models.read_in(side).count, 0);
}

// A slice of a model.

#[derive(Clone, Default)]
struct Tabs {
    active: usize,
    titles: Vec<String>,
}

/// Three memoized rows that each read only whether they are the active
/// tab, and a memoized header that reads every title.
fn tabs(rows: [Runs; 3], header: Runs) -> impl Fn(&mut Cx) -> El {
    move |cx| {
        let h = header.clone();
        let head = cx.memo("header", (), move |cx, _| {
            h.bump();
            text(cx.read::<Tabs>().titles.join(", "))
        });
        let rows = rows.clone();
        let built = each(cx, 0..3usize, |i| *i, move |cx, index| {
            let runs = rows[index].clone();
            cx.memo("row", index, move |cx, &index| {
                runs.bump();
                let active = cx.select::<Tabs, _>(move |tabs| tabs.active == index);
                let label = format!("row {index} {}", if active { "active" } else { "idle" });
                text(label.clone()).label(label)
            })
        });
        column().child(head).children(built)
    }
}

#[test]
fn a_selected_slice_reruns_its_memo_only_when_it_changes() {
    let rows = [Runs::default(), Runs::default(), Runs::default()];
    let header = Runs::default();
    let ran = |rows: &[Runs; 3]| [rows[0].get(), rows[1].get(), rows[2].get()];
    let mut ui = Ui::new(theme(), tabs(rows.clone(), header.clone()));
    ui.provide(Tabs { active: 0, titles: vec!["a".into(), "b".into(), "c".into()] });
    frame(&mut ui);
    assert_eq!((ran(&rows), header.get()), ([1, 1, 1], 1));
    // A write to another part of the model reruns the header alone.
    ui.update::<Tabs>(|tabs| tabs.titles[1] = "renamed".into());
    frame(&mut ui);
    assert_eq!((ran(&rows), header.get()), ([1, 1, 1], 2), "no row read the titles");
    // The slice changes for two rows.
    ui.update::<Tabs>(|tabs| tabs.active = 2);
    frame(&mut ui);
    assert_eq!(ran(&rows), [2, 1, 2], "the row that was active and the one that is");
    assert!(shows(&ui, "row 0 idle") && shows(&ui, "row 1 idle") && shows(&ui, "row 2 active"), "{}", ui.tree_json());
    // A write that leaves every slice as it was runs nothing.
    ui.update::<Tabs>(|tabs| tabs.active = 2);
    frame(&mut ui);
    assert_eq!(ran(&rows), [2, 1, 2]);
    // And the comparison is against what the row last picked, however many
    // writes ago.
    ui.update::<Tabs>(|tabs| tabs.active = 0);
    frame(&mut ui);
    assert_eq!(ran(&rows), [3, 1, 3]);
}

/// An outer memo that holds a reused inner one still runs again when the
/// slice the inner one picked changes.
#[test]
fn a_selected_slice_in_a_reused_inner_memo_reruns_the_memo_around_it() {
    let (outer, inner) = (Runs::default(), Runs::default());
    let (o, i) = (outer.clone(), inner.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let (o, i) = (o.clone(), i.clone());
        cx.memo("outer", (), move |cx, _| {
            o.bump();
            let own = cx.state("own", || 0u32);
            let n = own.get(cx);
            let i = i.clone();
            let inner = cx.memo("inner", (), move |cx, _| {
                i.bump();
                let active = cx.select::<Tabs, _>(|tabs| tabs.active);
                let label = format!("active {active}");
                text(label.clone()).label(label)
            });
            column().child(inner).child(text(format!("own {n}")).label("bump").on_press(move |act| own.update(act, |n| *n += 1)))
        })
    });
    frame(&mut ui);
    press(&mut ui, "bump");
    assert_eq!((outer.get(), inner.get()), (2, 1));
    ui.update::<Tabs>(|tabs| tabs.titles.push("new".into()));
    frame(&mut ui);
    assert_eq!((outer.get(), inner.get()), (2, 1), "the slice is the same");
    ui.update::<Tabs>(|tabs| tabs.active = 5);
    frame(&mut ui);
    assert_eq!((outer.get(), inner.get()), (3, 2));
    assert!(shows(&ui, "active 5"), "{}", ui.tree_json());
}

#[test]
fn a_slice_of_one_instance_is_not_touched_by_another() {
    let (left, right) = (ModelHandle::<Panel>::named("left"), ModelHandle::<Panel>::named("right"));
    let runs = Runs::default();
    let r = runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let r = r.clone();
        cx.memo("left", left, move |cx, model| {
            r.bump();
            let even = model.select(cx, |panel| panel.count % 2 == 0);
            let label = format!("even {even}");
            text(label.clone()).label(label)
        })
    });
    frame(&mut ui);
    right.update(&mut ui, |panel| panel.count += 1);
    frame(&mut ui);
    left.update(&mut ui, |panel| panel.count += 2);
    frame(&mut ui);
    assert_eq!(runs.get(), 1, "another instance, and a write that keeps the slice");
    left.update(&mut ui, |panel| panel.count += 1);
    frame(&mut ui);
    assert_eq!(runs.get(), 2);
    assert!(shows(&ui, "even false"), "{}", ui.tree_json());
}

/// Reading the whole model beside a slice of it is reading the whole model.
#[test]
fn a_whole_read_beside_a_slice_reruns_on_every_write() {
    let runs = Runs::default();
    let r = runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let r = r.clone();
        cx.memo("both", (), move |cx, _| {
            r.bump();
            let active = cx.select::<Tabs, _>(|tabs| tabs.active);
            let count = cx.read::<Tabs>().titles.len();
            text(format!("{active} of {count}"))
        })
    });
    frame(&mut ui);
    ui.update::<Tabs>(|tabs| tabs.titles.push("new".into()));
    frame(&mut ui);
    assert_eq!(runs.get(), 2);
}
