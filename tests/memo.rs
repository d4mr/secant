//! Partial rebuilds: `cx.memo(..)` runs a view again only when its props or
//! something it read changed, `State::touch` marks readers stale without a
//! new value, and `ui.stats()` counts both.

use std::cell::Cell;
use std::rc::Rc;

use secant::list::{VirtualList, virtual_list};
use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn frame(ui: &mut Ui) {
    ui.frame(300.0, 300.0, DT);
}

fn press(ui: &mut Ui, label: &str) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("no `{label}` in {}", ui.tree_json()));
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    frame(ui);
}

/// Times each named view function ran.
#[derive(Clone, Default)]
struct Runs(Rc<Cell<u32>>, Rc<Cell<u32>>);

impl Runs {
    fn a(&self) -> u32 {
        self.0.get()
    }
    fn b(&self) -> u32 {
        self.1.get()
    }
}

#[derive(Clone, Default, PartialEq)]
struct Title(String);

#[derive(Clone, Default)]
struct Other(u32);

/// Two memoized panels, each with a counter button; panel `a` also shows
/// the `Title` model and panel `b` takes a prop from the root's state.
fn two_panels(runs: Runs) -> impl Fn(&mut Cx) -> El {
    move |cx| {
        let prop = cx.state("prop", || 0u32);
        let prop_value = prop.get(cx);
        let (ra, rb) = (runs.0.clone(), runs.1.clone());
        let a = cx.memo("a", (), move |cx, _| {
            ra.set(ra.get() + 1);
            let count = cx.state("count", || 0u32);
            let title = cx.read::<Title>().0.clone();
            let n = count.get(cx);
            column()
                .child(text(format!("a {n} {title}")).label(format!("a {n} {title}")))
                .child(text("bump a").label("bump a").on_press(move |act| count.update(act, |c| *c += 1)))
        });
        let b = cx.memo("b", prop_value, move |cx, prop| {
            rb.set(rb.get() + 1);
            let count = cx.state("count", || 0u32);
            let n = count.get(cx);
            column()
                .child(text(format!("b {n} prop {prop}")).label(format!("b {n} prop {prop}")))
                .child(text("bump b").label("bump b").on_press(move |act| count.update(act, |c| *c += 1)))
        });
        column()
            .child(a)
            .child(b)
            .child(text("bump prop").label("bump prop").on_press(move |act| prop.update(act, |p| *p += 1)))
    }
}

#[test]
fn a_state_change_reruns_only_the_memo_that_read_it() {
    let runs = Runs::default();
    let mut ui = Ui::new(theme(), two_panels(runs.clone()));
    frame(&mut ui);
    assert_eq!((runs.a(), runs.b()), (1, 1));
    let before = ui.stats();
    press(&mut ui, "bump a");
    assert!(ui.find_label("a 1 ").is_some(), "a shows its new count: {}", ui.tree_json());
    assert!(ui.find_label("b 0 prop 0").is_some(), "b is still on screen");
    assert_eq!((runs.a(), runs.b()), (2, 1), "b did not run");
    let after = ui.stats();
    assert_eq!(after.builds, before.builds + 1);
    assert_eq!(after.memo_runs - before.memo_runs, 1);
    assert_eq!(after.memo_reuses - before.memo_reuses, 1);
    // And the other way round.
    press(&mut ui, "bump b");
    assert_eq!((runs.a(), runs.b()), (2, 2));
    assert!(ui.find_label("b 1 prop 0").is_some());
    assert!(ui.find_label("a 1 ").is_some());
}

#[test]
fn a_skipped_memo_keeps_its_state_and_handlers() {
    let runs = Runs::default();
    let mut ui = Ui::new(theme(), two_panels(runs.clone()));
    frame(&mut ui);
    press(&mut ui, "bump a");
    // b's count must survive builds in which b did not run.
    for _ in 0..3 {
        press(&mut ui, "bump a");
    }
    assert_eq!(runs.b(), 1);
    // Its handler, captured when it last ran, still writes its state.
    press(&mut ui, "bump b");
    assert!(ui.find_label("b 1 prop 0").is_some(), "{}", ui.tree_json());
    press(&mut ui, "bump b");
    assert!(ui.find_label("b 2 prop 0").is_some());
    assert!(ui.find_label("a 4 ").is_some(), "a's count survived b's builds too");
}

