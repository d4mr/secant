//! State lives here, outside the views.
//!
//! Two kinds:
//!
//! * a **model** is app state shared by type: `cx.read::<Tabs>()`,
//!   `act.update::<Tabs>(..)`. There is exactly one `Tabs` read that way;
//!   a [`ModelHandle`] names further instances of one type, and a view
//!   picks the part it needs with [`Cx::select`].
//! * a **state** is local to one place in the tree and has a name:
//!   `cx.state("hovered", || false)`. Its identity is the scope path plus the
//!   name (`tabs/42/hovered`), never the order of calls, so it survives code
//!   being edited and reloaded, and it can be read in the inspector.
//!
//! * a **context** is a value a view gives to everything it builds:
//!   `cx.provide(Density::Compact, sidebar)`, read below with
//!   `cx.context::<Density>()`. Nothing flows down the tree unasked.
//!
//! Views only read. Writes happen in handlers, which run between frames with
//! an [`Act`], so nothing is ever mutated while the tree is being built.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::rc::Rc;

use crate::theme::Theme;

/// App state shared by type. `Default` supplies the initial value, so a read
/// can never fail; `Clone` lets a view hold a snapshot while handlers queue.
pub trait Model: Any + Clone + Default {}
impl<T: Any + Clone + Default> Model for T {}

#[cfg(all(unix, feature = "hot-reload"))]
#[path = "hot/store.rs"]
mod patched;
#[cfg(all(unix, feature = "hot-reload"))]
use patched::{agrees, old_code};

/// Whether the code asking and a stored value mean the same type by `T`:
/// always, but for code replaced while the program runs (`hot`).
#[cfg(not(all(unix, feature = "hot-reload")))]
fn agrees<T: 'static>(_: &dyn Any) -> bool {
    true
}
#[cfg(not(all(unix, feature = "hot-reload")))]
fn old_code<T: 'static>() -> bool {
    false
}

struct Slot {
    value: Box<dyn Any>,
    path: String,
    type_name: &'static str,
    seen: u64,
}

/// Something a handler asked the runtime to do once the tree is current.
pub(crate) enum Request {
    Focus(String),
    /// Focus the first focusable element keyed exactly this.
    FocusKey(String),
    Blur,
    ScrollTo(String),
    /// Select a byte range in a field: `(target, anchor, focus)`.
    Select(String, usize, usize),
    /// The same three, for the element carrying a [`Target`].
    FocusTarget(u64),
    ScrollToTarget(u64),
    SelectTarget(u64, usize, usize),
    /// Put the second in place of the first.
    Correct(crate::Misspelling, String),
    /// The press in progress is not a drag.
    NoDrag,
}

/// Shared models, by type: what a host pushes in and what several `Ui`
/// roots read. Cloning shares them. A `Ui` makes its own unless it is given
/// one with [`Ui::with_models`](crate::Ui::with_models), so two roots (an
/// underlay and an overlay over one window, say) can read, and write, the
/// same facts: a change made through either, or through the host, rebuilds
/// every `Ui` that reads that model on its next frame.
///
/// ```
/// # use secant::prelude::*;
/// # use secant::Models;
/// #[derive(Clone, Default)]
/// struct Window { width: f32 }
/// let models = Models::default();
/// models.provide(Window { width: 800.0 });
/// let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
/// let mut under = Ui::new(theme, |_cx| el()).with_models(&models);
/// let mut over = Ui::new(theme, |_cx| el()).with_models(&models);
/// models.update::<Window>(|w| w.width = 900.0);
/// assert_eq!(over.read::<Window>().width, 900.0);
/// assert_eq!(under.read::<Window>().width, 900.0);
/// ```
#[derive(Clone, Default)]
pub struct Models(Rc<RefCell<ModelMap>>);

/// Which model: its type, and which instance of it (0 is the one shared by
/// type alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ModelKey {
    ty: TypeId,
    instance: u64,
}

impl ModelKey {
    pub(crate) fn of<T: Model>(handle: ModelHandle<T>) -> ModelKey {
        ModelKey { ty: TypeId::of::<T>(), instance: handle.instance }
    }
}

#[derive(Default)]
struct ModelMap {
    values: HashMap<ModelKey, Rc<dyn Any>>,
    /// Bumped on every write to that model.
    versions: HashMap<ModelKey, u64>,
    /// Bumped on every write to any model.
    clock: u64,
    #[cfg(all(unix, feature = "hot-reload"))]
    patched: patched::Names,
}

impl Models {
    /// A snapshot of `T`, or `T::default()` the first time.
    pub fn read<T: Model>(&self) -> Rc<T> {
        self.read_in(ModelHandle::shared())
    }

    /// Change `T` in place. Every `Ui` reading `T` rebuilds on its next frame.
    pub fn update<T: Model>(&self, change: impl FnOnce(&mut T)) {
        self.update_in(ModelHandle::shared(), change);
    }

    /// Replace `T`.
    pub fn provide<T: Model>(&self, value: T) {
        self.provide_in(ModelHandle::shared(), value);
    }

    /// A snapshot of the instance of `T` that `handle` names, or
    /// `T::default()` the first time.
    pub fn read_in<T: Model>(&self, handle: ModelHandle<T>) -> Rc<T> {
        if old_code::<T>() {
            return Rc::new(T::default());
        }
        let mut map = self.0.borrow_mut();
        #[cfg(all(unix, feature = "hot-reload"))]
        map.check::<T>(ModelKey::of(handle));
        let entry = map.values.entry(ModelKey::of(handle)).or_insert_with(|| Rc::new(T::default()) as Rc<dyn Any>);
        match Rc::clone(entry).downcast::<T>() {
            Ok(model) => model,
            // The map is keyed by the type, so the value is always a T.
            Err(_) => Rc::new(T::default()),
        }
    }

    /// Change that instance in place. Every `Ui` reading it rebuilds on its
    /// next frame.
    pub fn update_in<T: Model>(&self, handle: ModelHandle<T>, change: impl FnOnce(&mut T)) {
        if old_code::<T>() {
            return;
        }
        let key = ModelKey::of(handle);
        let mut model = self.read_in(handle);
        // Drop the map's reference so make_mut mutates in place: no view is
        // alive between frames, so this never copies in practice.
        self.0.borrow_mut().values.remove(&key);
        change(Rc::make_mut(&mut model));
        self.put(key, model as Rc<dyn Any>);
    }

    /// Replace that instance.
    pub fn provide_in<T: Model>(&self, handle: ModelHandle<T>, value: T) {
        if old_code::<T>() {
            return;
        }
        #[cfg(all(unix, feature = "hot-reload"))]
        self.0.borrow_mut().check::<T>(ModelKey::of(handle));
        self.put(ModelKey::of(handle), Rc::new(value) as Rc<dyn Any>);
    }

    fn put(&self, key: ModelKey, value: Rc<dyn Any>) {
        let mut map = self.0.borrow_mut();
        map.values.insert(key, value);
        map.clock += 1;
        let clock = map.clock;
        map.versions.insert(key, clock);
    }

    /// The model at `key` as it is now, if it has ever been read or written.
    fn any(&self, key: ModelKey) -> Option<Rc<dyn Any>> {
        self.0.borrow().values.get(&key).cloned()
    }

    pub(crate) fn clock(&self) -> u64 {
        self.0.borrow().clock
    }

    /// The models written since `seen`, updating `seen` to now.
    pub(crate) fn changed_since(&self, seen: &mut HashMap<ModelKey, u64>, out: &mut HashSet<ModelKey>) {
        let map = self.0.borrow();
        for (key, version) in &map.versions {
            if seen.get(key) != Some(version) {
                out.insert(*key);
                seen.insert(*key, *version);
            }
        }
    }

    pub(crate) fn same(&self, other: &Models) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A handle to one instance of a model: what lets two sidebars each have a
/// `SidebarModel`. Copy it into handlers freely, as a [`State`].
///
/// [`ModelHandle::shared`] (also its `Default`) is the instance
/// `cx.read::<T>()` and `act.update::<T>(..)` use; [`ModelHandle::named`]
/// is another, made the first time it is read. Instances live in the
/// [`Models`], not in the tree: they outlive the views that read them, the
/// host can write them, and every `Ui` on the same models sees them.
///
/// Give a subtree its instance with [`Cx::provide`]; a view below takes
/// the nearest one with [`Cx::model`], and gets the shared instance where
/// nothing provided one.
///
/// ```
/// # use secant::prelude::*;
/// #[derive(Clone, Default)]
/// struct Panel { open: bool }
///
/// fn panel(cx: &mut Cx) -> El {
///     let model = cx.model::<Panel>();
///     let open = model.read(cx).open;
///     text(if open { "open" } else { "closed" })
///         .on_press(move |act| model.update(act, |panel| panel.open = !panel.open))
/// }
///
/// fn app(cx: &mut Cx) -> El {
///     let (left, right) = (ModelHandle::<Panel>::named("left"), ModelHandle::<Panel>::named("right"));
///     row().child(cx.provide(left, panel).key("left")).child(cx.provide(right, panel).key("right"))
/// }
/// ```
pub struct ModelHandle<T> {
    instance: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T> Clone for ModelHandle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for ModelHandle<T> {}

/// Two handles are equal when they name the same instance.
impl<T> PartialEq for ModelHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.instance == other.instance
    }
}
impl<T> Eq for ModelHandle<T> {}

