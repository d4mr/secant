//! Hot reload: views edited while the program runs, with its state kept.
//!
//! `tools/dev.sh <example>` builds and starts the program, watches its
//! sources, and on a save compiles only the crate that changed. The pieces:
//!
//! * The driver (`tools/dev`) links the new code at an address inside the
//!   room this module reserved next to the program, against the program's
//!   own functions and statics. The program copies it there ([`load`]).
//! * [`root`] is the one call-through: `Ui` calls its root view through the
//!   address the newest patch gave for it. Everything a view calls is
//!   reached from there, so new code runs everywhere below.
//! * [`Ui::apply_patches`] throws away what was made by the old code:
//!   memoized views, their nodes and running tasks. States, models, focus,
//!   scrolling and springs stay.
//! * Old code is never unloaded. A handler or a timer it made keeps working
//!   until the next build replaces it.
//!
//! A type whose definition changed keeps its `TypeId`, so a stored value of
//! it would be misread by new code. The driver names such types; their
//! values are dropped, and code from before the change no longer sees the
//! new ones ([`stale`]).

mod load;

use std::any::type_name;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde_json::{Value, json};

use crate::el::{El, el};
use crate::store::{Cx, Store};
use crate::ui::Ui;

#[cfg(not(debug_assertions))]
compile_error!("`hot-reload` is for development builds: it loads code into the running program. Build without it, or without --release.");

/// Where the driver listens. Without it nothing here runs.
const SOCKET: &str = "SECANT_HOT";

/// One loaded patch.
struct Patch {
    /// The memory it was put in.
    room: std::ops::Range<usize>,
    /// Types whose definition it changed.
    types: Vec<String>,
}

/// What the listening thread tells the UI's.
#[derive(Default)]
struct Shared {
    patches: Vec<Patch>,
    /// Each [`enter`] ever compiled, and the newest one for the same view.
    enters: Arc<HashMap<usize, usize>>,
    /// The compiler's message while the source does not compile.
    error: Option<String>,
    wakers: Vec<crate::Waker>,
    /// A root view captured something, so a changed type may be inside it.
    captures: bool,
    /// The last patch some `Ui` has shown.
    shown: usize,
}

struct Hot {
    shared: Mutex<Shared>,
    /// `shared.patches.len()`, and a count that moves with `error`, to look
    /// at without the lock.
    patches: AtomicU64,
    notices: AtomicU64,
    /// Any patch changed a type.
    retyped: AtomicBool,
    driver: Mutex<UnixStream>,
}

static HOT: OnceLock<Option<Hot>> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The connection to the driver, made the first time it is asked for.
fn hot() -> Option<&'static Hot> {
    HOT.get_or_init(|| {
        let path = std::env::var_os(SOCKET)?;
        let stream = match UnixStream::connect(&path) {
            Ok(stream) => stream,
            Err(problem) => {
                eprintln!("hot reload: no driver at {}: {problem}", path.display());
                return None;
            }
        };
        let reading = stream.try_clone().ok()?;
        keep_panic_messages();
        std::thread::Builder::new().name("secant-hot".into()).spawn(move || listen(reading)).ok()?;
        Some(Hot {
            shared: Mutex::default(),
            patches: AtomicU64::new(0),
            notices: AtomicU64::new(0),
            retyped: AtomicBool::new(false),
            driver: Mutex::new(stream),
        })
    })
    .as_ref()
}

impl Hot {
    fn tell(&self, message: Value) {
        // A driver that has gone leaves the program running as it is.
        let _ = writeln!(lock(&self.driver), "{message}");
    }

    fn wake(&self) {
        let wakers = lock(&self.shared).wakers.clone();
        for waker in wakers {
            waker.wake();
        }
    }
}

fn listen(stream: UnixStream) {
    // The thread starts while `HOT` is being set.
    let hot = loop {
        match HOT.get() {
            Some(Some(hot)) => break hot,
            Some(None) => return,
            None => std::thread::yield_now(),
        }
    };
    let (image, base) = load::image_of(listen as *const () as usize);
    let room = load::reserve(base);
    hot.tell(json!({ "hello": std::process::id(), "image": image, "base": base, "room": [room.start, room.end] }));
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(names) = message["find"].as_array() {
            let found: Vec<usize> = names.iter().map(|name| name.as_str().map_or(0, load::system_symbol)).collect();
            hot.tell(json!({ "found": found }));
        } else if message["patch"].is_u64() {
            if let Err(why) = take_patch(hot, &message, &room) {
                hot.tell(json!({ "refused": message["patch"], "why": why }));
            }
        } else if message.get("error").is_some() {
            lock(&hot.shared).error = message["error"].as_str().map(str::to_string);
            hot.notices.fetch_add(1, Ordering::Release);
            hot.wake();
        }
    }
}

