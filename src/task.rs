//! Work a view starts and reads as state.
//!
//! A view names a task as it names a state: `cx.task("results", query, ..)`.
//! The work starts the first time the task appears, and again whenever its
//! key changes; what it has produced so far is read with [`Task::get`]
//! (pending, a value, or an error), and the views that read it build again
//! when it finishes. When the view leaves the tree the task goes with it:
//! a future is dropped where it stands, a thread is told through its
//! [`Cancel`] and its result is thrown away.
//!
//! Secant has no executor and needs none. A future is polled on the UI's
//! thread at the start of a frame, only after its waker woke it, so
//! whatever drives it (a channel, the host's runtime, a timer) decides when
//! the host runs that frame. Work that blocks goes on a thread of its own
//! with [`Cx::task_on_thread`].

use std::any::Any;
use std::future::Future;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake};

use crate::store::{Cx, Dep, Reads, Store, slot_id};

/// What a task has produced so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskState<T, E> {
    /// Still running.
    #[default]
    Pending,
    /// It finished with this.
    Value(T),
    /// It failed with this.
    Error(E),
}

impl<T, E> TaskState<T, E> {
    /// Whether there is no answer yet.
    pub fn is_pending(&self) -> bool {
        matches!(self, TaskState::Pending)
    }

    /// The value, once there is one.
    pub fn value(&self) -> Option<&T> {
        match self {
            TaskState::Value(value) => Some(value),
            _ => None,
        }
    }

    /// The error, if it failed.
    pub fn error(&self) -> Option<&E> {
        match self {
            TaskState::Error(error) => Some(error),
            _ => None,
        }
    }
}

impl<T, E> From<Result<T, E>> for TaskState<T, E> {
    fn from(result: Result<T, E>) -> Self {
        match result {
            Ok(value) => TaskState::Value(value),
            Err(error) => TaskState::Error(error),
        }
    }
}

/// A handle to one named task. Copy it freely, as a [`State`](crate::State).
pub struct Task<T, E> {
    id: u64,
    marker: PhantomData<fn() -> (T, E)>,
}

impl<T, E> Clone for Task<T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> Copy for Task<T, E> {}

/// Two handles are equal when they name the same task.
impl<T, E> PartialEq for Task<T, E> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<T, E> Eq for Task<T, E> {}

impl<T, E> std::fmt::Debug for Task<T, E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Task({:x})", self.id)
    }
}

impl<T: 'static, E: 'static> Task<T, E> {
    /// What the task has produced so far. A view that reads it through its
    /// `Cx` builds again when the task finishes or starts over.
    pub fn get(self, from: &impl Reads) -> TaskState<T, E>
    where
        T: Clone,
        E: Clone,
    {
        self.read(from, TaskState::clone)
    }

    /// [`Task::get`] without the copy: `read` sees the state where it is.
    pub fn read<R>(self, from: &impl Reads, read: impl FnOnce(&TaskState<T, E>) -> R) -> R {
        from.note(Dep::State(self.id));
        match from.store().get_ref::<Slot<T, E>>(self.id) {
            Some(slot) => read(&slot.state),
            // Its view is gone: nothing is running.
            None => read(&TaskState::Pending),
        }
    }
}

/// Told to a thread's work when its view has left the tree or its key has
/// changed: nobody will read what it produces, so it may as well stop.
#[derive(Clone, Debug)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// Whether nobody needs the answer any more. Check it between steps.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Cancels a thread's work when the task that started it is dropped.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// What a task's state slot holds.
struct Slot<T, E> {
    /// What the running work was started for.
    key: Box<dyn Any>,
    state: TaskState<T, E>,
}

/// Wakes one task: marks it to be polled and asks the host for a frame.
struct TaskWake {
    woken: AtomicBool,
    ui: crate::Waker,
}

impl Wake for TaskWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        // One frame per wake at most: a second wake before it joins it.
        if !self.woken.swap(true, Ordering::AcqRel) {
            self.ui.nudge();
        }
    }
}