impl<T> Default for ModelHandle<T> {
    fn default() -> Self {
        ModelHandle::shared()
    }
}

impl<T> std::fmt::Debug for ModelHandle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.instance {
            0 => write!(f, "ModelHandle<{}>(shared)", type_name::<T>()),
            instance => write!(f, "ModelHandle<{}>({instance:x})", type_name::<T>()),
        }
    }
}

impl<T> ModelHandle<T> {
    /// The instance found by type alone: what `cx.read::<T>()` reads.
    pub const fn shared() -> Self {
        ModelHandle { instance: 0, marker: PhantomData }
    }

    /// The instance of `T` called `name`. The same name is the same
    /// instance wherever it is written.
    pub fn named(name: impl Into<crate::el::Id>) -> Self {
        // 0 is the shared instance.
        ModelHandle { instance: slot_id(&name.into().0).max(1), marker: PhantomData }
    }
}

impl<T: Model> ModelHandle<T> {
    /// A snapshot of this instance. A view that reads it through its `Cx`
    /// builds again when the instance changes.
    pub fn read(self, from: &impl Reads) -> Rc<T> {
        from.note(Dep::Model(ModelKey::of(self)));
        from.store().models.read_in(self)
    }

    /// [`Cx::select`], of this instance.
    pub fn select<R: PartialEq + Clone + 'static>(self, cx: &Cx, pick: impl Fn(&T) -> R + 'static) -> R {
        let value = pick(&cx.store.models.read_in(self));
        // Only a memoized view can be skipped, so only one needs the means
        // to check.
        if !cx.store.recording.is_empty() {
            let kept = value.clone();
            let same = move |model: &dyn Any| model.downcast_ref::<T>().is_some_and(|model| pick(model) == kept);
            cx.noted.borrow_mut().selectors.push(Selector { key: ModelKey::of(self), same: Rc::new(same) });
        }
        value
    }

    /// Change this instance from a handler's [`Act`] or the host's
    /// [`Ui`](crate::Ui). The next frame rebuilds its readers.
    pub fn update(self, to: &mut impl Writes, change: impl FnOnce(&mut T)) {
        let store = to.store_mut();
        store.models.update_in(self, change);
        store.dirty = true;
    }

    /// Replace this instance.
    pub fn set(self, to: &mut impl Writes, value: T) {
        let store = to.store_mut();
        store.models.provide_in(self, value);
        store.dirty = true;
    }
}

/// What a view's output can depend on, recorded while it builds so that a
/// change rebuilds only the views that read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Dep {
    State(u64),
    Model(ModelKey),
    /// Whether focus is in one scope (by [`slot_id`] of its path).
    Focus(u64),
    /// The clock was read. Passing time alone never makes the view stale:
    /// a handler's [`Act::request_frame`] does.
    Time,
    /// The view asked for the next frame ([`Cx::request_frame`]). Only the
    /// views that asked are stale in it, not every reader of the clock.
    Frame,
    Drag,
    /// The laid-out size of one scope (by [`slot_id`] of its path).
    Size(u64),
    /// The scroll offset of a virtual list (rebuilt when its rows change).
    Scroll,
    /// One [`Cx::scroll_state`] or [`Cx::scroll_edges`] read (by [`slot_id`]).
    ScrollRead(u64),
    /// A [`Waker`](crate::Waker) woke the UI.
    Wake,
    /// The device scale changed.
    Scale,
    /// The window got or lost the keyboard.
    Window,
    /// What a view picked from a live value ([`Live::select`](crate::Live::select)).
    Live(u64),
    /// A fact about the device ([`crate::device`]) changed.
    Device(crate::device::Fact),
}

/// The scopes whose answer to [`Cx::focused`] another focus changes: those
/// around one of the two and not the other.
pub(crate) fn focus_moved(from: Option<&str>, to: Option<&str>) -> Vec<Dep> {
    let around = |scope: Option<&str>| -> HashSet<u64> {
        let Some(scope) = scope else { return HashSet::new() };
        let outer = scope.match_indices('/').map(|(at, _)| slot_id(&scope[..at]));
        outer.chain([slot_id(scope), slot_id("")]).collect()
    };
    around(from).symmetric_difference(&around(to)).map(|&slot| Dep::Focus(slot)).collect()
}

/// The dependencies and declarations of one memoized view while it builds.
/// Everything but `deps` (which [`Store::depend`] writes into every open
/// recording) is handed to the enclosing recording when a memo closes, so
/// an outer memo replays what its inner ones did.
#[derive(Default)]
pub(crate) struct Recording {
    pub(crate) deps: HashSet<Dep>,
    /// States declared inside, nested memos included: kept alive when the
    /// view is skipped.
    pub(crate) declared: Vec<u64>,
    pub(crate) diagnostics: Vec<String>,
    pub(crate) wants_frame: bool,
    /// Memos inside, by scope path: kept when the view is skipped.
    pub(crate) memos: Vec<String>,
    /// Virtual lists inside, by scope path: kept when the view is skipped.
    pub(crate) lists: Vec<String>,
    /// Contexts read from providers around this view, and what each read
    /// saw (`None`: nothing provided, the default).
    pub(crate) contexts: Vec<(TypeId, Option<Provided>)>,
    /// Slices of models read with [`Cx::select`].
    pub(crate) selectors: Vec<Selector>,
    /// How many contexts were provided around this view when it began: one
    /// provided at or past this is the view's own business.
    pub(crate) context_base: usize,
}

/// A value given to a subtree with [`Cx::provide`].
#[derive(Clone)]
pub(crate) struct Provided {
    ty: TypeId,
    value: Rc<dyn Any>,
    same: fn(&dyn Any, &dyn Any) -> bool,
}

impl Provided {
    fn new<T: PartialEq + 'static>(value: T) -> Provided {
        fn same<T: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
            matches!((a.downcast_ref::<T>(), b.downcast_ref::<T>()), (Some(a), Some(b)) if a == b)
        }
        Provided { ty: TypeId::of::<T>(), value: Rc::new(value), same: same::<T> }
    }

    fn equals(&self, other: &Provided) -> bool {
        Rc::ptr_eq(&self.value, &other.value) || (self.same)(&*self.value, &*other.value)
    }
}

/// The nearest value of this type provided, and how deep it was provided.
fn nearest(contexts: &[Provided], ty: TypeId) -> Option<(usize, &Provided)> {
    contexts.iter().enumerate().rev().find(|(_, provided)| provided.ty == ty)
}

/// Whether a context read that saw `seen` would see the same now.
fn context_same(contexts: &[Provided], ty: TypeId, seen: &Option<Provided>) -> bool {
    match (nearest(contexts, ty), seen) {
        (None, None) => true,
        (Some((_, now)), Some(seen)) => now.equals(seen),
        _ => false,
    }
}

/// One [`Cx::select`]: the model it read, and whether what it picked from
/// a model is still what it picked then.
#[derive(Clone)]
pub(crate) struct Selector {
    key: ModelKey,
    same: Rc<dyn Fn(&dyn Any) -> bool>,
}

/// Reads made through `&Cx` that carry more than a [`Dep`], folded into the
/// open recordings with it.
#[derive(Default)]
pub(crate) struct Noted {
    /// Each context read: its type and how deep its provider was.
    contexts: Vec<(TypeId, Option<usize>)>,
    selectors: Vec<Selector>,
}

impl Recording {
    /// Record a context read that saw `seen`, provided `depth` deep (`None`:
    /// not provided), unless this view provided it itself.
    fn note_context(&mut self, ty: TypeId, depth: Option<usize>, seen: Option<Provided>) {
        let inside = depth.is_some_and(|depth| depth >= self.context_base);
        if !inside && !self.contexts.iter().any(|(known, _)| *known == ty) {
            self.contexts.push((ty, seen));
        }
    }

    /// Fold a closed inner recording into this one. (Its contexts and
    /// selectors were recorded here as they were read.)
    fn absorb(&mut self, inner: &Recording) {
        self.deps.extend(inner.deps.iter().copied());
        self.declared.extend_from_slice(&inner.declared);
        self.diagnostics.extend(inner.diagnostics.iter().cloned());
        self.wants_frame |= inner.wants_frame;
        self.memos.extend(inner.memos.iter().cloned());
        self.lists.extend(inner.lists.iter().cloned());
    }
}

/// A memoized view's last output, and what it read to make it.
struct Memo {
    props: Box<dyn Any>,
    /// The scoped theme it was built in ([`Cx::themed`]); None: the `Ui`'s.
    scoped: Option<Rc<Theme>>,
    el: crate::El,
    recording: Recording,
    seen: u64,
}

/// The `Ui`'s clipboard, where handlers can reach it.
pub(crate) struct ClipboardSlot(pub(crate) Box<dyn crate::input::Clipboard>);

impl Default for ClipboardSlot {
    fn default() -> Self {
        ClipboardSlot(Box::new(crate::input::MemoryClipboard::default()))
    }
}

/// A handler to run once at `due` on the host clock ([`Act::after`]).
pub(crate) struct Timer {
    pub(crate) key: String,
    pub(crate) due: f64,
    pub(crate) handler: Box<dyn FnOnce(&mut Act)>,
}

