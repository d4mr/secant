//! Smaller pieces components and hosts need: accessibility roles and the
//! expanded state, focus leaving a subtree, the scene-changed flag, and
//! asking whether a point is interactive.

use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn tab(ui: &mut Ui) {
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 200.0, DT);
}

#[test]
fn roles_and_expanded_reach_the_tree() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(el().role(Role::Menu).label("menu").expanded(true).child(el().role(Role::MenuItem).label("item")))
            .child(el().role(Role::Checkbox).label("check").selected(false))
            .child(el().role(Role::Tooltip).label("tip"))
            .child(el().role(Role::ProgressBar).label("progress"))
            .child(el().role(Role::Alert).label("alert"))
            .child(el().role(Role::Status).label("status"))
            .child(el().role(Role::Dialog).label("dialog").expanded(false))
    });
    ui.frame(200.0, 200.0, DT);
    let tree = ui.tree_json();
    let find = |label: &str| tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap().clone();
    assert_eq!(find("menu")["role"], "menu");
    assert_eq!(find("menu")["expanded"], true);
    assert_eq!(find("item")["role"], "menuitem");
    assert_eq!(find("check")["role"], "checkbox");
    assert_eq!(find("tip")["role"], "tooltip");
    assert_eq!(find("progress")["role"], "progressbar");
    assert_eq!(find("alert")["role"], "alert");
    assert_eq!(find("status")["role"], "status");
    assert_eq!(find("dialog")["expanded"], false);
    assert!(find("item").get("expanded").is_none(), "unset is absent, not false");
}

#[derive(Clone, Default)]
struct Left(u32);

#[test]
fn focus_leaving_a_subtree_is_heard_once() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(
                column()
                    .label("menu")
                    .on_focus_leave(|act| act.update::<Left>(|l| l.0 += 1))
                    .child(el().size(20.0, 20.0).label("one").focusable().on_press(|act| act.blur()))
                    .child(el().size(20.0, 20.0).label("two").focusable()),
            )
            .child(el().size(20.0, 20.0).label("outside").focusable())
    });
    ui.provide(Left::default());
    ui.frame(200.0, 200.0, DT);
    tab(&mut ui);
    tab(&mut ui);
    assert_eq!(ui.read::<Left>().0, 0, "moving within the subtree is not leaving it");
    tab(&mut ui);
    assert_eq!(ui.read::<Left>().0, 1, "Tab to outside leaves it");
    tab(&mut ui);
    tab(&mut ui);
    assert_eq!(ui.read::<Left>().0, 1, "coming back in is not leaving");
    // A press on "one" keeps focus inside, then its handler blurs: focus
    // going nowhere leaves too.
    ui.input(Input::PointerDown { x: 10.0, y: 10.0 });
    ui.input(Input::PointerUp { x: 10.0, y: 10.0 });
    ui.frame(200.0, 200.0, DT);
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.read::<Left>().0, 2);
}

#[derive(Clone, Default)]
struct Wide(bool);

#[test]
fn changed_says_whether_the_scene_moved() {
    let mut ui = Ui::new(theme(), |cx| {
        let wide = cx.read::<Wide>().0;
        stack().size(200.0, 200.0).child(el().size(if wide { 80.0 } else { 40.0 }, 40.0).fill(Tok::Raised))
    });
    ui.provide(Wide(false));
    ui.frame(200.0, 200.0, DT);
    assert!(ui.changed(), "the first frame draws something new");
    ui.frame(200.0, 200.0, DT);
    assert!(!ui.changed(), "an identical frame does not");
    ui.provide(Wide(true));
    ui.frame(200.0, 200.0, DT);
    assert!(ui.changed());
    ui.frame(200.0, 200.0, DT);
    assert!(!ui.changed());
}

#[test]
fn interactive_at_finds_controls_not_chrome() {
    let mut ui = Ui::new(theme(), |_| {
        stack()
            .size(300.0, 100.0)
            .fill(Tok::Surface)
            .child(el().offset(0.0, 0.0).size(50.0, 50.0).fill(Tok::Raised).on_press(|_| {}))
            .child(el().offset(60.0, 0.0).size(50.0, 50.0).fill(Tok::Raised).on_pointer_down(|_, _| {}))
            .child(column().offset(120.0, 0.0).size(50.0, 50.0).scroll().child(el().size(50.0, 200.0)))
            .child(el().offset(180.0, 0.0).size(50.0, 50.0).fill(Tok::Raised).cursor(Cursor::Text))
            .child(el().offset(240.0, 0.0).size(50.0, 50.0).fill(Tok::Raised))
    });
    ui.frame(300.0, 100.0, DT);
    assert!(ui.interactive_at(25.0, 25.0), "a button");
    assert!(ui.interactive_at(85.0, 25.0), "a pointer handler");
    assert!(ui.interactive_at(145.0, 25.0), "a scroll area");
    assert!(ui.interactive_at(205.0, 25.0), "a cursor");
    assert!(!ui.interactive_at(265.0, 25.0), "a plain fill is chrome");
    assert!(!ui.interactive_at(150.0, 80.0), "the bare surface is chrome");
    assert!(!ui.interactive_at(f32::NAN, 10.0));
}