/// Load the patch the driver linked and let every `Ui` know.
fn take_patch(hot: &Hot, message: &Value, room: &std::ops::Range<usize>) -> Result<(), String> {
    let types: Vec<String> = message["types"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect();
    if !types.is_empty() && lock(&hot.shared).captures {
        return Err(format!(
            "the root view captures values, and {} changed: they may be of that type. A root view that is a plain function \
             keeps its state in models, which can be dropped one by one",
            types.join(", ")
        ));
    }
    let file = message["file"].as_str().ok_or("no file")?;
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let placed = load::place(&bytes, room)?;
    let pair = |pair: &Value| Some((pair[0].as_u64()? as usize, pair[1].as_u64()? as usize));
    let enters: HashMap<usize, usize> = message["enters"].as_array().into_iter().flatten().filter_map(pair).collect();
    let mut shared = lock(&hot.shared);
    if !types.is_empty() {
        hot.retyped.store(true, Ordering::Release);
    }
    shared.enters = Arc::new(enters);
    shared.patches.push(Patch { room: placed, types });
    shared.error = None;
    hot.patches.store(shared.patches.len() as u64, Ordering::Release);
    hot.notices.fetch_add(1, Ordering::Release);
    drop(shared);
    hot.wake();
    Ok(())
}

/// Whether the code asking was compiled before the last change to the
/// definition of `T`: what is stored as a `T` now is not laid out as that
/// code believes. Its reads see nothing, and its writes go nowhere.
pub(crate) fn stale<T: ?Sized>() -> bool {
    let Some(hot) = HOT.get().and_then(Option::as_ref) else { return false };
    if !hot.retyped.load(Ordering::Acquire) {
        return false;
    }
    // The name is a constant of the code that asks, so where it is stored
    // says which patch that is.
    let name = type_name::<T>();
    let at = name.as_ptr() as usize;
    let shared = lock(&hot.shared);
    let asking = shared.patches.iter().rposition(|patch| patch.room.contains(&at)).map_or(0, |i| i + 1);
    let changed = shared.patches.iter().rposition(|patch| patch.types.iter().any(|ty| names(name, ty))).map_or(0, |i| i + 1);
    asking < changed
}

/// Whether the type name `name` mentions the type `ty` (its last segment).
fn names(name: &str, ty: &str) -> bool {
    name.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == ty)
}

/// Whether a stored value has the size and alignment of a `T`. Catches the
/// changed types the driver does not see defined (made by a macro).
pub(crate) fn fits<T: 'static>(value: &dyn std::any::Any) -> bool {
    size_of_val(value) == size_of::<T>() && align_of_val(value) == align_of::<T>()
}

type Enter = fn(*const (), usize, usize, &mut Cx) -> Option<El>;

/// Calls a root view. The driver finds this function by name in each patch;
/// `None` when what the view captures is laid out differently there.
#[inline(never)]
fn enter<F: Fn(&mut Cx) -> El>(view: *const (), size: usize, align: usize, cx: &mut Cx) -> Option<El> {
    if (size, align) != (size_of::<F>(), align_of::<F>()) {
        return None;
    }
    // SAFETY: `view` is the `F` that `root` keeps, of the size and alignment
    // this version of `F` has.
    Some(unsafe { &*view.cast::<F>() }(cx))
}

/// The root view, called through the newest patch. A panic in it is caught:
/// the last frame stays, with the message over it.
pub(crate) fn root<F: Fn(&mut Cx) -> El + 'static>(view: F) -> Box<dyn Fn(&mut Cx) -> El> {
    let Some(hot) = hot() else { return Box::new(view) };
    if size_of::<F>() > 0 {
        lock(&hot.shared).captures = true;
    }
    let first: Enter = enter::<F>;
    Box::new(move |cx| {
        let at = cx.store.hot.enters.get(&(first as usize)).copied().unwrap_or(first as usize);
        // SAFETY: the driver gives the address of an `enter` for the same
        // view, in code that is loaded and stays loaded.
        let newest: Enter = unsafe { std::mem::transmute(at) };
        let data = (&raw const view).cast();
        let (size, align) = (size_of::<F>(), align_of::<F>());
        let depth = (cx.scope.len(), cx.contexts.len(), cx.scoped.clone(), cx.view_len);
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            newest(data, size, align, cx).or_else(|| {
                hot.tell(json!({ "refused": 0, "why": "the root view captures different things now" }));
                first(data, size, align, cx)
            })
        }));
        cx.store.hot.failed = None;
        match built {
            Ok(root) => root.unwrap_or_else(el),
            Err(_) => {
                cx.scope.truncate(depth.0);
                cx.contexts.truncate(depth.1);
                (cx.scoped, cx.view_len) = (depth.2, depth.3);
                cx.store.recording.clear();
                cx.store.hot.failed = Some(last_panic());
                el()
            }
        }
    })
}