#[derive(Default)]
pub(crate) struct Store {
    pub(crate) models: Models,
    /// Model versions as of the last build.
    pub(crate) model_seen: HashMap<ModelKey, u64>,
    pub(crate) model_clock: u64,
    slots: HashMap<u64, Slot>,
    declared: HashSet<u64>,
    pub(crate) build: u64,
    pub(crate) dirty: bool,
    pub(crate) diagnostics: Vec<String>,
    pub(crate) requests: Vec<Request>,
    /// What handlers asked to be read out, and whether at once.
    pub(crate) announce: Vec<(String, bool)>,
    /// Where a handler wants a screen reader's cursor.
    pub(crate) read_from: Option<String>,
    /// The misspelled word the last menu press was on.
    pub(crate) misspelling: Option<crate::Misspelling>,
    /// The scope path of the view that built the focused element.
    pub(crate) focus_scope: Option<String>,
    /// Host clock, seconds: what `cx.now()` reads.
    pub(crate) now: f64,
    /// Handlers waiting for their time ([`Act::after`]), at most one per key.
    pub(crate) timers: Vec<Timer>,
    /// A view or handler asked for another frame that rebuilds.
    pub(crate) frame_wanted: bool,
    /// The modifiers held during the input the running handler answers.
    pub(crate) modifiers: crate::input::Modifiers,
    /// Wakes the UI from other threads.
    pub(crate) waker: crate::Waker,
    /// The patches this `Ui` runs.
    #[cfg(all(unix, feature = "hot-reload"))]
    pub(crate) hot: crate::hot::Applied,
    /// Device pixels per point, as the host last said (`None`: 1).
    pub(crate) pixel_scale: Option<f32>,
    /// Another window has the keyboard, as the host last said.
    pub(crate) window_inactive: bool,
    /// What changed since the last build began: what the next build's
    /// memoized views check their dependencies against.
    pub(crate) changed: HashSet<Dep>,
    /// Rebuild every view, memoized or not (other models).
    pub(crate) everything: bool,
    /// The `Ui`'s theme is new. Views read their theme without recording it,
    /// so every one is rebuilt but those in a theme of their own
    /// ([`Cx::themed`]), which never see the `Ui`'s.
    pub(crate) new_theme: bool,
    /// `changed`, `everything` and `new_theme` as the build in progress took
    /// them.
    stale: HashSet<Dep>,
    stale_everything: bool,
    stale_theme: bool,
    /// Open memo recordings, innermost last.
    pub(crate) recording: Vec<Recording>,
    /// Memoized views' last outputs, by scope path.
    memos: HashMap<String, Memo>,
    /// Memoized views run, and reused without running.
    pub(crate) memo_runs: u64,
    pub(crate) memo_reuses: u64,
    /// Work started by views ([`Cx::task`]), still running.
    pub(crate) tasks: crate::task::Tasks,
    /// The drag in progress, as views see it.
    pub(crate) drag: Option<crate::drag::DragView>,
    /// The path of the element being dragged, for paint order.
    pub(crate) dragged: Option<String>,
    /// The dragged element as its drag began, while its ghost lands.
    pub(crate) landing_source: Option<crate::drag::DragSource>,
    /// A drop handler asked for its ghost to land (`act.land_ghost()`).
    pub(crate) land_ghost: bool,
    /// The element whose tooltip is showing.
    pub(crate) tooltip: Option<String>,
    /// Set by `act.stop()` while a bubbling pointer event runs.
    pub(crate) stopped: bool,
    /// Each scope's laid-out size as of the last layout (`""` is the
    /// surface), for `cx.size()`.
    pub(crate) sizes: HashMap<String, (f32, f32)>,
    /// The scopes (by slot) whose size a view read with `cx.size()` in the
    /// build in progress: only a change to one of these builds again.
    pub(crate) sizes_read: std::cell::RefCell<std::collections::HashSet<u64>>,
    /// Virtual lists, by scope.
    pub(crate) lists: crate::list::Lists,
    /// The scroll offset of each virtual list's container, by scope.
    pub(crate) scroll_tops: HashMap<String, f32>,
    /// Offsets virtual lists moved to, to keep their anchor row in place.
    pub(crate) scroll_fixes: Vec<(String, f32)>,
    /// Every scroll container, in tree order, for [`Cx::scroll_state`].
    pub(crate) scroll_areas: Vec<crate::scroll::ScrollArea>,
    /// What views read of them, by slot: only a change to one of these
    /// builds again.
    pub(crate) scroll_reads: RefCell<HashMap<u64, crate::scroll::ScrollRead>>,
    pub(crate) clipboard: ClipboardSlot,
    /// The live values that move, and who watches them.
    pub(crate) lives: crate::live::Lives,
    /// What the host said about the device, and the haptics it is to play.
    pub(crate) device: crate::device::Device,
    /// The person asked for less motion (the system's Reduce Motion).
    pub(crate) reduced_motion: bool,
    /// Set by [`Act::instantly`]: the next frame's boxes jump to where
    /// layout puts them instead of springing there.
    pub(crate) instant: bool,
    /// Set by [`Act::at_once`]: everything the next frame changes lands
    /// at once, colors and opacity included.
    pub(crate) at_once: bool,
    /// While a press made from the keyboard runs (see [`Act::by_keys`]).
    pub(crate) by_keys: bool,
    /// While a press made with the pointer runs (see [`Act::by_pointer`]).
    pub(crate) by_pointer: bool,
    /// Where the pointer press being answered was (surface points).
    pub(crate) pressed_at: Option<(f32, f32)>,
    /// Focus is shown: it came from the keyboard or the app, not a pointer
    /// press (see [`Act::focus_visible`]).
    pub(crate) focus_visible: bool,
}