#[derive(Clone, Default)]
struct Shared(std::rc::Rc<std::cell::RefCell<Option<String>>>);

impl secant::Clipboard for Shared {
    fn read(&mut self) -> Option<String> {
        self.0.borrow().clone()
    }
    fn write(&mut self, text: String) {
        *self.0.borrow_mut() = Some(text);
    }
}

#[derive(Clone, Default)]
struct Pasted(Option<String>);

#[test]
fn handlers_reach_the_clipboard() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(el().size(20.0, 20.0).fill(Tok::Raised).on_press(|act| act.clipboard().write("copied".into())))
            .child(el().size(20.0, 20.0).fill(Tok::Raised).on_press(|act| {
                let text = act.clipboard().read();
                act.update::<Pasted>(|p| p.0 = text);
            }))
    });
    let system = Shared::default();
    ui.set_clipboard(system.clone());
    ui.frame(100.0, 100.0, DT);
    for y in [10.0, 30.0] {
        ui.input(Input::PointerDown { x: 10.0, y });
        ui.input(Input::PointerUp { x: 10.0, y });
        ui.frame(100.0, 100.0, DT);
    }
    assert_eq!(system.0.borrow().as_deref(), Some("copied"), "the host's clipboard");
    assert_eq!(ui.read::<Pasted>().0.as_deref(), Some("copied"));
}

#[derive(Clone, Default)]
struct Open(bool);

#[test]
fn a_delayed_spring_waits_before_moving() {
    let mut ui = Ui::new(theme(), |cx| {
        let open = cx.read::<Open>().0;
        let x = if open { 100.0 } else { 0.0 };
        stack()
            .size(300.0, 100.0)
            .child(el().size(20.0, 20.0).offset(x, 0.0).fill(Tok::Raised).label("late").animate(motion::SMOOTH.delay(0.1)))
            .child(el().size(20.0, 20.0).offset(x, 40.0).fill(Tok::Raised).label("prompt").animate(motion::SMOOTH))
    });
    ui.frame(300.0, 100.0, DT);
    ui.provide(Open(true));
    let mut late_started = None;
    for frame in 1..=60 {
        ui.frame(300.0, 100.0, DT);
        let late = ui.rect_of("root/#0").unwrap()[0];
        let prompt = ui.rect_of("root/#1").unwrap()[0];
        if frame == 1 {
            assert!(prompt > 0.0, "an undelayed spring moves at once");
        }
        if late > 0.0 && late_started.is_none() {
            late_started = Some(frame);
        }
        assert!(ui.animating());
    }
    let started = late_started.expect("it moved eventually") as f32 * DT;
    assert!((0.1..0.1 + 2.0 * DT).contains(&started), "after its delay: {started}");
    ui.settle(300.0, 100.0, DT, 600);
    assert_eq!(ui.rect_of("root/#0").unwrap()[0], 100.0);
}

/// In promptly, out late: the delayed spring waits on the change that
/// follows a move made by an undelayed one.
#[test]
fn a_delayed_spring_after_a_prompt_one_still_waits() {
    let mut ui = Ui::new(theme(), |cx| {
        let open = cx.read::<Open>().0;
        let spring = if open { motion::SMOOTH } else { motion::SMOOTH.delay(0.1) };
        stack().size(300.0, 100.0).child(el().size(20.0, 20.0).offset(if open { 100.0 } else { 0.0 }, 0.0).fill(Tok::Raised).animate(spring))
    });
    ui.frame(300.0, 100.0, DT);
    ui.provide(Open(true));
    ui.settle(300.0, 100.0, DT, 600);
    assert_eq!(ui.rect_of("root/#0").unwrap()[0], 100.0);
    ui.provide(Open(false));
    for frame in 1..=10 {
        ui.frame(300.0, 100.0, DT);
        assert_eq!(ui.rect_of("root/#0").unwrap()[0], 100.0, "frame {frame}: still waiting out its delay");
    }
    ui.settle(300.0, 100.0, DT, 600);
    assert_eq!(ui.rect_of("root/#0").unwrap()[0], 0.0);
}

/// Text on a surface that is still dark while its spring takes it light
/// keeps an ink for the dark it shows, until the surface has lightened.
#[test]
fn inks_follow_the_surface_as_it_is_shown_while_it_moves() {
    let mut ui = Ui::new(theme(), |cx| {
        let open = cx.read::<Open>().0;
        let surface = if open { Paint::Raw(Oklch::new(0.97, 0.0, 0.0), 1.0) } else { Paint::Raw(Oklch::new(0.08, 0.0, 0.0), 1.0) };
        stack().size(200.0, 100.0).child(
            el().size(200.0, 100.0).fill(surface).animate(motion::SMOOTH.delay(0.1)).child(text("Label").label("Label")),
        )
    });
    let ink_l = |ui: &Ui| {
        let tree = ui.tree_json();
        let hex = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Label").unwrap()["ink"].as_str().unwrap().to_string();
        let v = u32::from_str_radix(hex.trim_start_matches('#').get(0..6).unwrap(), 16).unwrap();
        Oklch::from_srgb((v >> 16) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0).l
    };
    ui.frame(200.0, 100.0, DT);
    assert!(ink_l(&ui) > 0.7, "light text on the dark surface");
    ui.provide(Open(true));
    for frame in 1..=6 {
        ui.frame(200.0, 100.0, DT);
        assert!(ink_l(&ui) > 0.7, "frame {frame}: the surface is still dark, the text stays light");
    }
    ui.settle(200.0, 100.0, DT, 600);
    assert!(ink_l(&ui) < 0.5, "dark text once the surface is light");
}