#[test]
fn new_props_rerun_a_memo() {
    let runs = Runs::default();
    let mut ui = Ui::new(theme(), two_panels(runs.clone()));
    frame(&mut ui);
    press(&mut ui, "bump prop");
    assert_eq!((runs.a(), runs.b()), (1, 2), "only b takes the prop");
    assert!(ui.find_label("b 0 prop 1").is_some(), "{}", ui.tree_json());
}

#[test]
fn a_model_change_reruns_its_readers_only() {
    let runs = Runs::default();
    let mut ui = Ui::new(theme(), two_panels(runs.clone()));
    frame(&mut ui);
    ui.update::<Other>(|o| o.0 += 1);
    frame(&mut ui);
    assert_eq!((runs.a(), runs.b()), (1, 1), "nobody reads Other");
    ui.provide(Title("hello".into()));
    frame(&mut ui);
    assert_eq!((runs.a(), runs.b()), (2, 1));
    assert!(ui.find_label("a 0 hello").is_some(), "{}", ui.tree_json());
}

#[test]
fn a_new_theme_reruns_every_memo() {
    let runs = Runs::default();
    let mut ui = Ui::new(theme(), two_panels(runs.clone()));
    frame(&mut ui);
    ui.set_theme(ThemeSpec { appearance: Appearance::Light, ..theme() });
    frame(&mut ui);
    assert_eq!((runs.a(), runs.b()), (2, 2));
    // Only once.
    press(&mut ui, "bump a");
    assert_eq!((runs.a(), runs.b()), (3, 2));
}

/// While a window's theme travels to another space's, the two spaces' own
/// columns stand in theirs: only what is drawn in the window's is built.
#[test]
fn a_new_theme_leaves_memos_in_a_theme_of_their_own() {
    let runs = Runs::default();
    let (own, windows) = (runs.0.clone(), runs.1.clone());
    let hue = Rc::new(Cell::new(20.0));
    let of_hue = |hue: f32| ThemeSpec { seed: Seed::new(0.7, 0.8, hue), appearance: Appearance::Light };
    let seen = hue.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let count = |runs: &Rc<Cell<u32>>| {
            let runs = runs.clone();
            move |cx: &mut Cx, _: &()| {
                runs.set(runs.get() + 1);
                let accent = cx.theme().accent;
                let inner = cx.memo("inner", (), move |_, _| el().size(10.0, 10.0).fill(Paint::Raw(accent, 1.0)));
                column().child(inner)
            }
        };
        let scoped = secant::theme::Theme::resolve(of_hue(seen.get()));
        let own = count(&own);
        column().child(cx.memo("window", (), count(&windows))).child(cx.themed(&scoped, |cx| cx.memo("own", (), own)))
    });
    frame(&mut ui);
    assert_eq!((runs.a(), runs.b()), (1, 1));
    for hue in [40.0, 80.0, 120.0] {
        ui.set_theme(of_hue(hue));
        frame(&mut ui);
    }
    assert_eq!((runs.a(), runs.b()), (1, 4), "the window's theme moved, not its own");
    hue.set(200.0);
    ui.set_theme(of_hue(121.0));
    frame(&mut ui);
    assert_eq!((runs.a(), runs.b()), (2, 5), "and its own did");
}

#[test]
fn a_frame_without_changes_builds_nothing() {
    let runs = Runs::default();
    let mut ui = Ui::new(theme(), two_panels(runs.clone()));
    frame(&mut ui);
    let before = ui.stats();
    frame(&mut ui);
    frame(&mut ui);
    assert_eq!(ui.stats().builds, before.builds);
    assert_eq!((runs.a(), runs.b()), (1, 1));
}