pub(crate) fn slot_id(path: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

impl Store {
    /// Record that the view building now depends on `dep`.
    pub(crate) fn depend(&mut self, dep: Dep) {
        for recording in &mut self.recording {
            recording.deps.insert(dep);
        }
    }

    pub(crate) fn read<T: Model>(&mut self) -> Rc<T> {
        self.depend(Dep::Model(ModelKey::of(ModelHandle::<T>::shared())));
        self.models.read::<T>()
    }

    pub(crate) fn update<T: Model>(&mut self, change: impl FnOnce(&mut T)) {
        self.models.update(change);
        self.dirty = true;
    }

    pub(crate) fn set_model<T: Model>(&mut self, value: T) {
        self.models.provide(value);
        self.dirty = true;
    }

    /// Pick up writes to the shared models made elsewhere (the host, or
    /// another `Ui` on the same models). True if any.
    pub(crate) fn sync_models(&mut self) -> bool {
        if self.models.clock() == self.model_clock {
            return false;
        }
        self.model_clock = self.models.clock();
        let mut changed = HashSet::new();
        self.models.changed_since(&mut self.model_seen, &mut changed);
        let any = !changed.is_empty();
        self.changed.extend(changed.into_iter().map(Dep::Model));
        self.dirty |= any;
        any
    }

    /// Whether models changed since this store last looked.
    pub(crate) fn models_moved(&self) -> bool {
        self.models.clock() != self.model_clock
    }

    pub(crate) fn begin_build(&mut self) {
        self.build += 1;
        self.declared.clear();
        self.diagnostics.clear();
        self.recording.clear();
        // Changes from here on (sizes recorded after this layout, focus
        // moved by it) are for the next build.
        self.stale = std::mem::take(&mut self.changed);
        self.stale_everything = std::mem::take(&mut self.everything);
        self.stale_theme = std::mem::take(&mut self.new_theme);
    }

    /// Drop the state of everything that was not declared this build: its
    /// part of the tree is gone. Memos not reached go with it.
    pub(crate) fn end_build(&mut self) {
        let build = self.build;
        self.slots.retain(|_, slot| slot.seen == build);
        self.memos.retain(|_, memo| memo.seen == build);
        self.scroll_reads.get_mut().retain(|_, read| read.build == build);
        self.lives.watches.get_mut().retain(|_, watch| watch.build == build);
        // A task whose view left the tree is cancelled with it.
        let slots = &self.slots;
        self.tasks.retain(|slot| slots.contains_key(&slot));
    }

    /// The scroll container with this label or key path: an exact path, a
    /// path ending in `/target`, or a label, in that order.
    pub(crate) fn scroll_area(&self, target: &str) -> Option<&crate::scroll::ScrollArea> {
        let suffix = format!("/{target}");
        let areas = &self.scroll_areas;
        areas
            .iter()
            .find(|area| area.path == target)
            .or_else(|| areas.iter().find(|area| area.path.ends_with(&suffix)))
            .or_else(|| areas.iter().find(|area| area.label.as_deref() == Some(target)))
    }

    /// A virtual list at `scope` was built: a memo skipped later keeps it.
    pub(crate) fn list_built(&mut self, scope: &str) {
        if let Some(recording) = self.recording.last_mut() {
            recording.lists.push(scope.to_string());
        }
    }

    /// Mark the state's readers stale without changing its value.
    pub(crate) fn touch(&mut self, id: u64) {
        if self.slots.contains_key(&id) {
            self.dirty = true;
            self.changed.insert(Dep::State(id));
        }
    }

    /// Whether the memo at `path` can be reused: its props are equal and
    /// nothing it read changed since it ran.
    fn memo_fresh<P: PartialEq + 'static>(&self, path: &str, props: &P, scoped: &Option<Rc<Theme>>, contexts: &[Provided]) -> bool {
        if self.stale_everything || self.stale_theme && scoped.is_none() {
            return false;
        }
        let Some(memo) = self.memos.get(path) else { return false };
        let recording = &memo.recording;
        memo.props.downcast_ref::<P>() == Some(props)
            && memo.scoped == *scoped
            && recording.deps.is_disjoint(&self.stale)
            && recording.contexts.iter().all(|(ty, seen)| context_same(contexts, *ty, seen))
            && recording.selectors.iter().all(|selector| self.selector_fresh(selector))
    }

    /// Whether the slice a selector picked is still what it picked: its
    /// model was not written, or was and the slice came out equal.
    fn selector_fresh(&self, selector: &Selector) -> bool {
        if !self.stale.contains(&Dep::Model(selector.key)) {
            return true;
        }
        self.models.any(selector.key).is_some_and(|model| (selector.same)(&*model))
    }

    /// Reuse the memo at `path`: replay what it did when it ran (states
    /// declared, lists and inner memos kept, diagnostics, frame requests,
    /// dependencies of the views around it) and return its output's root.
    /// The elements below the root are not copied: the root says whose
    /// they are ([`MemoMark`](crate::el::MemoMark)), and the runtime keeps
    /// their nodes from the last build or asks for a copy
    /// ([`Store::memo_children`]).
    fn memo_reuse(&mut self, path: &str, contexts: &[Provided]) -> Option<crate::El> {
        let build = self.build;
        let mut memo = self.memos.remove(path)?;
        memo.seen = build;
        let recording = &memo.recording;
        self.redeclare(&recording.declared);
        for inner in &recording.memos {
            if let Some(inner) = self.memos.get_mut(inner) {
                inner.seen = build;
            }
        }
        for list in &recording.lists {
            if let Some(list) = self.lists.get_mut(list) {
                list.seen = build;
            }
        }
        self.diagnostics.extend(recording.diagnostics.iter().cloned());
        if recording.wants_frame {
            self.frame_wanted = true;
        }
        for dep in &recording.deps {
            if let Dep::Size(slot) = dep {
                self.sizes_read.borrow_mut().insert(*slot);
            }
            if let Dep::ScrollRead(slot) = dep
                && let Some(read) = self.scroll_reads.get_mut().get_mut(slot)
            {
                read.build = build;
            }
            if let Dep::Live(slot) = dep
                && let Some(watch) = self.lives.watches.get_mut().get_mut(slot)
            {
                watch.build = build;
            }
        }
        for open in &mut self.recording {
            open.deps.extend(recording.deps.iter().copied());
            open.selectors.extend(recording.selectors.iter().cloned());
            for (ty, seen) in &recording.contexts {
                // What it read is still what is provided (it is fresh), so
                // where that is provided now says whose business it is.
                let depth = nearest(contexts, *ty).map(|(depth, _)| depth);
                open.note_context(*ty, depth, seen.clone());
            }
        }
        if let Some(outer) = self.recording.last_mut() {
            outer.memos.push(path.to_string());
            outer.memos.extend(recording.memos.iter().cloned());
            outer.lists.extend(recording.lists.iter().cloned());
            outer.diagnostics.extend(recording.diagnostics.iter().cloned());
            outer.wants_frame |= recording.wants_frame;
        }
        // A wrapper can return another memo's root with children of its
        // own. Those additions cannot be recovered from the inner memo.
        let whole = memo.el.memo.as_ref().is_some_and(|mark| {
            !mark.kept && mark.child_count != 0 && mark.child_count == memo.el.children.len()
        });
        let root = if whole {
            // The root alone: its children stay where they are.
            let children = std::mem::take(&mut memo.el.children);
            let mut root = memo.el.clone();
            memo.el.children = children;
            if let Some(mark) = &mut root.memo {
                mark.kept = true;
            }
            root
        } else {
            // A leaf, or already a root alone (with what its caller added).
            memo.el.clone()
        };
        self.memos.insert(path.to_string(), memo);
        self.memo_reuses += 1;
        Some(root)
    }

    /// Whether the memoized view at `path` was in the last build.
    pub(crate) fn has_memo(&self, path: &str) -> bool {
        self.memos.contains_key(path)
    }

    /// A copy of the elements below the root of the memo at `path`'s last
    /// output: for the runtime, when it cannot keep their nodes.
    pub(crate) fn memo_children(&self, path: &str) -> Option<Vec<crate::El>> {
        self.memos.get(path).map(|memo| memo.el.children.clone())
    }

    /// A problem found while a view builds: reported, and replayed when a
    /// memo around it is reused.
    fn problem(&mut self, message: String) {
        if let Some(recording) = self.recording.last_mut() {
            recording.diagnostics.push(message.clone());
        }
        self.diagnostics.push(message);
    }

    pub(crate) fn declare<T: Any>(&mut self, path: String, init: impl FnOnce() -> T) -> u64 {
        let id = slot_id(&path);
        if !self.declared.insert(id) {
            self.problem(format!(
                "state `{path}` is declared twice in one build. Each state needs a unique \
                 name within its scope: rename one, or wrap repeated views in `each(..)` or \
                 `cx.scope(key, ..)` so each gets its own scope."
            ));
        }
        let build = self.build;
        let stale = self.slots.get(&id).is_some_and(|slot| !slot.value.is::<T>() || !agrees::<T>(&*slot.value));
        if stale {
            self.problem(format!(
                "state `{path}` changed type to `{}`; its old value was discarded.",
                type_name::<T>()
            ));
            self.slots.remove(&id);
        }
        let slot = self.slots.entry(id).or_insert_with(|| Slot {
            value: Box::new(init()),
            path,
            type_name: type_name::<T>(),
            seen: build,
        });
        slot.seen = build;
        if let Some(recording) = self.recording.last_mut() {
            recording.declared.push(id);
        }
        id
    }

    /// Keep the states a skipped view declared last time alive.
    fn redeclare(&mut self, ids: &[u64]) {
        let build = self.build;
        for id in ids {
            if let Some(slot) = self.slots.get_mut(id) {
                slot.seen = build;
                self.declared.insert(*id);
            }
        }
        if let Some(recording) = self.recording.last_mut() {
            recording.declared.extend_from_slice(ids);
        }
    }

    pub(crate) fn get<T: Any + Clone>(&self, id: u64) -> Option<T> {
        self.get_ref(id).cloned()
    }

    pub(crate) fn get_ref<T: Any>(&self, id: u64) -> Option<&T> {
        self.slots.get(&id)?.value.downcast_ref::<T>().filter(|value| agrees::<T>(*value))
    }

    /// A state's value to change in place without telling its readers:
    /// for what a view sets up as it declares it.
    pub(crate) fn slot_mut<T: Any>(&mut self, id: u64) -> Option<&mut T> {
        self.slots.get_mut(&id)?.value.downcast_mut::<T>().filter(|value| agrees::<T>(&**value))
    }

    pub(crate) fn with_mut<T: Any>(&mut self, id: u64, change: impl FnOnce(&mut T)) {
        // A handler can outlive its state by one frame (the row was removed
        // by an earlier handler in the same batch). Writing to it is a no-op.
        if let Some(value) = self.slot_mut(id) {
            change(value);
            self.dirty = true;
            self.changed.insert(Dep::State(id));
        }
    }

    /// The path a live state (or target, or task) was declared at.
    pub(crate) fn slot_path(&self, id: u64) -> Option<&str> {
        self.slots.get(&id).map(|slot| slot.path.as_str())
    }

    /// The build in progress reads `dep` as changed from here on: for a
    /// state a view replaces while building (a task started over).
    pub(crate) fn stale_now(&mut self, dep: Dep) {
        self.stale.insert(dep);
    }

    /// `(path, type name)` of every live state, sorted by path.
    pub(crate) fn state_paths(&self) -> Vec<(String, &'static str)> {
        let mut paths: Vec<_> =
            self.slots.values().map(|slot| (slot.path.clone(), slot.type_name)).collect();
        paths.sort();
        paths
    }
}

/// A handle to one named local state. Copy it into handlers freely.
pub struct State<T> {
    pub(crate) id: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for State<T> {}

/// Two handles are equal when they name the same state.
impl<T> PartialEq for State<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<T> Eq for State<T> {}

impl<T> std::fmt::Debug for State<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State({:x})", self.id)
    }
}

impl<T: Any + Clone> State<T> {
    /// The current value. Call with a view's `Cx` or a handler's `Act`.
    pub fn get(self, cx: &impl Reads) -> T
    where
        T: Default,
    {
        cx.read_state(self.id)
    }

    /// Give it a new value.
    pub fn set(self, act: &mut Act, value: T) {
        act.store.with_mut(self.id, |slot: &mut T| *slot = value);
    }

    /// Change the value in place.
    pub fn update(self, act: &mut Act, change: impl FnOnce(&mut T)) {
        act.store.with_mut(self.id, change);
    }
}