#[derive(Clone, Default)]
struct Hide(bool);

#[test]
fn cycles_repeat_from_the_clock_without_rebuilding() {
    use secant::motion::Cycle;
    let mut ui = Ui::new(theme(), |cx| {
        let hide = cx.read::<Hide>().0;
        let y = if hide { 500.0 } else { 0.0 };
        stack()
            .size(200.0, 100.0)
            .clip()
            .child(el().size(20.0, 20.0).offset(10.0, y).fill(Paint::rgb8(255, 0, 0)).cycle(Cycle::Spin { period: 1.0 }))
            .child(el().size(20.0, 20.0).offset(40.0, y).fill(Paint::rgb8(0, 255, 0)).cycle(Cycle::Pulse { period: 1.0, low: 0.2 }))
            .child(el().size(20.0, 20.0).offset(70.0, y).fill(Paint::rgb8(0, 0, 255)).cycle(Cycle::Sweep { period: 1.0, distance: 100.0 }).child(el().size(5.0, 5.0).fill(Paint::rgb8(9, 9, 9))))
    });
    ui.frame_at(200.0, 100.0, 0.0);
    let builds = ui.stats().builds;
    let sample = |ui: &Ui| {
        let q = |c: [f32; 4]| *ui.scene().quads().find(|q| q.color[..3] == c[..3] || q.color[3] < 1.0 && q.color[1] > 0.0).unwrap_or_else(|| panic!("{c:?}"));
        let spin = ui.scene().quads().find(|q| q.color == [1.0, 0.0, 0.0, 1.0]).unwrap().xf;
        let pulse = ui.scene().quads().find(|q| q.color[0] == 0.0 && q.color[1] > 0.0 && q.color[2] == 0.0).unwrap().color[3];
        let sweep = ui.scene().quads().find(|q| q.color == [0.0, 0.0, 1.0, 1.0]).unwrap().rect[0];
        let _ = q;
        (spin, pulse, sweep)
    };
    let (spin0, pulse0, sweep0) = sample(&ui);
    assert!(spin0.is_identity());
    assert_eq!((pulse0, sweep0), (1.0, 70.0));
    assert!(ui.animating(), "a visible cycle keeps frames coming");
    ui.frame_at(200.0, 100.0, 0.25);
    let (spin, pulse, sweep) = sample(&ui);
    let p = spin.apply([30.0, 10.0]);
    assert!((p[0] - 20.0).abs() < 1e-3 && (p[1] - 20.0).abs() < 1e-3, "a quarter turn about the center: {p:?}");
    assert!((pulse - 0.6).abs() < 1e-3, "{pulse}");
    assert_eq!(sweep, 95.0);
    let inner = ui.scene().quads().find(|q| q.color == [9.0 / 255.0, 9.0 / 255.0, 9.0 / 255.0, 1.0]).unwrap().rect[0];
    assert_eq!(inner, 95.0, "its contents sweep with it");
    ui.frame_at(200.0, 100.0, 1.5);
    let (_, pulse, sweep) = sample(&ui);
    assert!((pulse - 0.2).abs() < 1e-3);
    assert_eq!(sweep, 120.0);
    assert_eq!(ui.stats().builds, builds, "no rebuilds");
    // Clipped out of sight, they let the host sleep.
    ui.provide(Hide(true));
    ui.frame_at(200.0, 100.0, 2.0);
    ui.frame_at(200.0, 100.0, 2.1);
    assert!(!ui.animating());
}

/// A cycle started at a time of its own runs its phase from then: a sweep
/// begun at 0.3 s is at its start at 0.3 s, whatever the clock's beat.
#[test]
fn a_cycle_from_an_origin_starts_there() {
    use secant::motion::Cycle;
    let mut ui = Ui::new(theme(), |_| {
        stack().size(200.0, 100.0).child(el().size(20.0, 20.0).offset(10.0, 0.0).fill(Paint::rgb8(0, 0, 255)).cycle_from(Cycle::Sweep { period: 1.0, distance: 100.0 }, 0.3))
    });
    let x = |ui: &Ui| ui.scene().quads().find(|q| q.color == [0.0, 0.0, 1.0, 1.0]).unwrap().rect[0];
    ui.frame_at(200.0, 100.0, 0.3);
    assert_eq!(x(&ui), 10.0, "at its origin, the sweep's start");
    ui.frame_at(200.0, 100.0, 0.55);
    assert_eq!(x(&ui), 35.0, "a quarter period on");
}

