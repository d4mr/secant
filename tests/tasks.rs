//! Tasks: work a view starts by name and reads as state (pending, a value
//! or an error), restarted when its key changes and stopped when its view
//! leaves the tree.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use secant::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
}

fn frame(ui: &mut Ui) {
    ui.frame(300.0, 200.0, DT);
}

fn shows(ui: &Ui, wanted: &str) -> bool {
    ui.tree_json()["nodes"].as_array().unwrap().iter().any(|n| n["text"] == wanted)
}

#[track_caller]
fn assert_shows(ui: &Ui, wanted: &str) {
    assert!(shows(ui, wanted), "no `{wanted}` in {}", ui.tree_json());
}

/// What the test knows of the futures a view started: it finishes them
/// from outside, and counts their starts, polls and drops.
#[derive(Clone, Default)]
struct Gate {
    value: Rc<RefCell<Option<Result<u32, String>>>>,
    waker: Rc<RefCell<Option<std::task::Waker>>>,
    starts: Rc<Cell<u32>>,
    polls: Rc<Cell<u32>>,
    drops: Rc<Cell<u32>>,
}

impl Gate {
    fn start(&self) -> Later {
        self.starts.set(self.starts.get() + 1);
        Later(self.clone())
    }

    /// Finish the running future, as whatever drives it would.
    fn finish(&self, value: Result<u32, String>) {
        *self.value.borrow_mut() = Some(value);
        self.wake();
    }

    fn wake(&self) {
        if let Some(waker) = self.waker.borrow().as_ref() {
            waker.wake_by_ref();
        }
    }

    fn counts(&self) -> (u32, u32, u32) {
        (self.starts.get(), self.polls.get(), self.drops.get())
    }
}

struct Later(Gate);