impl<T> State<T> {
    /// Rebuild the views that read this state, as if it had changed, without
    /// giving it a new value: for state kept outside the store (an
    /// `Rc<RefCell<..>>` shared with the host) that this state stands for.
    /// Works from a handler's [`Act`] or from the host's [`Ui`](crate::Ui).
    /// Views that did not read it are not rebuilt.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// # use std::{cell::Cell, rc::Rc};
    /// let count = Rc::new(Cell::new(0));
    /// let shown = count.clone();
    /// let handle = Rc::new(Cell::new(None));
    /// let keep = handle.clone();
    /// let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
    /// let mut ui = Ui::new(theme, move |cx| {
    ///     let revision = cx.state("revision", || ());
    ///     revision.get(cx);
    ///     keep.set(Some(revision));
    ///     text(format!("{}", shown.get()))
    /// });
    /// ui.frame(200.0, 100.0, 0.0);
    /// count.set(1);
    /// handle.get().unwrap().touch(&mut ui);
    /// ui.frame(200.0, 100.0, 0.0);
    /// assert_eq!(ui.stats().builds, 2);
    /// ```
    pub fn touch(self, writer: &mut impl Writes) {
        writer.store_mut().touch(self.id);
    }
}

/// A handle to one element, for handlers to focus it or scroll to it:
/// declared by name in a view ([`Cx::target`]) and given to the element
/// with [`El::target`](crate::El::target). Copy it into handlers freely.
/// A string still names an element from outside the tree, for tests and
/// agents ([`Act::focus`], [`Ui::find_label`](crate::Ui::find_label)).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Target {
    pub(crate) id: u64,
}

/// What a target's slot holds: nothing but its name and its life.
struct TargetMark;

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Target({:x})", self.id)
    }
}

impl Target {
    /// Move keyboard focus to the element carrying this target, once the
    /// tree is rebuilt with the caller's changes, as [`Act::focus`] does by
    /// name. From a handler's [`Act`] or the host's [`Ui`](crate::Ui). An
    /// element that is not in the tree, or not focusable, is reported in
    /// the diagnostics.
    pub fn focus(self, to: &mut impl Writes) {
        to.store_mut().requests.push(Request::FocusTarget(self.id));
    }

    /// Scroll every scroll container around the element carrying this
    /// target just far enough that it is fully visible, as
    /// [`Act::scroll_to`] does by name. From a view, use
    /// [`Cx::scroll_to_target`].
    pub fn scroll_to(self, to: &mut impl Writes) {
        to.store_mut().requests.push(Request::ScrollToTarget(self.id));
    }

    /// Select the byte range `anchor..focus` in the field carrying this
    /// target (and focus it), as [`Act::select`] does by name.
    pub fn select(self, to: &mut impl Writes, anchor: usize, focus: usize) {
        to.store_mut().requests.push(Request::SelectTarget(self.id, anchor, focus));
    }
}

pub(crate) mod sealed {
    pub trait Sealed {}
}

/// Anything that changes what the next frame shows: [`Act`] in handlers and
/// the host's [`Ui`](crate::Ui) between frames. States are marked changed
/// through it ([`State::touch`]), model instances written
/// ([`ModelHandle::update`]) and targets focused ([`Target::focus`]).
pub trait Writes: sealed::Sealed {
    #[doc(hidden)]
    #[allow(private_interfaces)]
    fn store_mut(&mut self) -> &mut Store;
}

impl Writes for Act<'_> {
    #[allow(private_interfaces)]
    fn store_mut(&mut self) -> &mut Store {
        self.store
    }
}

/// Anything a state can be read through: a view's [`Cx`], a handler's
/// [`Act`], the host's [`Ui`](crate::Ui) between frames, and a driver's
/// [`Values`](crate::live::Values).
pub trait Reads: sealed::Sealed {
    #[doc(hidden)]
    #[allow(private_interfaces)]
    fn store(&self) -> &Store;
    #[doc(hidden)]
    fn read_state<T: Any + Clone + Default>(&self, id: u64) -> T {
        self.store().get(id).unwrap_or_default()
    }
    /// Record that whatever is building depends on `dep`: only a view's
    /// `Cx` records.
    #[doc(hidden)]
    #[allow(private_interfaces)]
    fn note(&self, _dep: Dep) {}
}

/// The context a view function builds with. Read-only.
pub struct Cx<'a> {
    pub(crate) store: &'a mut Store,
    pub(crate) theme: &'a Theme,
    /// The theme views here are built in, where [`Cx::themed`] set one.
    pub(crate) scoped: Option<Rc<Theme>>,
    pub(crate) scope: Vec<String>,
    /// State reads through `&Cx`, folded into the open recordings by the
    /// next `&mut` call.
    pub(crate) reads: RefCell<Vec<Dep>>,
    /// Context and selector reads through `&Cx`, folded in with them.
    pub(crate) noted: RefCell<Noted>,
    /// What the views around this one provided ([`Cx::provide`]),
    /// outermost first.
    pub(crate) contexts: Vec<Provided>,
    /// How much of `scope` is the view's: what follows is the scopes of the
    /// components it is building ([`Cx::component`]), which name states and
    /// nothing else.
    pub(crate) view_len: usize,
}

impl sealed::Sealed for Cx<'_> {}
impl Reads for Cx<'_> {
    #[allow(private_interfaces)]
    fn store(&self) -> &Store {
        self.store
    }
    fn read_state<T: Any + Clone + Default>(&self, id: u64) -> T {
        // Recording needs `&mut`; the recordings are interior to the build,
        // so a shared read goes through a cell.
        self.reads.borrow_mut().push(Dep::State(id));
        self.store.get(id).unwrap_or_default()
    }
    #[allow(private_interfaces)]
    fn note(&self, dep: Dep) {
        self.reads.borrow_mut().push(dep);
    }
}

impl<'a> Cx<'a> {
    pub(crate) fn new(store: &'a mut Store, theme: &'a Theme) -> Self {
        Cx {
            store,
            theme,
            scoped: None,
            scope: Vec::new(),
            reads: RefCell::new(Vec::new()),
            noted: RefCell::new(Noted::default()),
            contexts: Vec::new(),
            view_len: 0,
        }
    }

    /// Fold reads made through `&Cx` into the open recordings.
    pub(crate) fn flush_reads(&mut self) {
        let reads = std::mem::take(&mut *self.reads.borrow_mut());
        for dep in reads {
            self.store.depend(dep);
        }
        let noted = std::mem::take(&mut *self.noted.borrow_mut());
        if self.store.recording.is_empty() {
            return;
        }
        for (ty, depth) in noted.contexts {
            let seen = depth.and_then(|depth| self.contexts.get(depth)).cloned();
            for open in &mut self.store.recording {
                open.note_context(ty, depth, seen.clone());
            }
        }
        for selector in noted.selectors {
            for open in &mut self.store.recording {
                open.selectors.push(selector.clone());
            }
        }
    }

    /// The scope of the view building now, without the components it is in.
    fn view_scope(&self) -> String {
        self.scope[..self.view_len.min(self.scope.len())].join("/")
    }

    /// A snapshot of the shared model `T`.
    pub fn read<T: Model>(&self) -> Rc<T> {
        ModelHandle::<T>::shared().read(self)
    }