#[test]
fn a_restyle_that_changes_layout_is_diagnosed() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(el().size(20.0, 20.0).fill(Tok::Raised).label("grows").hover(|e| e.width(40.0)))
            .child(el().size(20.0, 20.0).fill(Tok::Raised).label("fine").hover(|e| e.fill(Tok::Sunken).opacity(0.5)))
    });
    ui.frame(100.0, 100.0, DT);
    let found: Vec<_> = ui.diagnostics().iter().filter(|d| d.contains("restyle")).collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`.hover(..)`") && found[0].contains("changes its size") && found[0].contains("root/#0"));
}

/// With Reduce Motion on, a spring still fades but moves nothing: a box
/// whose place and transform change is there on the next frame, while its
/// opacity takes its time.
#[test]
fn with_less_motion_things_arrive_at_once_but_still_fade() {
    let view = |cx: &mut Cx| {
        let open = cx.read::<Open>().0;
        let still = cx.reduced_motion();
        stack().size(300.0, 100.0).child(
            el().size(20.0, 20.0)
                .offset(if open { 100.0 } else { 0.0 }, 0.0)
                .translate(if open { 0.0 } else { 30.0 }, 0.0)
                .opacity(if open { 1.0 } else { 0.0 })
                .label(if still { "still" } else { "moving" })
                .fill(Tok::Raised)
                .animate(motion::SMOOTH),
        )
    };
    let opacity = |ui: &Ui| {
        let tree = ui.tree_json();
        tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "still" || n["label"] == "moving").unwrap()["opacity"].as_f64().unwrap()
    };
    for still in [false, true] {
        let mut ui = Ui::new(theme(), view);
        ui.set_reduced_motion(still);
        ui.frame(300.0, 100.0, DT);
        assert_eq!(ui.find_label(if still { "still" } else { "moving" }).is_some(), true, "views read the setting");
        ui.provide(Open(true));
        ui.frame(300.0, 100.0, DT);
        ui.frame(300.0, 100.0, DT);
        let x = ui.rect_of("root/#0").unwrap()[0];
        let shown = opacity(&ui);
        if still {
            assert_eq!(x, 100.0, "the place lands at once");
            assert!(shown > 0.0 && shown < 0.9, "the fade still travels: {shown}");
        } else {
            assert!(x < 60.0, "without the setting it travels: {x}");
        }
        ui.settle(300.0, 100.0, DT, 600);
        assert_eq!(ui.rect_of("root/#0").unwrap()[0], 100.0);
    }
}

/// A focus handler can tell keyboard focus from a pointer press:
/// `Act::focus_visible` is true when Tab brought focus in, false when a
/// click did.
#[test]
fn a_focus_handler_tells_keyboard_focus_from_a_click() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen: Rc<RefCell<Vec<(bool, bool)>>> = Rc::default();
    let log = seen.clone();
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.2, 0.5, 250.0), appearance: Appearance::Dark }, move |_| {
        let log = log.clone();
        column().fill_width().fill_height().child(
            el().size(80.0, 30.0).label("target").focusable().on_press(|_| {}).on_focus_change(move |act, inside| log.borrow_mut().push((inside, act.focus_visible()))),
        )
    });
    ui.frame(200.0, 100.0, 0.0);
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 100.0, 0.0);
    assert_eq!(*seen.borrow(), [(true, true)], "Tab brought focus in: visible");
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 100.0, 0.0);
    seen.borrow_mut().clear();
    // Away (Tab wraps back, or leaves): then a click brings it in.
    ui.input(Input::PointerDown { x: 190.0, y: 90.0 });
    ui.input(Input::PointerUp { x: 190.0, y: 90.0 });
    ui.frame(200.0, 100.0, 0.0);
    seen.borrow_mut().clear();
    ui.input(Input::PointerMove { x: 40.0, y: 15.0 });
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    ui.input(Input::PointerUp { x: 40.0, y: 15.0 });
    ui.frame(200.0, 100.0, 0.0);
    assert_eq!(seen.borrow().last(), Some(&(true, false)), "a click brought it in: not visible ({:?})", seen.borrow());
}

/// `.animate_look(..)` eases the look and lands the box: moved by layout,
/// the element is at its new place the same frame, while its fill still
/// travels.
#[test]
fn animate_look_moves_the_box_at_once_and_eases_the_look() {
    #[derive(Clone, Default)]
    struct Down(bool);
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.2, 0.5, 250.0), appearance: Appearance::Dark }, |cx| {
        let down = cx.read::<Down>().0;
        column().fill_width().fill_height().child(el().height(if down { 40.0 } else { 0.0 })).child(
            el().size(50.0, 20.0).label("box").fill(if down { Paint::rgb8(255, 0, 0) } else { Paint::rgb8(0, 0, 255) }).animate_look(motion::SMOOTH),
        )
    });
    ui.frame(100.0, 100.0, 1.0 / 60.0);
    ui.update::<Down>(|d| d.0 = true);
    ui.frame(100.0, 100.0, 1.0 / 60.0);
    let tree = ui.tree_json();
    let n = tree["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "box").unwrap().clone();
    assert_eq!(ui.rect_of(n["path"].as_str().unwrap()).unwrap()[1], 40.0, "at its new place at once");
    assert_ne!(n["fill"], "#ff0000", "its fill still on its way: {n}");
}