impl Future for Later {
    type Output = Result<u32, String>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.polls.set(self.0.polls.get() + 1);
        match self.0.value.borrow_mut().take() {
            Some(value) => Poll::Ready(value),
            None => {
                *self.0.waker.borrow_mut() = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl Drop for Later {
    fn drop(&mut self) {
        self.0.drops.set(self.0.drops.get() + 1);
    }
}

fn said(state: &TaskState<u32, String>) -> String {
    match state {
        TaskState::Pending => "pending".to_string(),
        TaskState::Value(value) => format!("value {value}"),
        TaskState::Error(error) => format!("error {error}"),
    }
}

/// What the views here are told from outside.
#[derive(Clone, Default, PartialEq)]
struct Query {
    key: u32,
    shown: bool,
    /// Read by the root only.
    knob: u32,
}

/// One task, keyed by the query, shown as text.
fn loader(gate: Gate) -> impl Fn(&mut Cx) -> El {
    move |cx| {
        let query = cx.read::<Query>();
        if !query.shown {
            return text("nothing");
        }
        let gate = gate.clone();
        cx.scope("loader", |cx| {
            let task: Task<u32, String> = cx.task("load", query.key, move |_| gate.start());
            text(task.read(cx, said))
        })
    }
}

fn shown(key: u32) -> Query {
    Query { key, shown: true, knob: 0 }
}

/// How often the host was asked for a frame.
fn host_calls(ui: &mut Ui) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    ui.set_wake_host(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    calls
}

#[test]
fn a_task_is_pending_until_its_future_finishes() {
    let gate = Gate::default();
    let mut ui = Ui::new(theme(), loader(gate.clone()));
    ui.provide(shown(1));
    let calls = host_calls(&mut ui);
    frame(&mut ui);
    assert_shows(&ui, "pending");
    assert_eq!(gate.counts(), (1, 1, 0), "started once and polled in its first frame");
    assert!(!ui.animating(), "nothing to do until it wakes");
    let builds = ui.stats().builds;
    frame(&mut ui);
    frame(&mut ui);
    assert_eq!((gate.counts(), ui.stats().builds), ((1, 1, 0), builds), "not polled, nothing built, while it sleeps");

    let before = calls.load(Ordering::SeqCst);
    gate.finish(Ok(7));
    assert_eq!(calls.load(Ordering::SeqCst), before + 1, "its waker asks the host for a frame");
    assert!(ui.animating(), "and the UI has work for it");
    frame(&mut ui);
    assert_shows(&ui, "value 7");
    assert_eq!(gate.counts(), (1, 2, 1), "polled once more, and dropped when done");
    assert!(!ui.animating());
    frame(&mut ui);
    assert_shows(&ui, "value 7");
    assert_eq!(gate.counts(), (1, 2, 1), "a finished task is not started again");
}

#[test]
fn a_future_that_is_ready_shows_in_its_first_frame() {
    let mut ui = Ui::new(theme(), |cx| {
        let task: Task<u32, String> = cx.task("ready", (), |_| async { Ok(3) });
        text(task.read(cx, said))
    });
    frame(&mut ui);
    assert_shows(&ui, "value 3");
    assert!(!ui.animating());
}

#[test]
fn a_task_that_fails_holds_its_error() {
    let gate = Gate::default();
    let mut ui = Ui::new(theme(), loader(gate.clone()));
    ui.provide(shown(1));
    frame(&mut ui);
    gate.finish(Err("offline".to_string()));
    frame(&mut ui);
    assert_shows(&ui, "error offline");
    let mut ui = Ui::new(theme(), |cx| {
        let task: Task<u32, &'static str> = cx.task("ready", (), |_| async { Err("no") });
        let state = task.get(cx);
        assert_eq!(state.value(), None);
        text(format!("{:?} {}", state.error(), state.is_pending()))
    });
    frame(&mut ui);
    assert_shows(&ui, "Some(\"no\") false");
}

#[test]
fn a_new_key_starts_the_work_again() {
    let gate = Gate::default();
    let mut ui = Ui::new(theme(), loader(gate.clone()));
    ui.provide(shown(1));
    frame(&mut ui);
    gate.finish(Ok(10));
    frame(&mut ui);
    assert_shows(&ui, "value 10");

    // A new key: what the old one produced is not shown for it.
    ui.update::<Query>(|q| q.key = 2);
    frame(&mut ui);
    assert_shows(&ui, "pending");
    assert_eq!(gate.counts(), (2, 3, 1));

    // Another before the second finished: that future is dropped unpolled
    // again, where it stands.
    ui.update::<Query>(|q| q.key = 3);
    frame(&mut ui);
    assert_shows(&ui, "pending");
    assert_eq!(gate.counts(), (3, 4, 2), "the second is dropped, the third started and polled");
    gate.finish(Ok(30));
    frame(&mut ui);
    assert_shows(&ui, "value 30");
    assert_eq!(gate.counts(), (3, 5, 3));

    // The same key again, and other builds: nothing starts.
    ui.update::<Query>(|q| q.knob += 1);
    frame(&mut ui);
    assert_shows(&ui, "value 30");
    assert_eq!(gate.counts(), (3, 5, 3));
}

#[test]
fn a_task_leaves_with_its_view() {
    let gate = Gate::default();
    let mut ui = Ui::new(theme(), loader(gate.clone()));
    ui.provide(shown(1));
    frame(&mut ui);
    assert_eq!(gate.counts(), (1, 1, 0));
    ui.update::<Query>(|q| q.shown = false);
    frame(&mut ui);
    assert_shows(&ui, "nothing");
    assert_eq!(gate.counts(), (1, 1, 1), "the future is dropped in the build that drops its view");
    // A late wake finds nothing to do.
    let builds = ui.stats().builds;
    gate.finish(Ok(1));
    frame(&mut ui);
    assert_eq!(ui.stats().builds, builds, "nothing reads it: nothing is built");
    assert_eq!(gate.counts(), (1, 1, 1));
    // The view comes back: the work starts from the beginning.
    *gate.value.borrow_mut() = None;
    ui.update::<Query>(|q| q.shown = true);
    frame(&mut ui);
    assert_shows(&ui, "pending");
    assert_eq!(gate.counts(), (2, 2, 1));
}

#[test]
fn a_wake_without_a_result_polls_once_and_stays_pending() {
    let gate = Gate::default();
    let mut ui = Ui::new(theme(), loader(gate.clone()));
    ui.provide(shown(1));
    let calls = host_calls(&mut ui);
    frame(&mut ui);
    let builds = ui.stats().builds;
    let before = calls.load(Ordering::SeqCst);
    // Three wakes before the frame they ask for: one request, one poll.
    gate.wake();
    gate.wake();
    gate.wake();
    assert_eq!(calls.load(Ordering::SeqCst), before + 1, "wakes before the frame join the first");
    frame(&mut ui);
    assert_eq!(gate.counts(), (1, 2, 0));
    assert_eq!(ui.stats().builds, builds, "still pending: nothing to build");
    assert!(!ui.animating());
    gate.wake();
    assert_eq!(calls.load(Ordering::SeqCst), before + 2, "after that frame a wake asks again");
    frame(&mut ui);
    assert_eq!(gate.counts(), (1, 3, 0));
}

/// A task in a memoized view: other builds leave it alone, and its result
/// runs the view that reads it.
#[test]
fn a_task_in_a_memo_runs_it_when_it_finishes() {
    let gate = Gate::default();
    let runs = Rc::new(Cell::new(0u32));
    let (g, r) = (gate.clone(), runs.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let knob = cx.read::<Query>().knob;
        let (g, r) = (g.clone(), r.clone());
        let panel = cx.memo("panel", (), move |cx, _| {
            r.set(r.get() + 1);
            let task: Task<u32, String> = cx.task("load", (), |_| g.start());
            column().child(text(task.read(cx, said))).child(text("beside"))
        });
        column().child(text(format!("knob {knob}"))).child(panel)
    });
    ui.provide(Query::default());
    frame(&mut ui);
    assert_shows(&ui, "pending");
    assert_eq!((runs.get(), gate.counts()), (1, (1, 1, 0)));
    for _ in 0..3 {
        ui.update::<Query>(|q| q.knob += 1);
        frame(&mut ui);
    }
    assert_eq!((runs.get(), gate.counts()), (1, (1, 1, 0)), "the memo is reused and its task goes on");
    gate.finish(Ok(5));
    frame(&mut ui);
    assert_shows(&ui, "value 5");
    assert_eq!((runs.get(), gate.counts()), (2, (1, 2, 1)));
    ui.update::<Query>(|q| q.knob += 1);
    frame(&mut ui);
    assert_shows(&ui, "value 5");
    assert_eq!(runs.get(), 2);
}

/// A task is named in its scope, as a state is: two views, and a view and
/// a component inside it, may use one name.
#[test]
fn tasks_are_named_in_their_scope() {
    let (a, b, c) = (Gate::default(), Gate::default(), Gate::default());
    let gates = (a.clone(), b.clone(), c.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let (a, b, c) = gates.clone();
        let one = cx.scope("one", |cx| {
            let task: Task<u32, String> = cx.task("load", (), |_| a.start());
            let inner = cx.component("badge", |cx| {
                let task: Task<u32, String> = cx.task("load", (), |_| c.start());
                text(format!("badge {}", task.read(cx, said)))
            });
            column().child(text(format!("one {}", task.read(cx, said)))).child(inner)
        });
        let two = cx.scope("two", |cx| {
            let task: Task<u32, String> = cx.task("load", (), |_| b.start());
            text(format!("two {}", task.read(cx, said)))
        });
        column().child(one).child(two)
    });
    frame(&mut ui);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    b.finish(Ok(2));
    frame(&mut ui);
    c.finish(Err("c".into()));
    frame(&mut ui);
    assert_shows(&ui, "one pending");
    assert_shows(&ui, "two value 2");
    assert_shows(&ui, "badge error c");
    a.finish(Ok(1));
    frame(&mut ui);
    assert_shows(&ui, "one value 1");
}

/// A handler reads a task as it reads a state.
#[test]
fn a_handler_reads_a_task() {
    #[derive(Clone, Default)]
    struct Seen(Vec<String>);
    let gate = Gate::default();
    let g = gate.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let task: Task<u32, String> = cx.task("load", (), |_| g.start());
        el().size(50.0, 50.0).label("ask").on_press(move |act| {
            let now = said(&task.get(act));
            act.update::<Seen>(|seen| seen.0.push(now));
        })
    });
    ui.provide(Seen::default());
    let press = |ui: &mut Ui| {
        ui.input(Input::PointerDown { x: 10.0, y: 10.0 });
        ui.input(Input::PointerUp { x: 10.0, y: 10.0 });
        frame(ui);
    };
    frame(&mut ui);
    press(&mut ui);
    gate.finish(Ok(4));
    frame(&mut ui);
    press(&mut ui);
    assert_eq!(ui.read::<Seen>().0, ["pending", "value 4"]);
}