    /// One value picked from the shared model `T`. A memoized view
    /// ([`Cx::memo`]) that read `T` only this way runs again when what it
    /// picked comes out different, not on every write to `T`: a row that
    /// shows whether it is the active tab is not rebuilt when another
    /// tab's title changes. `pick` runs again on each write to `T`, so keep
    /// it a lookup; it must give the same answer for the same model.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// #[derive(Clone, Default)]
    /// struct Tabs { active: usize, titles: Vec<String> }
    ///
    /// fn tab(cx: &mut Cx, index: usize) -> El {
    ///     cx.memo(index, index, |cx, &index| {
    ///         let active = cx.select::<Tabs, _>(move |tabs| tabs.active == index);
    ///         el().size(80.0, 28.0).selected(active)
    ///     })
    /// }
    /// ```
    pub fn select<T: Model, R: PartialEq + Clone + 'static>(&self, pick: impl Fn(&T) -> R + 'static) -> R {
        ModelHandle::<T>::shared().select(self, pick)
    }

    /// The instance of the model `T` this subtree was given: the nearest
    /// [`ModelHandle<T>`] provided with [`Cx::provide`], or the shared one.
    /// A view written with it works for the one instance an app has and
    /// for each of several.
    pub fn model<T: Model>(&self) -> ModelHandle<T> {
        *self.context::<ModelHandle<T>>()
    }

    /// Build `view` with `value` as context: every view in it reads the
    /// nearest value of that type with [`Cx::context`]. Context is read by
    /// asking, never inherited: an element's size, ink or spacing does not
    /// change because of what is provided above it.
    ///
    /// A memoized view below that read a context runs again when a
    /// different value is provided (by `==`), as it does for a new theme.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// #[derive(Clone, Copy, Default, PartialEq)]
    /// enum Density { #[default] Regular, Compact }
    ///
    /// fn row_height(cx: &Cx) -> f32 {
    ///     match *cx.context::<Density>() {
    ///         Density::Regular => 32.0,
    ///         Density::Compact => 24.0,
    ///     }
    /// }
    ///
    /// fn sidebar(cx: &mut Cx) -> El {
    ///     cx.provide(Density::Compact, |cx| el().height(row_height(cx)))
    /// }
    /// ```
    pub fn provide<T: PartialEq + 'static, R>(&mut self, value: T, view: impl FnOnce(&mut Cx) -> R) -> R {
        self.flush_reads();
        self.contexts.push(Provided::new(value));
        let built = view(self);
        self.flush_reads();
        self.contexts.pop();
        built
    }

    /// The nearest `T` provided around this view ([`Cx::provide`]), or
    /// `T::default()` where none was.
    pub fn context<T: Default + 'static>(&self) -> Rc<T> {
        self.try_context().unwrap_or_default()
    }

    /// The nearest `T` provided around this view, if any was: for a context
    /// with no sensible default.
    pub fn try_context<T: 'static>(&self) -> Option<Rc<T>> {
        let ty = TypeId::of::<T>();
        let found = nearest(&self.contexts, ty);
        self.noted.borrow_mut().contexts.push((ty, found.map(|(depth, _)| depth)));
        found.and_then(|(_, provided)| Rc::clone(&provided.value).downcast::<T>().ok())
    }

    /// The host clock, in seconds: the time the host passed to
    /// [`Ui::frame_at`](crate::Ui::frame_at), or the sum of the `dt`s it
    /// passed to [`Ui::frame`](crate::Ui::frame). Reading it does not make
    /// the view rebuild on later frames; ask for that with
    /// [`Cx::request_frame`] or [`Cx::animate_while`].
    pub fn now(&mut self) -> f64 {
        self.store.depend(Dep::Time);
        self.store.now
    }

    /// [`Cx::now`] without being remembered for it: a view under
    /// [`Cx::memo`] that read only this is reused as time passes. For motion
    /// that asks for its own frames while it runs ([`Cx::animate_while`],
    /// which does depend on the time) and holds still otherwise.
    pub fn peek_now(&self) -> f64 {
        self.store.now
    }

    /// Build again on the next frame: for visuals sampled from
    /// [`Cx::now`] (a spinner, a progress sweep). Ask again in that build to
    /// keep going. Frames without a request do not rebuild.
    pub fn request_frame(&mut self) {
        self.store.depend(Dep::Time);
        self.store.depend(Dep::Frame);
        self.store.frame_wanted = true;
        if let Some(recording) = self.store.recording.last_mut() {
            recording.wants_frame = true;
        }
    }

    /// Build again at host time `at`, with no frames until then: for a view
    /// whose look changes once at a known time. The host is asked to wake
    /// for it ([`Ui::wake_in`](crate::Ui::wake_in)). `name` is scoped as a
    /// [`state`](Cx::state)'s; a newer call under it replaces the waiting
    /// one, and `None` takes it back.
    pub fn rebuild_at(&mut self, name: &str, at: Option<f64>) {
        self.store.depend(Dep::Time);
        let mut key = format!("rebuild:{}", self.scope.join("/"));
        key.push('/');
        key.push_str(name);
        self.store.timers.retain(|t| t.key != key);
        if let Some(due) = at.filter(|at| at.is_finite()) {
            self.store.timers.push(Timer { key, due, handler: Box::new(|act| act.request_frame()) });
        }
    }

    /// Build again in the frame after a [`Waker::wake`](crate::Waker::wake)
    /// from any thread: for views showing what another thread produces (a
    /// pty's output, a download). Unlike [`Cx::request_frame`], nothing runs
    /// until something wakes.
    pub fn rebuild_on_wake(&mut self) {
        self.store.depend(Dep::Wake);
    }

    /// A [`Waker`](crate::Waker) for this UI, to hand to another thread.
    pub fn waker(&self) -> crate::Waker {
        self.store.waker.clone()
    }

    /// `request_frame()` while `running` is true: the declarative form.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn spinner(cx: &mut Cx) -> El {
    ///     let turn = (cx.now() * 360.0) as f32 % 360.0;
    ///     cx.animate_while(true);
    ///     el().size(16.0, 16.0).rotate(turn)
    /// }
    /// ```
    pub fn animate_while(&mut self, running: bool) {
        if running {
            self.request_frame();
        }
    }

    /// [`Act::scroll_to`] from a view, for what this build just placed: once
    /// the tree is laid out, every scroll container around the element with
    /// this label or key path moves just far enough to show it. Ask when
    /// what should be shown changes, not on every build, or the user can
    /// never scroll away from it.
    pub fn scroll_to(&mut self, target: &str) {
        self.store.requests.push(Request::ScrollTo(target.to_string()));
    }

    /// [`Cx::scroll_to`], for the element carrying `target`.
    pub fn scroll_to_target(&mut self, target: Target) {
        self.store.requests.push(Request::ScrollToTarget(target.id));
    }

    /// The path of something named `name` in the current scope.
    pub(crate) fn named(&self, name: &str) -> String {
        let mut path = self.scope.join("/");
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str(name);
        path
    }

    /// Declare a named local state in the current scope. `init` runs only the
    /// first time this state appears.
    pub fn state<T: Any>(&mut self, name: &str, init: impl FnOnce() -> T) -> State<T> {
        let path = self.named(name);
        State { id: self.store.declare(path, init), marker: PhantomData }
    }

    /// Declare a named target in the current scope: a handle to hand to one
    /// element ([`El::target`](crate::El::target)) and to the handlers that
    /// focus it or scroll to it ([`Target::focus`], [`Target::scroll_to`]).
    /// Unlike a label or a key path, it cannot be misspelt, and it still
    /// names its element after a title is translated or a wrapper is added.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn search(cx: &mut Cx) -> El {
    ///     let query = cx.state("query", String::new);
    ///     let input = cx.target("input");
    ///     row()
    ///         .child(field(query).target(input))
    ///         .child(text("Search").on_press(move |act| input.focus(act)))
    /// }
    /// ```
    pub fn target(&mut self, name: &str) -> Target {
        // Its own names: a target and a state may share one.
        let path = self.named(&format!("target:{name}"));
        Target { id: self.store.declare(path, || TargetMark) }
    }

    /// Run `view` in a child scope named `key`, so its states get their own
    /// identity. The returned element takes `key` unless it already has one.
    pub fn scope(&mut self, key: impl Into<crate::el::Id>, view: impl FnOnce(&mut Cx) -> crate::El) -> crate::El {
        let key = key.into();
        let around = self.view_len;
        self.scope.push(key.0.clone());
        self.view_len = self.scope.len();
        let mut el = view(self);
        if el.scope.is_none() {
            el.scope = Some(self.scope.join("/").into());
        }
        self.scope.pop();
        self.view_len = around;
        if el.key.is_none() {
            el.key = Some(key);
        }
        el
    }

    /// Run `build` in a scope of its own for the component `name`, so the
    /// states, targets, tasks and timers it names cannot meet its caller's:
    /// a component calls this once around everything it declares, and its
    /// caller need not know which names it uses. They show in the tree as
    /// `caller/<name>/state`.
    ///
    /// The scope names things and nothing else: the elements `build`
    /// returns keep their keys and paths, and [`Cx::size`] and
    /// [`Cx::focused`] inside it are still the calling view's. Two of one
    /// component in one view share the scope, as two calls of one function
    /// would: give each its own with [`each`](crate::each),
    /// [`Cx::scope`], or a name that says which (`"edge:left"`).
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn disclosure(cx: &mut Cx, title: &str) -> El {
    ///     cx.component("disclosure", |cx| {
    ///         let open = cx.state("open", || false);
    ///         text(title).on_press(move |act| open.update(act, |open| *open = !*open))
    ///     })
    /// }
    ///
    /// fn panel(cx: &mut Cx) -> El {
    ///     // The caller's own `open` is a different state.
    ///     let open = cx.state("open", || true);
    ///     column().child(disclosure(cx, "Details")).expanded(open.get(cx))
    /// }
    /// ```
    pub fn component<R>(&mut self, name: &str, build: impl FnOnce(&mut Cx) -> R) -> R {
        self.scope.push(format!("<{name}>"));
        let built = build(self);
        self.scope.pop();
        built
    }

    /// [`Cx::scope`], remembered: `view` runs again only when `props`
    /// differ from last build's or something it read changed since (a
    /// state, a model, focus, a drag, its size, the clock, a new theme).
    /// Otherwise its last element is used as is, without running it, and
    /// its states, inner memos and virtual lists stay alive.
    ///
    /// `props` is everything the view uses that it does not read through
    /// `cx`: values it captures from outside (a row's data, a style) must
    /// be in it, or the view shows them stale. `ui.stats()` counts memos
    /// run (`memo_runs`) and reused (`memo_reuses`).
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn row(cx: &mut Cx, title: &str) -> El {
    ///     cx.memo(title.to_string(), title.to_string(), |cx, title| {
    ///         let open = cx.state("open", || false);
    ///         let label = if open.get(cx) { format!("{title} (open)") } else { title.clone() };
    ///         text(label).on_press(move |act| open.update(act, |o| *o = !*o))
    ///     })
    /// }
    /// ```
    pub fn memo<P: PartialEq + 'static>(
        &mut self,
        key: impl Into<crate::el::Id>,
        props: P,
        view: impl FnOnce(&mut Cx, &P) -> crate::El,
    ) -> crate::El {
        self.flush_reads();
        let key = key.into();
        self.scope.push(key.0.clone());
        let path = self.scope.join("/");
        if self.store.memo_fresh(&path, &props, &self.scoped, &self.contexts)
            && let Some(el) = self.store.memo_reuse(&path, &self.contexts)
        {
            self.scope.pop();
            return el;
        }
        let around = self.view_len;
        self.view_len = self.scope.len();
        self.store.recording.push(Recording { context_base: self.contexts.len(), ..Recording::default() });
        let mut el = view(self, &props);
        self.flush_reads();
        let shared: Rc<str> = path.as_str().into();
        if el.scope.is_none() {
            el.scope = Some(shared.clone());
        }
        self.scope.pop();
        self.view_len = around;
        if el.key.is_none() {
            el.key = Some(key);
        }
        // Whose elements these are, for the runtime to keep their nodes
        // while this view is reused. (A view that returns another memo's
        // output as its own is already marked as that memo's.)
        if el.memo.is_none() {
            el.memo = Some(crate::el::MemoMark { path: shared, child_count: el.children.len(), kept: false });
        }
        let recording = self.store.recording.pop().unwrap_or_default();
        if let Some(outer) = self.store.recording.last_mut() {
            outer.absorb(&recording);
            outer.memos.push(path.clone());
        }
        let build = self.store.build;
        let memo = Memo { props: Box::new(props), scoped: self.scoped.clone(), el: el.clone(), recording, seen: build };
        self.store.memos.insert(path, memo);
        self.store.memo_runs += 1;
        el
    }

    /// The element being dragged, as it was when the drag began (its box
    /// and where the pointer took hold), while a drag is on: for building
    /// its ghost. Builds again when a drag starts or ends.
    pub fn drag_source(&self) -> Option<crate::drag::DragSource> {
        self.reads.borrow_mut().push(Dep::Drag);
        Some(self.store.drag.as_ref()?.source.clone())
    }

    /// The payload of the drag in progress, if it carries a `T`. Builds
    /// again when a drag starts or ends.
    pub fn dragging<T: std::any::Any + Clone>(&self) -> Option<T> {
        self.reads.borrow_mut().push(Dep::Drag);
        let drag = self.store.drag.as_ref()?;
        drag.payload.as_ref()?.downcast_ref::<T>().cloned()
    }

    /// Where the item being dragged in the `.sortable(name)` list would
    /// land, while it is dragged. Builds again whenever that changes.
    pub fn sorting(&self, name: &str) -> Option<crate::drag::Sorting> {
        self.reads.borrow_mut().push(Dep::Drag);
        match &self.store.drag.as_ref()?.sorting {
            Some((list, sorting)) if &**list == name => Some(*sorting),
            _ => None,
        }
    }

    /// The size this view's element was laid out at in the last layout:
    /// the element `cx.scope(..)` (or `each(..)`) returned for this scope,
    /// or the surface for the root view. `None` before its first layout.
    /// When layout gives it a different size, the view builds again in the
    /// same frame, so it can choose what to build for the space it has
    /// (how many rows fit, a compact layout). The element's size must not
    /// depend on what it builds for it, or it may never settle; it is built
    /// at most three times a frame.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn rows(cx: &mut Cx) -> El {
    ///     let (_, height) = cx.size().unwrap_or((0.0, 0.0));
    ///     let fit = (height / 20.0) as usize;
    ///     column().fill_width().fill_height().children((0..fit).map(|i| text(format!("row {i}"))))
    /// }
    /// # fn app(cx: &mut Cx) -> El { cx.scope("rows", rows) }
    /// ```
    pub fn size(&self) -> Option<(f32, f32)> {
        let scope = self.view_scope();
        let slot = slot_id(&scope);
        self.reads.borrow_mut().push(Dep::Size(slot));
        self.store.sizes_read.borrow_mut().insert(slot);
        self.store.sizes.get(&scope).copied()
    }

    /// Where the scroll container with this label or key path is (named as
    /// for [`Cx::scroll_to`], among scroll containers). `None` until it has
    /// been laid out; the view then builds again in the same frame.
    ///
    /// The view builds again whenever the answer changes, which is every
    /// frame of a scroll: for a view that only cares whether there is more
    /// to see, [`Cx::scroll_edges`] builds far less. What it builds must not
    /// change the container's content size, or it may never settle.
    pub fn scroll_state(&self, target: &str) -> Option<crate::scroll::ScrollState> {
        self.read_scroll(target, false)
    }

    /// Which sides of the scroll container with this label or key path have
    /// content out of view: for edge hairlines and fades. The view builds
    /// again only when one of them flips, not as the offset moves.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn sidebar(cx: &mut Cx) -> El {
    ///     let edges = cx.scroll_edges("rows").unwrap_or_default();
    ///     let hairline = |on: bool| el().fill_width().height(1.0).opacity(if on { 1.0 } else { 0.0 }).fill(Tok::Raised);
    ///     column()
    ///         .fill_height()
    ///         .child(hairline(edges.before))
    ///         .child(column().key("rows").fill_height().scroll())
    ///         .child(hairline(edges.after))
    /// }
    /// ```
    pub fn scroll_edges(&self, target: &str) -> Option<crate::scroll::ScrollEdges> {
        self.read_scroll(target, true).map(crate::scroll::ScrollState::edges)
    }

    fn read_scroll(&self, target: &str, edges: bool) -> Option<crate::scroll::ScrollState> {
        let slot = slot_id(&format!("{}:{target}", if edges { "edges" } else { "state" }));
        self.reads.borrow_mut().push(Dep::ScrollRead(slot));
        let seen = self.store.scroll_area(target).map(|area| area.state);
        let watch = if edges {
            crate::scroll::ScrollWatch::Edges(seen.map(crate::scroll::ScrollState::edges))
        } else {
            crate::scroll::ScrollWatch::State(seen)
        };
        let read = crate::scroll::ScrollRead { target: target.to_string(), watch, build: self.store.build };
        self.store.scroll_reads.borrow_mut().insert(slot, read);
        seen
    }

    /// What moves the scroll container with this label or key path now: a
    /// finger, its momentum, or the app. The view builds again when that
    /// changes.
    pub fn scroll_motion(&self, target: &str) -> crate::ScrollMotion {
        let slot = slot_id(&format!("motion:{target}"));
        self.reads.borrow_mut().push(Dep::ScrollRead(slot));
        let seen = self.store.scroll_area(target).map(|area| area.motion).unwrap_or_default();
        let read = crate::scroll::ScrollRead { target: target.to_string(), watch: crate::scroll::ScrollWatch::Motion(seen), build: self.store.build };
        self.store.scroll_reads.borrow_mut().insert(slot, read);
        seen
    }

    /// Content coordinates to materialize in a shared scroller. Leave exact
    /// spacers for skipped content. Before layout only the leading overscan
    /// is known. Layout and large jumps refresh the interval before paint.
    /// Small deltas consume half the overscan without invalidating the view.
    pub fn scroll_window(&self, target: &str, overscan: f32) -> std::ops::Range<f32> {
        use crate::scroll::{ScrollRead, ScrollWatch};
        let overscan = if overscan.is_finite() { overscan.max(0.0) } else { 0.0 };
        let slot = slot_id(&format!("window:{overscan}:{target}"));
        self.reads.borrow_mut().push(Dep::ScrollRead(slot));
        let area = self.store.scroll_area(target);
        let mut reads = self.store.scroll_reads.borrow_mut();
        let origin = match reads.get(&slot) {
            Some(read) if read.sees(area) => match read.watch {
                ScrollWatch::Window { origin, .. } => origin,
                _ => unreachable!(),
            },
            _ => area.map(|a| (a.state.offset, a.viewport)),
        };
        let watch = ScrollWatch::Window { origin, overscan };
        reads.insert(slot, ScrollRead { target: target.to_string(), watch, build: self.store.build });
        let (offset, viewport) = origin.unwrap_or_default();
        (offset - overscan).max(0.0)..offset + viewport + overscan
    }

    /// True when the focused element was built by this view or by a view
    /// inside it (a `cx.scope(..)` or `each(..)` below this one). Focus
    /// changes rebuild, so a view can style itself or show a popover on it.
    pub fn focused(&self) -> bool {
        let here = self.view_scope();
        self.reads.borrow_mut().push(Dep::Focus(slot_id(&here)));
        let Some(focus) = &self.store.focus_scope else { return false };
        here.is_empty() || *focus == here || focus.starts_with(&format!("{here}/"))
    }

    /// The theme this view is built in.
    pub fn theme(&self) -> &Theme {
        self.theme
    }

    /// Build `view` in `theme`: views in it read `theme` from
    /// [`Cx::theme`] (parts that compute colors from it get its colors),
    /// what it returns paints in it ([`El::theme`](crate::El::theme)), and
    /// memoized views in it build again when it changes. For a sidebar
    /// travelling with a space switch's theme while the rest of the window
    /// keeps the `Ui`'s.
    pub fn themed(&mut self, theme: &Theme, view: impl FnOnce(&mut Cx) -> crate::El) -> crate::El {
        self.flush_reads();
        let scoped = Rc::new(theme.clone());
        let mut inner = Cx {
            store: &mut *self.store,
            theme: &scoped,
            scoped: Some(scoped.clone()),
            scope: std::mem::take(&mut self.scope),
            reads: RefCell::new(Vec::new()),
            noted: RefCell::new(Noted::default()),
            contexts: std::mem::take(&mut self.contexts),
            view_len: self.view_len,
        };
        let mut el = view(&mut inner);
        inner.flush_reads();
        self.scope = std::mem::take(&mut inner.scope);
        self.contexts = std::mem::take(&mut inner.contexts);
        drop(inner);
        el.theme = Some(scoped);
        el
    }

    /// True when the person asked for less motion ([`Ui::set_reduced_motion`](crate::Ui::set_reduced_motion)).
    /// Springs already stop moving things then; a view reads this to choose
    /// a different motion altogether (a cross-fade for a slide, a still mark
    /// for a busy spinner).
    pub fn reduced_motion(&self) -> bool {
        self.store.reduced_motion
    }

    /// True when the host or a handler asked this frame's layout changes to
    /// land at once ([`Ui::instantly`](crate::Ui::instantly) / [`Act::instantly`]),
    /// such as live sidebar or window resizing. Manual springs inside views
    /// read this alongside [`Cx::reduced_motion`] so they snap with the rest
    /// of the tree instead of trailing behind the pointer.
    pub fn instant(&self) -> bool {
        self.store.instant
    }

    /// Device pixels per point where this UI is drawn (2 on a Retina
    /// display, 1.5 on some scaled ones), as the host reports it with
    /// [`Ui::set_pixel_scale`](crate::Ui::set_pixel_scale); 1 until it
    /// does. For lines that must be whole device pixels: a view that reads
    /// it builds again when it changes.
    pub fn pixel_scale(&self) -> f32 {
        self.reads.borrow_mut().push(Dep::Scale);
        self.store.pixel_scale.unwrap_or(1.0)
    }

    /// Whether the window this UI is in has the keyboard, as the host says
    /// with [`Ui::set_window_active`](crate::Ui::set_window_active); `true`
    /// until it does. Focus stays where it is while another window is used,
    /// so a view that draws a caret shows it while this and
    /// [`Cx::focused`] both hold. Fields do so on their own.
    pub fn window_active(&self) -> bool {
        self.reads.borrow_mut().push(Dep::Window);
        !self.store.window_inactive
    }

    pub(crate) fn diagnose(&mut self, message: String) {
        self.store.problem(message);
    }
}