/// What has focus, by label, from the tree.
fn focused_label(ui: &Ui) -> Option<String> {
    let tree = ui.tree_json();
    tree["nodes"].as_array().unwrap().iter().find(|n| n["focused"] == true).and_then(|n| n["label"].as_str()).map(str::to_string)
}

/// `.on_press_down(..)` acts as the button goes down and keeps the press:
/// the row around it hears nothing (no pointer-down, no press, no focus),
/// the down is the UI's and the release the host's.
#[test]
fn a_press_down_control_acts_on_the_down_and_keeps_the_press() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let l = log.clone();
    let mut ui = Ui::new(theme(), move |_| {
        let (a, b, c) = (l.clone(), l.clone(), l.clone());
        column().fill_width().fill_height().child(
            row()
                .size(160.0, 30.0)
                .label("row")
                .focus_on_press()
                .on_pointer_down(move |_, _| a.borrow_mut().push("row down"))
                .on_press_through(move |_| b.borrow_mut().push("row press"))
                .child(el().grow())
                .child(el().size(20.0, 20.0).label("close").on_press_down(move |_| c.borrow_mut().push("close"))),
        )
    });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::PointerMove { x: 150.0, y: 15.0 });
    let down = ui.input(Input::PointerDown { x: 150.0, y: 15.0 });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(*log.borrow(), ["close"], "acted on the down, and the row heard nothing");
    let up = ui.input(Input::PointerUp { x: 150.0, y: 15.0 });
    ui.frame(200.0, 200.0, DT);
    assert_eq!((down, up), (Handled::Yes, Handled::No), "the down is taken, the release left to the host");
    assert_eq!(*log.borrow(), ["close"], "nor its release");
    assert_eq!(focused_label(&ui), None, "the row did not take focus");
    // The row itself still hears its own presses.
    ui.input(Input::PointerDown { x: 20.0, y: 15.0 });
    ui.input(Input::PointerUp { x: 20.0, y: 15.0 });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(*log.borrow(), ["close", "row down", "row press"]);
}

/// `.focus_on_press()`: a click or a secondary click focuses the row, Tab
/// passes rows by, and Tab from a focused row goes on from where it sits.
#[test]
fn focus_on_press_focuses_by_pointer_but_tab_passes_it_by() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .fill_width()
            .fill_height()
            .child(el().size(100.0, 20.0).label("first").focusable().on_press(|_| {}))
            .child(el().size(100.0, 20.0).label("row a").focus_on_press().on_press(|_| {}))
            .child(el().size(100.0, 20.0).label("row b").focus_on_press().on_press(|_| {}))
            .child(el().size(100.0, 20.0).label("last").focusable().on_press(|_| {}))
    });
    ui.frame(200.0, 200.0, DT);
    tab(&mut ui);
    assert_eq!(focused_label(&ui).as_deref(), Some("first"));
    tab(&mut ui);
    assert_eq!(focused_label(&ui).as_deref(), Some("last"), "Tab passed the rows by");
    ui.input(Input::PointerDown { x: 50.0, y: 30.0 });
    ui.input(Input::PointerUp { x: 50.0, y: 30.0 });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(focused_label(&ui).as_deref(), Some("row a"), "a click focused the row");
    let secondary = |down| Input::PointerButton { x: 50.0, y: 50.0, button: Button::Secondary, down, clicks: 1, modifiers: Modifiers::NONE };
    ui.input(secondary(true));
    ui.input(secondary(false));
    ui.frame(200.0, 200.0, DT);
    assert_eq!(focused_label(&ui).as_deref(), Some("row b"), "a secondary click focused the row");
    tab(&mut ui);
    assert_eq!(focused_label(&ui).as_deref(), Some("last"), "Tab went on from the row");
    // A secondary click on nothing leaves focus be.
    let bare = |down| Input::PointerButton { x: 150.0, y: 150.0, button: Button::Secondary, down, clicks: 1, modifiers: Modifiers::NONE };
    ui.input(bare(true));
    ui.input(bare(false));
    ui.frame(200.0, 200.0, DT);
    assert_eq!(focused_label(&ui).as_deref(), Some("last"));
}

/// An element that only focuses on press (a sidebar landmark) takes the
/// focus but not the press: the host hears it as not taken, going down or
/// coming up, and a window drag zone around it still moves the window.
#[test]
fn a_focus_on_press_area_leaves_the_press_to_the_host() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .fill_width()
            .fill_height()
            .window_drag()
            .child(column().size(100.0, 100.0).label("pane").focus_on_press().child(el().size(100.0, 20.0).label("row").focus_on_press().on_press(|_| {})))
    });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.input(Input::PointerDown { x: 50.0, y: 60.0 }), Handled::No, "the down is the host's");
    assert_eq!(ui.input(Input::PointerUp { x: 50.0, y: 60.0 }), Handled::No, "the up is the host's");
    ui.frame(200.0, 200.0, DT);
    assert_eq!(focused_label(&ui).as_deref(), Some("pane"), "and it took the focus");
    assert!(!ui.interactive_at(50.0, 60.0) && ui.window_drag_at(50.0, 60.0), "a window drag zone still");
    assert_eq!(ui.input(Input::PointerDown { x: 50.0, y: 10.0 }), Handled::Yes, "a row in it takes its press");
    ui.input(Input::PointerUp { x: 50.0, y: 10.0 });
}