#[test]
fn focus_reruns_memos_that_read_it() {
    let runs = Runs::default();
    let r = runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let (ra, rb) = (r.0.clone(), r.1.clone());
        let a = cx.memo("a", (), move |cx, _| {
            ra.set(ra.get() + 1);
            let focused = cx.focused();
            text(format!("a focused {focused}")).label(format!("a focused {focused}")).focusable()
        });
        let b = cx.memo("b", (), move |_, _| {
            rb.set(rb.get() + 1);
            text("b").label("b").focusable()
        });
        column().child(a).child(b)
    });
    frame(&mut ui);
    press(&mut ui, "a focused false");
    frame(&mut ui);
    assert!(ui.find_label("a focused true").is_some(), "{}", ui.tree_json());
    assert_eq!(runs.b(), 1, "b never read focus");
    press(&mut ui, "b");
    frame(&mut ui);
    assert!(ui.find_label("a focused false").is_some(), "{}", ui.tree_json());
}

/// A field that takes focus elsewhere is no reason to build a sidebar again
/// that only asks whether focus is in it.
#[test]
fn focus_reruns_only_the_memos_whose_answer_changes() {
    let runs = Runs::default();
    let r = runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let (ra, rb) = (r.0.clone(), r.1.clone());
        let a = cx.memo("a", (), move |cx, _| {
            ra.set(ra.get() + 1);
            let inner = cx.memo("inner", (), |cx, _| text("in a").label(format!("inner {}", cx.focused())).focusable());
            column().child(text("a").label(format!("a {}", cx.focused()))).child(inner).child(text("beside").label("beside").focusable())
        });
        let b = cx.memo("b", (), move |cx, _| {
            rb.set(rb.get() + 1);
            text("b").label(format!("b {}", cx.focused())).focusable()
        });
        let elsewhere = |name: &str| text(name.to_string()).label(name.to_string()).focusable();
        column().child(a).child(b).child(elsewhere("one")).child(elsewhere("two"))
    });
    frame(&mut ui);
    press(&mut ui, "one");
    press(&mut ui, "two");
    assert_eq!((runs.a(), runs.b()), (1, 1), "focus is in neither, as before");
    press(&mut ui, "inner false");
    assert!(ui.find_label("a true").is_some() && ui.find_label("inner true").is_some(), "{}", ui.tree_json());
    assert_eq!((runs.a(), runs.b()), (2, 1));
    // Within a, but out of the memo in it.
    press(&mut ui, "beside");
    assert!(ui.find_label("a true").is_some() && ui.find_label("inner false").is_some(), "{}", ui.tree_json());
    press(&mut ui, "b false");
    assert!(ui.find_label("a false").is_some() && ui.find_label("b true").is_some(), "{}", ui.tree_json());
    assert_eq!(runs.b(), 2);
}

#[test]
fn an_inner_change_reruns_the_memos_around_it() {
    let outer_runs = Rc::new(Cell::new(0));
    let inner_runs = Rc::new(Cell::new(0));
    let (o, i) = (outer_runs.clone(), inner_runs.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let (o, i) = (o.clone(), i.clone());
        let flag = cx.state("flag", || 0u32);
        let flagged = flag.get(cx);
        let outer = cx.memo("outer", (), move |cx, _| {
            o.set(o.get() + 1);
            let own = cx.state("own", || 0u32);
            let own_n = own.get(cx);
            let i = i.clone();
            let inner = cx.memo("inner", (), move |cx, _| {
                i.set(i.get() + 1);
                let count = cx.state("count", || 0u32);
                let n = count.get(cx);
                text(format!("inner {n}")).label(format!("inner {n}")).on_press(move |act| count.update(act, |c| *c += 1))
            });
            column()
                .child(inner)
                .child(text(format!("outer {own_n}")).label(format!("outer {own_n}")).on_press(move |act| own.update(act, |c| *c += 1)))
        });
        column().child(outer).child(text(format!("root {flagged}")).label("root").on_press(move |act| flag.update(act, |f| *f += 1)))
    });
    frame(&mut ui);
    // The outer memo's last output holds the inner one's: an inner change
    // has to rerun both, or the old inner text would come back.
    press(&mut ui, "inner 0");
    assert!(ui.find_label("inner 1").is_some(), "{}", ui.tree_json());
    assert_eq!((outer_runs.get(), inner_runs.get()), (2, 2));
    // Skipping the outer right after both ran keeps the states the inner
    // one declared in that run.
    press(&mut ui, "root");
    assert_eq!((outer_runs.get(), inner_runs.get()), (2, 2));
    // An outer-only change reuses the inner memo.
    press(&mut ui, "outer 0");
    assert_eq!((outer_runs.get(), inner_runs.get()), (3, 2));
    assert!(ui.find_label("inner 1").is_some());
    // A root-only change skips the outer, which keeps the inner memo and
    // its state alive across that build.
    press(&mut ui, "root");
    press(&mut ui, "root");
    assert_eq!((outer_runs.get(), inner_runs.get()), (3, 2));
    press(&mut ui, "outer 1");
    assert_eq!((outer_runs.get(), inner_runs.get()), (4, 2), "inner was kept while outer was skipped");
    press(&mut ui, "inner 1");
    assert!(ui.find_label("inner 2").is_some(), "inner's state survived: {}", ui.tree_json());
}

