//! A component's own scope (`cx.component`): the names it declares cannot
//! meet its caller's, and nothing else about what it builds changes.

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

fn state_paths(ui: &Ui) -> Vec<String> {
    let tree = ui.tree_json();
    tree["states"].as_array().unwrap().iter().map(|s| s["path"].as_str().unwrap().to_string()).collect()
}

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

/// A component that keeps a state called `open`, as its caller may.
fn disclosure(cx: &mut Cx, title: &str) -> El {
    cx.component("disclosure", |cx| {
        let open = cx.state("open", || false);
        let label = format!("{title} {}", if open.get(cx) { "open" } else { "closed" });
        text(label.clone()).label(label).on_press(move |act| open.update(act, |open| *open = !*open))
    })
}

#[test]
fn a_components_names_do_not_meet_its_callers() {
    let mut ui = Ui::new(theme(), |cx| {
        let open = cx.state("open", || 0u32);
        let n = open.get(cx);
        let details = disclosure(cx, "details");
        column()
            .child(details)
            .child(text(format!("caller {n}")).label(format!("caller {n}")).on_press(move |act| open.update(act, |n| *n += 1)))
    });
    frame(&mut ui);
    assert!(ui.diagnostics().is_empty(), "the two `open`s are different states: {:?}", ui.diagnostics());
    assert_eq!(state_paths(&ui), ["<disclosure>/open", "open"]);
    press(&mut ui, "details closed");
    press(&mut ui, "caller 0");
    press(&mut ui, "caller 1");
    assert!(ui.find_label("details open").is_some() && ui.find_label("caller 2").is_some(), "{}", ui.tree_json());
}

/// A component in a scope of its own builds the very tree it built without
/// one: element paths and keys are its caller's to rely on.
#[test]
fn a_component_scope_leaves_the_tree_as_it_was() {
    let build = |scoped: bool| {
        let mut ui = Ui::new(theme(), move |cx| {
            let part = |cx: &mut Cx| {
                let on = cx.state("on", || false);
                row().key("part").child(text("part").key("title").selected(on.get(cx))).child(el().key("dot").size(8.0, 8.0))
            };
            let part = if scoped { cx.component("part", part) } else { part(cx) };
            column().child(text("above")).child(part)
        });
        frame(&mut ui);
        ui
    };
    let (plain, scoped) = (build(false), build(true));
    let nodes = |ui: &Ui| ui.tree_json()["nodes"].clone();
    assert_eq!(nodes(&plain), nodes(&scoped));
    assert_eq!(drawn(&plain), drawn(&scoped));
    assert!(scoped.rect_of("root/part/title").is_some());
    assert_eq!(state_paths(&plain), ["on"]);
    assert_eq!(state_paths(&scoped), ["<part>/on"]);
}

/// The scope names things. The view a component is built in is still its
/// caller: its size and its focus are the caller's.
#[test]
fn size_and_focus_inside_a_component_are_its_views() {
    let mut ui = Ui::new(theme(), |cx| {
        let pane = cx.scope("pane", |cx| {
            let own = (cx.size(), cx.focused());
            let (inside, button) = cx.component("badge", |cx| {
                let inside = (cx.size(), cx.focused());
                (inside, text("button").label("button").focusable())
            });
            let label = format!("same {}", own == inside);
            let sized = format!("sized {}", inside.0 == Some((120.0, 80.0)));
            let focus = format!("focused {}", inside.1);
            column().size(120.0, 80.0).child(button).child(text(label.clone()).label(label)).child(text(sized.clone()).label(sized)).child(text(focus.clone()).label(focus))
        });
        column().child(pane)
    });
    frame(&mut ui);
    assert!(ui.find_label("same true").is_some() && ui.find_label("sized true").is_some(), "{}", ui.tree_json());
    assert!(ui.find_label("focused false").is_some());
    // Focus on an element the view built outside the component's scope
    // still counts inside it: there is one view.
    press(&mut ui, "button");
    frame(&mut ui);
    assert!(ui.find_label("focused true").is_some(), "{}", ui.tree_json());
    assert!(ui.find_label("same true").is_some());
}

/// A scope inside a component is under the component's: `each` rows and
/// memoized views there keep their states apart from the caller's rows.
#[test]
fn scopes_inside_a_component_nest_under_it() {
    let mut ui = Ui::new(theme(), |cx| {
        let rows = |cx: &mut Cx| {
            each(cx, 0..2u32, |i| *i, |cx, i| {
                let hits = cx.state("hits", || 0u32);
                let n = hits.get(cx);
                text(format!("row {i} {n}"))
            })
        };
        let own = rows(cx);
        let part = cx.component("list", |cx| rows(cx));
        column().child(column().key("own").children(own)).child(column().key("part").children(part))
    });
    frame(&mut ui);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    assert_eq!(state_paths(&ui), ["0/hits", "1/hits", "<list>/0/hits", "<list>/1/hits"]);
}

/// Two of one component in one view share its scope, as two calls of one
/// function share their names: the diagnostic says so, and a name that
/// tells them apart is the way out.
#[test]
fn two_of_one_component_need_telling_apart() {
    let held = |cx: &mut Cx, name: &str| cx.component(name, |cx| cx.state("held", || false));
    let mut ui = Ui::new(theme(), move |cx| {
        held(cx, "edge");
        held(cx, "edge");
        el()
    });
    frame(&mut ui);
    assert!(ui.diagnostics().iter().any(|d| d.contains("<edge>/held") && d.contains("declared twice")), "{:?}", ui.diagnostics());
    let mut ui = Ui::new(theme(), move |cx| {
        held(cx, "edge:left");
        held(cx, "edge:right");
        el()
    });
    frame(&mut ui);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    assert_eq!(state_paths(&ui), ["<edge:left>/held", "<edge:right>/held"]);
}

/// A timer a component names is its own too.
#[test]
fn a_components_rebuild_timers_are_its_own() {
    use std::cell::Cell;
    use std::rc::Rc;
    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        b.set(b.get() + 1);
        // The caller's waits a long time; the component's fires first and
        // does not take its place.
        cx.rebuild_at("tick", Some(100.0));
        cx.component("clock", |cx| {
            let waiting = cx.now() < 0.5;
            cx.rebuild_at("tick", waiting.then_some(0.5));
        });
        el()
    });
    ui.frame_at(300.0, 300.0, 0.0);
    assert_eq!(builds.get(), 1);
    let wake = ui.wake_in().expect("a timer is waiting");
    assert!((wake - 0.5).abs() < 1e-3, "the nearer timer is the component's: {wake}");
    ui.frame_at(300.0, 300.0, 0.6);
    ui.frame_at(300.0, 300.0, 0.7);
    assert!(builds.get() >= 2, "the component's timer rebuilt the view");
    let wake = ui.wake_in().expect("the caller's is still waiting");
    assert!(wake > 90.0, "{wake}");
}