/// `act.by_pointer()` tells a pointer's press from the keyboard's (and
/// assistive technology's), so a control that acts on the down can still
/// answer every other press.
#[test]
fn a_press_handler_tells_the_pointer_from_the_keyboard() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = seen.clone();
    let mut ui = Ui::new(theme(), move |_| {
        let log = log.clone();
        column().child(el().size(80.0, 30.0).label("b").focusable().on_press(move |act| log.borrow_mut().push(act.by_pointer())))
    });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    ui.input(Input::PointerUp { x: 40.0, y: 15.0 });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(*seen.borrow(), [true, false], "a click, then Enter");
}

/// `ui.press_on_drag_source()`: true from the button going down on a drag
/// source until it comes up, dragged or not; never for other presses.
#[test]
fn a_host_can_ask_whether_a_press_holds_a_drag_source() {
    #[derive(Clone)]
    struct Card;
    let mut ui = Ui::new(theme(), |_| {
        column().child(el().size(80.0, 30.0).label("card").fill(Tok::Raised).draggable(Card)).child(el().size(80.0, 30.0).label("plain").on_press(|_| {}))
    });
    ui.frame(200.0, 200.0, DT);
    assert!(!ui.press_on_drag_source());
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    assert!(ui.press_on_drag_source(), "held on the card");
    ui.input(Input::PointerMove { x: 40.0, y: 80.0 });
    ui.frame(200.0, 200.0, DT);
    assert!(ui.press_on_drag_source(), "dragging it");
    ui.input(Input::PointerUp { x: 40.0, y: 80.0 });
    ui.frame(200.0, 200.0, DT);
    assert!(!ui.press_on_drag_source(), "let go");
    ui.input(Input::PointerDown { x: 40.0, y: 45.0 });
    assert!(!ui.press_on_drag_source(), "a plain press");
    ui.input(Input::PointerUp { x: 40.0, y: 45.0 });
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    ui.input(Input::PointerUp { x: 40.0, y: 15.0 });
    assert!(!ui.press_on_drag_source(), "a click on the card that never dragged");
}

/// `act.no_drag()` from a down handler: that press never becomes a drag
/// (a favourite's ⌘-press is a gesture of its own), and the next one can.
#[test]
fn a_down_handler_can_keep_its_press_from_dragging() {
    #[derive(Clone)]
    struct Card;
    #[derive(Clone, Default)]
    struct Got(u32);
    let mut ui = Ui::new(theme(), |_| {
        column().fill_width().fill_height().child(
            el().size(80.0, 30.0)
                .label("card")
                .fill(Tok::Raised)
                .draggable(Card)
                .on_pointer_down(|act, p| {
                    if p.modifiers.cmd {
                        act.no_drag();
                    }
                }),
        )
        .child(el().size(80.0, 60.0).label("bin").fill(Tok::Raised).on_drop::<Card>(|act, _, _| act.update::<Got>(|g| g.0 += 1)))
    });
    ui.provide(Got::default());
    ui.frame(200.0, 200.0, DT);
    let cmd = Modifiers { cmd: true, ..Modifiers::NONE };
    let press = |ui: &mut Ui, modifiers: Modifiers| {
        ui.input(Input::PointerButton { x: 40.0, y: 15.0, button: Button::Primary, down: true, clicks: 1, modifiers });
        ui.frame(200.0, 200.0, DT);
        for y in [30.0, 50.0, 60.0] {
            ui.input(Input::PointerMove { x: 40.0, y });
            ui.frame(200.0, 200.0, DT);
        }
        let dragging = ui.press_on_drag_source();
        ui.input(Input::PointerButton { x: 40.0, y: 60.0, button: Button::Primary, down: false, clicks: 1, modifiers });
        ui.frame(200.0, 200.0, DT);
        dragging
    };
    assert!(!press(&mut ui, cmd), "a ⌘-press never drags");
    assert_eq!(ui.read::<Got>().0, 0, "nothing dropped");
    assert!(press(&mut ui, Modifiers::NONE), "a plain press drags");
    assert_eq!(ui.read::<Got>().0, 1, "and drops");
    // Turned off after a move already lifted it, the drag is cancelled.
    ui.input(Input::PointerButton { x: 40.0, y: 15.0, button: Button::Primary, down: true, clicks: 1, modifiers: cmd });
    ui.input(Input::PointerMove { x: 40.0, y: 60.0 });
    ui.frame(200.0, 200.0, DT);
    assert!(!ui.press_on_drag_source(), "a drag lifted before the handler ran is cancelled");
    ui.input(Input::PointerButton { x: 40.0, y: 60.0, button: Button::Primary, down: false, clicks: 1, modifiers: cmd });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.read::<Got>().0, 1, "and drops nothing");
}