/// Run frames until `done`, as a host woken by the task would.
#[track_caller]
fn frames_until(ui: &mut Ui, what: &str, done: impl Fn(&Ui) -> bool) {
    let started = Instant::now();
    while !done(ui) {
        assert!(started.elapsed() < Duration::from_secs(20), "waited too long for {what}: {}", ui.tree_json());
        std::thread::sleep(Duration::from_millis(2));
        frame(ui);
    }
}

#[track_caller]
fn wait_for(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn work_on_a_thread_is_read_when_it_is_done() {
    let (go, wait) = mpsc::channel::<u32>();
    let wait = Arc::new(std::sync::Mutex::new(wait));
    let ui_thread = std::thread::current().id();
    let mut ui = Ui::new(theme(), move |cx| {
        let wait = wait.clone();
        let task: Task<u32, String> = cx.task_on_thread("sum", (), move |_| {
            assert_ne!(std::thread::current().id(), ui_thread, "off the UI's thread");
            let n = wait.lock().unwrap().recv().map_err(|e| e.to_string())?;
            Ok(n * 2)
        });
        text(task.read(cx, said))
    });
    let calls = host_calls(&mut ui);
    frame(&mut ui);
    assert_shows(&ui, "pending");
    frame(&mut ui);
    assert!(!ui.animating(), "nothing to do while the thread works");
    let before = calls.load(Ordering::SeqCst);
    go.send(21).unwrap();
    // The thread asks the host for a frame when it is done.
    wait_for("the host to be asked", || calls.load(Ordering::SeqCst) > before);
    assert!(ui.animating());
    frame(&mut ui);
    assert_shows(&ui, "value 42");
    assert!(!ui.animating());
}

#[test]
fn a_thread_is_told_when_its_view_leaves_or_its_key_changes() {
    let stopped = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(AtomicUsize::new(0));
    let (s, b) = (stopped.clone(), started.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let query = cx.read::<Query>();
        if !query.shown {
            return text("nothing");
        }
        let (s, b) = (s.clone(), b.clone());
        let key = query.key;
        let task: Task<u32, String> = cx.task_on_thread("spin", key, move |cancel| {
            b.fetch_add(1, Ordering::SeqCst);
            // Key 9 finishes at once; the others work until told to stop.
            while key != 9 && !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            s.fetch_add(1, Ordering::SeqCst);
            Ok(key)
        });
        text(task.read(cx, said))
    });
    ui.provide(shown(1));
    frame(&mut ui);
    wait_for("the first to start", || started.load(Ordering::SeqCst) == 1);
    assert_eq!(stopped.load(Ordering::SeqCst), 0);

    // A new key: the first is told, and what it returns is thrown away.
    ui.update::<Query>(|q| q.key = 2);
    frame(&mut ui);
    wait_for("the first to stop", || stopped.load(Ordering::SeqCst) == 1);
    wait_for("the second to start", || started.load(Ordering::SeqCst) == 2);
    for _ in 0..5 {
        frame(&mut ui);
    }
    assert_shows(&ui, "pending");

    // The view leaves: the second is told.
    ui.update::<Query>(|q| q.shown = false);
    frame(&mut ui);
    wait_for("the second to stop", || stopped.load(Ordering::SeqCst) == 2);
    for _ in 0..5 {
        frame(&mut ui);
    }
    assert_shows(&ui, "nothing");

    // Back, with a key that finishes.
    ui.update::<Query>(|q| *q = shown(9));
    frame(&mut ui);
    frames_until(&mut ui, "key 9", |ui| shows(ui, "value 9"));
    assert_eq!((started.load(Ordering::SeqCst), stopped.load(Ordering::SeqCst)), (3, 3));
}