/// `Some(state)` once the work is done: a boxed `TaskState<T, E>`.
type PollFn = Box<dyn FnMut(&mut Context<'_>) -> Option<Box<dyn Any>>>;

struct Running {
    slot: u64,
    wake: Arc<TaskWake>,
    poll: PollFn,
    /// Writes the finished state into the slot, knowing its type.
    finish: fn(&mut Store, u64, Box<dyn Any>),
    /// Dropped with the task.
    _cancel: Option<CancelOnDrop>,
}

/// The work views started that has not finished.
#[derive(Default)]
pub(crate) struct Tasks {
    running: Vec<Running>,
}

impl Tasks {
    /// Drop (and so cancel) the tasks whose slot is gone.
    pub(crate) fn retain(&mut self, live: impl Fn(u64) -> bool) {
        self.running.retain(|task| live(task.slot));
    }

    /// Drop every task, returning their slots: a patch replaced the code
    /// their futures run.
    #[cfg(all(unix, feature = "hot-reload"))]
    pub(crate) fn stop_all(&mut self) -> Vec<u64> {
        self.running.drain(..).map(|task| task.slot).collect()
    }

    /// Whether a task is waiting to be polled.
    pub(crate) fn woken(&self) -> bool {
        self.running.iter().any(|task| task.wake.woken.load(Ordering::Acquire))
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.running.len()
    }
}

impl Store {
    /// Poll the tasks that were woken, and write the state of those that
    /// finished (their readers build again).
    pub(crate) fn run_tasks(&mut self) {
        if !self.tasks.woken() {
            return;
        }
        let mut running = std::mem::take(&mut self.tasks.running);
        let mut at = 0;
        while at < running.len() {
            let task = &mut running[at];
            if task.wake.woken.swap(false, Ordering::AcqRel) {
                let waker = std::task::Waker::from(task.wake.clone());
                if let Some(state) = (task.poll)(&mut Context::from_waker(&waker)) {
                    let task = running.swap_remove(at);
                    (task.finish)(self, task.slot, state);
                    continue;
                }
            }
            at += 1;
        }
        // Nothing starts a task while they are polled: only views do.
        running.append(&mut self.tasks.running);
        self.tasks.running = running;
    }
}

fn finish<T: 'static, E: 'static>(store: &mut Store, slot: u64, state: Box<dyn Any>) {
    if let Ok(state) = state.downcast::<TaskState<T, E>>() {
        store.with_mut(slot, |slot: &mut Slot<T, E>| slot.state = *state);
    }
}

impl Cx<'_> {
    /// Start `start(&key)` the first time the task `name` appears in this
    /// scope, and again whenever `key` differs from the one it is running
    /// (or ran) for; read what it has produced with [`Task::get`]. The
    /// future is polled on this thread at the start of a frame, after its
    /// waker wakes it, and dropped when this view leaves the tree or the
    /// key changes. It finishes with `Ok` (a value) or `Err` (an error).
    ///
    /// `key` is everything the work depends on, as a memo's props are:
    /// the query a search runs for, the address an image is loaded from.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// # async fn search(query: String) -> Result<Vec<String>, String> { Ok(vec![query]) }
    /// fn results(cx: &mut Cx, query: &str) -> El {
    ///     let found = cx.task("results", query.to_string(), |query| search(query.clone()));
    ///     match found.get(cx) {
    ///         TaskState::Pending => text("Searching"),
    ///         TaskState::Value(rows) => column().children(rows.into_iter().map(text)),
    ///         TaskState::Error(problem) => text(problem),
    ///     }
    /// }
    /// ```
    pub fn task<K, T, E, F>(&mut self, name: &str, key: K, start: impl FnOnce(&K) -> F) -> Task<T, E>
    where
        K: PartialEq + 'static,
        T: 'static,
        E: 'static,
        F: Future<Output = Result<T, E>> + 'static,
    {
        self.start_task(name, key, |key, _| {
            let mut future = Box::pin(start(key));
            let poll: PollFn = Box::new(move |context| match future.as_mut().poll(context) {
                Poll::Ready(result) => Some(Box::new(TaskState::from(result)) as Box<dyn Any>),
                Poll::Pending => None,
            });
            (poll, None)
        })
    }

    /// [`Cx::task`] for work that blocks (a file read, a decode): `work`
    /// runs on a thread of its own, started when the task first appears
    /// and again when `key` changes. When this view leaves the tree, or
    /// the key changes, its [`Cancel`] says so and what it returns is
    /// thrown away. A panic in `work` leaves the task pending.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn preview(cx: &mut Cx, path: &str) -> El {
    ///     let file = path.to_string();
    ///     let bytes = cx.task_on_thread("bytes", path.to_string(), move |_cancel| std::fs::read(&file).map_err(|e| e.to_string()));
    ///     let size = bytes.read(cx, |state| state.value().map(Vec::len));
    ///     text(match size {
    ///         Some(size) => format!("{size} bytes"),
    ///         None => "Reading".to_string(),
    ///     })
    /// }
    /// ```
    pub fn task_on_thread<K, T, E>(&mut self, name: &str, key: K, work: impl FnOnce(&Cancel) -> Result<T, E> + Send + 'static) -> Task<T, E>
    where
        K: PartialEq + 'static,
        T: Send + 'static,
        E: Send + 'static,
    {
        self.start_task(name, key, |_, wake| {
            let result: Arc<Mutex<Option<Result<T, E>>>> = Arc::new(Mutex::new(None));
            let cancelled = Arc::new(AtomicBool::new(false));
            let (sent, cancel, wake) = (result.clone(), Cancel(cancelled.clone()), wake.clone());
            let spawned = std::thread::Builder::new().name("secant-task".to_string()).spawn(move || {
                let done = work(&cancel);
                *sent.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
                wake.wake_by_ref();
            });
            // No thread to be had: the task stays pending, as the docs of
            // a panic say; there is no error of the caller's type to give.
            drop(spawned);
            let poll: PollFn = Box::new(move |_| {
                let done = result.lock().unwrap_or_else(|e| e.into_inner()).take()?;
                Some(Box::new(TaskState::from(done)) as Box<dyn Any>)
            });
            (poll, Some(CancelOnDrop(cancelled)))
        })
    }

    fn start_task<K, T, E>(&mut self, name: &str, key: K, make: impl FnOnce(&K, &Arc<TaskWake>) -> (PollFn, Option<CancelOnDrop>)) -> Task<T, E>
    where
        K: PartialEq + 'static,
        T: 'static,
        E: 'static,
    {
        let path = self.named(name);
        let id = slot_id(&path);
        let running = self.store.get_ref::<Slot<T, E>>(id).is_some_and(|slot| slot.key.downcast_ref::<K>() == Some(&key));
        let declared = self.store.declare(path, || Slot::<T, E> { key: Box::new(()), state: TaskState::Pending });
        debug_assert_eq!(declared, id);
        if !running {
            // What ran for another key stops here, and is not read again.
            self.store.tasks.retain(|slot| slot != id);
            // Polled in the first frame, whoever wakes it later.
            let wake = Arc::new(TaskWake { woken: AtomicBool::new(true), ui: self.store.waker.clone() });
            let (poll, cancel) = make(&key, &wake);
            if let Some(slot) = self.store.slot_mut::<Slot<T, E>>(id) {
                slot.key = Box::new(key);
                slot.state = TaskState::Pending;
            }
            self.store.tasks.running.push(Running { slot: id, wake, poll, finish: finish::<T, E>, _cancel: cancel });
            // Views built after this one in this build read it as pending.
            self.store.stale_now(Dep::State(id));
        }
        Task { id, marker: PhantomData }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    fn theme() -> ThemeSpec {
        ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
    }

    /// A future finished from outside: `Some` once its value is set, and
    /// counts its drops.
    struct Later {
        value: Rc<RefCell<Option<Result<u32, String>>>>,
        waker: Rc<RefCell<Option<std::task::Waker>>>,
        dropped: Rc<Cell<u32>>,
    }

    impl Future for Later {
        type Output = Result<u32, String>;
        fn poll(self: std::pin::Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
            match self.value.borrow_mut().take() {
                Some(value) => Poll::Ready(value),
                None => {
                    *self.waker.borrow_mut() = Some(context.waker().clone());
                    Poll::Pending
                }
            }
        }
    }

    impl Drop for Later {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    /// A task whose view leaves the tree is no longer running: its future
    /// is dropped, in the build that dropped the view.
    #[test]
    fn a_task_is_dropped_with_its_view() {
        #[derive(Clone, Default)]
        struct Shown(bool);
        let dropped = Rc::new(Cell::new(0));
        let waker = Rc::new(RefCell::new(None));
        let (d, w) = (dropped.clone(), waker.clone());
        let mut ui = Ui::new(theme(), move |cx| {
            if !cx.read::<Shown>().0 {
                return el();
            }
            let (d, w) = (d.clone(), w.clone());
            cx.scope("loader", move |cx| {
                let task: Task<u32, String> =
                    cx.task("load", (), move |_| Later { value: Rc::default(), waker: w, dropped: d });
                text(format!("{:?}", task.get(cx)))
            })
        });
        ui.provide(Shown(true));
        ui.frame(200.0, 100.0, 0.016);
        assert_eq!(ui.store.tasks.len(), 1);
        assert!(waker.borrow().is_some(), "polled in its first frame");
        assert_eq!(dropped.get(), 0);
        ui.provide(Shown(false));
        ui.frame(200.0, 100.0, 0.016);
        assert_eq!(ui.store.tasks.len(), 0);
        assert_eq!(dropped.get(), 1, "the future went with its view");
    }
}