/// `act.pressed_at()`: where the pointer pressed, for a press made with it
/// (on the down for `on_press_down`, the release for `on_press`), so a
/// control can hang something from the point; `None` from the keyboard.
#[test]
fn a_press_handler_knows_where_the_pointer_pressed() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen: Rc<RefCell<Vec<(&str, Option<(f32, f32)>)>>> = Rc::default();
    let log = seen.clone();
    let mut ui = Ui::new(theme(), move |_| {
        let (a, b, c) = (log.clone(), log.clone(), log.clone());
        column()
            .child(el().size(80.0, 30.0).label("down").on_press_down(move |act| a.borrow_mut().push(("down", act.pressed_at()))).on_press(move |act| b.borrow_mut().push(("keys", act.pressed_at()))))
            .child(el().size(80.0, 30.0).label("up").focusable().on_press(move |act| c.borrow_mut().push(("up", act.pressed_at()))))
    });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::PointerDown { x: 12.0, y: 7.0 });
    ui.input(Input::PointerUp { x: 12.0, y: 7.0 });
    ui.input(Input::PointerDown { x: 30.0, y: 40.0 });
    ui.input(Input::PointerUp { x: 31.0, y: 41.0 });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(*seen.borrow(), vec![("down", Some((12.0, 7.0))), ("up", Some((31.0, 41.0))), ("up", None)]);
}

/// `ui.rect_of_key(key)`: the first keyed element's box, without the tree.
#[test]
fn a_host_finds_a_box_by_its_key() {
    let mut ui = Ui::new(theme(), |_| column().child(el().height(12.0)).child(row().padding_xy(5.0, 3.0).child(el().key("body").size(50.0, 20.0))));
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.rect_of_key("body"), Some([5.0, 15.0, 50.0, 20.0]));
    assert_eq!(ui.rect_of_key("nothing"), None);
}

/// `ui.rect_of_key_in(parent, key)`: the key looked up only inside the
/// first element keyed `parent`, so two parts' "back" never collide.
#[test]
fn a_host_finds_a_box_by_its_key_inside_a_part() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(row().key("bar").child(el().key("back").size(10.0, 10.0)))
            .child(row().key("command").padding_xy(20.0, 0.0).child(el().key("deep").child(el().key("back").size(30.0, 10.0))))
            .child(el().key("loose").size(5.0, 5.0))
    });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.rect_of_key("back"), Some([0.0, 0.0, 10.0, 10.0]), "unscoped: the first");
    assert_eq!(ui.rect_of_key_in("command", "back"), Some([20.0, 10.0, 30.0, 10.0]), "nested any depth inside");
    assert_eq!(ui.rect_of_key_in("bar", "back"), Some([0.0, 0.0, 10.0, 10.0]));
    assert_eq!(ui.rect_of_key_in("bar", "loose"), None, "not outside it");
    assert_eq!(ui.rect_of_key_in("command", "command"), None, "not the parent itself");
    assert_eq!(ui.rect_of_key_in("nothing", "back"), None);
}

#[test]
fn keyed_geometry_tracks_tree_replacements_of_the_same_size() {
    let mut ui = Ui::new(theme(), |cx| {
        let swap = cx.state("swap", || false);
        let key = if swap.get(cx) { "second" } else { "first" };
        column().child(el().key(key).size(30.0, 20.0).on_press(move |act| swap.set(act, true)))
    });
    ui.frame(200.0, 200.0, DT);
    assert!(ui.rect_of_key("first").is_some());
    assert!(ui.rect_of_key("second").is_none());
    ui.input(Input::PointerDown { x: 10.0, y: 10.0 });
    ui.input(Input::PointerUp { x: 10.0, y: 10.0 });
    ui.frame(200.0, 200.0, DT);
    assert!(ui.rect_of_key("first").is_none());
    assert!(ui.rect_of_key("second").is_some());
}

/// A host focuses an element by its key (never its label) from outside
/// any handler, or a handler does with `act.focus_key`; a field focused so
/// has its whole text selected, ready to be typed over.
#[test]
fn a_host_or_handler_focuses_by_key_and_a_field_selects_all() {
    let mut ui = Ui::new(theme(), |cx| {
        let words = cx.state("words", || "example.com".to_string());
        column()
            .child(el().key("open").size(40.0, 20.0).label("Open").focusable().on_press(|act| act.focus_key("address")))
            .child(field(words).key("address").label("Search or enter address").width(150.0))
            .child(el().key("other").size(40.0, 20.0).label("address").focusable())
    });
    ui.frame(200.0, 200.0, DT);
    assert!(!ui.focus_key("nothing"), "no such key");
    assert!(ui.focus_key("address"), "found by key");
    ui.frame(200.0, 200.0, DT);
    let focused = |ui: &Ui| ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["path"].as_str().unwrap().to_string());
    assert!(focused(&ui).is_some_and(|p| p.ends_with("/address")), "the field, not the element labelled address: {:?}", focused(&ui));
    ui.input(Input::Commit { text: "x".into() });
    ui.frame(200.0, 200.0, DT);
    assert!(ui.tree_json()["nodes"].as_array().unwrap().iter().any(|n| n["full_text"] == "x" || n["text"] == "x"), "typing replaced the whole text");
    // From a handler.
    ui.focus_key("open");
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 200.0, DT);
    ui.frame(200.0, 200.0, DT);
    assert!(focused(&ui).is_some_and(|p| p.ends_with("/address")), "act.focus_key moved it: {:?}", focused(&ui));
}