#[test]
fn touch_rebuilds_readers_without_a_new_value() {
    let shared = Rc::new(Cell::new(0u32));
    let handle: Rc<Cell<Option<State<()>>>> = Rc::new(Cell::new(None));
    let runs = Runs::default();
    let (s, h, r) = (shared.clone(), handle.clone(), runs.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let (s, h, ra, rb) = (s.clone(), h.clone(), r.0.clone(), r.1.clone());
        let a = cx.memo("a", (), move |cx, _| {
            ra.set(ra.get() + 1);
            let revision = cx.state("revision", || ());
            revision.get(cx);
            h.set(Some(revision));
            let n = s.get();
            let s = s.clone();
            text(format!("shared {n}")).label(format!("shared {n}")).on_press(move |act| {
                s.set(s.get() + 1);
                revision.touch(act);
            })
        });
        let b = cx.memo("b", (), move |_, _| {
            rb.set(rb.get() + 1);
            text("b")
        });
        column().child(a).child(b)
    });
    frame(&mut ui);
    // From the host.
    shared.set(5);
    frame(&mut ui);
    assert!(ui.find_label("shared 0").is_some(), "no touch, no rebuild");
    handle.get().unwrap().touch(&mut ui);
    frame(&mut ui);
    assert!(ui.find_label("shared 5").is_some(), "{}", ui.tree_json());
    // From a handler.
    press(&mut ui, "shared 5");
    assert!(ui.find_label("shared 6").is_some(), "{}", ui.tree_json());
    assert_eq!((runs.a(), runs.b()), (3, 1));
}

#[test]
fn a_skipped_memo_keeps_its_virtual_list() {
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let r = r.clone();
        let other = cx.state("other", || 0u32);
        let n = other.get(cx);
        let list = cx.memo("panel", (), move |cx, _| {
            r.set(r.get() + 1);
            let rows = VirtualList::uniform(10_000, 20.0);
            virtual_list(cx, "list", rows, |_, i| el().label(format!("row {i}"))).size(200.0, 200.0)
        });
        column().child(list).child(text(format!("other {n}")).label("other").on_press(move |act| other.update(act, |o| *o += 1)))
    });
    frame(&mut ui);
    // It runs again while its size settles in the first frame, then not.
    let settled = runs.get();
    press(&mut ui, "other");
    press(&mut ui, "other");
    assert_eq!(runs.get(), settled);
    // Scrolling past the built rows still builds the new ones: the list is
    // still registered although its memo did not run for two builds.
    ui.input(Input::Scroll { x: 50.0, y: 50.0, dx: 0.0, dy: -2000.0, precise: true, phase: ScrollPhase::Wheel });
    frame(&mut ui);
    assert!(ui.find_label("row 100").is_some(), "{}", ui.tree_json());
    assert_eq!(runs.get(), settled + 1);
}

#[test]
fn a_skipped_memo_reports_its_diagnostics_again() {
    let mut ui = Ui::new(theme(), |cx| {
        let other = cx.state("other", || 0u32);
        let n = other.get(cx);
        let bad = cx.memo("bad", (), |cx, _| {
            let rows = each(cx, [1, 1], |i| *i, |_, i| text(format!("{i}")));
            column().children(rows)
        });
        column().child(bad).child(text(format!("other {n}")).label("other").on_press(move |act| other.update(act, |o| *o += 1)))
    });
    frame(&mut ui);
    assert!(ui.diagnostics().iter().any(|d| d.contains("twice")), "{:?}", ui.diagnostics());
    let reuses = ui.stats().memo_reuses;
    press(&mut ui, "other");
    assert_eq!(ui.stats().memo_reuses, reuses + 1);
    assert!(ui.diagnostics().iter().any(|d| d.contains("twice")), "{:?}", ui.diagnostics());
}