/// Dropping the `Ui` stops what its views started.
#[test]
fn work_stops_with_the_ui() {
    let gate = Gate::default();
    let cancelled = Arc::new(AtomicBool::new(false));
    let (g, c) = (gate.clone(), cancelled.clone());
    let mut ui = Ui::new(theme(), move |cx| {
        let c = c.clone();
        let a: Task<u32, String> = cx.task("load", (), |_| g.start());
        let b: Task<u32, String> = cx.task_on_thread("spin", (), move |cancel| {
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            c.store(true, Ordering::SeqCst);
            Ok(0)
        });
        text(format!("{} {}", a.read(cx, said), b.read(cx, said)))
    });
    frame(&mut ui);
    assert_shows(&ui, "pending pending");
    drop(ui);
    assert_eq!(gate.counts(), (1, 1, 1));
    wait_for("the thread to be told", || cancelled.load(Ordering::SeqCst));
}

/// A panic in a thread's work leaves its task pending and the UI running.
#[test]
fn a_panic_on_a_thread_leaves_the_task_pending() {
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    let mut ui = Ui::new(theme(), move |cx| {
        let d = d.clone();
        let task: Task<u32, String> = cx.task_on_thread("bad", (), move |_| {
            struct Mark(Arc<AtomicBool>);
            impl Drop for Mark {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _mark = Mark(d);
            std::panic::resume_unwind(Box::new("task failed"));
        });
        text(task.read(cx, said))
    });
    frame(&mut ui);
    wait_for("the panic", || done.load(Ordering::SeqCst));
    for _ in 0..5 {
        frame(&mut ui);
    }
    assert_shows(&ui, "pending");
    assert!(!ui.animating());
}