/// A field tells its handler the whole new text after every edit, and not
/// when the app sets its value.
#[test]
fn a_field_reports_every_edit() {
    #[derive(Clone, Default)]
    struct Heard(Vec<String>);
    let mut ui = Ui::new(theme(), |cx| {
        let words = cx.state("words", String::new);
        column().child(field(words).key("f").label("f").width(150.0).on_edit(|act, text| {
            let text = text.to_string();
            act.update::<Heard>(|h| h.0.push(text))
        }))
    });
    ui.provide(Heard::default());
    ui.frame(200.0, 200.0, DT);
    ui.focus_key("f");
    for t in ["o", "k"] {
        ui.input(Input::Commit { text: t.into() });
        ui.frame(200.0, 200.0, DT);
    }
    ui.input(Input::KeyDown { key: Key::Backspace, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.read::<Heard>().0, vec!["o", "ok", "o"]);
}

/// Typing the letter that an autocomplete had filled in and selected
/// changes no text, but it is what the person typed.
#[test]
fn a_field_reports_typing_what_was_filled_in() {
    #[derive(Clone, Default)]
    struct Heard(Vec<String>);
    let mut ui = Ui::new(theme(), |cx| {
        let words = cx.state("words", String::new);
        column().child(field(words).key("f").label("f").width(150.0).on_edit(move |act, text| {
            let typed = text.to_string();
            act.update::<Heard>(|h| h.0.push(typed));
            if text == "ky" {
                words.set(act, "kyo".to_string());
                act.select("f", 2, 3);
            }
        }))
    });
    ui.provide(Heard::default());
    ui.frame(200.0, 200.0, DT);
    ui.focus_key("f");
    for t in ["ky", "o"] {
        ui.input(Input::Commit { text: t.into() });
        ui.frame(200.0, 200.0, DT);
        ui.frame(200.0, 200.0, DT);
    }
    ui.input(Input::KeyDown { key: Key::Left, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.read::<Heard>().0, vec!["ky", "kyo"], "moving the caret is no edit");
}

/// The host's keyboard follows the theme around the field.
#[test]
fn a_field_has_the_theme_of_its_scope() {
    let other = secant::theme::Theme::resolve(ThemeSpec { appearance: Appearance::Dark, ..theme() });
    let mut ui = Ui::new(ThemeSpec { appearance: Appearance::Light, ..theme() }, move |cx| {
        let (one, two) = (cx.state("one", String::new), cx.state("two", String::new));
        column().child(field(one).key("one").label("one").width(150.0)).child(row().theme(&other).child(field(two).key("two").label("two").width(150.0)))
    });
    for (key, wants) in [("one", Appearance::Light), ("two", Appearance::Dark)] {
        ui.frame(200.0, 200.0, DT);
        ui.focus_key(key);
        ui.frame(200.0, 200.0, DT);
        assert_eq!(ui.focused_field_theme().spec.appearance, wants);
    }
}

/// A drag tells its source when it lifts (once), and its moves and its
/// drop leave the pointer to the host.
#[test]
fn a_drag_says_when_it_lifts_and_leaves_its_moves_to_the_host() {
    #[derive(Clone)]
    struct Card;
    #[derive(Clone, Default)]
    struct Lifts(u32);
    let mut ui = Ui::new(theme(), |_| {
        column()
            .fill_width()
            .fill_height()
            .child(el().size(80.0, 30.0).label("card").fill(Tok::Raised).draggable(Card).on_lift(|act| act.update::<Lifts>(|l| l.0 += 1)))
            .child(el().size(80.0, 60.0).label("bin").fill(Tok::Raised).on_drop::<Card>(|_, _, _| {}))
    });
    ui.provide(Lifts::default());
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::PointerButton { x: 40.0, y: 15.0, button: Button::Primary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(200.0, 200.0, DT);
    ui.input(Input::PointerMove { x: 40.0, y: 17.0 });
    ui.frame(200.0, 200.0, DT);
    assert_eq!(ui.read::<Lifts>().0, 0, "not past the threshold");
    let mut answers = Vec::new();
    for y in [30.0, 50.0, 60.0] {
        answers.push(ui.input(Input::PointerMove { x: 40.0, y }));
        ui.frame(200.0, 200.0, DT);
    }
    assert_eq!(ui.read::<Lifts>().0, 1, "lifted once");
    assert!(answers.iter().all(|&a| a == Handled::No), "moves not taken: {answers:?}");
    let up = ui.input(Input::PointerButton { x: 40.0, y: 60.0, button: Button::Primary, down: false, clicks: 1, modifiers: Modifiers::NONE });
    assert_eq!(up, Handled::No, "the drop not taken");
}