/// The context a handler runs with. Handlers run between frames, never while
/// the tree is being built.
pub struct Act<'a> {
    pub(crate) store: &'a mut Store,
}

impl sealed::Sealed for Act<'_> {}
impl Reads for Act<'_> {
    #[allow(private_interfaces)]
    fn store(&self) -> &Store {
        self.store
    }
}

impl Act<'_> {
    /// The shared model `T`, with every write this handler has made to it.
    pub fn read<T: Model>(&mut self) -> Rc<T> {
        self.store.read::<T>()
    }

    /// Change the shared model `T`. The next frame rebuilds.
    pub fn update<T: Model>(&mut self, change: impl FnOnce(&mut T)) {
        self.store.update(change);
    }

    /// Move keyboard focus to the element with this label or key path
    /// (`"Address"`, `"sidebar/tabs/42"`), once the tree is rebuilt with
    /// this handler's changes. A field's whole text is selected, as when
    /// Tab reaches it. Unknown names are reported in the diagnostics.
    pub fn focus(&mut self, target: &str) {
        self.store.requests.push(Request::Focus(target.to_string()));
    }

    /// The press this handler answers (a pointer going down) does not
    /// become a drag: a drag source's press with a gesture of its own
    /// (⌘-press on a favourite). A drag a quick move already lifted is
    /// cancelled, dropping nothing. The next press may drag as usual.
    pub fn no_drag(&mut self) {
        self.store.requests.push(Request::NoDrag);
    }

    /// Move keyboard focus to the first focusable element (in tree order)
    /// keyed exactly `key`, once the tree is rebuilt with this handler's
    /// changes: by key, never by a label that a translation or a title
    /// change could move. A field's whole text is selected (the command
    /// bar opening on the address, ready to replace). Not found is
    /// reported in the diagnostics.
    pub fn focus_key(&mut self, key: &str) {
        self.store.requests.push(Request::FocusKey(key.to_string()));
    }

    /// Take keyboard focus away from whatever has it.
    pub fn blur(&mut self) {
        self.store.requests.push(Request::Blur);
    }

    /// Scroll every scroll container around the element with this label or
    /// key path just far enough that it is fully visible, with a spring.
    pub fn scroll_to(&mut self, target: &str) {
        self.store.requests.push(Request::ScrollTo(target.to_string()));
    }

    /// Select the byte range `anchor..focus` in the field with this label or
    /// key path (and focus it), once the tree is current. For inline
    /// autocomplete: write the completed value, then select the part the
    /// user did not type.
    pub fn select(&mut self, target: &str, anchor: usize, focus: usize) {
        self.store.requests.push(Request::Select(target.to_string(), anchor, focus));
    }

    /// Have a screen reader read `text` out when it is done with what it is
    /// saying: something that happened and shows nowhere near what has
    /// focus ("Copied", "3 results"). Text that stays on screen belongs in
    /// an element with [`Role::Status`](crate::Role::Status) instead.
    /// Nothing without a screen reader.
    pub fn announce(&mut self, text: impl Into<String>) {
        self.store.announce.push((text.into(), false));
    }

    /// [`Act::announce`], cutting off what is being said: a failure, or
    /// something that cannot wait.
    pub fn announce_now(&mut self, text: impl Into<String>) {
        self.store.announce.push((text.into(), true));
    }

    /// Take a screen reader's cursor to the element with this name or key
    /// path: to what a press made appear, or to the next row when the one it
    /// was on is gone. Nothing without a screen reader, and keyboard focus
    /// stays ([`Act::focus`] moves both).
    pub fn read_from(&mut self, target: impl Into<String>) {
        self.store.read_from = Some(target.into());
    }

    /// The host clock, in seconds.
    pub fn now(&self) -> f64 {
        self.store.now
    }

    /// Run `handler` once, `seconds` from now on the host clock, with no
    /// input to start it: the first frame at or after that time runs it,
    /// before building, and the host is asked to wake for it
    /// ([`Ui::wake_in`](crate::Ui::wake_in)). A newer call under the same
    /// `key` takes the waiting one's place, so "release the swipe after
    /// 90 ms of scroll silence" is one `after` per scroll.
    ///
    /// "Now" is the clock of the frame the calling handler runs in; for a
    /// handler run during input (`on_key`, `on_scroll`), the last frame's.
    pub fn after(&mut self, key: &str, seconds: f64, handler: impl FnOnce(&mut Act) + 'static) {
        let seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
        self.store.timers.retain(|t| t.key != key);
        self.store.timers.push(Timer { key: key.to_string(), due: self.store.now + seconds, handler: Box::new(handler) });
    }

    /// The modifier keys held during the input this handler answers: ⌘ for
    /// "open in a new tab" on a press, shift to extend. Handlers that get a
    /// [`Pointer`](crate::Pointer) or [`KeyPress`](crate::KeyPress) have
    /// them there too.
    pub fn modifiers(&self) -> crate::input::Modifiers {
        self.store.modifiers
    }

    /// What this handler changes takes effect at once: boxes that move or
    /// resize in the next frame because of it jump there instead of
    /// springing (their colors and opacity still animate). For changes that
    /// follow the pointer frame by frame, like a resize handle's width,
    /// where a spring would trail behind the hand.
    pub fn instantly(&mut self) {
        self.store.instant = true;
    }

    /// Everything this handler changes lands in the next frame, with no
    /// animation at all: boxes, colors and opacity. For changes driven
    /// from the keyboard (arrow keys moving a selection, a shortcut
    /// switching a segment), which happen too often, and too
    /// deliberately, to wait on a transition.
    pub fn at_once(&mut self) {
        self.store.instant = true;
        self.store.at_once = true;
    }

    /// Whether the press this handler answers came from the keyboard
    /// (Enter or Space on the focused element) rather than the pointer.
    /// Such a press already lands at once ([`Act::at_once`]).
    pub fn by_keys(&self) -> bool {
        self.store.by_keys
    }

    /// Whether the press this handler answers came from the pointer (a
    /// release over the element, or the down for `on_press_down`), rather
    /// than the keyboard or assistive technology. A control that acts on
    /// the pointer's down acts in `on_press` only when this is false.
    pub fn by_pointer(&self) -> bool {
        self.store.by_pointer
    }

    /// Where the pointer pressed, in surface points, for a press made with
    /// it (the down for `on_press_down`, the release for `on_press`): what
    /// a control hangs a popover from. `None` from the keyboard or
    /// assistive technology.
    pub fn pressed_at(&self) -> Option<(f32, f32)> {
        self.store.pressed_at
    }

    /// Whether focus is showing its ring: it got where it is by the
    /// keyboard (or the app), not by a pointer press. A focus handler
    /// (`on_focus_change`) reads it to open what keyboard focus should open
    /// and a click should not.
    pub fn focus_visible(&self) -> bool {
        self.store.focus_visible
    }

    /// True when the person asked for less motion, as [`Cx::reduced_motion`]:
    /// a handler starting a motion of its own (a slide, say) reads it.
    pub fn reduced_motion(&self) -> bool {
        self.store.reduced_motion
    }

    /// Run another frame, and rebuild in it, even if this handler changes
    /// nothing.
    pub fn request_frame(&mut self) {
        self.store.frame_wanted = true;
        self.store.dirty = true;
        self.store.changed.insert(Dep::Time);
    }

    /// The clipboard the host gave the `Ui` (`ui.set_clipboard(..)`), or
    /// its private in-memory one: for copy and paste in elements that are
    /// not fields.
    pub fn clipboard(&mut self) -> &mut dyn crate::input::Clipboard {
        &mut *self.store.clipboard.0
    }

    /// In a pointer handler (`.on_pointer_down`, `.on_click`, ...): do not
    /// pass this event on to the elements around this one.
    pub fn stop(&mut self) {
        self.store.stopped = true;
    }
}