#[test]
fn a_memo_that_reads_its_size_reruns_when_it_changes() {
    #[derive(Clone, Default)]
    struct Width(f32);
    let fixed_runs = Rc::new(Cell::new(0));
    let f = fixed_runs.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let width = cx.read::<Width>().0;
        let f = f.clone();
        let panel = row().size(width, 100.0).child(cx.memo("panel", (), |cx, _| {
            let (w, _) = cx.size().unwrap_or((0.0, 0.0));
            column().fill_width().fill_height().child(text(format!("w {w}")).label(format!("w {w}")))
        }));
        let fixed = row().size(50.0, 50.0).child(cx.memo("fixed", (), move |cx, _| {
            f.set(f.get() + 1);
            let (w, _) = cx.size().unwrap_or((0.0, 0.0));
            column().fill_width().fill_height().child(text(format!("fixed {w}")))
        }));
        column().child(panel).child(fixed)
    });
    ui.provide(Width(200.0));
    frame(&mut ui);
    assert!(ui.find_label("w 200").is_some(), "{}", ui.tree_json());
    let settled = fixed_runs.get();
    ui.provide(Width(120.0));
    frame(&mut ui);
    assert!(ui.find_label("w 120").is_some(), "{}", ui.tree_json());
    assert_eq!(fixed_runs.get(), settled, "a size it did not read changed");
}

/// One view moves; the one beside it only read the clock (when it was built,
/// say). The moving view's frames are its own. A handler's `request_frame`
/// still reaches every reader of the clock: it may have moved a state that
/// is timed against it.
#[test]
fn a_view_that_moves_does_not_build_the_one_that_read_the_clock() {
    let runs = Runs::default();
    let (moves, still) = (runs.0.clone(), runs.1.clone());
    let mut ui = Ui::new(theme(), move |cx: &mut Cx| {
        let (moves, still) = (moves.clone(), still.clone());
        let a = cx.memo("moves", (), move |cx, _| {
            moves.set(moves.get() + 1);
            let turn = cx.now();
            cx.animate_while(turn < 0.5);
            el().size(10.0, 10.0).opacity(turn as f32)
        });
        let b = cx.memo("still", (), move |cx, _| {
            still.set(still.get() + 1);
            let _ = cx.now();
            text("nudge").label("nudge").on_press(|act| act.request_frame())
        });
        column().child(a).child(b)
    });
    frame(&mut ui);
    let (moved, stood) = (runs.a(), runs.b());
    for _ in 0..10 {
        frame(&mut ui);
    }
    assert_eq!(runs.a() - moved, 10, "the moving view built every frame");
    assert_eq!(runs.b(), stood, "the still one built none of them");
    for _ in 0..40 {
        frame(&mut ui);
    }
    let settled = runs.a();
    let stood = runs.b();
    press(&mut ui, "nudge");
    assert!(runs.b() > stood, "a handler's request reaches it");
    assert!(runs.a() > settled);
}

/// A view that only looked at the clock is left alone when a handler asks
/// for a frame, unlike one that read it.
#[test]
fn a_view_that_peeked_at_the_clock_is_not_built_for_the_time() {
    let runs = Runs::default();
    let (read, peeked) = (runs.0.clone(), runs.1.clone());
    let mut ui = Ui::new(theme(), move |cx: &mut Cx| {
        let (read, peeked) = (read.clone(), peeked.clone());
        let a = cx.memo("read", (), move |cx, _| {
            read.set(read.get() + 1);
            let _ = cx.now();
            text("nudge").label("nudge").on_press(|act| act.request_frame())
        });
        let b = cx.memo("peeked", (), move |cx, _| {
            peeked.set(peeked.get() + 1);
            text(format!("at {}", cx.peek_now() >= 0.0))
        });
        column().child(a).child(b)
    });
    frame(&mut ui);
    let (read, peeked) = (runs.a(), runs.b());
    press(&mut ui, "nudge");
    assert!(runs.a() > read, "the time reaches the one that read it");
    assert_eq!(runs.b(), peeked, "and not the one that only looked");
}