static PANIC: Mutex<String> = Mutex::new(String::new());

/// Remember what each panic says, for the overlay, and print it as before.
fn keep_panic_messages() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload_as_str().unwrap_or("panic");
        let place = info.location().map_or(String::new(), |at| format!("\n{}:{}:{}", at.file(), at.line(), at.column()));
        *lock(&PANIC) = format!("The view panicked: {message}{place}");
        before(info);
    }));
}

fn last_panic() -> String {
    lock(&PANIC).clone()
}

/// What one `Ui` has taken so far.
#[derive(Default)]
pub(crate) struct Applied {
    patches: u64,
    notices: u64,
    /// Patches wake it.
    joined: bool,
    /// As of `patches`: a patch that arrives while a frame builds waits for
    /// the next one.
    enters: Arc<HashMap<usize, usize>>,
    /// The view panicked in its last build.
    failed: Option<String>,
    /// To tell the driver once the frame is made: what was dropped.
    report: Option<Vec<String>>,
}

impl Store {
    /// The compiler's message, or the panic of the last build.
    pub(crate) fn hot_problem(&self) -> Option<String> {
        let compiler = HOT.get().and_then(Option::as_ref).and_then(|hot| lock(&hot.shared).error.clone());
        compiler.or_else(|| self.hot.failed.clone())
    }
}

impl Ui {
    /// Take the patches that arrived since the last call: before anything
    /// they changed runs, so at the start of a frame and of an input.
    pub(crate) fn apply_patches(&mut self) {
        let Some(hot) = HOT.get().and_then(Option::as_ref) else { return };
        if self.is_overlay() {
            return;
        }
        if !std::mem::replace(&mut self.store.hot.joined, true) {
            lock(&hot.shared).wakers.push(self.store.waker.clone());
        }
        if self.store.hot.notices != hot.notices.load(Ordering::Acquire) {
            self.store.hot.notices = hot.notices.load(Ordering::Acquire);
            self.repaint_all();
        }
        if self.store.hot.patches == hot.patches.load(Ordering::Acquire) {
            return;
        }
        let (count, types) = {
            let shared = lock(&hot.shared);
            let new = &shared.patches[self.store.hot.patches as usize..];
            self.store.hot.enters = shared.enters.clone();
            (shared.patches.len() as u64, new.iter().flat_map(|patch| patch.types.iter().cloned()).collect::<Vec<_>>())
        };
        self.store.hot.patches = count;
        let dropped = self.store.forget_old_code(count, |name| types.iter().any(|ty| names(name, ty)));
        self.forget_built(!types.is_empty());
        self.store.hot.report.get_or_insert_default().extend(dropped);
    }

    /// The view panicked in this build: what the last one made stays.
    pub(crate) fn view_failed(&mut self) -> bool {
        if self.store.hot.failed.is_none() {
            return false;
        }
        self.store.keep_everything();
        true
    }

    /// After a frame: tell the driver that its patch is in it.
    pub(crate) fn report_patches(&mut self) {
        let Some(dropped) = self.store.hot.report.take() else { return };
        let Some(hot) = HOT.get().and_then(Option::as_ref) else { return };
        let count = self.store.hot.patches as usize;
        let mut shared = lock(&hot.shared);
        if shared.shown < count || !dropped.is_empty() {
            shared.shown = count;
            drop(shared);
            hot.tell(json!({ "shown": count, "dropped": dropped, "panicked": self.store.hot.failed }));
        }
    }
}

/// Run `work`; a panic in it is reported by the overlay instead of ending
/// the program. Around handlers, which are edited as views are.
pub(crate) fn guard(ui: &mut Ui, work: impl FnOnce(&mut Ui)) {
    if hot().is_none() {
        return work(ui);
    }
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(ui))).is_err() {
        ui.store.hot.failed = Some(last_panic().replacen("The view", "A handler", 1));
        ui.store.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_is_found_by_its_last_segment_wherever_it_is_in_a_name() {
        assert!(names("app::Tabs", "Tabs"));
        assert!(names("alloc::vec::Vec<app::model::Tab>", "Tab"));
        assert!(names("(app::Tab, u8)", "Tab"));
        assert!(!names("app::Tabs", "Tab"));
        assert!(!names("app::MyTab", "Tab"));
    }

    #[test]
    fn a_value_of_another_size_or_alignment_does_not_fit() {
        assert!(fits::<u64>(&7u64));
        assert!(!fits::<u64>(&7u32));
        assert!(!fits::<[u8; 8]>(&7u64));
    }
}
