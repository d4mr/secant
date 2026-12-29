//! The runtime. Embed-first: there is no run loop and no window here.
//!
//! A host owns the surface and the clock. It feeds input with [`Ui::input`],
//! calls [`Ui::frame`] when its display link ticks, and hands the returned
//! [`Scene`] to a renderer. Each frame does, in order:
//!
//! 1. run queued handlers (the only place state changes, besides key
//!    handlers, which run inside `input` because the host needs their
//!    answer);
//! 2. if anything changed, rebuild the tree from the root view and lay it out;
//! 3. carry out what handlers asked for (focus, scroll into view);
//! 4. advance springs, scroll offsets and the caret toward their targets;
//! 5. paint the scene.
//!
//! Springs, scrolling and the caret advance without a rebuild, so motion
//! never runs through app code and never re-shapes text.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use taffy::prelude::*;

use crate::el::{Align, Dir, El, HoverHandler, Justify, KeyHandler, Len, Look, PictureSpec, PressHandler, Role, Source, States};
use crate::field::FieldEditor;
use crate::input::{Chord, Clipboard, Cursor, Handled, Input, Key, Modifiers};
use crate::drag::{DragKind, DragView, Dnd, Sorting};
use crate::pointer::{Button, Pointer, PointerHandler, PointerSpec, Report, ReportHook};
use crate::look;
use crate::motion::{Spring, Sprung};

/// The sort axis of a wrapping sortable row: both, in reading order.
const GRID: usize = 2;
use crate::paint::{CornerShape, Fit};
use crate::scene::{Affine, Clip, Layer, Picture, Prim, Quad, Scene, Text, TextureDraw};
use crate::scroll::{Axis, Scroller};
use crate::store::{Act, Cx, Model, Request, Store};
use crate::layout_tree::{LayoutTree, Leaf, Measure};
use crate::text::{ShapeSpan, ShapedText, TextStyle, TextSystem, bolder};
use crate::theme::{Ink, Paint, Resolved, Theme, ThemeSpec, Under};

/// One element after build and layout. Retained between frames.
pub(crate) struct Node {
    pub(crate) path: String,
    pub(crate) parent: Option<usize>,
    /// One past this node's last descendant: its subtree is `index..end`.
    pub(crate) end: usize,
    /// Its place among its siblings as written, if a `z` draws them in
    /// another order.
    pub(crate) written: usize,
    /// Layout target, absolute, before any scrolling.
    pub(crate) rect: [f32; 4],
    /// Left, top, right, bottom.
    pub(crate) padding: [f32; 4],
    look: Look,
    /// With `.hover`/`.focused`/`.pressed` restyles: the look for every
    /// combination of those states, indexed by hover 1, focused 2, pressed 4.
    looks: Option<Box<[Look; 8]>>,
    pub(crate) cut: bool,
    ink_band: Option<(f32, f32)>,
    held: bool,
    /// Drawn as a decoration line in this style (`.line_style(..)`).
    line: crate::text::LineStyle,
    disabled: bool,
    selected: Option<bool>,
    pub(crate) expanded: Option<bool>,
    focus_ring: bool,
    /// Its own theme (`.theme(..)`), for its subtree.
    pub(crate) theme: Option<Rc<Theme>>,
    picture: Option<PictureSpec>,
    vector: Option<crate::vector::Icon>,
    role: Option<Role>,
    pub(crate) label: Option<String>,
    pub(crate) a11y: Option<Box<crate::a11y::Extra>>,
    pub(crate) on_press: Option<PressHandler>,
    pub(crate) press_through: bool,
    pub(crate) menu_press: crate::el::MenuPress,
    pub(crate) on_press_down: Option<PressHandler>,
    pub(crate) off_walk: bool,
    pub(crate) press_keeps_focus: bool,
    pub(crate) keeps_focus_inside: bool,
    pub(crate) page_keys: Option<Box<str>>,
    window_drag: bool,
    lane: Option<crate::drag::LaneSpec>,
    lands: bool,
    on_hover: Option<HoverHandler>,
    pub(crate) spring: Option<Spring>,
    paint_spring: Option<Spring>,
    pub(crate) bound: Option<Box<crate::live::Bound>>,
    pub(crate) look_only: bool,
    cycle: Option<(crate::motion::Cycle, f64)>,
    text: Option<NodeText>,
    pub(crate) clip: bool,
    pub(crate) scroll: Option<Axis>,
    scroll_indicator: Option<Box<(String, crate::ScrollEdge)>>,
    pub(crate) focusable: bool,
    pub(crate) focus_scope: bool,
    pub(crate) on_key: Option<KeyHandler>,
    pub(crate) on_key_up: Option<KeyHandler>,
    /// Each chord, its handler, and whether it leaves the key unclaimed.
    pub(crate) shortcuts: Vec<(Chord, PressHandler, bool)>,
    shortcut_specs: Vec<String>,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) native_cursor: bool,
    pub(crate) field: Option<NodeField>,
    pub(crate) pointer: PointerSpec,
    /// A `row`: children laid out along x.
    pub(crate) horizontal: bool,
    /// Children that do not fit start a new line (`.wrap()`): a sortable
    /// one is a grid, sorted in reading order.
    pub(crate) wraps: bool,
    /// Scope path of the view that built this node.
    pub(crate) scope: Rc<str>,
    /// Set on the top node of a lifted layer.
    pub(crate) layer: Option<LayerNode>,
    pub(crate) modal: bool,
    tooltip: bool,
    /// The look on first appearing, and on the way out.
    enter: Option<Box<Look>>,
    exit: Option<Box<Look>>,
    shared: Option<String>,
    /// Kept on screen after its build dropped it, going to its exit look.
    ghost: bool,
    /// The handle handlers reach it by (`.target(..)`).
    target: Option<u64>,
    /// Its node in the layout tree.
    layout: NodeId,
    /// On the root of a memoized view's output: the memo's scope path.
    memo: Option<Rc<str>>,
    /// Kept from the last build, not made again: its memoized view was
    /// reused.
    kept: bool,
    /// What is left in the last build's list of a node this build kept.
    vacant: bool,
}

/// Where a layer came from and where it was put.
#[derive(Clone, Copy)]
pub(crate) struct LayerNode {
    /// The node it was written inside.
    pub(crate) owner: usize,
    pub(crate) place: crate::layer::Place,
    /// The owner's top-left on screen when the layer was placed: a layer
    /// moves with its anchor when it scrolls or springs.
    at: [f32; 2],
}

impl LayerNode {
    pub(crate) fn anchored(&self) -> bool {
        matches!(self.place, crate::layer::Place::Anchored { .. })
    }
}

/// A layer taken out of its parent while flattening, flattened after the
/// whole tree.
struct Lifted {
    el: El,
    path: String,
    scope: Rc<str>,
    owner: usize,
    pass_through: bool,
    mirrored: bool,
}

#[cfg(feature = "inspector")]
#[path = "inspect.rs"]
mod inspect;

struct NodeText {
    content: String,
    style: TextStyle,
    shaped: Rc<ShapedText>,
    rich: Option<crate::el::Rich>,
    /// Span backgrounds, from the shaped text: `(span, rect)` relative to
    /// the text's top-left.
    backgrounds: Vec<(u32, [f32; 4])>,
    /// Span underlines and strikethroughs: `(span, strike, rect)`.
    decorations: Vec<(u32, bool, [f32; 4])>,
    /// The cached texts `shaped` came from, kept alive while it is.
    pins: Vec<crate::text::Pin>,
}

impl Node {
    /// What takes the place of a node moved out of the last build's list.
    fn vacant(scope: Rc<str>) -> Node {
        Node {
            path: String::new(),
            parent: None,
            end: 0,
            written: 0,
            rect: [0.0; 4],
            padding: [0.0; 4],
            look: Look::default(),
            looks: None,
            cut: false,
            ink_band: None,
            held: false,
            line: crate::text::LineStyle::Single,
            disabled: false,
            selected: None,
            expanded: None,
            focus_ring: false,
            theme: None,
            picture: None,
            vector: None,
            role: None,
            label: None,
            a11y: None,
            on_press: None,
            press_through: false,
            menu_press: crate::el::MenuPress::Taken,
            on_press_down: None,
            off_walk: false,
            press_keeps_focus: false,
            keeps_focus_inside: false,
            page_keys: None,
            window_drag: false,
            lane: None,
            lands: false,
            on_hover: None,
            spring: None,
            paint_spring: None,
            bound: None,
            look_only: false,
            cycle: None,
            text: None,
            clip: false,
            scroll: None,
            scroll_indicator: None,
            focusable: false,
            focus_scope: false,
            on_key: None,
            on_key_up: None,
            shortcuts: Vec::new(),
            shortcut_specs: Vec::new(),
            cursor: None,
            native_cursor: false,
            field: None,
            pointer: PointerSpec::default(),
            horizontal: false,
            wraps: false,
            scope,
            layer: None,
            modal: false,
            tooltip: false,
            enter: None,
            exit: None,
            shared: None,
            ghost: false,
            target: None,
            layout: NodeId::from(0u64),
            memo: None,
            kept: false,
            vacant: true,
        }
    }

    fn look_for(&self, hovered: bool, focused: bool, pressed: bool) -> &Look {
        match &self.looks {
            Some(looks) => &looks[hovered as usize | (focused as usize) << 1 | (pressed as usize) << 2],
            None => &self.look,
        }
    }

    /// Focusable in a way that takes the press: an element that is only
    /// focused by a press (`focus_on_press`, out of the Tab walk) takes the
    /// focus and leaves the press itself to the host.
    pub(crate) fn takes_focus(&self) -> bool {
        self.focusable && !self.off_walk
    }
}

pub(crate) struct NodeField {
    pub(crate) value: u64,
    pub(crate) placeholder: String,
    pub(crate) placeholder_shaped: Rc<ShapedText>,
    pub(crate) placeholder_ink: Paint,
    pub(crate) multiline: bool,
    pub(crate) style: TextStyle,
    pub(crate) on_submit: Option<PressHandler>,
    pub(crate) on_edit: Option<Rc<dyn Fn(&mut crate::store::Act, &str)>>,
    pub(crate) spans: Option<crate::field::spans::SpansOf>,
    pub(crate) options: crate::el::FieldOptions,
}

/// What is actually on screen for an animated node this frame.
pub(crate) struct Presented {
    handed_over: bool,
    /// The targets as of the last frame, and how long a delayed spring
    /// still waits before going after new ones.
    targets: Vec<f32>,
    wait: f32,
    pub(crate) rect: [Sprung; 4],
    /// The look's numbers (see `look::encode`); colors are Oklab, so color
    /// travel is perceptual.
    params: Vec<Sprung>,
    signature: u64,
    seen: u64,
    /// The interaction states (hover 1, focus 2, press 4) its look was
    /// chosen for last frame, and whether it is fading out of one.
    state: u8,
    leaving: bool,
}

struct PendingHold {
    start: Option<f64>,
    delay: f64,
    origin: Pointer,
    pull_down: Option<f32>,
    handler: PointerHandler,
}

pub(crate) enum Queued {
    Press(PressHandler),
    /// A press made from the keyboard (Enter or Space on the focused
    /// element): what it changes lands at once (`Act::at_once`), and the
    /// handler can tell (`Act::by_keys`).
    KeyPress(PressHandler),
    /// A press made with the pointer (`Act::by_pointer`), and where
    /// (`Act::pressed_at`).
    PointerPress(PressHandler, (f32, f32)),
    Hover(HoverHandler, bool),
    /// A bubbling pointer event: run in order until one calls `act.stop()`.
    Chain(Vec<(PointerHandler, Pointer)>),
    Drop(crate::drag::DropHandler, Rc<dyn std::any::Any>, Pointer),
    Reorder(crate::drag::ReorderHandler, usize, usize),
    /// A step of an adjustable element, and whether a key asked for it.
    Adjust(crate::el::AdjustHandler, crate::el::Adjust, bool),
}

/// Handlers waiting to run, each with the modifiers held during the input
/// that queued it (what `act.modifiers()` reads when it runs).
#[derive(Default)]
pub(crate) struct HandlerQueue {
    items: Vec<(Queued, Modifiers)>,
    /// The modifiers of the input being handled.
    pub(crate) modifiers: Modifiers,
}

impl HandlerQueue {
    pub(crate) fn push(&mut self, queued: Queued) {
        self.items.push((queued, self.modifiers));
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn take(&mut self) -> Vec<(Queued, Modifiers)> {
        std::mem::take(&mut self.items)
    }
}

/// A node as painted this frame; kept for hit testing and inspection.
#[derive(Clone)]
pub(crate) struct Painted {
    /// Layout space: before this node's transform (see `xf`).
    pub(crate) rect: [f32; 4],
    radii: [f32; 4],
    fill: Resolved,
    opacity: f32,
    /// The resolved text color, for text nodes.
    ink: Option<Resolved>,
    /// The clip this node is drawn in (its ancestors'), and the one its
    /// children are drawn in.
    pub(crate) clip: Option<Clip>,
    inner_clip: Option<Clip>,
    /// The surface this node shows to its children: a band of lightness
    /// when it is translucent over something unknown.
    under: Under,
    /// How far springs have this node from its layout target, passed down.
    delta: (f32, f32),
    /// How far scrolling has moved this node's children.
    shift: (f32, f32),
    /// From layout space to the target, for this node and its children.
    xf: Affine,
    inverse: Affine,
    /// Live values have it (or something around it) out of sight: nothing
    /// lands on it.
    pub(crate) unreachable: bool,
}

impl Painted {
    /// Whether any of this node can be seen through its clips.
    pub(crate) fn visible(&self) -> bool {
        self.clip.is_none_or(|clip| clip.rect[2] > 0.0 && clip.rect[3] > 0.0 && clip.overlaps(self.xf.bounds(self.rect)))
    }

    /// Its box on the target: transforms (its ancestors' too) applied.
    pub(crate) fn on_screen(&self) -> [f32; 4] {
        self.xf.bounds(self.rect)
    }

    /// A box in this node's layout space, on the target.
    pub(crate) fn to_surface(&self, rect: [f32; 4]) -> [f32; 4] {
        self.xf.bounds(rect)
    }

    /// A target-space point in this node's layout space.
    pub(crate) fn local(&self, x: f32, y: f32) -> [f32; 2] {
        if self.xf.is_identity() { [x, y] } else { self.inverse.apply([x, y]) }
    }

    /// Whether a target-space point is on this node.
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        let r = self.rect;
        let [lx, ly] = self.local(x, y);
        lx >= r[0] && lx < r[0] + r[2] && ly >= r[1] && ly < r[1] + r[3] && self.clip.is_none_or(|c| c.contains(x, y))
    }
}

struct LaidOut {
    rect: [f32; 4],
    clip: Option<Clip>,
    inner_clip: Option<Clip>,
    delta: (f32, f32),
    shift: (f32, f32),
    xf: Affine,
    inverse: Affine,
    unreachable: bool,
    /// The transform around it, without its own.
    outer: Affine,
}

/// Closer than this to its source, a shared element is there.
const HERO_AT: f32 = 0.0005;

/// A shared element between two places.
struct HeroPlace {
    to: usize,
    from: Option<usize>,
    along: f32,
    start: [f32; 4],
    end: [f32; 4],
}

impl HeroPlace {
    /// Its transform, box and corner radius now. It keeps the width layout
    /// gave it and scales as a whole, so what is inside keeps its layout;
    /// the height is what that scale leaves of the box between the two.
    fn place(&self, outer: Affine, rect: [f32; 4], from_radius: f32, to_radius: f32) -> (Affine, [f32; 4], f32) {
        let mix = |a: f32, b: f32| a + (b - a) * self.along;
        let on_screen = std::array::from_fn(|i| mix(self.start[i], self.end[i]));
        let [x, y, w, h] = outer.inverse().bounds(on_screen);
        let scale = (w / rect[2].max(1e-3)).max(1e-4);
        let own = Affine::about([rect[0], rect[1]], [x - rect[0], y - rect[1]], [scale; 2], 0.0);
        let radius = mix(from_radius, to_radius).max(0.0) / (scale * outer.scale_factor()).max(1e-4);
        (outer.then(&own), [rect[0], rect[1], rect[2], (h / scale).max(0.0)], radius)
    }
}

impl LaidOut {
    fn contains(&self, x: f32, y: f32) -> bool {
        let r = self.rect;
        let [lx, ly] = if self.xf.is_identity() { [x, y] } else { self.inverse.apply([x, y]) };
        lx >= r[0] && lx < r[0] + r[2] && ly >= r[1] && ly < r[1] + r[3] && self.clip.is_none_or(|c| c.contains(x, y))
    }
}

/// Counters for checking that work is not repeated. Monotonic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames run.
    pub frames: u64,
    /// Times the tree was rebuilt from the root view.
    pub builds: u64,
    /// Memoized views ([`Cx::memo`](crate::Cx::memo)) run in those builds.
    pub memo_runs: u64,
    /// Memoized views whose last output was reused without running them.
    pub memo_reuses: u64,
    /// Leaves (texts, fields, images) measured by layout. Layout is kept
    /// between builds, so a leaf that did not change is not measured again.
    pub measures: u64,
    /// Nodes in the kept layout tree now: one per element, plus one per
    /// layer. Not a counter.
    pub layout_nodes: u64,
    /// Texts shaped from scratch (labels and fields), not served from cache.
    pub shapes: u64,
    /// Of those, the ones set on the mono grid without the shaper
    /// (printable ASCII on one line in [`Font::Mono`](crate::text::Font)).
    pub grid_shapes: u64,
    /// System fonts loaded because the text's own lack a glyph, each once:
    /// up to 4 ms ([`Ui::load_fonts_for`]).
    pub fonts_loaded: u64,
    /// Nodes made from elements in those builds.
    pub nodes_built: u64,
    /// Nodes kept from the build before instead: those under a memoized
    /// view that was reused, which are not flattened, styled or shaped
    /// again.
    pub nodes_kept: u64,
}

/// Where the last frame spent its time (wall clock): for a host's frame
/// log and for finding what a slow frame did. Builds and layouts sum over
/// the rounds a frame ran.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Handlers queued by input since the last frame.
    pub handlers: std::time::Duration,
    /// Running the views.
    pub view: std::time::Duration,
    /// Flattening the tree, layout, and shaping.
    pub layout: std::time::Duration,
    /// Building the scene.
    pub paint: std::time::Duration,
    /// The whole frame.
    pub total: std::time::Duration,
}

/// Seconds a caret stays on, and then off.
pub(crate) const BLINK_HALF: f32 = 0.5;

/// How layout meets the device pixel grid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Rounding {
    /// Layout in unrounded points; every edge snaps to a device pixel
    /// once, when painted ([`crate::pixel::snap_rect`]). The default.
    #[default]
    AtPaint,
    /// Layout in whole device pixels, for a surface that must meet one laid
    /// out by that rule (GPUI's). Every authored length (sizes, min and max,
    /// basis, padding, gap, margins, insets and offsets) rounds to whole
    /// device pixels before layout, midpoints toward zero; measured leaves
    /// (text, fields, pictures) round their size up to whole device pixels;
    /// layout runs in device pixels; then each box's absolute edges round
    /// to device pixels, midpoints toward zero, from unrounded parent
    /// origins. Rects are reported in points as always. `scale` is device
    /// pixels per point: set it again when the surface changes display.
    DevicePixels { scale: f32 },
}

/// Layout units for one build: points, or device pixels under
/// [`Rounding::DevicePixels`].
#[derive(Clone, Copy)]
struct Grid(Option<f32>);

impl Grid {
    fn of(rounding: Rounding) -> Self {
        match rounding {
            Rounding::DevicePixels { scale } if scale.is_finite() && scale > 0.0 => Grid(Some(scale)),
            _ => Grid(None),
        }
    }

    /// Layout units per point.
    fn per_point(self) -> f32 {
        self.0.unwrap_or(1.0)
    }

    /// An authored length, in layout units.
    fn authored(self, points: f32) -> f32 {
        match self.0 {
            Some(scale) => crate::pixel::round_half_toward_zero(points * scale),
            None => points,
        }
    }

    /// A measured leaf's size (points), in layout units: whole points as
    /// before, or whole device pixels.
    fn measured(self, points: f32) -> f32 {
        match self.0 {
            Some(scale) => (points * scale).ceil(),
            None => points.ceil(),
        }
    }

    /// A box from its absolute origin and size in layout units, in points.
    fn rect(self, origin: [f32; 2], size: [f32; 2]) -> [f32; 4] {
        match self.0 {
            None => [origin[0], origin[1], size[0], size[1]],
            Some(scale) => {
                let round = crate::pixel::round_half_toward_zero;
                let (x0, y0) = (round(origin[0]), round(origin[1]));
                let (x1, y1) = (round(origin[0] + size[0]), round(origin[1] + size[1]));
                [x0 / scale, y0 / scale, (x1 - x0) / scale, (y1 - y0) / scale]
            }
        }
    }
}

/// A tree of elements and everything it remembers.
///
/// The host makes one, feeds it input and asks it for frames. It needs no
/// window and no GPU, so a test uses it the same way.
pub struct Ui {
    root: Box<dyn Fn(&mut Cx) -> El>,
    pub(crate) store: Store,
    pub(crate) text: TextSystem,
    /// The layout tree, kept between builds.
    layout: LayoutTree,
    theme: Theme,
    pub(crate) nodes: Vec<Node>,
    // Built lazily for hosts that query keyed geometry. Indices survive
    // scrolling and animation. Rectangles always come from the latest paint.
    first_by_key: std::cell::OnceCell<HashMap<String, usize>>,
    /// The key of the element the view returned, which nothing goes by.
    root_key: Option<String>,
    pub(crate) painted: Vec<Painted>,
    pub(crate) presented: HashMap<String, Presented>,
    /// The paths of the elements the last frame held ([`El::held`]).
    held_back: std::collections::HashSet<String>,
    pub(crate) queue: HandlerQueue,
    scene: Scene,
    pub(crate) size: (f32, f32),
    rounding: Rounding,
    pub(crate) pointer: Option<(f32, f32)>,
    times: FrameTimes,
    /// The view part of the build in progress.
    view_time: std::time::Duration,
    /// Elements with `on_hover` the pointer is inside (their subtree),
    /// innermost first, each with the handler it had when last seen: one
    /// that is taken away under the pointer is still told it was left.
    hovered: Vec<(String, HoverHandler)>,
    pressed: Option<String>,
    hold: Option<PendingHold>,
    /// Only controls currently compressed or returning from a press.
    press_scales: HashMap<String, Sprung>,
    pub(crate) animating: bool,
    /// Something moves, but only where nobody sees it.
    unseen: bool,
    frame: u64,
    builds: u64,
    /// Seconds of frame time, for click counting.
    pub(crate) time: f64,
    pub(crate) scrolls: HashMap<String, Scroller>,
    pub(crate) scroll_latch: Option<String>,
    /// A scrollbar thumb being dragged: its container, and where along the
    /// thumb the pointer took it.
    pub(crate) bar_drag: Option<(String, f32)>,
    /// Scroll handlers that let a gesture's start pass: offered its moves
    /// before the container it latched to (see `scroll_input`).
    pub(crate) scroll_offers: Vec<String>,
    pub(crate) focused: Option<String>,
    pub(crate) focus_visible: bool,
    /// Tab's order around the focused element in the last build, while it is
    /// inside a `keeps_focus_inside`: where focus goes on if it leaves.
    pub(crate) stops: Vec<String>,
    pub(crate) editors: HashMap<String, FieldEditor>,
    /// What the scroll containers last made room for, and which field.
    pub(crate) roomed: Option<crate::field::room::Roomed>,
    pub(crate) roomed_for: Option<String>,
    pub(crate) speller: Option<Box<dyn crate::Speller>>,
    /// What an input method is composing in an `.on_text` element: its path
    /// and the text.
    pub(crate) composed: Option<(String, String)>,
    /// The field a pointer drag is selecting in.
    pub(crate) drag: Option<String>,
    /// Click count, time and place of the last pointer press.
    pub(crate) clicks: (u32, f64, (f32, f32)),
    pub(crate) handled_keys: HashSet<Key>,
    /// What ctrl-k cut, for ctrl-y.
    pub(crate) yank: String,
    /// The lightness band of what the host shows under the surface, if it
    /// said.
    host: Option<(f32, f32)>,
    /// Force non-cut backdrop surfaces to paint an opaque frosted tint when
    /// live pixels behind glass cannot be sampled (e.g. WebKit tabs).
    backdrop_opaque_fallback: bool,
    /// Optional host base color (non-linear sRGB) behind transparent regions
    /// of an overlay surface: fills `(1 - s.a)` inside `K_BACKDROP` so glass
    /// panels straddling transparent chrome and opaque captured content never
    /// leak sharp unblurred host edges beneath.
    backdrop_under: Option<[f32; 3]>,
    /// Pointer input since the last frame: hover and press restyles need a
    /// repaint even when nothing else moves.
    pub(crate) repaint: bool,
    /// Paths from the element a press landed on out to the root, while a
    /// button is held, and which button.
    press_chain: Vec<String>,
    /// The last primary down went to an `on_press_down` element: its
    /// release is left to the host.
    down_taken: bool,
    /// The primary press went down in a field, nearer than any pressable
    /// element: its release is the host's.
    field_down: bool,
    /// The last menu press's answer, for its release.
    menu_down: Option<crate::el::MenuPress>,
    pub(crate) held: Option<Button>,
    /// The element holding the pointer (`.capture()`), while a button is held.
    captured: Option<String>,
    modifiers: Modifiers,
    reports: Vec<Report>,
    /// What the last frame's handlers asked to be read out, and how many
    /// came before.
    said: Vec<crate::a11y::Announcement>,
    said_before: u64,
    report_hook: Option<ReportHook>,
    /// A press that may become a drag, or the drag it became.
    pub(crate) dnd: Option<Dnd>,
    /// The scene before the last frame's, kept to compare and to paint into
    /// (no allocation per frame).
    previous: Scene,
    changed: bool,
    scratch: Scratch,
    /// The element with a tooltip under the pointer, and since when.
    tip: Option<(String, f64)>,
    /// When the last tooltip hid (tooltips are warm for a while after).
    tip_hidden: f64,
    /// An element whose tooltip a press hid, until the pointer leaves it.
    tip_suppressed: Option<String>,
    /// Modal layers on screen, and what had focus before each appeared
    /// (and whether its ring showed).
    modals: Vec<(String, Option<String>, bool)>,
    /// Where the leaving elements kept on screen start in `nodes` (they are
    /// last), and the ones whose exit has finished.
    ghost_base: Option<usize>,
    ghost_done: HashSet<String>,
    /// How far across the drag ghost follows the pointer (`Ghost::follow_x`).
    ghost_follow_x: f32,
    /// Where the drag ghost's own box is kept (`Ghost::within`).
    ghost_within: Option<[f32; 4]>,
    /// A drag's ghost after the drag, landing.
    landing: Option<crate::drag::Landing>,
    /// Where each memoized view's output is in `nodes`, by the memo's scope
    /// path: what the next build keeps if the view is reused.
    memo_nodes: HashMap<Rc<str>, Flattened>,
    /// Whether nodes are kept at all (`keep_memo_nodes`).
    keeps: bool,
    /// The tooltip showing and the element dragged when `nodes` was made:
    /// both change what flattening makes of the elements around them.
    flat_tooltip: Option<String>,
    flat_dragged: Option<String>,
    /// The symbol fallback `nodes` was shaped with.
    symbols_epoch: u64,
    nodes_built: u64,
    nodes_kept: u64,
    /// Fingers on the glass and what they are doing.
    pub(crate) touches: crate::touch::Touches,
    #[cfg(feature = "inspector")]
    dev: inspect::Dev,
}

/// Per-frame working memory, kept so frames allocate nothing per element.
#[derive(Default)]
struct Scratch {
    values: Vec<f32>,
    shown: Vec<f32>,
    colors: Vec<u32>,
    hovered: Vec<bool>,
    near: Vec<Option<usize>>,
    /// Each node's theme where it is not the `Ui`'s: its own or its
    /// parent's.
    themes: Vec<Option<Rc<Theme>>>,
    layers: Vec<(usize, usize)>,
    /// Paint-only transforms and clips, through each pressed subtree's end.
    pressure: Vec<(usize, Affine, Option<Clip>)>,
    entering: Vec<f32>,
    entering_colors: Vec<u32>,
    gone: Vec<String>,
    /// Scrollbars waiting to be drawn over their container's content:
    /// drawn before the node at the index given.
    bars: Vec<(usize, Quad)>,
}

impl crate::store::sealed::Sealed for Ui {}
impl crate::store::Writes for Ui {
    #[allow(private_interfaces)]
    fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }
}
impl crate::store::Reads for Ui {
    #[allow(private_interfaces)]
    fn store(&self) -> &Store {
        &self.store
    }
}

impl Ui {
    /// Construct a UI with bundled OpenType fonts available to [`crate::text::Font::Family`].
    /// Give each family a private alias to avoid matching an installed font.
    /// Registration is local to this UI and precedes all layout and caching.
    /// [`Ui::set_system_font`] sets everything in one of them.
    /// Returns the offending alias if a font cannot be read.
    pub fn new_with_fonts<'a>(
        theme: ThemeSpec,
        root: impl Fn(&mut Cx) -> El + 'static,
        fonts: &[(&'a str, &'static [u8])],
    ) -> Result<Self, &'a str> {
        use parley::fontique::{Blob, FontInfoOverride};
        let mut ui = Self::new(theme, root);
        for &(alias, bytes) in fonts {
            let info = FontInfoOverride { family_name: Some(alias), ..Default::default() };
            let blob = Blob::new(std::sync::Arc::new(bytes));
            if ui.text.fonts.collection.register_fonts(blob, Some(info)).is_empty() {
                return Err(alias);
            }
        }
        Ok(ui)
    }

    /// Make [`Font::System`](crate::text::Font::System) mean these families:
    /// each letter comes from the first one that has it. For an app with a
    /// face of its own, and for a host with no fonts to offer (a browser).
    /// Call it before the first frame. Returns the first family that is
    /// neither installed nor bundled ([`Ui::new_with_fonts`]).
    pub fn set_system_font<'a>(&mut self, families: &[&'a str]) -> Result<(), &'a str> {
        let collection = &mut self.text.fonts.collection;
        let ids = families.iter().map(|name| collection.family_id(name).ok_or(*name)).collect::<Result<Vec<_>, _>>()?;
        collection.set_generic_families(parley::fontique::GenericFamily::SystemUi, ids.into_iter());
        Ok(())
    }

    /// A `Ui` that shows what `root` returns, in `theme`.
    pub fn new(theme: ThemeSpec, root: impl Fn(&mut Cx) -> El + 'static) -> Self {
        let mut store = Store::default();
        store.dirty = true;
        Ui {
            #[cfg(all(unix, feature = "hot-reload"))]
            root: crate::hot::root(root),
            #[cfg(not(all(unix, feature = "hot-reload")))]
            root: Box::new(root),
            store,
            text: TextSystem::default(),
            layout: LayoutTree::default(),
            theme: Theme::resolve(theme),
            nodes: Vec::new(),
            first_by_key: Default::default(),
            root_key: None,
            painted: Vec::new(),
            presented: HashMap::new(),
            held_back: Default::default(),
            queue: HandlerQueue::default(),
            scene: Scene::default(),
            size: (0.0, 0.0),
            rounding: Rounding::AtPaint,
            pointer: None,
            times: FrameTimes::default(),
            view_time: std::time::Duration::ZERO,
            hovered: Vec::new(),
            pressed: None,
            hold: None,
            press_scales: HashMap::new(),
            animating: false,
            unseen: false,
            frame: 0,
            builds: 0,
            time: 0.0,
            scrolls: HashMap::new(),
            scroll_latch: None,
            bar_drag: None,
            scroll_offers: Vec::new(),
            focused: None,
            focus_visible: false,
            stops: Vec::new(),
            editors: HashMap::new(),
            roomed: None,
            roomed_for: None,
            speller: None,
            composed: None,
            drag: None,
            clicks: (0, f64::NEG_INFINITY, (0.0, 0.0)),
            handled_keys: HashSet::new(),
            yank: String::new(),
            host: None,
            backdrop_opaque_fallback: false,
            backdrop_under: None,
            repaint: false,
            press_chain: Vec::new(),
            down_taken: false,
            field_down: false,
            menu_down: None,
            held: None,
            captured: None,
            modifiers: Modifiers::NONE,
            reports: Vec::new(),
            said: Vec::new(),
            said_before: 0,
            report_hook: None,
            dnd: None,
            previous: Scene::default(),
            changed: true,
            scratch: Scratch::default(),
            tip: None,
            tip_hidden: f64::NEG_INFINITY,
            tip_suppressed: None,
            modals: Vec::new(),
            ghost_base: None,
            ghost_done: HashSet::new(),
            ghost_follow_x: 1.0,
            ghost_within: None,
            landing: None,
            memo_nodes: HashMap::new(),
            keeps: true,
            flat_tooltip: None,
            flat_dragged: None,
            symbols_epoch: crate::text::symbols_epoch(),
            nodes_built: 0,
            nodes_kept: 0,
            touches: Default::default(),
            #[cfg(feature = "inspector")]
            dev: Default::default(),
        }
    }

    /// Forget what the last build made with code that is replaced: the nodes
    /// kept for memoized views, and, when a type changed, a drag that may
    /// carry one.
    #[cfg(all(unix, feature = "hot-reload"))]
    pub(crate) fn forget_built(&mut self, retyped: bool) {
        self.memo_nodes.clear();
        self.store.dirty = true;
        if retyped {
            (self.dnd, self.landing) = (None, None);
            (self.store.drag, self.store.dragged, self.store.landing_source) = (None, None, None);
        }
    }

    #[cfg(all(unix, feature = "hot-reload"))]
    pub(crate) fn repaint_all(&mut self) {
        self.repaint = true;
    }

    /// Whether a reused memoized view keeps its nodes from the build before
    /// (the default) or has them made again from a copy of its elements.
    /// Both give the same frame; this is for tests that prove it.
    #[doc(hidden)]
    pub fn keep_memo_nodes(&mut self, on: bool) {
        self.keeps = on;
        self.store.dirty = true;
    }

    /// Say what the host shows under the surface: content anywhere between
    /// these two Oklab lightnesses (`(0.0, 1.0)` when it could be anything).
    /// Elements with nothing painted under them, and `.cut()` holes, then
    /// solve their inks against that whole band. Without this, Secant
    /// assumes the host shows the theme's surface.
    pub fn set_host_backdrop(&mut self, lo: f32, hi: f32) {
        let (lo, hi) = (lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0));
        self.host = Some((lo.min(hi), lo.max(hi)));
        self.store.dirty = true;
    }

    /// Force every non-cut `.backdrop(...)` surface to paint an opaque frosted
    /// tint instead of sampling behind the layer. Used when the host cannot
    /// supply live pixels behind glass (content another process
    /// draws), preventing raw unblurred content from bleeding through any glass
    /// panel.
    pub fn set_backdrop_opaque_fallback(&mut self, opaque: bool) {
        if self.backdrop_opaque_fallback != opaque {
            self.backdrop_opaque_fallback = opaque;
            self.repaint = true;
        }
    }

    /// Set the opaque host base color (`[r, g, b]` in non-linear sRGB, 0..=1)
    /// behind transparent regions of this surface.
    ///
    /// When a host embeds Secant as a transparent overlay over both host chrome
    /// (transparent in this layer) and opaque captured content (such as a web
    /// page), glass panels straddling that boundary otherwise blur `alpha < 1`
    /// and leak sharp unblurred host pixels beneath. Supplying this base color
    /// seals every non-cut `.backdrop(...)` panel to full opacity while
    /// smoothly blurring the host base across the seam into captured content.
    pub fn set_backdrop_under(&mut self, color: Option<[f32; 3]>) {
        if self.backdrop_under != color {
            self.backdrop_under = color;
            self.repaint = true;
        }
    }

    /// Land the next frame's layout boxes where layout puts them instead of
    /// springing there (the host equivalent of [`Act::instantly`], for live
    /// drags such as sidebar or window resizing).
    pub fn instantly(&mut self) {
        self.store.instant = true;
    }

    fn host_under(&self) -> Option<Under> {
        self.host.map(|(lo, hi)| Under {
            lo,
            hi,
            color: crate::color::Oklch { l: (lo + hi) * 0.5, ..self.theme.surface },
        })
    }

    /// Read and write models through `models` instead of this `Ui`'s own,
    /// so several roots (an underlay and an overlay over one window) share
    /// the host's facts. Models already provided to this `Ui` are dropped.
    pub fn with_models(mut self, models: &crate::store::Models) -> Self {
        if !self.store.models.same(models) {
            self.store.models = models.clone();
            self.store.model_clock = u64::MAX;
            self.store.model_seen.clear();
            self.store.dirty = true;
            self.store.everything = true;
        }
        self
    }

    /// The models this `Ui` reads, to share with another `Ui` or keep on
    /// the host side. Cloning the handle shares them.
    pub fn models(&self) -> crate::store::Models {
        self.store.models.clone()
    }

    /// How layout meets the device pixel grid ([`Rounding`]). Changing it
    /// lays the surface out again on the next frame.
    pub fn set_rounding(&mut self, rounding: Rounding) {
        if self.rounding != rounding {
            self.rounding = rounding;
            self.store.dirty = true;
        }
        if let Rounding::DevicePixels { scale } = rounding {
            self.set_pixel_scale(scale);
        }
    }

    /// Device pixels per point on the display this UI is drawn on, for
    /// views that read [`Cx::pixel_scale`]. Hosts set it before each frame
    /// (the shell does); a change rebuilds the views that read it.
    /// Nonsense scales are ignored.
    pub fn set_pixel_scale(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0.0 && self.store.pixel_scale != Some(scale) {
            self.store.pixel_scale = Some(scale);
            self.store.dirty = true;
            self.store.changed.insert(crate::store::Dep::Scale);
        }
    }

    /// Whether this UI's window has the keyboard (AppKit's key window).
    /// While it has not, the focused field shows no caret and its blink asks
    /// for no frames; views read it with [`Cx::window_active`].
    pub fn set_window_active(&mut self, active: bool) {
        if std::mem::replace(&mut self.store.window_inactive, !active) == active {
            self.store.dirty = true;
            self.store.changed.insert(crate::store::Dep::Window);
        }
    }

    /// Replace the shared model `T`. The usual way for a host to push facts in.
    pub fn provide<T: Model>(&mut self, value: T) {
        self.store.set_model(value);
    }

    /// Change the shared model `T` from the host side.
    pub fn update<T: Model>(&mut self, change: impl FnOnce(&mut T)) {
        self.store.update(change);
    }

    /// The shared model `T`, as views see it.
    pub fn read<T: Model>(&mut self) -> std::rc::Rc<T> {
        self.store.read::<T>()
    }

    /// Switch theme. Elements with `.animate(..)` travel to their new colors;
    /// the rest change at once.
    pub fn set_theme(&mut self, theme: ThemeSpec) {
        self.theme = Theme::resolve(theme);
        self.store.dirty = true;
        self.store.new_theme = true;
    }

    /// The theme everything is drawn in.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Follow the person's Reduce Motion setting. While it is on, springs
    /// still fade and recolor, but nothing travels: places, sizes, moves,
    /// scales and turns go straight to where they end (an opening panel
    /// appears open, a sliding body appears in place, fading in). Views
    /// read it with `cx.reduced_motion()`.
    pub fn set_reduced_motion(&mut self, on: bool) {
        if self.store.reduced_motion != on {
            self.store.reduced_motion = on;
            self.store.dirty = true;
            self.store.everything = true;
        }
    }

    /// Forget the shaped text kept for what may show again: when the system
    /// runs out of memory. Nothing on screen changes; the surface has more
    /// to give ([`Surface::release`](crate::gpu::Surface::release)).
    pub fn release_memory(&mut self) {
        self.text.drop_spares();
    }

    /// Whether motion is reduced ([`Ui::set_reduced_motion`]).
    pub fn reduced_motion(&self) -> bool {
        self.store.reduced_motion
    }

    /// Where copy and paste go. Without one, a private in-memory clipboard.
    pub fn set_clipboard(&mut self, clipboard: impl Clipboard + 'static) {
        self.store.clipboard = crate::store::ClipboardSlot(Box::new(clipboard));
    }

    /// True while a spring is moving, a scroll is settling or a handler is
    /// waiting: the host should keep ticking. When false the host can stop
    /// its display link, and wake again after [`Ui::wake_in`].
    pub fn animating(&self) -> bool {
        self.animating
            || self.repaint
            || !self.queue.is_empty()
            || self.store.dirty
            || self.store.frame_wanted
            || self.store.models_moved()
            || !self.store.requests.is_empty()
            || !self.store.announce.is_empty()
            || self.store.waker.pending()
            || self.store.tasks.woken()
            || self.store.lives.awake()
    }

    /// A [`Waker`](crate::Waker): another thread calls `wake()` and the host
    /// runs a frame, in which views that asked with
    /// [`Cx::rebuild_on_wake`](crate::Cx::rebuild_on_wake) build again.
    pub fn waker(&self) -> crate::Waker {
        self.store.waker.clone()
    }

    /// For hosts: what a wake calls, from whatever thread woke, to schedule
    /// a frame on the UI's thread. Called once per pending wake; a wake
    /// before this is set is passed on when it is.
    pub fn set_wake_host(&mut self, host: impl Fn() + Send + Sync + 'static) {
        self.store.waker.set_host(Some(std::sync::Arc::new(host)));
    }

    /// When the host must run the next frame even without input: `Some(0)`
    /// while animating, the time to the caret's next blink while a field is
    /// focused or to a scrollbar's fade while one shows, [`UNSEEN_STEP`]
    /// while something moves only out of sight, `None` when nothing will change on its own.
    pub fn wake_in(&self) -> Option<f32> {
        if self.animating() {
            return Some(0.0);
        }
        let editor = self.focused.as_ref().and_then(|path| self.editors.get(path));
        let caret = editor.filter(|_| !self.store.device.native_caret && !self.store.window_inactive).and_then(|editor| editor.caret_shown().then(|| BLINK_HALF - editor.blink % BLINK_HALF));
        // A tooltip waiting for the pointer to rest long enough.
        let tip = self
            .tip
            .as_ref()
            .filter(|(path, _)| self.store.tooltip.as_ref() != Some(path) && self.tip_suppressed.as_ref() != Some(path))
            .map(|(_, since)| (crate::layer::TOOLTIP_DELAY as f64 - (self.time - since)).max(0.0) as f32);
        // The next handler waiting for its time.
        let timer = self.store.timers.iter().map(|t| (t.due - self.time).max(0.0) as f32).min_by(f32::total_cmp);
        let hold = self.hold.as_ref().map(|hold| hold.start.map_or(0.0, |t| (t + hold.delay - self.time).max(0.0) as f32));
        [caret, tip, timer, hold, self.touch_wake(), self.bars_fade_in(), self.unseen.then_some(UNSEEN_STEP)].into_iter().flatten().min_by(f32::total_cmp)
    }

    /// Show or hide the tooltip for where the pointer is now.
    fn update_tooltip(&mut self) {
        use crate::layer::{TOOLTIP_DELAY, TOOLTIP_WARM};
        let busy = self.held.is_some() || self.dnd.as_ref().is_some_and(|d| d.active);
        let hovered = match self.pointer {
            Some((x, y)) if !busy || self.tip_suppressed.is_some() => self.hit(x, y, |node, _| node.tooltip).map(|i| self.nodes[i].path.clone()),
            _ => None,
        };
        // A press's suppression lasts until the pointer leaves the element,
        // through the hold too, while nothing counts as under the pointer.
        if self.tip_suppressed.is_some() && self.tip_suppressed != hovered {
            self.tip_suppressed = None;
        }
        let under = if busy { None } else { hovered };
        let Some(target) = under.filter(|path| self.tip_suppressed.as_ref() != Some(path)) else {
            self.tip = None;
            self.hide_tooltip(false);
            return;
        };
        if self.tip.as_ref().is_none_or(|(path, _)| *path != target) {
            self.tip = Some((target.clone(), self.time));
        }
        if self.store.tooltip.as_ref() == Some(&target) {
            return;
        }
        let since = self.tip.as_ref().map_or(self.time, |tip| tip.1);
        // Moving from one tooltip to the next, or back soon after one hid.
        let warm = self.store.tooltip.is_some() || self.time - self.tip_hidden <= TOOLTIP_WARM as f64;
        if warm || self.time - since >= TOOLTIP_DELAY as f64 - 1e-6 {
            self.store.tooltip = Some(target);
            self.store.dirty = true;
        }
    }

    /// Hide the tooltip. A press also keeps the one under the pointer from
    /// coming back until the pointer leaves its element, and cools tooltips.
    pub(crate) fn hide_tooltip(&mut self, press: bool) {
        if press {
            self.tip_suppressed = self.pointer.and_then(|(x, y)| self.hit(x, y, |node, _| node.tooltip)).map(|i| self.nodes[i].path.clone());
            self.tip = None;
        }
        if self.store.tooltip.take().is_some() {
            self.tip_hidden = if press { f64::NEG_INFINITY } else { self.time };
            self.store.dirty = true;
        }
    }

    /// Problems found during the last build or input since, each written to
    /// say what to do.
    pub fn diagnostics(&self) -> &[String] {
        &self.store.diagnostics
    }

    /// What the runtime has done so far: builds, views run and reused, texts
    /// shaped.
    pub fn stats(&self) -> Stats {
        Stats {
            frames: self.frame,
            builds: self.builds,
            memo_runs: self.store.memo_runs,
            memo_reuses: self.store.memo_reuses,
            measures: self.layout.measures,
            layout_nodes: self.layout.taffy.total_node_count() as u64,
            shapes: self.text.shapes,
            grid_shapes: self.text.grid_shapes,
            fonts_loaded: self.text.substitutes.len() as u64,
            nodes_built: self.nodes_built,
            nodes_kept: self.nodes_kept,
        }
    }

    /// Load the system fonts that `text` needs beyond the text's own (key
    /// symbols, say). The first text that needs one waits for its file, up to
    /// 4 ms: a host does it here, while nothing moves, for what a surface
    /// will show.
    pub fn load_fonts_for(&mut self, text: &str) {
        self.text.shape(text, crate::text::TextStyle::default(), None);
    }

    pub(crate) fn diagnose(&mut self, message: String) {
        if !self.store.diagnostics.contains(&message) {
            self.store.diagnostics.push(message);
        }
    }

    /// Feed one input. Returns whether Secant used it; when it did not, the
    /// host should do what it would have done without Secant (a browser
    /// passes the key or scroll to the page, or the click to what is under a
    /// `.cut()`).
    pub fn input(&mut self, input: Input) -> Handled {
        #[cfg(all(unix, feature = "hot-reload"))]
        self.apply_patches();
        #[cfg(feature = "inspector")]
        if self.dev_input(&input) {
            return Handled::Yes;
        }
        if matches!(
            input,
            Input::PointerMove { .. }
                | Input::PointerDown { .. }
                | Input::PointerUp { .. }
                | Input::PointerButton { .. }
                | Input::PointerLeave
                | Input::Touch(_)
        ) {
            self.repaint = true;
        }
        match input {
            Input::PointerMove { x, y } => {
                if !(x.is_finite() && y.is_finite()) {
                    return Handled::No;
                }
                self.pointer = Some((x, y));
                if self.bar_drag_to(x, y) {
                    return Handled::Yes;
                }
                self.bar_hover(x, y);
                self.update_hover();
                self.drag_to(x, y);
                // A drag's moves leave the pointer to the host too.
                if self.drag_moved(x, y) {
                    return Handled::No;
                }
                if self.hold.as_ref().is_some_and(|hold| {
                    hold.pull_down.is_some_and(|distance| y - hold.origin.y >= distance)
                }) {
                    self.step_hold();
                }
                self.pointer_moved(x, y);
                if self.captured.is_some() { Handled::Yes } else { self.over_ui(x, y) }
            }
            Input::PointerButton { x, y, button, down, clicks, modifiers } => {
                if !(x.is_finite() && y.is_finite()) {
                    return Handled::No;
                }
                self.modifiers = modifiers;
                self.queue.modifiers = self.modifiers;
                self.store.modifiers = self.modifiers;
                self.pointer_button(x, y, button, down, clicks.max(1), modifiers)
            }
            Input::PointerLeave => {
                self.hold = None;
                self.pointer = None;
                self.bar_hover(f32::NAN, f32::NAN);
                self.update_hover();
                Handled::No
            }
            Input::PointerDown { x, y } => {
                self.pointer_button(x, y, Button::Primary, true, 1, Modifiers::NONE)
            }
            Input::PointerUp { x, y } => {
                self.pointer_button(x, y, Button::Primary, false, 1, Modifiers::NONE)
            }
            Input::Scroll { x, y, dx, dy, precise, phase } => self.scroll_input(x, y, dx, dy, precise, phase),
            Input::KeyDown { key: Key::Escape, .. } if self.dnd.as_ref().is_some_and(|d| d.active) => {
                self.end_drag(None);
                Handled::Yes
            }
            Input::KeyDown { key, modifiers, repeat } => {
                self.input(Input::Key(crate::input::KeyPress { key, modifiers, repeat, unmodified: None }))
            }
            Input::Key(press) => {
                self.modifiers = press.modifiers;
                self.queue.modifiers = self.modifiers;
                self.store.modifiers = self.modifiers;
                let handled = self.key_down(press);
                if handled.yes() {
                    self.handled_keys.insert(press.key.folded());
                }
                handled
            }
            Input::KeyUp { key, modifiers } => {
                self.modifiers = modifiers;
                self.queue.modifiers = self.modifiers;
                self.store.modifiers = self.modifiers;
                let up = self.key_up(crate::input::KeyPress::new(key, modifiers));
                // A key whose press was handled is the UI's on the way up too.
                if self.handled_keys.remove(&key.folded()) || up.yes() { Handled::Yes } else { Handled::No }
            }
            Input::Compose { text, selection } => self.compose(&text, selection),
            Input::Commit { text } => self.commit(&text),
            Input::Touch(touch) => self.touch(touch),
        }
    }

    /// The element rects views asked for with `.report(name)`, as of the
    /// last frame, in paint order.
    pub fn reports(&self) -> &[Report] {
        &self.reports
    }

    /// Call `hook` after every frame whose reported rects changed (and after
    /// the first): the host moves its native views to match.
    pub fn on_reports(&mut self, hook: impl FnMut(&[Report]) + 'static) {
        self.report_hook = Some(Box::new(hook));
    }

    /// `event` as the element at `index` sees it.
    pub(crate) fn pointer_at(&self, index: usize, event: Pointer) -> Pointer {
        let (x, y) = (event.x, event.y);
        let local = match self.painted.get(index) {
            Some(p) => {
                let [lx, ly] = p.local(x, y);
                (lx - p.rect[0], ly - p.rect[1])
            }
            None => (0.0, 0.0),
        };
        Pointer { local, ..event }
    }

    /// Queue `pick`'s handler on every node of `chain` (innermost first) as
    /// one bubbling event.
    fn bubble(&mut self, chain: &[usize], pick: impl Fn(&PointerSpec) -> Option<PointerHandler>, event: Pointer) {
        let handlers: Vec<(PointerHandler, Pointer)> = chain
            .iter()
            .filter_map(|&i| pick(&self.nodes[i].pointer).map(|h| (h, self.pointer_at(i, event))))
            .collect();
        if !handlers.is_empty() {
            self.queue.push(Queued::Chain(handlers));
        }
    }

    /// `chain` (innermost first), continuing from each layer to the element
    /// it was written inside rather than to the root.
    pub(crate) fn logical_chain(&self, chain: &[usize]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = chain.first().copied();
        while let Some(i) = at {
            out.push(i);
            // Owners and parents come before their layers and children, so
            // this ends.
            at = match self.nodes[i].layer {
                Some(layer) => Some(layer.owner),
                None => self.nodes[i].parent,
            };
        }
        out
    }

    /// The target under the point and its ancestors, innermost first.
    pub(crate) fn chain_at(&self, x: f32, y: f32) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut at = self.hit(x, y, |_, _| true);
        while let Some(i) = at {
            chain.push(i);
            at = self.nodes[i].parent;
        }
        chain
    }

    fn captured_index(&self) -> Option<usize> {
        self.captured.as_deref().and_then(|path| self.index_of(path))
    }

    /// The direct children of `parent`, in layout order along `axis`.
    fn children_along(&self, parent: usize, axis: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = parent + 1;
        while at < self.nodes[parent].end {
            out.push(at);
            at = self.nodes[at].end;
        }
        if axis == GRID {
            // Reading order: by line, then along it.
            out.sort_by(|&a, &b| {
                let (ra, rb) = (self.nodes[a].rect, self.nodes[b].rect);
                (ra[1].round() as i64, ra[0]).partial_cmp(&(rb[1].round() as i64, rb[0])).unwrap_or(std::cmp::Ordering::Equal)
            });
        } else {
            out.sort_by(|&a, &b| self.nodes[a].rect[axis].total_cmp(&self.nodes[b].rect[axis]));
        }
        out
    }

    /// What a primary press on `chain` would drag, if it moves far enough.
    /// A sort's axis is 0 along x, 1 along y, or [`GRID`].
    pub(crate) fn drag_candidate(&self, chain: &[usize], x: f32, y: f32) -> Option<Dnd> {
        for &i in chain {
            let node = &self.nodes[i];
            let kind = if let Some(drag) = &node.pointer.drag {
                Some(DragKind::Payload(drag.clone()))
            } else if let Some(p) = node.parent
                && let Some(sort) = &self.nodes[p].pointer.sort
            {
                let axis = match (self.nodes[p].horizontal, self.nodes[p].wraps) {
                    (_, true) => GRID,
                    (true, false) => 0,
                    (false, false) => 1,
                };
                let from = self.children_along(p, axis).iter().position(|&c| c == i)?;
                Some(DragKind::Sort { list: self.nodes[p].path.clone(), name: sort.name.clone(), from, to: from, axis })
            } else {
                None
            };
            if let Some(kind) = kind {
                // A payload's ghost is drawn at the root, so it is held by
                // where the source shows; a sorted item moves in its own
                // list's space.
                let painted = self.painted.get(i)?;
                let rect = if matches!(kind, DragKind::Payload(_)) && painted.xf.is_translation() { painted.on_screen() } else { painted.rect };
                return Some(Dnd {
                    source: node.path.clone(),
                    start: (x, y),
                    grab: (x - rect[0], y - rect[1]),
                    rect,
                    active: false,
                    kind,
                    over: None,
                    lane: None,
                });
            }
        }
        None
    }

    /// Follow the pointer with a press that may be, or is, a drag. Returns
    /// whether a drag is on (and so owns the pointer).
    fn drag_moved(&mut self, x: f32, y: f32) -> bool {
        let Some(dnd) = &mut self.dnd else { return false };
        if !dnd.active {
            if self.held != Some(Button::Primary) {
                self.dnd = None;
                return false;
            }
            let (dx, dy) = (x - dnd.start.0, y - dnd.start.1);
            if !self.touches.lifting && dx * dx + dy * dy < crate::drag::THRESHOLD * crate::drag::THRESHOLD {
                return false;
            }
            // It is a drag now: the press will not press or click.
            dnd.active = true;
            let independent = matches!(&dnd.kind, DragKind::Payload(spec) if spec.independent);
            let source = crate::drag::DragSource { independent, path: dnd.source.as_str().into(), rect: dnd.rect, grab: dnd.grab };
            self.store.drag = Some(match &dnd.kind {
                DragKind::Payload(spec) => DragView { payload: Some(spec.payload.clone()), source, sorting: None, off_lane: false },
                DragKind::Sort { name, from, to, .. } => {
                    DragView { payload: None, source, sorting: Some((name.clone(), Sorting { from: *from, to: *to })), off_lane: false }
                }
            });
            let source = dnd.source.clone();
            self.store.dragged = Some(source.clone());
            // A new drag ends any ghost still landing from the last.
            if self.landing.take().is_some() {
                self.store.landing_source = None;
            }
            if let Some(lift) = self.node(&source).and_then(|node| node.pointer.lift.clone()) {
                self.queue.push(Queued::Press(lift));
            }
            self.pressed = None;
            self.hold = None;
            self.press_chain.clear();
            self.captured = None;
            self.drag = None;
            self.drag_changed();
        }
        self.drag_track(x, y, true);
        true
    }

    fn drag_changed(&mut self) {
        self.store.dirty = true;
        self.store.changed.insert(crate::store::Dep::Drag);
        self.repaint = true;
    }

    /// Update the drop target or the sort position for a pointer at (x, y).
    /// `moved`: the pointer moved (drop targets hear `over`); otherwise
    /// things moved under a still pointer.
    fn drag_track(&mut self, x: f32, y: f32, moved: bool) {
        let (x, y) = self.lane_probe(x, y);
        let Some(dnd) = &self.dnd else { return };
        match &dnd.kind {
            DragKind::Payload(spec) => {
                let ty = spec.ty;
                let target = self
                    .hit(x, y, |node, _| node.pointer.drops.iter().any(|d| d.ty == ty))
                    .map(|i| self.nodes[i].path.clone());
                let spec_of = |ui: &Ui, path: &Option<String>| {
                    path.as_deref()
                        .and_then(|p| ui.node(p))
                        .and_then(|n| n.pointer.drops.iter().find(|d| d.ty == ty).cloned())
                };
                if target != dnd.over {
                    if let Some(leave) = spec_of(self, &dnd.over).and_then(|d| d.leave) {
                        self.queue.push(Queued::Press(leave));
                    }
                    if let Some(enter) = spec_of(self, &target).and_then(|d| d.enter) {
                        self.queue.push(Queued::Press(enter));
                    }
                }
                if moved
                    && let (Some(over), Some(index)) =
                        (spec_of(self, &target).and_then(|d| d.over), target.as_deref().and_then(|p| self.index_of(p)))
                {
                    let event = Pointer { x, y, local: (0.0, 0.0), button: Button::Primary, clicks: 1, modifiers: self.modifiers };
                    let event = self.pointer_at(index, event);
                    self.queue.push(Queued::Chain(vec![(over, event)]));
                }
                if let Some(dnd) = &mut self.dnd {
                    dnd.over = target;
                }
            }
            DragKind::Sort { list, axis, to, .. } => {
                let (axis, to) = (*axis, *to);
                let (Some(list), Some(source)) = (self.index_of(list), self.index_of(&dnd.source)) else { return };
                if self.painted.len() != self.nodes.len() {
                    return;
                }
                // Where the dragged item's middle is, against the middles of
                // the others.
                let own = self.painted[source].rect;
                let (mx, my) = (x - dnd.grab.0 + own[2] / 2.0, y - dnd.grab.1 + own[3] / 2.0);
                let now = self
                    .children_along(list, axis)
                    .into_iter()
                    .filter(|&c| c != source)
                    .filter(|&c| {
                        let r = self.painted[c].rect;
                        let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
                        match axis {
                            0 => cx < mx,
                            1 => cy < my,
                            // A grid: every item on a line above the middle,
                            // and those before it on its own line.
                            _ => cy + r[3] / 2.0 <= my - own[3] / 2.0 || ((cy - my).abs() < r[3] / 2.0 && cx < mx),
                        }
                    })
                    .count();
                if now != to {
                    if let Some(Dnd { kind: DragKind::Sort { to, .. }, .. }) = &mut self.dnd {
                        *to = now;
                    }
                    if let Some(DragView { sorting: Some((_, sorting)), .. }) = &mut self.store.drag {
                        sorting.to = now;
                    }
                    self.drag_changed();
                }
            }
        }
    }

    /// Where a payload drag's targets are looked for with the pointer at
    /// (x, y): brought into its drag lane across while the lane holds it
    /// ([`El::drag_lane`](crate::El::drag_lane)). Updates whether it does.
    fn lane_probe(&mut self, x: f32, y: f32) -> (f32, f32) {
        let Some(dnd) = &self.dnd else { return (x, y) };
        let DragKind::Payload(spec) = &dnd.kind else { return (x, y) };
        if !dnd.active || self.painted.len() != self.nodes.len() {
            return (x, y);
        }
        let ty = spec.ty;
        let Some((index, lane)) = self.nodes.iter().enumerate().find_map(|(i, n)| n.lane.filter(|l| l.ty == ty).map(|l| (i, l))) else {
            return (x, y);
        };
        let r = self.painted[index].on_screen();
        let (left, right) = (r[0], r[0] + r[2]);
        if !(right > left) {
            return (x, y);
        }
        // A drag begun inside the lane's span starts held; one begun
        // outside it is held once it comes inside.
        let start = dnd.start.0;
        let inside = |v: f32| (left..=right).contains(&v);
        let held = match (lane.breakout, dnd.lane) {
            (Some((pull, back)), was) if inside(start) => {
                // Check the first sample too: it can already be over the page.
                if was == Some(false) {
                    x <= (start + back).min(right)
                } else {
                    x <= (start + pull).min(right + lane.reach)
                }
            }
            (_, Some(true)) => x <= right + lane.reach,
            (_, Some(false)) => inside(x),
            (_, None) => inside(start),
        };
        let was = dnd.lane;
        if let Some(dnd) = &mut self.dnd {
            dnd.lane = Some(held);
        }
        if was != Some(held)
            && let Some(view) = &mut self.store.drag
            && view.off_lane == held
        {
            view.off_lane = !held;
            self.drag_changed();
        }
        if held {
            // Half a point inside its edges, so the edge row is hit.
            (x.clamp(left + 0.5, (right - 0.5).max(left + 0.5)), y)
        } else {
            (x, y)
        }
    }

    /// End the drag: dropped at the point, or cancelled with `None`.
    fn end_drag(&mut self, at: Option<(f32, f32)>) {
        let at = at.map(|(x, y)| self.lane_probe(x, y));
        let Some(dnd) = self.dnd.take() else { return };
        // Its ghost stays to land: back home when cancelled; when dropped,
        // only if the drop asks for it (`act.land_ghost()`).
        if let (DragKind::Payload(spec), Some(source)) = (&dnd.kind, self.store.drag.as_ref().map(|d| d.source.clone()))
            && dnd.active
            && let Some(preview) = spec.preview.clone()
        {
            let from = self.index_of(PREVIEW).and_then(|i| self.painted.get(i)).map(|p| [p.rect[0], p.rect[1]]);
            let to = if at.is_some() { crate::drag::LandTo::Undecided } else { crate::drag::LandTo::Source(dnd.source.clone()) };
            self.landing = Some(crate::drag::Landing { preview, to, pos: None, from, rested: None, holding: false, began: self.time, ended: false });
            self.store.landing_source = Some(source);
            self.store.land_ghost = false;
        }
        match dnd.kind {
            DragKind::Payload(spec) => {
                let target = dnd.over.as_deref().and_then(|p| self.index_of(p));
                let drop_spec = target.and_then(|i| self.nodes[i].pointer.drops.iter().find(|d| d.ty == spec.ty).cloned());
                if let Some(drop_spec) = drop_spec {
                    if let (Some((x, y)), Some(handler), Some(index)) = (at, drop_spec.drop, target) {
                        let event = Pointer { x, y, local: (0.0, 0.0), button: Button::Primary, clicks: 1, modifiers: self.modifiers };
                        let event = self.pointer_at(index, event);
                        self.queue.push(Queued::Drop(handler, spec.payload.clone(), event));
                    }
                    if let Some(leave) = drop_spec.leave {
                        self.queue.push(Queued::Press(leave));
                    }
                }
            }
            DragKind::Sort { list, from, to, .. } => {
                let handler = self.node(&list).and_then(|n| n.pointer.sort.as_ref()).and_then(|s| s.on_reorder.clone());
                if let (Some(_), Some(handler)) = (at, handler)
                    && from != to
                {
                    self.queue.push(Queued::Reorder(handler, from, to));
                }
            }
        }
        self.store.drag = None;
        self.store.dragged = None;
        self.drag_changed();
    }

    /// Spring a landing ghost toward where it lands, and end the landing
    /// once it is there and nothing holds it (or it has run too long).
    /// Returns whether it still moves.
    fn step_landing(&mut self, dt: f32) -> bool {
        if self.dnd.as_ref().is_some_and(|d| d.active) {
            return false;
        }
        let Some(landing) = &self.landing else { return false };
        if landing.ended {
            return true;
        }
        if landing.to == crate::drag::LandTo::Undecided || self.painted.len() != self.nodes.len() {
            return false;
        }
        let now = self.time;
        let preview = self.index_of(PREVIEW);
        let offset = preview.map_or([0.0; 2], |i| self.nodes[i].look.transform.translate);
        let corner = |i: usize| self.painted.get(i).map(|p| p.on_screen()).map(|r| [r[0], r[1]]);
        let (target, gone) = match &landing.to {
            crate::drag::LandTo::Source(path) => match self.index_of(path).and_then(corner) {
                Some(at) => (Some(at), false),
                None => (None, true),
            },
            crate::drag::LandTo::Marked => (self.nodes.iter().position(|n| n.lands).and_then(corner).map(|at| [at[0] - offset[0], at[1] - offset[1]]), false),
            crate::drag::LandTo::Undecided => (None, false),
        };
        let still = self.store.reduced_motion;
        let landing = self.landing.as_mut().expect("checked");
        if landing.pos.is_none() {
            let from = landing.from.or(target).unwrap_or([0.0; 2]);
            landing.pos = Some(from.map(crate::motion::Sprung::at));
        }
        let mut moving = false;
        if let (Some(target), Some(pos)) = (target, landing.pos.as_mut()) {
            for i in 0..2 {
                if still {
                    pos[i] = crate::motion::Sprung::at(target[i]);
                } else {
                    moving |= pos[i].step(target[i], crate::drag::LAND_SPRING, dt, 0.25);
                }
            }
        }
        if !moving {
            landing.rested.get_or_insert(now);
        } else {
            landing.rested = None;
        }
        let held = landing.holding && landing.rested.is_some_and(|at| now - at < crate::drag::LAND_HOLD);
        let done = gone || now - landing.began > crate::drag::LAND_MAX || (landing.rested.is_some() && !held);
        if done {
            // Painted once more where it rests; the next build drops it.
            landing.ended = true;
            self.drag_changed();
            return true;
        }
        // Holding still asks for frames: what it waits on may arrive.
        true
    }

    /// While a drag is on: the node drawn at the pointer, where its top-left
    /// goes, and how far toward there on each axis (a ghost's `follow_x`).
    fn drag_follower(&self) -> Option<(usize, [f32; 2], [f32; 2])> {
        if self.dnd.as_ref().is_none_or(|d| !d.active)
            && let Some(landing) = &self.landing
            && let Some(at) = landing.pos.as_ref().map(|pos| [pos[0].value, pos[1].value]).or(landing.from)
        {
            // Until its spring starts, where it was let go.
            return Some((self.index_of(PREVIEW)?, at, [1.0, 1.0]));
        }
        let dnd = self.dnd.as_ref().filter(|d| d.active)?;
        let (x, y) = self.pointer?;
        let at = [x - dnd.grab.0, y - dnd.grab.1];
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        match &dnd.kind {
            DragKind::Payload(_) => Some((self.index_of(PREVIEW)?, at, [self.ghost_follow_x, 1.0])),
            DragKind::Sort { axis, .. } => Some((self.index_of(&dnd.source)?, at, [on(*axis != 1), on(*axis != 0)])),
        }
    }

    fn pointer_moved(&mut self, x: f32, y: f32) {
        let chain = match self.captured_index() {
            Some(i) => vec![i],
            None => self.chain_at(x, y),
        };
        let (button, modifiers) = (self.held.unwrap_or(Button::Primary), self.modifiers);
        self.bubble(&chain, |p| p.moved.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks: 0, modifiers });
    }

    pub(crate) fn pointer_button(&mut self, x: f32, y: f32, button: Button, down: bool, clicks: u8, modifiers: Modifiers) -> Handled {
        if !(x.is_finite() && y.is_finite()) {
            return Handled::No;
        }
        self.queue.modifiers = modifiers;
        // Handlers from earlier events run first, so what they changed (a
        // capture asked for, a menu opened) is in place for this one.
        self.pointer = Some((x, y));
        if button == Button::Primary && !self.touches.by_finger {
            if down && !modifiers.ctrl {
                if self.bar_press(x, y) {
                    return Handled::Yes;
                }
            } else if !down && self.bar_drag.take().is_some() {
                self.bar_hover(x, y);
                self.update_hover();
                return Handled::Yes;
            }
        }
        self.hold = None;
        let chain = self.chain_at(x, y);
        if down {
            let context = button == Button::Secondary || (button == Button::Primary && modifiers.ctrl);
            // Presses outside: every element that asked and is not on the
            // way from the target to the root (through the elements layers
            // were written in). A layer's anchor is not outside it.
            let inside = self.logical_chain(&chain);
            let outside: Vec<PressHandler> = self
                .nodes
                .iter()
                .enumerate()
                .filter(|(i, _)| !inside.contains(i))
                .flat_map(|(_, node)| {
                    let anchor_pressed = node.layer.is_some_and(|l| l.anchored() && inside.contains(&l.owner));
                    let dismiss = node.pointer.dismiss.clone().filter(|_| !anchor_pressed);
                    node.pointer.outside.clone().into_iter().chain(dismiss)
                })
                .collect();
            for handler in outside {
                self.queue.push(Queued::Press(handler));
            }
            self.hide_tooltip(true);
            // A press-down element takes the primary down. An editable field
            // gets first refusal before a surrounding dialog's catch-all:
            // it needs the normal focus path for caret placement and drags.
            let taker = (button == Button::Primary && !context)
                .then(|| chain.iter().position(|&i| {
                    let node = &self.nodes[i];
                    node.on_press_down.is_some() || (node.field.is_some() && !node.disabled)
                }))
                .flatten()
                .filter(|&at| self.nodes[chain[at]].on_press_down.is_some());
            let chain = match taker {
                Some(at) => {
                    if let Some(handler) = self.nodes[chain[at]].on_press_down.clone() {
                        self.queue.push(Queued::PointerPress(handler, (x, y)));
                    }
                    chain[..=at].to_vec()
                }
                None => chain,
            };
            self.down_taken = taker.is_some();
            // Pressed where an `.on_text` element composes: the text is taken
            // as it stands before the press is answered.
            if let Some((path, _)) = self.composed.clone().filter(|(path, _)| chain.iter().any(|&i| self.nodes[i].path == *path)) {
                self.finish_text(&path);
            }
            self.bubble(&chain, |p| p.down.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks, modifiers });
            self.store.misspelling = context.then(|| self.misspelling_at(x, y)).flatten();
            if context {
                self.bubble(&chain, |p| p.context.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks, modifiers });
            }
            self.press_chain = chain.iter().map(|&i| self.nodes[i].path.clone()).collect();
            self.held = Some(button);
            self.captured = chain.iter().find(|&&i| self.nodes[i].pointer.capture).map(|&i| self.nodes[i].path.clone());
            if let Some(at) = taker {
                self.begin_press(Some(chain[at]));
                self.update_hover();
                return Handled::Yes;
            }
            if button == Button::Primary && !context {
                self.dnd = self.drag_candidate(&chain, x, y);
                return self.primary_down(x, y);
            }
            // A secondary press focuses too (a row given a menu).
            self.press_focus(x, y, false);
            self.update_hover();
            // A menu press answers as the element whose menu it opens asks
            // (`menu_press`), whatever its plain presses do.
            let menu = context.then(|| chain.iter().find(|&&i| self.nodes[i].pointer.context.is_some())).flatten();
            self.menu_down = menu.map(|&i| self.nodes[i].menu_press);
            return match self.menu_down {
                Some(crate::el::MenuPress::Taken | crate::el::MenuPress::TakenDown) => Handled::Yes,
                Some(crate::el::MenuPress::Through) => Handled::No,
                None => self.over_ui(x, y),
            };
        }
        // (A press that never became a drag is dropped here.)
        if button == Button::Primary
            && let Some(dnd) = self.dnd.take()
            && dnd.active
        {
            self.dnd = Some(dnd);
            // A coalesced final move can leave the last hover on a different
            // column than the actual release. Resolve the release point.
            self.drag_track(x, y, false);
            self.end_drag(Some((x, y)));
            self.held = None;
            self.update_hover();
            // The drop, too, is left to the host: not taken.
            return Handled::No;
        }
        // Up: to the holder if there is one, else to what is under the
        // pointer; clicks where the press and release share an element.
        let up_chain = match self.captured_index() {
            Some(i) => vec![i],
            None => chain.clone(),
        };
        self.bubble(&up_chain, |p| p.up.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks, modifiers });
        let pressed: Vec<usize> = std::mem::take(&mut self.press_chain).iter().filter_map(|p| self.index_of(p)).collect();
        if self.held == Some(button) {
            let clicked: Vec<usize> = chain.iter().copied().filter(|i| pressed.contains(i)).collect();
            self.bubble(&clicked, |p| p.click.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks, modifiers });
            self.bubble(&pressed, |p| p.release.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks, modifiers });
        }
        self.held = None;
        self.captured = None;
        if button == Button::Primary && std::mem::take(&mut self.down_taken) {
            self.pressed = None;
            self.update_hover();
            return Handled::No;
        }
        // A menu press's release: as its element asked.
        let menu = self.menu_down.take();
        let answer = if button == Button::Primary {
            let up = self.primary_up(x, y);
            if std::mem::take(&mut self.field_down) { Handled::No } else { up }
        } else {
            self.update_hover();
            self.over_ui(x, y)
        };
        match menu {
            Some(crate::el::MenuPress::TakenDown | crate::el::MenuPress::Through) => Handled::No,
            _ => answer,
        }
    }

    /// Forget the press in progress without completing it: a touch the
    /// system took away, or one that became a scroll or a gesture. Whoever
    /// heard it go down hears `on_release`, never `on_click` or `on_press`.
    pub(crate) fn cancel_press(&mut self) {
        if self.dnd.as_ref().is_some_and(|dnd| dnd.active) {
            self.end_drag(None);
        }
        self.dnd = None;
        self.hold = None;
        self.drag = None;
        self.bar_drag = None;
        self.pressed = None;
        self.captured = None;
        self.menu_down = None;
        self.down_taken = false;
        self.field_down = false;
        let chain: Vec<usize> = std::mem::take(&mut self.press_chain).iter().filter_map(|p| self.index_of(p)).collect();
        if let (Some(button), Some((x, y))) = (self.held.take(), self.pointer) {
            self.bubble(&chain, |p| p.release.clone(), Pointer { x, y, local: (0.0, 0.0), button, clicks: 1, modifiers: self.modifiers });
        }
        self.repaint = true;
    }

    fn step_hold(&mut self) {
        let Some(mut hold) = self.hold.take() else { return };
        let Some((x, y)) = self.pointer else { return };
        let Some(path) = &self.pressed else { return };
        let Some(node) = self.node(path) else { return };
        if node.pointer.hold.is_none() || self.held != Some(Button::Primary) {
            return;
        }
        let dx = (x - hold.origin.x).abs();
        let dy = y - hold.origin.y;
        let pulled = hold.pull_down.is_some_and(|distance| dy >= distance && dx <= dy + distance);
        if !pulled {
            let inside = self.hit(x, y, |n, _| n.on_press.is_some()).is_some_and(|i| self.nodes[i].path == *path);
            // A pull that starts at the bottom edge may leave the hit box
            // before crossing the threshold. Never fire the timer outside.
            if !inside && !hold.pull_down.is_some_and(|d| dy > 0.0 && dy < d && dx <= d) {
                return;
            }
            // The previous frame may predate the down by an arbitrarily long idle.
            let elapsed = self.time - *hold.start.get_or_insert(self.time);
            if !inside && elapsed >= hold.delay {
                return;
            }
            if elapsed < hold.delay {
                self.hold = Some(hold);
                return;
            }
        }
        self.pressed = None;
        let at = (hold.origin.x, hold.origin.y);
        self.queue.push(Queued::PointerPress(Rc::new(move |act| (hold.handler)(act, hold.origin)), at));
    }

    fn begin_press(&mut self, target: Option<usize>) {
        self.hold = target.and_then(|i| {
            let spec = &self.nodes[i].pointer;
            let (delay, handler) = spec.hold.clone()?;
            let (x, y) = self.pointer?;
            let origin = self.pointer_at(i, Pointer {
                x, y, local: (0.0, 0.0), button: Button::Primary, clicks: 1, modifiers: self.modifiers,
            });
            Some(PendingHold { start: None, delay, origin, pull_down: spec.pull_down, handler })
        });
        self.pressed = target.map(|i| {
            let node = &self.nodes[i];
            // Start here so even a down and up between two frames register.
            if node.pointer.press_scale.is_some() && !self.store.reduced_motion {
                self.press_scales.insert(node.path.clone(), Sprung::at(1.0));
            }
            node.path.clone()
        });
    }

    /// A flat hold never requests frames. Only the release springs, and a
    /// drag takes over at full size. No per-row springs for idle controls.
    fn step_press_scales(&mut self, pressed: Option<usize>, carrying: bool, dt: f32) -> bool {
        if carrying || self.store.reduced_motion {
            self.press_scales.clear();
            return false;
        }
        let held = pressed.map(|i| &self.nodes[i]).filter(|node| node.pointer.press_scale.is_some());
        let mut moving = false;
        self.press_scales.retain(|path, depth| {
            if held.is_some_and(|node| node.path == *path) {
                *depth = Sprung::at(1.0);
                return true;
            }
            // The first frame after an idle hold can include the entire hold
            // in dt. Only count time since release toward the return.
            let step = if depth.value == 1.0 { dt.min(1.0 / 60.0) } else { dt };
            let returning = depth.step(0.0, Spring::new(0.14, 0.0), step, 0.001);
            moving |= returning;
            returning
        });
        // Re-entering after a full release while still holding the button.
        if let Some(node) = held && !self.press_scales.contains_key(&node.path) {
            self.press_scales.insert(node.path.clone(), Sprung::at(1.0));
        }
        moving
    }

    fn primary_down(&mut self, x: f32, y: f32) -> Handled {
        {
            {
                self.pointer = Some((x, y));
                self.update_hover();
                self.begin_press(self.hit(x, y, |node, _| node.on_press.is_some()));
                let field = self.hit(x, y, |node, _| node.field.is_some()).map(|i| self.nodes[i].path.clone());
                self.field_down = field.is_some_and(|f| self.pressed.as_ref().is_none_or(|p| f.starts_with(&format!("{p}/"))));
                self.stop_scrolls_at(x, y);
                self.press_focus(x, y, true);
                self.over_ui(x, y)
            }
        }
    }

    fn primary_up(&mut self, x: f32, y: f32) -> Handled {
        {
            {
                self.pointer = Some((x, y));
                self.drag = None;
                let target = self.hit(x, y, |node, _| node.on_press.is_some()).map(|i| self.nodes[i].path.clone());
                if let (Some(pressed), Some(target)) = (self.pressed.take(), target)
                    && pressed == target
                    && let Some(handler) = self.node(&target).and_then(|node| node.on_press.clone())
                {
                    self.queue.push(Queued::PointerPress(handler, (x, y)));
                }
                self.update_hover();
                self.over_ui(x, y)
            }
        }
    }

    /// Advance one frame of `dt` seconds for a surface of this logical size.
    pub fn frame(&mut self, width: f32, height: f32, dt: f32) -> &Scene {
        let dt = if dt.is_finite() { dt.clamp(0.0, 1.0) } else { 0.0 };
        self.time += dt as f64;
        self.run_frame(width, height, dt)
    }

    /// Advance to `now` on the host's own clock (seconds, any epoch, never
    /// going backwards): what `cx.now()` and `act.now()` read. The step is
    /// the time since the last frame, at most one second.
    pub fn frame_at(&mut self, width: f32, height: f32, now: f64) -> &Scene {
        let now = if now.is_finite() { now.max(self.time) } else { self.time };
        let dt = if self.frame == 0 { 0.0 } else { ((now - self.time) as f32).clamp(0.0, 1.0) };
        self.time = now;
        self.run_frame(width, height, dt)
    }

    /// The host clock as of the last frame, seconds.
    pub fn now(&self) -> f64 {
        self.time
    }

    fn run_frame(&mut self, width: f32, height: f32, dt: f32) -> &Scene {
        let started = crate::clock::Instant::now();
        self.times = FrameTimes::default();
        self.frame += 1;
        self.store.now = self.time;
        #[cfg(all(unix, feature = "hot-reload"))]
        self.apply_patches();
        self.step_hold();
        let touching = self.step_touches(dt);
        #[cfg(all(unix, feature = "hot-reload"))]
        crate::hot::guard(self, |ui| {
            ui.run_handlers();
            ui.run_timers();
        });
        #[cfg(not(all(unix, feature = "hot-reload")))]
        self.run_handlers();
        #[cfg(not(all(unix, feature = "hot-reload")))]
        self.run_timers();
        let living = self.step_lives(dt);
        self.store.run_tasks();
        self.times.handlers = started.elapsed();
        self.update_tooltip();
        self.store.sync_models();
        if self.store.frame_wanted {
            self.store.frame_wanted = false;
            self.store.dirty = true;
            self.store.changed.insert(crate::store::Dep::Frame);
        }
        if self.store.waker.take() {
            self.store.dirty = true;
            self.store.changed.insert(crate::store::Dep::Wake);
        }
        let mut resized = self.size != (width, height);
        // A build can produce requests (a handler asked for focus) and a
        // request can make the tree stale (focus is read by views): settle
        // both, a few rounds at most.
        let mut rebuilt = false;
        for _ in 0..3 {
            let build = self.store.dirty || resized;
            if !build && self.store.requests.is_empty() {
                break;
            }
            if build {
                self.size = (width, height);
                self.build();
                resized = false;
                rebuilt = true;
                // A task this build started may be done already: show it
                // in this frame.
                self.store.run_tasks();
            }
            self.apply_requests();
        }
        self.make_room();
        let mut moving = self.advance_scrolls(dt) | touching | living;
        self.scroll_texts();
        if self.lists_moved() {
            // Scrolling brought other rows of a virtual list into range:
            // build them before painting.
            self.store.dirty = true;
            self.store.changed.insert(crate::store::Dep::Scroll);
            self.build();
            self.apply_requests();
            rebuilt = true;
        }
        // A view that read a scroll container's position shows this frame's.
        // Twice at most: what it builds can move the container's end.
        for _ in 0..2 {
            if !self.scroll_reads_moved() {
                break;
            }
            self.build();
            self.apply_requests();
            rebuilt = true;
        }
        if let (Some(true), Some((x, y))) = (self.dnd.as_ref().map(|d| d.active), self.pointer) {
            // Keep frames coming while a drag is held: autoscroll and the
            // target follow things moving under a still pointer.
            self.autoscroll(x, y, dt);
            moving = true;
        }
        self.advance_caret(dt);
        self.dress_fields();
        let painting = crate::clock::Instant::now();
        moving |= self.paint(dt, rebuilt);
        self.times.paint = painting.elapsed();
        if let (Some(true), Some((x, y))) = (self.dnd.as_ref().map(|d| d.active), self.pointer) {
            self.drag_track(x, y, false);
        }
        self.collect_reports();
        self.collect_announcements();
        // One more frame after an announcement, for a bridge to take it back,
        // and for a host to take a reader where a handler said.
        self.animating = moving || !self.said.is_empty() || self.store.read_from.is_some();
        self.repaint = false;
        if self.scrolled() | rebuilt {
            // What is under the pointer may have changed without it moving.
            self.update_hover();
        }
        self.times.total = started.elapsed();
        #[cfg(all(unix, feature = "hot-reload"))]
        self.report_patches();
        #[cfg(feature = "inspector")]
        self.dev_frame();
        &self.scene
    }

    /// Where the last frame spent its time.
    pub fn frame_times(&self) -> FrameTimes {
        self.times
    }

    fn collect_reports(&mut self) {
        let mut fresh = Vec::new();
        if self.painted.len() == self.nodes.len() {
            for (node, painted) in self.nodes.iter().zip(&self.painted) {
                if let Some(name) = &node.pointer.report {
                    let rect = painted.on_screen();
                    // A clip it lies inside of cuts nothing.
                    let clip = painted.clip.filter(|clip| !clip.leaves_whole(rect));
                    fresh.push(Report { name: name.to_string(), rect, layout: painted.rect, transform: painted.xf, clip, radii: painted.radii, squircle: node.look.corner == CornerShape::Squircle, visible: painted.visible() });
                }
            }
        }
        let changed = fresh != self.reports || self.frame == 1;
        self.reports = fresh;
        if changed && let Some(hook) = &mut self.report_hook {
            hook(&self.reports);
        }
    }

    /// Run frames of `dt` until nothing is moving, or `max_frames` pass.
    /// Returns the number of frames run. For tests and headless snapshots.
    pub fn settle(&mut self, width: f32, height: f32, dt: f32, max_frames: usize) -> usize {
        for frame in 1..=max_frames {
            self.frame(width, height, dt);
            if !self.animating() {
                return frame;
            }
        }
        max_frames
    }

    /// What the last frame painted, for a renderer to draw.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Whether the last frame's scene differs from the one before it. A host
    /// can skip presenting when it does not (a spring settling below a
    /// pixel still animates, but may draw the same scene). Host textures
    /// are the host's to track: a new video frame does not change the scene.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Whether a press at this point lands on anything that takes pointer
    /// input: a button, a field or other focusable, a scroll area, a drag
    /// source or target, or anything with a pointer handler or cursor.
    /// Hosts ask this before starting a window drag from bare chrome.
    pub fn interactive_at(&self, x: f32, y: f32) -> bool {
        self.hit(x, y, |node, _| {
            node.on_press.is_some()
                || node.on_press_down.is_some()
                || node.takes_focus()
                || node.field.is_some()
                || node.scroll.is_some()
                || node.pointer.handles()
                || node.cursor.is_some_and(|c| c != Cursor::Default)
                || node.parent.is_some_and(|p| self.nodes[p].pointer.sort.is_some())
        })
        .is_some()
    }

    pub(crate) fn run_handlers(&mut self) {
        // Handlers may queue nothing new: input arrives only through `input`.
        for (queued, modifiers) in self.queue.take() {
            self.store.modifiers = modifiers;
            let mut act = Act { store: &mut self.store };
            match queued {
                Queued::Press(handler) => handler(&mut act),
                Queued::PointerPress(handler, at) => {
                    act.store.by_pointer = true;
                    act.store.pressed_at = Some(at);
                    handler(&mut act);
                    act.store.by_pointer = false;
                    act.store.pressed_at = None;
                }
                Queued::KeyPress(handler) => {
                    act.at_once();
                    act.store.by_keys = true;
                    handler(&mut act);
                    act.store.by_keys = false;
                }
                Queued::Hover(handler, over) => handler(&mut act, over),
                Queued::Chain(handlers) => {
                    act.store.stopped = false;
                    for (handler, pointer) in handlers {
                        handler(&mut act, pointer);
                        if act.store.stopped {
                            break;
                        }
                    }
                    act.store.stopped = false;
                }
                Queued::Drop(handler, payload, pointer) => handler(&mut act, &*payload, pointer),
                Queued::Reorder(handler, from, to) => handler(&mut act, from, to),
                Queued::Adjust(handler, adjust, by_keys) => {
                    if by_keys {
                        act.at_once();
                    }
                    act.store.by_keys = by_keys;
                    handler(&mut act, adjust);
                    act.store.by_keys = false;
                }
            }
        }
        // Handlers that run during input (`on_key`) see that input's.
        self.store.modifiers = self.queue.modifiers;
    }

    /// Run the timers due by now, earliest first. Those they set wait for
    /// a later frame, even at no delay, so a timer setting itself cannot
    /// hold a frame forever; one a timer this frame replaced does not run.
    fn run_timers(&mut self) {
        let now = self.time;
        let (mut due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.store.timers).into_iter().partition(|t| t.due <= now);
        self.store.timers = waiting;
        due.sort_by(|a, b| a.due.total_cmp(&b.due));
        self.store.modifiers = crate::input::Modifiers::NONE;
        for timer in due {
            if self.store.timers.iter().any(|t| t.key == timer.key) {
                continue;
            }
            let mut act = Act { store: &mut self.store };
            (timer.handler)(&mut act);
        }
        self.store.modifiers = self.queue.modifiers;
    }

    fn apply_requests(&mut self) {
        for request in std::mem::take(&mut self.store.requests) {
            match request {
                Request::Blur => self.set_focus(None, false, false),
                Request::NoDrag => match &self.dnd {
                    Some(dnd) if dnd.active => self.end_drag(None),
                    Some(_) => self.dnd = None,
                    None => {}
                },
                Request::Focus(name) => match self.find_target(&name) {
                    Some(index) => self.focus_found(index, &format!("`act.focus(\"{name}\")`")),
                    None => {
                        let message = self.not_found("act.focus", &name);
                        self.diagnose(message);
                    }
                },
                Request::FocusTarget(id) => match self.target_index(id) {
                    Some(index) => self.focus_found(index, "`target.focus(..)`"),
                    None => {
                        let message = self.target_missing("target.focus(..)", id);
                        self.diagnose(message);
                    }
                },
                Request::FocusKey(key) => {
                    if !self.focus_key(&key) {
                        // The one place a key is given and not there.
                        let root = if self.root_key.as_deref() == Some(&*key) {
                            " It is the key of the element the view returns, which is always called `root`: put that element inside another."
                        } else {
                            ""
                        };
                        self.diagnose(format!("`act.focus_key(\"{key}\")` found no focusable element keyed `{key}`.{root}"));
                    }
                }
                Request::Select(name, anchor, focus) => match self.find_target(&name) {
                    Some(index) => self.select_found(index, anchor, focus, &format!("`act.select(\"{name}\", ..)`")),
                    None => {
                        let message = self.not_found("act.select", &name);
                        self.diagnose(message);
                    }
                },
                Request::SelectTarget(id, anchor, focus) => match self.target_index(id) {
                    Some(index) => self.select_found(index, anchor, focus, "`target.select(..)`"),
                    None => {
                        let message = self.target_missing("target.select(..)", id);
                        self.diagnose(message);
                    }
                },
                Request::Correct(wrong, better) => self.correct(&wrong, &better),
                Request::ScrollTo(name) => match self.find_target(&name) {
                    Some(index) => self.scroll_into_view(index),
                    None => {
                        let message = self.not_found("act.scroll_to", &name);
                        self.diagnose(message);
                    }
                },
                Request::ScrollToTarget(id) => match self.target_index(id) {
                    Some(index) => self.scroll_into_view(index),
                    None => {
                        let message = self.target_missing("target.scroll_to(..)", id);
                        self.diagnose(message);
                    }
                },
            }
        }
    }

    /// Focus the node a request found, or say why it cannot be.
    fn focus_found(&mut self, index: usize, call: &str) {
        if self.nodes[index].focusable {
            self.set_focus(Some(index), true, true);
            self.scroll_into_view(index);
        } else {
            let path = self.nodes[index].path.clone();
            self.diagnose(format!(
                "{call} found `{path}`, which is not focusable. Add \
                 `.focusable()` to it, or focus a field."
            ));
        }
    }

    /// Select in the field a request found, or say why it cannot.
    pub(crate) fn select_found(&mut self, index: usize, anchor: usize, focus: usize, call: &str) {
        let path = self.nodes[index].path.clone();
        if self.nodes[index].field.is_some() {
            self.set_focus(Some(index), true, false);
            self.select_range_in(&path, anchor, focus);
        } else {
            self.diagnose(format!(
                "{call} found `{path}`, which is not a field. Select \
                 text in a `field(..)`."
            ));
        }
    }

    /// The first node carrying the target `id`.
    fn target_index(&self, id: u64) -> Option<usize> {
        self.nodes.iter().position(|node| node.target == Some(id) && !node.ghost)
    }

    fn target_missing(&self, call: &str, id: u64) -> String {
        match self.store.slot_path(id) {
            Some(path) => format!(
                "`{call}`: no element in the tree carries `{path}`. Give it to the element with \
                 `.target(..)` in every build that should answer for it."
            ),
            None => format!(
                "`{call}`: its target is not declared in this build. Declare it with \
                 `cx.target(..)` in the view that builds its element, every build."
            ),
        }
    }

    fn not_found(&self, call: &str, name: &str) -> String {
        let mut labels: Vec<&str> = self.nodes.iter().filter_map(|node| node.label.as_deref()).take(12).collect();
        labels.dedup();
        format!(
            "`{call}(\"{name}\")` found no element with that label or key path. Name an element by \
             its `.label(..)`, its full path (`root/list/42`) or the end of it (`list/42`). Some \
             labels on screen: {labels:?}."
        )
    }

    /// The node named by a label or key path: an exact path, a path ending
    /// in `/name`, or a label, in that order of preference.
    pub(crate) fn find_target(&self, name: &str) -> Option<usize> {
        let suffix = format!("/{name}");
        self.nodes
            .iter()
            .position(|node| node.path == name)
            .or_else(|| self.nodes.iter().position(|node| node.path.ends_with(&suffix)))
            .or_else(|| self.nodes.iter().position(|node| node.label.as_deref() == Some(name)))
    }

    fn build(&mut self) {
        let started = crate::clock::Instant::now();
        self.build_inner();
        let total = started.elapsed();
        self.times.layout += total.saturating_sub(self.view_time);
        self.times.view += self.view_time;
    }

    fn build_inner(&mut self) {
        let viewing = crate::clock::Instant::now();
        self.remember_stops();
        self.builds += 1;
        // A landing that came to its end goes now, before the build that shows
        // what it stood for.
        if self.landing.as_ref().is_some_and(|l| l.ended) {
            self.landing = None;
            self.store.landing_source = None;
        }
        // A landing that a drop did not ask for ends with the drop.
        if let Some(landing) = &mut self.landing
            && landing.to == crate::drag::LandTo::Undecided
        {
            if std::mem::take(&mut self.store.land_ghost) {
                landing.to = crate::drag::LandTo::Marked;
            } else {
                self.landing = None;
                self.store.landing_source = None;
            }
        }
        self.store.begin_build();
        self.store.sizes_read.borrow_mut().clear();
        self.store.sizes.insert(String::new(), self.size);
        self.refresh_scroll_areas();
        let mut root = {
            let mut cx = Cx::new(&mut self.store, &self.theme);
            let el = (self.root)(&mut cx);
            cx.flush_reads();
            el
        };
        #[cfg(all(unix, feature = "hot-reload"))]
        if self.view_failed() {
            return;
        }
        if root.scope.is_none() {
            root.scope = Some("".into());
        }
        self.root_key = root.key.as_ref().map(|key| key.as_str().to_owned());
        let preview = match &self.dnd {
            Some(Dnd { active: true, kind: DragKind::Payload(spec), .. }) => spec.preview.clone().map(|p| (p, false)),
            _ => self.landing.as_ref().map(|l| (l.preview.clone(), true)),
        };
        if let Some((preview, landing)) = preview {
            // Built as a view, at the source's place; above everything,
            // never hit; moved to the pointer when painted.
            let at = self.store.drag.as_ref().map(|d| d.source.rect).or_else(|| self.store.landing_source.as_ref().map(|s| s.rect)).unwrap_or([0.0; 4]);
            let (mut follow_x, mut within, mut holding) = (1.0, None, false);
            let el = {
                let mut cx = Cx::new(&mut self.store, &self.theme);
                let el = cx.scope(PREVIEW_KEY, |cx| {
                    let ghost = preview(cx);
                    (follow_x, within, holding) = (ghost.follow_x, ghost.within, ghost.holding);
                    ghost.el
                });
                cx.flush_reads();
                el
            };
            self.ghost_follow_x = follow_x;
            self.ghost_within = if landing { None } else { within };
            if let Some(l) = &mut self.landing
                && landing
            {
                l.holding = holding;
            }
            let preview = el.key(PREVIEW_KEY).left(at[0]).top(at[1]).pass_through().z(i32::MAX);
            root = root.child(preview);
        } else {
            self.ghost_within = None;
        }
        self.store.end_build();
        self.store.dirty = false;
        self.view_time = viewing.elapsed();

        // Kept from the last build (`layout_tree`): only what changed is
        // laid out again. Layout stays in unrounded points: edges snap once,
        // in device pixels, when painted (`pixel::snap_rect`).
        let mut tree = std::mem::take(&mut self.layout);
        let grid = Grid::of(self.rounding);
        let unit = grid.per_point();
        // What the last build made of each memoized view: kept for the
        // ones reused in this build, where nothing it was made from changed.
        let mut before = std::mem::take(&mut self.memo_nodes);
        let symbols = crate::text::symbols_epoch();
        if tree.units != grid.0 {
            // Its cached sizes are in the old units.
            let measures = tree.measures;
            tree = LayoutTree::in_units(grid.0);
            tree.measures = measures;
            before.clear();
        }
        if symbols != self.symbols_epoch {
            // Shaped with another symbol fallback.
            self.symbols_epoch = symbols;
            before.clear();
        }
        tree.begin();
        self.text.begin_build();
        let mut flat = Vec::new();
        let mut problems = Vec::new();
        let mut lifted = Vec::new();
        let mut keep = Keep {
            on: self.keeps,
            old: &mut self.nodes,
            before,
            now: HashMap::new(),
            tooltip_before: self.flat_tooltip.as_deref(),
            dragged_before: self.flat_dragged.as_deref(),
            blank: "".into(),
            moved: Vec::new(),
            kept: 0,
        };
        let root_id = flatten(
            root,
            Parent { index: None, path: "root".to_string(), dir: Dir::Column, scope: "".into(), pass_through: false, mirrored: self.store.device.preferences.right_to_left },
            &self.store,
            &mut tree,
            &mut flat,
            &mut problems,
            &mut lifted,
            &mut keep,
        );
        // Layers, in the order they were written (nested ones after the
        // layer they are in): each laid out on its own over the surface.
        let mut layers: Vec<NodeId> = Vec::new();
        while root_id.is_some() && !lifted.is_empty() {
            for item in std::mem::take(&mut lifted) {
                let start = flat.len();
                let parent = Parent { index: Some(0), path: item.path, dir: Dir::Column, scope: item.scope, pass_through: item.pass_through, mirrored: item.mirrored };
                let place = item.el.layer;
                let key = format!("{}\u{1}layer", parent.path);
                let Some(id) = flatten(item.el, parent, &self.store, &mut tree, &mut flat, &mut problems, &mut lifted, &mut keep) else {
                    flat.truncate(start);
                    continue;
                };
                let surface = Style {
                    size: Size { width: length(self.size.0 * unit), height: length(self.size.1 * unit) },
                    align_items: AlignItems::START,
                    justify_content: JustifyContent::START,
                    ..Style::default()
                };
                let Some(container) = tree.node(&key, surface, None, &[id]) else {
                    flat.truncate(start);
                    continue;
                };
                let place = place.unwrap_or(crate::layer::Place::Surface);
                flat[start].0.layer = Some(LayerNode { owner: item.owner, place, at: [0.0; 2] });
                layers.push(container);
            }
        }
        let count = flat.len();
        if let Some((root, _)) = flat.first_mut() {
            root.end = count;
        }
        self.store.diagnostics.extend(problems);
        let space = Size {
            width: AvailableSpace::Definite(self.size.0 * unit),
            height: AvailableSpace::Definite(self.size.1 * unit),
        };
        if let Some(root_id) = root_id {
            let text = &mut self.text;
            let measures = &mut tree.measures;
            let mut measure = |inputs: taffy::LayoutInput, context: Option<&mut Leaf>, style: &Style| {
                taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |known, available| {
                    let Some(leaf) = context else { return Size::ZERO };
                    leaf.size(known, available, |measure| {
                    *measures += 1;
                    let available_width = match available.width {
                        AvailableSpace::Definite(width) => Some(width / unit),
                        AvailableSpace::MinContent => Some(0.0),
                        AvailableSpace::MaxContent => None,
                    };
                    let max_size_width = taffy::MaybeResolve::maybe_resolve(
                        style.max_size.width,
                        available.width.into_option(),
                        |_, _| 0.0,
                    )
                    .map(|w| w / unit);
                    let available_width = match (available_width, max_size_width) {
                        (Some(a), Some(m)) => Some(a.min(m)),
                        (Some(a), None) => Some(a),
                        (None, Some(m)) => Some(m),
                        (None, None) => None,
                    };
                    match measure {
                        Measure::Text(content, text_style, spans) => {
                            let max_width =
                                if text_style.wrap { known.width.map(|w| w / unit).or(available_width) } else { None };
                            let shaped = text.shape_rich(content, *text_style, spans.as_ref(), max_width);
                            Size {
                                width: known.width.unwrap_or(grid.measured(shaped.width)),
                                height: known.height.unwrap_or(grid.measured(shaped.height)),
                            }
                        }
                        Measure::Field { content, style, multiline, lines } => {
                            let line = text.line_height(*style).ceil();
                            let width = known.width.map_or(FIELD_WIDTH, |w| w / unit);
                            let height = if *multiline {
                                let (min, max) = (lines.0.max(1) as f32 * line, lines.1 as f32 * line);
                                let height = text.shape(content, *style, Some(width)).height.ceil().max(min);
                                if lines.1 > 0 { height.min(max) } else { height }
                            } else {
                                line
                            };
                            Size {
                                width: known.width.unwrap_or(width * unit),
                                height: known.height.unwrap_or(grid.measured(height)),
                            }
                        }
                        Measure::Picture(width, height) => {
                            let (width, height) = match grid.0 {
                                Some(scale) => ((*width * scale).ceil(), (*height * scale).ceil()),
                                None => (*width, *height),
                            };
                            // Keep the aspect ratio when one side is set.
                            match (known.width, known.height) {
                                (Some(w), Some(h)) => Size { width: w, height: h },
                                (Some(w), None) => Size { width: w, height: w * height / width },
                                (None, Some(h)) => Size { width: h * width / height, height: h },
                                (None, None) => Size { width, height },
                            }
                        }
                    }
                    })
                })
            };
            let mut measured = tree.taffy.compute_layout_with_measure(root_id, space, |inputs, _, context, style| {
                measure(inputs, context, style)
            });
            for &layer in &layers {
                measured = measured.and(tree.taffy.compute_layout_with_measure(layer, space, |inputs, _, context, style| {
                    measure(inputs, context, style)
                }));
            }
            if measured.is_err() {
                self.store.diagnostics.push("layout failed; the last frame is kept.".to_string());
                // The last frame's nodes go back where they were.
                keep.undo(&mut flat);
                self.text.end_build();
                // Start over next build rather than trust a half-told tree.
                self.layout = LayoutTree::default();
                return;
            }
        }
        let Keep { now: memo_nodes, kept, .. } = keep;
        self.memo_nodes = memo_nodes;
        self.flat_tooltip = self.store.tooltip.clone();
        self.flat_dragged = self.store.dragged.clone();
        self.nodes_kept += kept;
        self.nodes_built += flat.len() as u64 - kept;
        let mut nodes: Vec<Node> = Vec::with_capacity(flat.len());
        // Each node's absolute origin in layout units, unrounded: children
        // place from it.
        let mut origins: Vec<[f32; 2]> = Vec::with_capacity(flat.len());
        for (node, id) in flat {
            let mut node = node;
            node.layout = id;
            let width_before = node.rect[2];
            let mut origin = match node.parent {
                // A layer's own layout is on the surface.
                Some(_) if node.layer.is_some() => [0.0, 0.0],
                Some(p) => origins[p],
                None => [0.0, 0.0],
            };
            if let Ok(layout) = tree.taffy.layout(id) {
                origin = [origin[0] + layout.location.x, origin[1] + layout.location.y];
                node.rect = grid.rect(origin, [layout.size.width, layout.size.height]);
            }
            if let Some(layer) = &mut node.layer {
                // Where the owner is on screen now (its scrolling taken out).
                let owner = &nodes[layer.owner];
                let [mut x, mut y] = [owner.rect[0], owner.rect[1]];
                let mut at = owner.parent;
                while let Some(p) = at {
                    if let Some(scroller) = nodes[p].scroll.and_then(|_| self.scrolls.get(&nodes[p].path)) {
                        match scroller.axis {
                            Axis::X => x -= scroller.offset.value,
                            Axis::Y => y -= scroller.offset.value,
                        }
                    }
                    at = nodes[p].parent;
                }
                layer.at = [x, y];
                if let crate::layer::Place::Anchored { side, along, gap } = layer.place {
                    let anchor = [x, y, owner.rect[2], owner.rect[3]];
                    let surface = [self.size.0, self.size.1];
                    let [px, py] = crate::layer::place(anchor, [node.rect[2], node.rect[3]], surface, side, along, gap);
                    node.rect[0] = px;
                    node.rect[1] = py;
                    origin = [px * unit, py * unit];
                }
            }
            // A kept text given the width it had is shaped already: its
            // cached shapes are held, as shaping it again would hold them.
            let shaped = node.kept && node.rect[2] == width_before;
            if let Some(text) = node.text.as_ref().filter(|_| shaped) {
                self.text.pin(&text.pins);
            }
            // Shape once more at the width layout actually gave the text.
            if let Some(text) = node.text.as_mut().filter(|_| !shaped) {
                let spans = text.rich.as_ref().map(|rich| &rich.shape);
                let width = node.rect[2];
                let (content, style) = (&text.content, text.style);
                text.shaped = self.text.traced(&mut text.pins, |system| {
                    if style.truncate && style.fade <= 0.0 {
                        system.shape_truncated(content, style, spans, width)
                    } else if style.wrap {
                        system.shape_rich(content, style, spans, Some(width))
                    } else {
                        system.shape_in(content, style, spans, None, Some(width))
                    }
                });
                if let Some(rich) = &text.rich {
                    text.backgrounds.clear();
                    text.decorations.clear();
                    for (i, span) in rich.spans.iter().enumerate() {
                        let range = &rich.shape[i];
                        if span.background.is_some() {
                            crate::text::range_rects(&text.shaped, range.start..range.end, |rect| {
                                text.backgrounds.push((i as u32, rect))
                            });
                        }
                        let bytes = range.start as usize..range.end as usize;
                        if span.underline.is_some() {
                            text.shaped.decoration_rects(bytes.clone(), false, |rect| text.decorations.push((i as u32, false, rect)));
                        }
                        if span.strikethrough {
                            text.shaped.decoration_rects(bytes, true, |rect| text.decorations.push((i as u32, true, rect)));
                        }
                    }
                }
            }
            if let Some(field) = &mut node.field
                && !field.placeholder.is_empty()
            {
                let width = field.multiline.then_some(node.rect[2] - node.padding[0] - node.padding[2]);
                field.placeholder_shaped = self.text.shape(&field.placeholder, field.style, width);
            }
            origins.push(origin);
            nodes.push(node);
        }
        tree.end();
        self.layout = tree;
        self.first_by_key.take();
        let old = std::mem::replace(&mut self.nodes, nodes);
        self.record_sizes();
        self.sync_fields();
        self.text.end_build();
        self.sync_scrollers();
        self.sync_text_scrollers();
        self.apply_scroll_fixes();
        self.sync_focus();
        self.sync_modals();
        self.transitions(old);
        self.retire_scrollers();
    }

    /// After a build: hand a shared element's motion to the one that took
    /// its place, and keep elements that left with an `.exit(..)` look on
    /// screen (at the end of `nodes`, never hit) until they get there.
    fn transitions(&mut self, old: Vec<Node>) {
        self.ghost_base = None;
        let done = std::mem::take(&mut self.ghost_done);
        if !old.iter().any(|n| n.exit.is_some() || n.shared.is_some()) {
            return;
        }
        let live: HashSet<&str> = self.nodes.iter().map(|n| n.path.as_str()).collect();
        let before: HashSet<&str> = old.iter().filter(|n| !n.ghost && !n.vacant).map(|n| n.path.as_str()).collect();
        let mut handed: HashSet<usize> = HashSet::new();
        let mut moves: Vec<(String, String)> = Vec::new();
        // (A kept node was in the last build, though it is no longer in `old`.)
        for node in self.nodes.iter().filter(|n| n.shared.is_some() && !n.kept && !before.contains(n.path.as_str())) {
            let found = old.iter().enumerate().find(|(i, o)| {
                o.shared == node.shared && !o.ghost && !live.contains(o.path.as_str()) && !handed.contains(i)
            });
            if let Some((i, o)) = found {
                handed.insert(i);
                moves.push((o.path.clone(), node.path.clone()));
            }
        }
        // What leaves (a leaving element's subtree goes with it, so one
        // inside another is already taken when its turn comes).
        let mut tops: Vec<usize> = Vec::new();
        for (i, node) in old.iter().enumerate() {
            let leaving = node.exit.is_some()
                && !live.contains(node.path.as_str())
                && !handed.contains(&i)
                && !done.contains(&node.path);
            if leaving {
                tops.push(i);
            }
        }
        drop(live);
        drop(before);
        for (from, to) in moves {
            if let Some(mut presented) = self.presented.remove(&from) {
                presented.handed_over = true;
                self.presented.insert(to, presented);
            }
        }
        if tops.is_empty() {
            return;
        }
        let paths: Vec<String> = old.iter().map(|n| n.path.clone()).collect();
        let parents: Vec<Option<usize>> = old.iter().map(|n| n.parent).collect();
        let mut old: Vec<Option<Node>> = old.into_iter().map(Some).collect();
        // The nearest ancestor that is still there.
        let anchor = |ui: &Ui, mut at: Option<usize>| loop {
            match at {
                Some(p) => match ui.index_of(&paths[p]) {
                    Some(index) => break index,
                    None => at = parents[p],
                },
                None => break 0,
            }
        };
        if self.nodes.is_empty() {
            return;
        }
        self.ghost_base = Some(self.nodes.len());
        for top in tops {
            let base = self.nodes.len();
            let Some(end) = old[top].as_ref().map(|n| n.end.max(top + 1)) else { continue };
            let parent = anchor(self, parents[top]);
            // An exiting scroll container keeps its clip but loses its
            // scroller. Bake its last content offset into the frozen
            // descendants exactly once, before retiring the scroll state.
            let scroll = old[top].as_mut().and_then(|node| {
                let axis = node.scroll.take()?;
                let offset = self.scrolls.get(&node.path)?.offset.value;
                Some((match axis { Axis::X => 0, Axis::Y => 1 }, offset))
            });
            for k in top..end.min(old.len()) {
                let Some(mut node) = old[k].take() else { continue };
                if k != top && let Some((axis, offset)) = scroll {
                    node.rect[axis] -= offset;
                }
                node.parent = if k == top { Some(parent) } else { node.parent.map(|p| p - top + base) };
                node.end = node.end.max(k + 1).min(end) - top + base;
                if let Some(layer) = &mut node.layer {
                    layer.owner = anchor(self, Some(layer.owner));
                }
                if k == top {
                    if let Some(exit) = node.exit.take() {
                        node.look = *exit;
                    }
                    // Keep it a ghost on later builds until it has gone.
                    node.exit = Some(Box::new(node.look.clone()));
                    node.looks = None;
                    node.ghost = true;
                }
                // Nothing reaches what is leaving.
                node.on_press = None;
                node.window_drag = false;
                node.lane = None;
                node.lands = false;
                node.on_hover = None;
                node.on_key = None;
                node.on_key_up = None;
                node.shortcuts.clear();
                node.focusable = false;
                node.focus_scope = false;
                node.modal = false;
                node.tooltip = false;
                node.field = None;
                node.cursor = None;
                node.shared = None;
                node.pointer = PointerSpec { pass_through: true, ..PointerSpec::default() };
                self.nodes.push(node);
            }
        }
    }

    /// A modal that appeared takes focus (its first focusable element,
    /// unless focus is already inside); one that went gives it back to what
    /// had it before, if that is still there.
    fn sync_modals(&mut self) {
        let inside = |focused: &Option<String>, path: &str| {
            focused.as_deref().is_some_and(|f| f == path || f.strip_prefix(path).is_some_and(|rest| rest.starts_with('/')))
        };
        while let Some(at) = self.modals.iter().rposition(|(path, ..)| !self.nodes.iter().any(|n| n.modal && n.path == *path)) {
            let (path, restore, visible) = self.modals.remove(at);
            if self.focused.is_none() || inside(&self.focused, &path) {
                let index = restore.and_then(|restore| self.index_of(&restore));
                self.set_focus(index, visible, false);
            }
        }
        for index in 0..self.nodes.len() {
            if !self.nodes[index].modal || self.modals.iter().any(|(path, ..)| *path == self.nodes[index].path) {
                continue;
            }
            let path = self.nodes[index].path.clone();
            self.modals.push((path.clone(), self.focused.clone(), self.focus_visible));
            if !inside(&self.focused, &path) {
                let first = (index..self.nodes[index].end).find(|&i| self.nodes[i].focusable);
                let visible = self.focus_visible;
                self.set_focus(first, visible, true);
            }
        }
    }

    /// After layout: each scope's size, for `cx.size()`. If one a view read
    /// changed, build again.
    fn record_sizes(&mut self) {
        let mut sizes = HashMap::with_capacity(self.store.sizes.len());
        sizes.insert(String::new(), self.size);
        let build = self.store.build;
        self.store.lists.retain(|_, list| list.seen == build);
        for node in &self.nodes {
            let root = match node.parent {
                Some(p) => self.nodes[p].scope != node.scope,
                None => !node.scope.is_empty(),
            };
            if root {
                sizes.entry(node.scope.to_string()).or_insert((node.rect[2], node.rect[3]));
                if node.scroll.is_some()
                    && let Some(list) = self.store.lists.get_mut(&*node.scope)
                {
                    list.path = Some(node.path.clone());
                }
            }
        }
        if !self.store.sizes_read.borrow().is_empty() && sizes != self.store.sizes {
            // Only views that read a size that moved build again, and only
            // if one did: a scope resizing that no view asked the size of
            // (a sidebar being dragged wider) is layout's business alone.
            let old = &self.store.sizes;
            let moved = sizes.iter().filter(|(scope, size)| old.get(*scope) != Some(size)).map(|(scope, _)| scope);
            let gone = old.keys().filter(|scope| !sizes.contains_key(*scope));
            let read = self.store.sizes_read.borrow();
            let slots: Vec<u64> = moved.chain(gone).map(|scope| crate::store::slot_id(scope)).filter(|slot| read.contains(slot)).collect();
            drop(read);
            if !slots.is_empty() {
                self.store.dirty = true;
            }
            for slot in slots {
                self.store.changed.insert(crate::store::Dep::Size(slot));
            }
        }
        self.store.sizes = sizes;
    }

    /// After a build: move focus from an element that is gone to a
    /// neighbour where its place asks for that (`keeps_focus_inside`), or to
    /// its nearest focusable ancestor still here (else nothing), and keep the
    /// focused view's scope current.
    fn sync_focus(&mut self) {
        let Some(path) = self.focused.clone() else { return };
        match self.nodes.iter().position(|node| node.path == path) {
            Some(index) => {
                let scope = self.nodes[index].scope.to_string();
                if self.store.focus_scope.as_deref() != Some(scope.as_str()) {
                    self.set_focus_scope(Some(scope));
                }
            }
            None => {
                let mut at = path.as_str();
                let mut heir = None;
                while let Some((parent, _)) = at.rsplit_once('/') {
                    at = parent;
                    if let Some(index) = self.nodes.iter().position(|node| node.path == at) {
                        let node = &self.nodes[index];
                        if node.keeps_focus_inside
                            && let Some(next) = self.stop_beside(&path, index)
                        {
                            heir = Some(next);
                            // A pointer's press must not move the page under it.
                            if self.focus_visible {
                                self.scroll_into_view(next);
                            }
                            break;
                        }
                        let node = &self.nodes[index];
                        if node.focusable && !node.disabled {
                            heir = Some(index);
                            break;
                        }
                    }
                }
                let visible = self.focus_visible;
                self.set_focus(heir, visible, false);
            }
        }
    }

    /// Paint the scene. Returns true while a spring is still moving.
    fn paint(&mut self, dt: f32, rebuilt: bool) -> bool {
        let frame = self.frame;
        let mut scene = std::mem::take(&mut self.previous);
        scene.clear();
        let mut scratch = std::mem::take(&mut self.scratch);
        let (mut moving, mut unseen) = (false, false);
        let mut ring: Option<Quad> = None;
        // A handler asked for this frame's moves to land at once.
        let instant = std::mem::take(&mut self.store.instant);
        let at_once = std::mem::take(&mut self.store.at_once);

        // Interaction states: use last frame's painted boxes when the tree did
        // not change, and fall back to laid-out boxes on rebuild frames so
        // hover and press never drop for one frame when nodes mount or unmount.
        let count = self.nodes.len();
        let laid_out = (rebuilt || self.painted.len() != count).then(|| self.laid_out_boxes(self.store.reduced_motion || instant));
        scratch.hovered.clear();
        scratch.hovered.resize(count, false);
        let under = match self.captured_index() {
            Some(index) => Some(index),
            None => self.pointer.and_then(|(x, y)| match &laid_out {
                Some(boxes) => self.hit_laid_out(boxes, x, y),
                None => self.hit(x, y, |_, _| true),
            }),
        };
        // While a drag is on, nothing under its ghost lights up: the
        // pointer is carrying something, not pointing at controls.
        let carrying = self.dnd.as_ref().is_some_and(|d| d.active);
        if let Some(mut at) = under.filter(|_| !carrying) {
            loop {
                scratch.hovered[at] = true;
                match self.nodes[at].parent {
                    Some(parent) => at = parent,
                    None => break,
                }
            }
        }
        let pressed = self.pressed.as_deref().and_then(|path| self.index_of(path)).filter(|&index| {
            self.pointer.is_some_and(|(x, y)| match &laid_out {
                Some(boxes) => boxes.get(index).is_some_and(|b| b.contains(x, y)),
                None => self.painted.get(index).is_some_and(|p| p.contains(x, y)),
            })
        });
        let pressed = pressed.or_else(|| self.finger_pressed());
        let heroes = self.hero_places();
        moving |= self.step_press_scales(pressed, carrying, dt);
        let focused_index = self.focused.as_deref().and_then(|path| self.index_of(path));
        moving |= self.step_landing(dt);
        let follow = self.drag_follower();
        let within = self.ghost_within.filter(|_| self.dnd.as_ref().is_some_and(|d| d.active));
        // Hover and press are read from last frame's boxes above; this
        // frame's are written fresh.
        let mut painted = std::mem::take(&mut self.painted);
        painted.clear();
        scratch.near.clear();
        scratch.themes.clear();
        scratch.layers.clear();
        scratch.pressure.clear();
        let host = self.host_under();
        let root_under = host.unwrap_or(Under::solid(self.theme.surface));
        let mut skip_until = 0;
        let mut held_until = 0;
        let held_before = std::mem::take(&mut self.held_back);

        scratch.bars.clear();
        let mut instant_hover_until = 0;
        for (index, node) in self.nodes.iter().enumerate() {
            if node.pointer.instant_hover_exit {
                instant_hover_until = instant_hover_until.max(node.end);
            }
            while scratch.bars.last().is_some_and(|&(end, _)| end <= index) {
                let (_, bar) = scratch.bars.pop().expect("checked");
                scene.prims.push(Prim::Quad(bar));
            }
            while let Some(&(start, end)) = scratch.layers.last() {
                if end > index {
                    break;
                }
                scratch.layers.pop();
                close_layer(&mut scene, start);
            }
            let (under, parent_opacity, parent_delta, shift, clip, parent_xf, parent_near) = match node.parent {
                // A layer is above everything: no clip, scroll or transform
                // of the tree reaches it, but it moves with its owner.
                Some(_) if let Some(layer) = node.layer => {
                    let owner = &painted[layer.owner];
                    // A move on the owner (or around it) carries the layer;
                    // a press's scale or a turn does not shake it.
                    let carried = if owner.xf.is_translation() { [owner.xf.0[4], owner.xf.0[5]] } else { [0.0, 0.0] };
                    let delta = (owner.rect[0] + carried[0] - layer.at[0], owner.rect[1] + carried[1] - layer.at[1]);
                    (root_under, 1.0, delta, (0.0, 0.0), None, Affine::IDENTITY, None)
                }
                Some(p) => {
                    let parent = &painted[p];
                    (parent.under, parent.opacity, parent.delta, parent.shift, parent.inner_clip, parent.xf, scratch.near[p])
                }
                None => (root_under, 1.0, (0.0, 0.0), (0.0, 0.0), None, Affine::IDENTITY, None),
            };
            let scoped = node.theme.clone().or_else(|| node.parent.and_then(|p| scratch.themes[p].clone()));
            scratch.themes.push(scoped.clone());
            let theme: &Theme = scoped.as_deref().unwrap_or(&self.theme);
            let interactive = node.on_press.is_some() || node.on_press_down.is_some() || node.focusable;
            let near = if interactive || node.disabled || node.pointer.local_states { Some(index) } else { parent_near };
            scratch.near.push(near);
            let root = near.unwrap_or(index);
            let focused_within = focused_index.is_some_and(|f| f >= root && f < self.nodes[root].end);
            let hovered = match &node.pointer.group_hover {
                // A group member hovers with its group.
                Some(group) => {
                    let mut at = node.parent;
                    loop {
                        match at {
                            Some(p) if self.nodes[p].pointer.group.as_deref() == Some(&**group) => break scratch.hovered[p],
                            Some(p) => at = self.nodes[p].parent,
                            None => break false,
                        }
                    }
                }
                None => scratch.hovered[root],
            };
            let look = node.look_for(hovered, focused_within, pressed == Some(root));
            // Resolve against the same scroller as hit testing. Keep the
            // normal look spring and avoid a view dependency on the offset.
            let mut hidden;
            let look = if let Some((target, edge)) = node.scroll_indicator.as_deref() {
                let edges = self.scroll_state(target).map(|state| state.edges()).unwrap_or_default();
                let visible = match edge {
                    crate::ScrollEdge::Before => edges.before,
                    crate::ScrollEdge::After => edges.after,
                };
                if visible {
                    look
                } else {
                    hidden = look.clone();
                    hidden.opacity = 0.0;
                    &hidden
                }
            } else {
                look
            };
            let base = if let Some((lo, hi)) = node.ink_band {
                Under { lo, hi, color: crate::color::Oklch { l: (lo + hi) * 0.5, ..theme.surface } }
            } else if node.cut {
                host.unwrap_or(under)
            } else {
                under
            };

            let mut rect = [node.rect[0] + parent_delta.0, node.rect[1] + parent_delta.1, node.rect[2], node.rect[3]];
            look::encode(look, theme, base, &mut scratch.values, &mut scratch.colors);
            let mut own_delta = parent_delta;
            let mut spring_moving = false;
            if node.held {
                held_until = held_until.max(node.end);
            }
            let held = index < held_until;
            if held && node.spring.is_some() {
                self.held_back.insert(node.path.clone());
            }
            let values: &[f32] = if let Some(spring) = node.spring.filter(|_| !held) {
                let signature = look::signature(look);
                let target = &scratch.values;
                if !self.presented.contains_key(&node.path) {
                    // Appearing: from its enter look, if it has one that
                    // has the same parts. What was held has waited already.
                    let mut start: &[f32] = target;
                    if let Some(enter) = node.enter.as_deref().filter(|enter| look::signature(enter) == signature && !held_before.contains(&node.path)) {
                        look::encode(enter, theme, base, &mut scratch.entering, &mut scratch.entering_colors);
                        if scratch.entering.len() == target.len() {
                            start = &scratch.entering;
                        }
                    }
                    let presented = Presented {
                        handed_over: false,
                        targets: node.rect.iter().chain(target.iter()).copied().collect(),
                        wait: 0.0,
                        rect: node.rect.map(Sprung::at),
                        params: start.iter().copied().map(Sprung::at).collect(),
                        signature,
                        seen: frame,
                        state: 0,
                        leaving: false,
                    };
                    self.presented.insert(node.path.clone(), presented);
                }
                let Some(entry) = self.presented.get_mut(&node.path) else { unreachable!() };
                entry.seen = frame;
                // The handoff starts on this frame. Time the host spent idle
                // before rebuilding belongs to the previous element.
                let dt = if std::mem::take(&mut entry.handed_over) { dt.min(1.0 / 60.0) } else { dt };
                // The targets are tracked whatever the spring, so a delayed
                // spring that follows an undelayed one (a fade out after a
                // prompt fade in) sees the change it should wait on.
                let now = node.rect.iter().chain(target.iter());
                if entry.targets.len() != 4 + target.len() || !entry.targets.iter().eq(now.clone()) {
                    entry.targets.clear();
                    entry.targets.extend(now);
                    entry.wait = spring.delay;
                }
                let waiting = entry.wait > 1e-4;
                if waiting {
                    entry.wait -= dt;
                    spring_moving = true;
                }
                let still = self.store.reduced_motion || instant;
                // Waiting, the spring holds where it is.
                for i in 0..4 {
                    let goal = if waiting && !node.look_only { entry.rect[i].value } else { node.rect[i] };
                    if (still && !waiting) || node.look_only {
                        entry.rect[i] = Sprung::at(goal);
                    }
                    spring_moving |= entry.rect[i].step(goal, spring, dt, 0.05);
                }
                if entry.signature != signature || entry.params.len() != target.len() {
                    // A part appeared or went: jump, there is nothing to travel from.
                    entry.params.clear();
                    entry.params.extend(target.iter().copied().map(Sprung::at));
                    entry.signature = signature;
                }
                // A color coming from clear has no color of its own to travel
                // from: it fades in at its target color.
                for at in look::color_indices(&scratch.colors) {
                    if entry.params[at + 3].value <= 0.001 {
                        for (sprung, &goal) in entry.params[at..at + 3].iter_mut().zip(&target[at..at + 3]) {
                            *sprung = Sprung::at(goal);
                        }
                    }
                }
                // Hover, focus and press show at once and fade only when
                // they end: a highlight that eases in reads as lag.
                let state = if node.looks.is_some() {
                    hovered as u8 | (focused_within as u8) << 1 | ((pressed == Some(root)) as u8) << 2
                } else {
                    0
                };
                let snap_look = state & !entry.state != 0
                    || (index < instant_hover_until && entry.state & 1 != 0 && !hovered);
                if snap_look {
                    entry.leaving = false;
                } else if entry.state & !state != 0 {
                    entry.leaving = true;
                }
                entry.state = state;
                if !waiting {
                    // With less motion, the transform's move, scale, turn
                    // and origin (the last seven numbers) land at once;
                    // opacity and colors still travel.
                    let moves = target.len().saturating_sub(7);
                    let paint_spring = node.paint_spring.unwrap_or(spring);
                    let mut params_moving = false;
                    // A color fading to clear keeps its own hue/lightness
                    // while its alpha drops to zero (otherwise a light wash
                    // darkens toward black mid-fade and disappears early).
                    for i in 0..entry.params.len() {
                        let hold_rgb = !snap_look
                            && !at_once
                            && look::color_indices(&scratch.colors).any(|at| {
                                i >= at && i < at + 3 && target[at + 3] <= 0.001 && entry.params[at + 3].value > 0.001
                            });
                        let goal = if hold_rgb { entry.params[i].value } else { target[i] };
                        let sprung = &mut entry.params[i];
                        if snap_look || at_once || (still && i >= moves) {
                            *sprung = Sprung::at(goal);
                        }
                        let by = if entry.leaving {
                            crate::motion::STATE_OUT
                        } else if i < moves {
                            paint_spring
                        } else {
                            spring
                        };
                        params_moving |= sprung.step(goal, by, dt, 0.001);
                    }
                    if !params_moving {
                        entry.leaving = false;
                    }
                    spring_moving |= params_moving;
                }
                rect = entry.rect.map(|s| s.value);
                own_delta = (rect[0] - node.rect[0], rect[1] - node.rect[1]);
                scratch.shown.clear();
                scratch.shown.extend(entry.params.iter().map(|s| s.value));
                look::keep_exact_at_rest(&mut scratch.colors, &scratch.shown, &scratch.values);
                std::mem::swap(&mut scratch.values, &mut scratch.shown);
                &scratch.values
            } else {
                &scratch.values
            };
            if node.ghost && !spring_moving {
                // There: gone from the next frame.
                scratch.gone.push(node.path.clone());
            }
            if node.ghost && self.ghost_done.contains(&node.path) {
                skip_until = skip_until.max(node.end);
            }
            // Scrolling moves everything inside a scroll container, springs
            // and all, without touching their layout targets.
            rect[0] += shift.0;
            rect[1] += shift.1;
            let mut unreachable = match node.parent {
                Some(_) if let Some(layer) = node.layer => painted[layer.owner].unreachable,
                Some(p) => painted[p].unreachable,
                None => false,
            };
            let mut parent_xf = parent_xf;
            let values: &[f32] = if let Some(bound) = &node.bound {
                let live = crate::live::Values { store: &self.store, scrolls: &self.scrolls };
                let mut moved = bound.moved(&live);
                for i in 0..2 {
                    rect[2 + i] = moved.size[i].unwrap_or(rect[2 + i]);
                }
                let solid = |paint: Paint| theme.paint_over(paint, base);
                let mut fill = bound.fill(&live).map(|(t, [from, to])| look::mix(solid(from), solid(to), t));
                if let Some(hero) = heroes.iter().find(|hero| hero.to == index || hero.from == Some(index)) {
                    let away = hero.along <= HERO_AT;
                    if hero.to != index {
                        moved.opacity *= if away { 1.0 } else { 0.0 };
                    } else if let Some(from) = hero.from {
                        if away {
                            moved.opacity = 0.0;
                        }
                        let source = &self.nodes[from].look;
                        let (outer, own, radius) = hero.place(parent_xf, rect, source.radii[0], look.radii[0]);
                        (parent_xf, rect) = (outer, own);
                        moved.radius = Some(radius);
                        if let (crate::paint::Fill::Paint(a), crate::paint::Fill::Paint(b)) = (&source.fill, &look.fill) {
                            fill = fill.or(Some(look::mix(solid(*a), solid(*b), hero.along.clamp(0.0, 1.0))));
                        }
                    } else {
                        moved.opacity *= hero.along.clamp(0.0, 1.0);
                    }
                }
                unreachable |= moved.opacity <= 0.001;
                look::drive(look, &moved, fill, &mut scratch.values, &mut scratch.colors);
                &scratch.values
            } else {
                values
            };
            if let Some((follower, at, axes)) = follow
                && follower == index
            {
                // The dragged item (or preview) is where the pointer holds
                // it; its spring is kept there so a release springs home
                // from where it was seen.
                // Kept inside its bounds (`Ghost::within`): its own box is
                // its rect moved by its own translate.
                let offset = node.look.transform.translate;
                for i in 0..2 {
                    let mut d = if axes[i] > 0.0 { (at[i] - rect[i]) * axes[i] } else { 0.0 };
                    if let Some(w) = within {
                        let lo = w[i] - offset[i];
                        let hi = w[i] + w[i + 2] - rect[i + 2] - offset[i];
                        let now = rect[i] + d;
                        let held = match (lo.is_finite(), hi.is_finite()) {
                            (true, true) => {
                                if hi >= lo {
                                    now.clamp(lo, hi)
                                } else {
                                    0.5 * (lo + hi)
                                }
                            }
                            (true, false) => now.max(lo),
                            (false, true) => now.min(hi),
                            (false, false) => now,
                        };
                        if held.is_finite() {
                            d = held - rect[i];
                        }
                    }
                    if d != 0.0 {
                        rect[i] += d;
                        if i == 0 { own_delta.0 += d } else { own_delta.1 += d }
                        if let Some(entry) = self.presented.get_mut(&node.path) {
                            entry.rect[i] = Sprung::at(entry.rect[i].value + d);
                        }
                    }
                }
            }

            let mut spin = 0.0;
            let mut fade = 1.0;
            if let Some((cycle, origin)) = node.cycle {
                let (radians, opacity, dx) = cycle.sample(self.time - origin, rect[2]);
                rect[0] += dx;
                own_delta.0 += dx;
                (spin, fade) = (radians, opacity);
            }
            let opacity = values.get(values.len().wrapping_sub(8)).copied().unwrap_or(1.0).clamp(0.0, 1.0) * fade;
            let opacity = if held { 0.0 } else { opacity };
            let parts = look::parts(look, node.text.is_some(), node.picture.is_some() || node.vector.is_some(), node.field.is_some());
            let masked = look.mask.is_some_and(|mask| mask.strength > 0.0 || spring_moving);
            let group = masked || (opacity < 0.999 && (node.end > index + 1 || parts > 1));
            let direct = if group { 1.0 } else { opacity };
            let (stops_before, shadows_before) = (scene.stops.len(), scene.shadows.len());
            let mut quad = Quad::new(rect, [0.0; 4]);
            let decoded = look::emit(look, values, &scratch.colors, rect, direct, &mut scene, &mut quad);
            if self.backdrop_opaque_fallback && !node.cut {
                if let Some(fx) = &mut quad.backdrop {
                    let a = fx.tint[3];
                    let (r, g, b) = if a > 1e-4 {
                        (fx.tint[0] / a, fx.tint[1] / a, fx.tint[2] / a)
                    } else {
                        self.theme.surface.to_srgb()
                    };
                    fx.sigma = 0.0;
                    fx.saturation = 1.0;
                    fx.brightness = 1.0;
                    fx.lightness = [0.0, 1.0];
                    fx.refraction = 0.0;
                    fx.tint = [r * direct, g * direct, b * direct, direct];
                    fx.under = [0.0; 4];
                }
            } else if let (Some([r, g, b]), Some(fx)) = (self.backdrop_under, &mut quad.backdrop)
                && !node.cut
            {
                fx.under = [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), direct];
            }
            let mut xf = match look::transform(&decoded, rect) {
                Some(own) => parent_xf.then(&own),
                None => parent_xf,
            };
            if spin != 0.0 {
                let center = [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
                xf = xf.then(&Affine::about(center, [0.0, 0.0], [1.0, 1.0], spin));
            }
            // Pressure lives only in the scene. Hit testing, accessibility,
            // drag anchors and geometry reported to the host stay at rest.
            let (hit_xf, hit_clip) = (xf, clip);
            while scratch.pressure.last().is_some_and(|(end, _, _)| *end <= index) {
                scratch.pressure.pop();
            }
            let clip = if let Some((_, parent, inherited)) = scratch.pressure.last() {
                xf = parent.then(&xf);
                *inherited
            } else {
                clip
            };
            if let Some(scale) = node.pointer.press_scale
                && let Some(depth) = self.press_scales.get(&node.path)
            {
                let center = xf.apply([rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5]);
                let factor = 1.0 - (1.0 - scale) * depth.value;
                let shrink = Affine::about(center, [0.0; 2], [factor; 2], 0.0);
                xf = shrink.then(&xf);
                let combined = scratch.pressure.last().map_or(shrink, |(_, parent, _)| shrink.then(parent));
                scratch.pressure.push((node.end, combined, clip));
            }
            if node.cycle.is_some() && visible_hint(clip, xf, rect) {
                moving = true;
            }
            quad.xf = xf;
            quad.clip = clip;

            let reach = quad.outset(&scene);
            if spring_moving
                && clip.is_some()
                && let Some(room) = self.presented.get(&node.path).and_then(|entry| travel(entry, &scratch.shown))
            {
                // Out of sight all the way, with everything in it: a row
                // scrolled out of a list moves on with the frames that come,
                // but asks for none of its own.
                let goal = [node.rect[0] + shift.0, node.rect[1] + shift.1, node.rect[2], node.rect[3]];
                let mut swept = hull(rect, goal);
                for child in &self.nodes[index + 1..node.end] {
                    let at = [child.rect[0] + shift.0, child.rect[1] + shift.1, child.rect[2], child.rect[3]];
                    swept = hull(swept, hull(at, [at[0] + own_delta.0, at[1] + own_delta.1, at[2], at[3]]));
                }
                let room = room + reach;
                if !visible_hint(clip, xf, [swept[0] - room, swept[1] - room, swept[2] + 2.0 * room, swept[3] + 2.0 * room]) {
                    spring_moving = false;
                    unseen = true;
                }
            }
            moving |= spring_moving;
            let painted_rect = [rect[0] - reach, rect[1] - reach, rect[2] + 2.0 * reach, rect[3] + 2.0 * reach];
            let on_screen = clip.is_none_or(|c| c.rect[2] > 0.0 && c.rect[3] > 0.0 && c.overlaps(xf.bounds(painted_rect)));
            let visible = clip.is_none_or(|c| c.rect[2] > 0.0 && c.rect[3] > 0.0 && c.overlaps(xf.bounds(rect)));
            if index >= skip_until && (group && opacity <= 0.002 || held) {
                skip_until = node.end;
            }
            let drawing = index >= skip_until && on_screen;
            if drawing && group {
                let mask = decoded.mask.map(|mask| crate::scene::LayerMask::resolve(mask, rect, xf));
                scene.prims.push(Prim::Layer(Layer { opacity, mask, bounds: [0.0; 4] }));
                scratch.layers.push((scene.prims.len() - 1, node.end));
            }
            if drawing && node.cut {
                scene.prims.push(Prim::Quad(Quad {
                    color: [0.0, 0.0, 0.0, direct],
                    gradient: None,
                    border_widths: [0.0; 4],
                    border_color: [0.0; 4],
                    border_gradient: None,
                    shadows: crate::scene::Span::default(),
                    backdrop: None,
                    grain: 0.0,
                    cut: true,
                    ..quad
                }));
                quad.backdrop = None;
            }
            let boxed = quad.color[3] > 0.0
                || quad.gradient.is_some()
                || quad.has_border()
                || quad.shadows.len > 0
                || quad.backdrop.is_some()
                || (quad.grain > 0.0 && !look.fill.is_clear());
            if drawing && boxed && node.line != crate::text::LineStyle::Single {
                crate::scene::push_line(&mut scene, quad.rect, node.line, quad.color, quad.clip, quad.xf);
            } else if drawing && boxed {
                scene.prims.push(Prim::Quad(quad));
            } else {
                scene.stops.truncate(stops_before);
                scene.shadows.truncate(shadows_before);
            }

            // Inks are solved against what the element shows. At rest that is
            // its look; while its spring moves a plain fill, it is the fill
            // as presented this frame (a panel that stays dark while it
            // closes keeps light text until it lightens).
            let own_under = match &look.fill {
                // (A clear fill staying clear shows nothing to solve against.)
                crate::paint::Fill::Paint(_) if (spring_moving || node.bound.is_some()) && look.backdrop.is_none() && !(look.fill.is_clear() && decoded.fill.alpha <= 0.0) => {
                    base.under(decoded.fill.color, decoded.fill.alpha * opacity)
                }
                _ => look::lit(look, theme, base),
            };
            if let (true, Some(picture)) = (drawing, &node.picture) {
                let (w, h) = picture.source.size();
                let dest = fit(picture.fit, rect, w, h);
                let squircle = look.corner == CornerShape::Squircle;
                scene.prims.push(match &picture.source {
                    Source::Bitmap(bitmap) => Prim::Picture(Picture {
                        rect,
                        radii: decoded.radii,
                        squircle,
                        dest,
                        bitmap: bitmap.clone(),
                        opacity: direct,
                        clip,
                        xf,
                    }),
                    Source::Texture(texture) => Prim::Texture(TextureDraw {
                        rect,
                        radii: decoded.radii,
                        squircle,
                        dest,
                        texture: *texture,
                        opacity: direct,
                        clip,
                        xf,
                    }),
                });
            }
            let mut ink = None;
            let plain_ink = || {
                let live = crate::live::Values { store: &self.store, scrolls: &self.scrolls };
                match node.bound.as_ref().and_then(|bound| bound.ink(&live)) {
                    Some((t, ends)) => {
                        let [from, to] = ends.map(|paint| theme.paint_over(paint, own_under));
                        look::mix(from, to, t)
                    }
                    None => theme.paint_over(look.ink, own_under),
                }
            };
            if let Some(icon) = &node.vector {
                let mut color = plain_ink();
                color.alpha *= direct;
                if drawing && visible {
                    scene.prims.push(Prim::Vector(crate::scene::VectorDraw {
                        rect,
                        icon: icon.clone(),
                        color: color.premultiplied(),
                        clip,
                        xf,
                    }));
                }
                ink = Some(color);
            }
            if let Some(text) = &node.text {
                // A faded line past its room fades over the room's last
                // points; the rest of it is drawn at no alpha. One that reads
                // from right to left begins at the right, and ends at the left.
                let mut fade = decoded.fade.and_then(|fade| look::fade_span(rect[0], rect[2], text.shaped.width, fade));
                let mut left = rect[0];
                if text.shaped.rtl && let Some(span) = &mut fade {
                    *span = span.map(|x| 2.0 * rect[0] + rect[2] - x);
                    left += rect[2] - text.shaped.width;
                }
                let mut resolved = plain_ink();
                resolved.alpha *= direct;
                if drawing && visible {
                    let mut inks = crate::scene::Span { start: scene.inks.len() as u32, len: 0 };
                    if let Some(rich) = &text.rich {
                        for &(i, r) in &text.backgrounds {
                            let Some(paint) = rich.spans.get(i as usize).and_then(|s| s.background) else { continue };
                            let mut fill = theme.paint_over(paint, own_under);
                            fill.alpha *= direct;
                            let mut q = crate::scene::Quad::new(
                                [left + r[0], rect[1] + r[1], r[2], r[3]],
                                fill.premultiplied(),
                            );
                            q.clip = clip;
                            q.xf = xf;
                            scene.prims.push(Prim::Quad(q));
                        }
                        for span in rich.spans.iter() {
                            let mut ink = match span.ink {
                                Some(paint) => theme.paint_over(paint, own_under),
                                None => theme.paint_over(look.ink, own_under),
                            };
                            ink.alpha *= direct;
                            scene.inks.push(ink.premultiplied());
                        }
                        inks.len = rich.spans.len() as u32;
                    }
                    // Wrapped or truncated text whose glyphs still exceed its
                    // box (e.g. an unbreakable long token) clips cleanly to it.
                    let text_clip = if (text.style.wrap || (text.style.truncate && text.style.fade <= 0.0))
                        && text.shaped.width > rect[2] + 0.5
                    {
                        let box_rect = [rect[0], rect[1] - 4.0, rect[2], rect[3] + 8.0];
                        Some(Clip::new(box_rect, [0.0; 4], false, xf).within(clip, &mut scene.clips))
                    } else {
                        clip
                    };
                    scene.prims.push(Prim::Text(Text {
                        origin: [left, rect[1]],
                        shaped: text.shaped.clone(),
                        color: resolved.premultiplied(),
                        clip: text_clip,
                        xf,
                        inks,
                        fade,
                    }));
                    // Lines go over the glyphs (a strikethrough crosses them).
                    if let Some(rich) = &text.rich {
                        for &(i, strike, r) in &text.decorations {
                            let Some(span) = rich.spans.get(i as usize) else { continue };
                            let paint = if strike { span.ink.unwrap_or(look.ink) } else { span.underline.unwrap_or(look.ink) };
                            let mut color = theme.paint_over(paint, own_under);
                            color.alpha *= direct;
                            let style = if strike { crate::text::LineStyle::Single } else { span.underline_style };
                            let r = [left + r[0], rect[1] + r[1], r[2], r[3]];
                            crate::scene::push_line(&mut scene, r, style, color.premultiplied(), clip, xf);
                        }
                    }
                }
                ink = Some(resolved);
            }
            let focused = focused_index == Some(index);
            if let Some(field) = &node.field {
                let editor = self.editors.get(&node.path);
                if let (true, Some(editor)) = (drawing && visible, editor) {
                    let field_ink = crate::field::paint(
                        &mut scene,
                        theme,
                        editor,
                        field,
                        look.ink,
                        rect,
                        node.padding,
                        clip,
                        xf,
                        own_under,
                        direct,
                        focused && !self.store.device.native_caret && !self.store.window_inactive,
                        // Whoever types has the caret at the end that would fade.
                        look.fade.filter(|_| !focused),
                    );
                    ink = Some(field_ink);
                }
            }
            if focused && visible && !held && node.focus_ring && (self.focus_visible || node.field.is_some()) {
                let mut color = theme.paint_over(Paint::Ink(Ink::Focus), under);
                color.alpha *= opacity * parent_opacity;
                let mut focus = Quad::new(
                    [rect[0] - RING_GAP, rect[1] - RING_GAP, rect[2] + 2.0 * RING_GAP, rect[3] + 2.0 * RING_GAP],
                    [0.0; 4],
                );
                focus.radii = decoded.radii.map(|r| r + RING_GAP);
                focus.squircle = look.corner == CornerShape::Squircle;
                focus.border_color = color.premultiplied();
                focus.border_widths = [RING_WIDTH; 4];
                focus.clip = clip;
                focus.xf = xf;
                ring = Some(focus);
            }
            let inner_clip = if node.clip {
                let bounds = Clip::new(rect, decoded.radii, look.corner == CornerShape::Squircle, hit_xf);
                if let Some(&(_, transform, _)) = scratch.pressure.last() {
                    scratch.pressure.push((node.end, transform, Some(Clip { xf, ..bounds }.within(clip, &mut scene.clips))));
                }
                Some(bounds.within(hit_clip, &mut scene.clips))
            } else {
                hit_clip
            };
            let mut child_shift = shift;
            if let Some(scroller) = node.scroll.and_then(|_| self.scrolls.get(&node.path)) {
                match scroller.axis {
                    Axis::X => child_shift.0 -= scroller.offset.value,
                    Axis::Y => child_shift.1 -= scroller.offset.value,
                }
                // Its scrollbar, over its content once that is drawn.
                let alpha = scroller.bar_alpha() * direct;
                if drawing && visible && alpha > 0.0 {
                    use crate::scroll::{BAR_INSET, BAR_WIDTH};
                    let (at, length) = scroller.thumb();
                    let bar = match scroller.axis {
                        Axis::Y => [rect[0] + rect[2] - BAR_INSET - BAR_WIDTH, rect[1] + BAR_INSET + at, BAR_WIDTH, length],
                        Axis::X => [rect[0] + BAR_INSET + at, rect[1] + rect[3] - BAR_INSET - BAR_WIDTH, length, BAR_WIDTH],
                    };
                    let mut color = theme.paint_over(Paint::Ink(Ink::Quiet), own_under);
                    let strength = if scroller.pinned { 0.58 } else { 0.42 };
                    color.alpha *= strength * alpha;
                    let mut thumb = Quad::new(bar, color.premultiplied());
                    thumb.radii = [BAR_WIDTH / 2.0; 4];
                    thumb.clip = inner_clip;
                    thumb.xf = xf;
                    scratch.bars.push((node.end, thumb));
                }
            }
            painted.push(Painted {
                rect,
                radii: decoded.radii,
                fill: decoded.fill,
                opacity: opacity * parent_opacity,
                ink,
                clip: hit_clip,
                inner_clip,
                under: own_under,
                delta: own_delta,
                shift: child_shift,
                xf: hit_xf,
                inverse: hit_xf.inverse(),
                unreachable,
            });
        }
        while let Some((_, bar)) = scratch.bars.pop() {
            scene.prims.push(Prim::Quad(bar));
        }
        while let Some((start, _)) = scratch.layers.pop() {
            close_layer(&mut scene, start);
        }
        // The focus ring goes over everything, so nothing hides it.
        if let Some(ring) = ring {
            scene.prims.push(Prim::Quad(ring));
        }

        self.presented.retain(|_, presented| presented.seen == frame);
        self.painted = painted;
        self.unseen = unseen;
        self.ghost_done.extend(scratch.gone.drain(..));
        if let Some(base) = self.ghost_base
            && self.nodes[base..].iter().all(|node| !node.ghost || self.ghost_done.contains(&node.path))
        {
            // Every exit has finished: drop what was kept for them.
            self.first_by_key.take();
            self.nodes.truncate(base);
            self.painted.truncate(base);
            self.ghost_base = None;
            self.ghost_done.clear();
            // One more frame, to draw the scene without them.
            moving = true;
        }
        self.changed = scene != self.scene;
        self.previous = std::mem::replace(&mut self.scene, scene);
        self.scratch = scratch;
        moving
    }

    pub(crate) fn node(&self, path: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.path == path)
    }

    pub(crate) fn index_of(&self, path: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.path == path)
    }

    /// Approximate on-screen hit boxes for the freshly built `self.nodes`
    /// before `paint` writes `self.painted`.
    fn laid_out_boxes(&self, still: bool) -> Vec<LaidOut> {
        let mut boxes: Vec<LaidOut> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let around = match node.layer {
                Some(layer) if node.parent.is_some() => Some(layer.owner),
                _ => node.parent,
            };
            boxes.push(self.laid_out_box(node, around.map(|i| &boxes[i]), still));
        }
        boxes
    }

    /// One node's box, in what is around it: its parent, or for a layer
    /// the element it was written in.
    fn laid_out_box(&self, node: &Node, around: Option<&LaidOut>, still: bool) -> LaidOut {
        {
            let (parent_delta, shift, clip, parent_xf) = match around {
                Some(owner) if let Some(layer) = node.layer => {
                    let carried = if owner.xf.is_translation() { [owner.xf.0[4], owner.xf.0[5]] } else { [0.0, 0.0] };
                    let delta = (owner.rect[0] + carried[0] - layer.at[0], owner.rect[1] + carried[1] - layer.at[1]);
                    (delta, (0.0, 0.0), None, Affine::IDENTITY)
                }
                Some(parent) => (parent.delta, parent.shift, parent.inner_clip, parent.xf),
                None => ((0.0, 0.0), (0.0, 0.0), None, Affine::IDENTITY),
            };
            let (mut rect, own_delta) = if !still
                && node.spring.is_some()
                && !node.look_only
                && let Some(entry) = self.presented.get(&node.path)
            {
                let r = entry.rect.map(|s| s.value);
                (r, (r[0] - node.rect[0], r[1] - node.rect[1]))
            } else {
                ([node.rect[0] + parent_delta.0, node.rect[1] + parent_delta.1, node.rect[2], node.rect[3]], parent_delta)
            };
            rect[0] += shift.0;
            rect[1] += shift.1;
            let mut tf = node.look.transform;
            let mut unreachable = around.is_some_and(|a| a.unreachable);
            if let Some(bound) = &node.bound {
                let moved = bound.moved(&crate::live::Values { store: &self.store, scrolls: &self.scrolls });
                for i in 0..2 {
                    rect[2 + i] = moved.size[i].unwrap_or(rect[2 + i]);
                    tf.translate[i] += moved.translate[i];
                    tf.scale[i] *= moved.scale[i];
                }
                tf.rotate_deg += moved.rotate;
                unreachable |= moved.opacity <= 0.001;
            }
            let xf = if tf.translate == [0.0, 0.0] && tf.scale == [1.0, 1.0] && tf.rotate_deg == 0.0 {
                parent_xf
            } else {
                let origin = [rect[0] + tf.origin[0] * rect[2], rect[1] + tf.origin[1] * rect[3]];
                parent_xf.then(&Affine::about(origin, tf.translate, tf.scale, tf.rotate_deg.to_radians()))
            };
            let inner_clip = if node.clip {
                let own = Clip::new(rect, node.look.radii, node.look.corner == CornerShape::Squircle, xf);
                Some(Clip { rect: own.seen_in(clip), ..own })
            } else {
                clip
            };
            let mut child_shift = shift;
            if let Some(scroller) = node.scroll.and_then(|_| self.scrolls.get(&node.path)) {
                match scroller.axis {
                    Axis::X => child_shift.0 -= scroller.offset.value,
                    Axis::Y => child_shift.1 -= scroller.offset.value,
                }
            }
            LaidOut { rect, clip, inner_clip, delta: own_delta, shift: child_shift, xf, inverse: xf.inverse(), unreachable, outer: parent_xf }
        }
    }

    /// Whether live values have a node out of sight as of the last frame: no
    /// finger, key or screen reader gets to it.
    pub(crate) fn out_of_reach(&self, index: usize) -> bool {
        self.painted.len() == self.nodes.len() && self.painted[index].unreachable
    }

    /// Where a node is on the target with nothing under way between shared
    /// elements, and without its own transform.
    fn resting_box(&self, index: usize) -> [f32; 4] {
        let mut chain = vec![index];
        while let Some(&i) = chain.last()
            && let Some(around) = self.nodes[i].layer.map(|layer| layer.owner).or(self.nodes[i].parent)
        {
            chain.push(around);
        }
        let mut at: Option<LaidOut> = None;
        for &i in chain.iter().rev() {
            at = Some(self.laid_out_box(&self.nodes[i], at.as_ref(), self.store.reduced_motion));
        }
        at.map_or([0.0; 4], |laid| laid.outer.bounds(laid.rect))
    }

    /// Every shared element on its way ([`El::hero_to`](crate::El::hero_to)),
    /// with the box it comes from and the one it goes to.
    fn hero_places(&self) -> Vec<HeroPlace> {
        let hero = |node: &Node| node.bound.as_ref().and_then(|bound| bound.hero.clone());
        let live = crate::live::Values { store: &self.store, scrolls: &self.scrolls };
        let mut out = Vec::new();
        for (to, node) in self.nodes.iter().enumerate().filter(|(_, node)| node.bound.is_some()) {
            let Some(crate::live::Hero { id, along: Some(along) }) = hero(node) else { continue };
            let from = self.nodes.iter().position(|other| !other.ghost && hero(other).is_some_and(|h| h.along.is_none() && h.id == id));
            let along = along.read(&live);
            let start = from.map_or([0.0; 4], |from| self.resting_box(from));
            out.push(HeroPlace { to, from, along, start, end: self.resting_box(to) });
        }
        out
    }

    fn hit_laid_out(&self, boxes: &[LaidOut], x: f32, y: f32) -> Option<usize> {
        let floor = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        let clips = |at: usize| boxes[at].inner_clip;
        (floor..self.nodes.len()).rev().find(|&index| !boxes[index].unreachable && self.occludes_laid_out(index) && boxes[index].contains(x, y) && self.inside_clips(index, clips, x, y))
    }

    /// Whether the point is inside the shape of every clip around a node:
    /// its corners, which the node's own clip leaves to them.
    fn inside_clips(&self, index: usize, clips: impl Fn(usize) -> Option<Clip>, x: f32, y: f32) -> bool {
        let mut at = index;
        // Nothing around a layer clips it.
        while self.nodes[at].layer.is_none()
            && let Some(parent) = self.nodes[at].parent
        {
            if self.nodes[parent].clip && !clips(parent).is_none_or(|clip| clip.contains(x, y)) {
                return false;
            }
            at = parent;
        }
        true
    }

    fn occludes_laid_out(&self, index: usize) -> bool {
        let node = &self.nodes[index];
        !node.pointer.pass_through
            && (node.cut
                || look::paints_box(&node.look)
                || node.picture.is_some()
                || node.vector.is_some()
                || node.text.is_some()
                || node.field.is_some()
                || node.on_press.is_some()
                || node.on_press_down.is_some()
                || node.window_drag
                || node.on_hover.is_some()
                || node.focusable
                || node.scroll.is_some()
                || node.cursor.is_some()
                || node.pointer.local_states
                || node.pointer.group.is_some()
                || node.pointer.handles()
                || node.pointer.outside.is_some())
    }

    /// The topmost node under the point that satisfies `wants`, among nodes
    /// the pointer can reach (inside every clip around them).
    pub(crate) fn hit(&self, x: f32, y: f32, wants: impl Fn(&Node, &Painted) -> bool) -> Option<usize> {
        if self.painted.len() != self.nodes.len() {
            return None;
        }
        // The topmost element at the point that shows or handles anything
        // hides what is below; the answer is it or its nearest ancestor
        // that `wants` says.
        // Nothing under the topmost modal layer can be reached.
        let floor = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        let top = (floor..self.nodes.len()).rev().find(|&index| {
            !self.painted[index].unreachable && self.occludes(index) && self.painted[index].contains(x, y) && self.inside_clips(index, |at| self.painted[at].inner_clip, x, y)
        })?;
        let mut at = Some(top);
        while let Some(index) = at {
            if wants(&self.nodes[index], &self.painted[index]) {
                return Some(index);
            }
            at = self.nodes[index].parent;
        }
        None
    }

    /// Whether a node is something the pointer stops at.
    fn occludes(&self, index: usize) -> bool {
        let node = &self.nodes[index];
        let painted = &self.painted[index];
        !node.pointer.pass_through
            && (node.cut
                || painted.fill.alpha > 0.0
                || node.picture.is_some()
                || node.vector.is_some()
                || look::paints_box(&node.look)
                || node.text.is_some()
                || node.field.is_some()
                || node.on_press.is_some()
                || node.on_press_down.is_some()
                || node.window_drag
                || node.on_hover.is_some()
                || node.focusable
                || node.scroll.is_some()
                || node.cursor.is_some()
                || node.pointer.local_states
                || node.pointer.group.is_some()
                || node.pointer.handles()
                || node.pointer.outside.is_some())
    }

    /// Whether the point is over something Secant draws or handles, rather
    /// than over a cut or bare surface showing the host's content.
    fn over_ui(&self, x: f32, y: f32) -> Handled {
        // A window drag zone is the host's: it moves the window.
        if self.window_drag_at(x, y) {
            return Handled::No;
        }
        let top =self.hit(x, y, |node, painted| {
            node.cut
                || painted.fill.alpha > 0.0
                || node.picture.is_some()
                || node.vector.is_some()
                || look::paints_box(&node.look)
                || node.text.is_some()
                || node.field.is_some()
                || node.on_press.is_some()
                || node.on_press_down.is_some()
                || node.window_drag
                || node.on_hover.is_some()
                || node.takes_focus()
                || node.scroll.is_some()
        });
        let Some(index) = top.filter(|&index| !self.nodes[index].cut) else { return Handled::No };
        // The nearest pressable element decides: a press-through one leaves
        // the input to the host.
        let mut at = Some(index);
        while let Some(i) = at {
            if self.nodes[i].on_press.is_some() {
                return if self.nodes[i].press_through { Handled::No } else { Handled::Yes };
            }
            at = self.nodes[i].parent;
        }
        Handled::Yes
    }

    /// Whether a touch at this point lands on something Secant shows or
    /// handles, rather than on a cut or bare surface. Unlike [`over_ui`]
    /// (the mouse's answer), an element that draws nothing and only listens
    /// counts, and so does one that lets presses through.
    ///
    /// [`over_ui`]: Ui::over_ui
    pub(crate) fn takes_at(&self, x: f32, y: f32) -> bool {
        let handles = |node: &Node| {
            node.pointer.handles() || node.on_press.is_some() || node.on_press_down.is_some() || node.field.is_some() || node.scroll.is_some()
        };
        if self.edge_gesture_at(x, y) {
            return true;
        }
        let Some(top) = self.hit(x, y, |_, _| true) else { return false };
        // A cut shows the host's content: only what listens on it, or
        // around it up to the surface, takes the touch from the host.
        let shows = |index: usize| {
            let (node, painted) = (&self.nodes[index], &self.painted[index]);
            painted.fill.alpha > 0.0
                || node.picture.is_some()
                || node.vector.is_some()
                || node.text.is_some()
                || look::paints_box(&node.look)
                || node.takes_focus()
        };
        handles(&self.nodes[top]) || (!self.nodes[top].cut && shows(top)) || {
            let mut at = self.nodes[top].parent;
            std::iter::from_fn(|| {
                let index = at?;
                at = self.nodes[index].parent;
                Some(index)
            })
            .any(|index| handles(&self.nodes[index]))
        }
    }

    /// Something open waits to hear about a press anywhere outside it: a
    /// modal layer, or an element with `on_press_outside` or `on_dismiss`.
    pub(crate) fn listens_everywhere(&self) -> bool {
        self.nodes.iter().any(|node| node.modal || node.pointer.outside.is_some() || node.pointer.dismiss.is_some())
    }

    /// Enter and leave are for subtrees: an element is hovered while the
    /// pointer is over it or anything inside it, so a hover-tracking
    /// control inside a hover-held panel does not take the hover away.
    fn update_hover(&mut self) {
        if self.touches.by_finger && self.captured.is_none() {
            // A finger presses; it does not hover.
            return;
        }
        let mut at = match self.captured_index() {
            Some(index) => Some(index),
            None => self.pointer.and_then(|(x, y)| self.hit(x, y, |_, _| true)),
        };
        let mut now = Vec::new();
        while let Some(i) = at {
            if let Some(handler) = &self.nodes[i].on_hover {
                now.push((self.nodes[i].path.clone(), handler.clone()));
            }
            at = self.nodes[i].parent;
        }
        let before = std::mem::replace(&mut self.hovered, now);
        let within = |set: &[(String, HoverHandler)], path: &str| set.iter().any(|(p, _)| p == path);
        // Leaves innermost first, then enters outermost first.
        for (path, last) in before.iter().filter(|(path, _)| !within(&self.hovered, path)) {
            let left = self.node(path).and_then(|node| node.on_hover.clone()).unwrap_or_else(|| last.clone());
            self.queue.push(Queued::Hover(left, false));
        }
        for (_, entered) in self.hovered.iter().rev().filter(|(path, _)| !within(&before, path)) {
            self.queue.push(Queued::Hover(entered.clone(), true));
        }
    }

    /// Whether a press at this point would land on something that takes
    /// presses. Hosts ask this to decide whether a drag on bare chrome
    /// should move the window instead.
    pub fn pressable_at(&self, x: f32, y: f32) -> bool {
        self.hit(x, y, |node, _| node.on_press.is_some() || node.on_press_down.is_some()).is_some()
    }

    /// Whether a press at this point should move the window: it lands on an
    /// element declared [`El::window_drag`](crate::El::window_drag) before
    /// reaching anything that takes the pointer (a press, a pointer
    /// handler, a drag or drop, a field, text, a sortable list's item, a
    /// focusable control). A focused field that is itself declared takes
    /// only the presses on its text.
    pub fn window_drag_at(&self, x: f32, y: f32) -> bool {
        let takes = |node: &Node| {
            node.on_press.is_some()
                || node.on_press_down.is_some()
                || node.field.is_some()
                || node.takes_focus()
                || node.pointer.handles()
                || node.cursor == Some(Cursor::Text)
                || node.parent.is_some_and(|p| self.nodes[p].pointer.sort.is_some())
        };
        let found = self.hit(x, y, |node, _| node.window_drag || takes(node));
        found.is_some_and(|index| self.nodes[index].window_drag && (self.past_text(index, x, y) || !takes(&self.nodes[index])))
    }

    /// Last pointer location in UI points, or None after a pointer leave.
    /// A rebuild can change the hovered subtree without moving this point.
    pub fn pointer_position(&self) -> Option<(f32, f32)> {
        self.pointer
    }

    /// The pointer shape the host should show: what the element under the
    /// pointer (or the nearest ancestor that says) asks for.
    pub fn cursor(&self) -> Cursor {
        self.resolve_cursor(self.pointer, false)
    }

    /// The cursor for a native hit test. Hosts may ask before delivering
    /// the corresponding move. This never moves the pointer or fires hover.
    pub fn cursor_at(&self, x: f32, y: f32) -> Cursor {
        self.resolve_cursor(Some((x, y)), false)
    }

    /// Like `cursor_at`, restricted to explicit `El::native_cursor` requests.
    /// A child with its own cursor still overrides its parent.
    pub fn native_cursor_at(&self, x: f32, y: f32) -> Cursor {
        self.resolve_cursor(Some((x, y)), true)
    }

    fn resolve_cursor(&self, point: Option<(f32, f32)>, native_only: bool) -> Cursor {
        if self.dnd.as_ref().is_some_and(|d| d.active) {
            return Cursor::Grabbing;
        }
        if self.drag.is_some() {
            return Cursor::Text;
        }
        let Some((x, y)) = point else { return Cursor::Default };
        let mut at = self.hit(x, y, |_, _| true);
        while let Some(index) = at {
            if self.nodes[index].window_drag && self.past_text(index, x, y) {
                return Cursor::Default;
            }
            if let Some(cursor) = self.nodes[index].cursor {
                return if native_only && !self.nodes[index].native_cursor { Cursor::Default } else { cursor };
            }
            at = self.nodes[index].parent;
        }
        Cursor::Default
    }

    /// The tree as JSON: every node's path, role, label, on-screen rect and
    /// resolved color, plus the theme and every live state. This is what an
    /// agent reads to check its work without looking at pixels.
    pub fn tree_json(&self) -> serde_json::Value {
        use serde_json::json;
        let round = |v: f32| (v as f64 * 100.0).round() / 100.0;
        let nodes: Vec<_> = self
            .nodes
            .iter()
            .zip(&self.painted)
            .map(|(node, painted)| {
                let mut entry = json!({
                    "path": node.path,
                    "rect": painted.rect.map(round),
                });
                if let Some(role) = node.role {
                    entry["role"] = json!(role.name());
                }
                if let Some(label) = &node.label {
                    entry["label"] = json!(label);
                }
                if let Some(text) = &node.text {
                    entry["text"] = json!(text.shaped.shown);
                    if text.shaped.shown != text.content {
                        entry["full_text"] = json!(text.content);
                    }
                    // Wider than its room, with nothing to wrap, cut or fade
                    // it there: it is drawn over what is beside it.
                    if !(text.style.wrap || text.style.truncate || text.style.fade > 0.0)
                        && text.shaped.width > node.rect[2] + 0.5
                    {
                        entry["spills"] = json!(true);
                    }
                    if let Some(ink) = painted.ink {
                        entry["ink"] = json!(ink.hex());
                    }
                }
                if node.cut {
                    entry["cut"] = json!(true);
                } else if painted.fill.alpha > 0.0 {
                    entry["fill"] = json!(painted.fill.hex());
                    if painted.fill.alpha < 1.0 {
                        entry["alpha"] = json!(round(painted.fill.alpha));
                    }
                }
                if painted.opacity < 1.0 {
                    entry["opacity"] = json!(round(painted.opacity));
                }
                if node.disabled {
                    entry["disabled"] = json!(true);
                }
                if let Some(selected) = node.selected {
                    entry["selected"] = json!(selected);
                }
                if let Some(expanded) = node.expanded {
                    entry["expanded"] = json!(expanded);
                }
                if let crate::paint::Fill::Gradient(gradient) = &node.look.fill {
                    entry["gradient"] = json!(gradient.stops.len());
                }
                if !node.look.shadows.is_empty() {
                    entry["shadows"] = json!(node.look.shadows.len());
                }
                if let Some(backdrop) = &node.look.backdrop {
                    entry["backdrop_blur"] = json!(round(backdrop.blur));
                }
                // A text's band is what its ink was solved against: always
                // given, so its legibility can be checked from the tree.
                if painted.under.hi - painted.under.lo > 0.001 || node.text.is_some() {
                    entry["under"] = json!([round(painted.under.lo), round(painted.under.hi)]);
                }
                if !painted.xf.is_identity() {
                    entry["transform"] = json!(painted.xf.0.map(round));
                }
                if node.on_press.is_some() || node.on_press_down.is_some() {
                    entry["pressable"] = json!(true);
                }
                if self.hovered.iter().any(|(path, _)| *path == node.path) {
                    entry["hovered"] = json!(true);
                }
                if let Some(extra) = node.a11y.as_deref() {
                    if let Some(level) = extra.level {
                        entry["heading"] = json!(level);
                    }
                    if !extra.actions.is_empty() && !node.disabled {
                        entry["actions"] = json!(extra.actions.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>());
                    }
                }
                if node.a11y_has_menu() {
                    entry["menu"] = json!(true);
                }
                if node.focusable {
                    entry["focusable"] = json!(true);
                }
                if node.focus_scope {
                    entry["focus_scope"] = json!(true);
                }
                if self.focused.as_deref() == Some(node.path.as_str()) {
                    entry["focused"] = json!(true);
                }
                if !painted.visible() {
                    entry["clipped"] = json!(true);
                }
                if let Some(cursor) = node.cursor {
                    entry["cursor"] = json!(cursor.name());
                }
                if !node.shortcut_specs.is_empty() {
                    entry["shortcuts"] = json!(node.shortcut_specs);
                }
                if let Some(scroller) = self.scrolls.get(&node.path) {
                    entry["scroll"] = scroller.json();
                }
                if let (Some(field), Some(editor)) = (&node.field, self.editors.get(&node.path)) {
                    editor.json(field, &mut entry, painted.ink);
                }
                entry
            })
            .collect();
        let states: Vec<_> = self
            .store
            .state_paths()
            .into_iter()
            .map(|(path, ty)| json!({ "path": path, "type": ty }))
            .collect();
        let seed = self.theme.seed();
        let stats = self.stats();
        json!({
            "size": [self.size.0, self.size.1],
            "animating": self.animating(),
            "focused": self.focused,
            "focus_visible": self.focus_visible,
            "cursor": self.cursor().name(),
            "text_input": self.text_input_rect().map(|r| r.map(round)),
            "stats": { "frames": stats.frames, "builds": stats.builds, "shapes": stats.shapes },
            "theme": {
                "appearance": format!("{:?}", self.theme.spec.appearance).to_lowercase(),
                "seed": { "l": round(seed.l), "s": round(seed.s), "h": round(seed.h_deg) },
                "surface": self.theme.surface.to_hex(),
                "raised": self.theme.raised.to_hex(),
                "sunken": self.theme.sunken.to_hex(),
                "accent": self.theme.accent.to_hex(),
            },
            "nodes": nodes,
            "states": states,
            "diagnostics": self.store.diagnostics,
        })
    }

    /// The center of the visible part of the first node with this label
    /// that can be seen, for scripted input. `None` when there is none, or
    /// when every such node is scrolled or clipped out of sight (the tree
    /// marks those `clipped`; scroll to them first).
    pub fn find_label(&self, label: &str) -> Option<(f32, f32)> {
        self.nodes.iter().zip(&self.painted).find_map(|(node, painted)| {
            if node.label.as_deref() != Some(label) || !painted.visible() {
                return None;
            }
            let rect = match painted.clip {
                Some(clip) => Clip::new(painted.rect, [0.0; 4], false, painted.xf).seen_in(Some(clip)),
                None => painted.rect,
            };
            let [x, y] = painted.xf.apply([rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5]);
            Some((x, y))
        })
    }

    /// The on-screen rect of the element carrying `target`, as of the last
    /// frame. `None` when no element carries it.
    pub fn rect_of_target(&self, target: crate::Target) -> Option<[f32; 4]> {
        let index = self.target_index(target.id)?;
        self.painted.get(index).map(Painted::on_screen)
    }

    /// The center of the element carrying `target`, for scripted input:
    /// [`find_label`](Ui::find_label) without the string.
    pub fn find(&self, target: crate::Target) -> Option<(f32, f32)> {
        let [x, y, width, height] = self.rect_of_target(target)?;
        Some((x + width * 0.5, y + height * 0.5))
    }

    /// The on-screen rect `[x, y, width, height]` of the node at `path`.
    pub fn rect_of(&self, path: &str) -> Option<[f32; 4]> {
        let index = self.index_of(path)?;
        self.painted.get(index).map(Painted::on_screen)
    }

    /// Do what a handler does, from outside any: a host with news (an answer
    /// from the network) that a view should follow with more than new state,
    /// such as a field to focus once it is built ([`Act::focus_key`]), a
    /// timer or words for a screen reader.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn root(cx: &mut Cx) -> El {
    ///     let code = cx.state("code", String::new);
    ///     column().child(field(code).key("code").label("Code"))
    /// }
    /// let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.5, 220.0), appearance: Appearance::Dark }, root);
    /// ui.act(|act| act.focus_key("code"));
    /// ui.frame(200.0, 100.0, 0.016);
    /// assert!(ui.focused_field_traits().is_some());
    /// ```
    pub fn act<R>(&mut self, does: impl FnOnce(&mut Act) -> R) -> R {
        does(&mut Act { store: &mut self.store })
    }

    /// Move keyboard focus to the first focusable element (in tree order)
    /// keyed exactly `key`, from outside any handler: a host opening a
    /// part by a menu command or a shortcut of its own. Focus shows (as
    /// from the keyboard) and a field's whole text is selected. False when
    /// no focusable element has that key.
    pub fn focus_key(&mut self, key: &str) -> bool {
        let Some(index) = self.nodes.iter().position(|node| node.focusable && node.path.rsplit('/').next() == Some(key)) else {
            return false;
        };
        self.set_focus(Some(index), true, true);
        self.scroll_into_view(index);
        true
    }

    /// [`focus_key`](Ui::focus_key) without showing it: no ring, and nothing
    /// scrolls. A host putting the keyboard at the start of a page it opened,
    /// from where Tab goes on. False when no focusable element has that key.
    pub fn focus_key_quietly(&mut self, key: &str) -> bool {
        let Some(index) = self.nodes.iter().position(|node| node.focusable && node.path.rsplit('/').next() == Some(key)) else {
            return false;
        };
        self.set_focus(Some(index), false, false);
        true
    }

    /// Whether keyboard focus shows: it came from a key or a program, not
    /// from a press.
    pub fn focus_visible(&self) -> bool {
        self.focus_visible
    }

    fn first_key_index(&self, key: &str) -> Option<usize> {
        let indices = self.first_by_key.get_or_init(|| {
            let mut first = HashMap::new();
            for (i, node) in self.nodes.iter().enumerate() {
                if let Some(name) = node.path.rsplit('/').next()
                    && !first.contains_key(name)
                {
                    first.insert(name.to_owned(), i);
                }
            }
            first
        });
        indices.get(key).copied()
    }

    /// The on-screen rects of the panes with a backdrop that are held
    /// ([`El::held`]), as of the last frame: where glass is going to be.
    pub fn held_panes(&self) -> Vec<[f32; 4]> {
        let mut panes = Vec::new();
        if self.painted.len() == self.nodes.len() {
            let mut held_until = 0;
            for (index, node) in self.nodes.iter().enumerate() {
                if node.held {
                    held_until = held_until.max(node.end);
                }
                if index < held_until && node.look.backdrop.is_some() {
                    panes.push(self.painted[index].on_screen());
                }
            }
        }
        panes
    }

    /// The on-screen rect of the first element (in tree order) keyed
    /// `key`, as of the last frame: what a host asks each frame for the
    /// few boxes it tracks, without serialising the tree.
    pub fn rect_of_key(&self, key: &str) -> Option<[f32; 4]> {
        if self.painted.len() != self.nodes.len() {
            return None;
        }
        let index = self.first_key_index(key)?;
        Some(self.painted[index].on_screen())
    }

    /// [`rect_of_key`](Ui::rect_of_key) inside a part: the first element
    /// keyed `key` (at any depth) under the first keyed `parent`, so two
    /// parts' own keys ("back", "copy") never answer for each other.
    pub fn rect_of_key_in(&self, parent: &str, key: &str) -> Option<[f32; 4]> {
        if self.painted.len() != self.nodes.len() {
            return None;
        }
        let keyed = |node: &Node, name: &str| node.path.rsplit('/').next() == Some(name);
        let outer = self.first_key_index(parent)?;
        let index = (outer + 1..self.nodes[outer].end).find(|&i| keyed(&self.nodes[i], key))?;
        Some(self.painted[index].on_screen())
    }

    /// Whether the primary press now held went down on a control: something
    /// pressed, typed into or dragged. Not what [`input`](Ui::input)
    /// answers, which says whether the host may use the event too: a
    /// press-through row answers no and is a control all the same. Ask this
    /// before treating a press as one on nothing. A pressable
    /// [`Role::Group`] is a region answering for its bare parts, not a
    /// control.
    pub fn press_on_control(&self) -> bool {
        self.held == Some(Button::Primary)
            && self.press_chain.iter().filter_map(|path| self.node(path)).any(|node| {
                node.on_press_down.is_some()
                    || node.field.is_some()
                    || node.pointer.drag.is_some()
                    || (node.on_press.is_some() && node.role != Some(Role::Group))
            })
    }

    /// Whether a point is on the element keyed `key`: inside its shape, with
    /// nothing drawn over it there that the pointer stops at. Its bare parts
    /// count, which nothing paints and a press falls through.
    pub fn key_is_at(&self, key: &str, x: f32, y: f32) -> bool {
        if self.painted.len() != self.nodes.len() {
            return false;
        }
        let Some(index) = self.first_key_index(key).filter(|&index| self.painted[index].contains(x, y)) else {
            return false;
        };
        let modal = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        modal < self.nodes[index].end
            && !(self.nodes[index].end..self.nodes.len()).any(|over| self.occludes(over) && self.painted[over].contains(x, y))
    }

    /// Whether a press is held on a drag source (from the button going
    /// down on it until it comes up, a drag or not): a host clears its
    /// window-drag zones meanwhile, so the press drags the item and not the
    /// window.
    pub fn press_on_drag_source(&self) -> bool {
        self.dnd.is_some()
    }
}

/// Space between an element and its focus ring, and the ring's width.
/// How often, in seconds, what moves only out of sight moves on when no
/// other frame comes: once or twice, and it is there.
const UNSEEN_STEP: f32 = 0.5;
const RING_GAP: f32 = 3.0;
const RING_WIDTH: f32 = 2.0;
/// A field's width when nothing else sizes it.
const FIELD_WIDTH: f32 = 160.0;

/// Where a `width x height` bitmap lands in `rect`.
fn fit(fit: Fit, rect: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let (w, h) = (width as f32, height as f32);
    let scale = match fit {
        Fit::Stretch => return rect,
        Fit::Cover => (rect[2] / w).max(rect[3] / h),
        Fit::Contain => (rect[2] / w).min(rect[3] / h),
    };
    let (dw, dh) = (w * scale, h * scale);
    [rect[0] + (rect[2] - dw) * 0.5, rect[1] + (rect[3] - dh) * 0.5, dw, dh]
}

/// The target-space box a primitive can touch.
pub(crate) fn prim_bounds(prim: &Prim, scene: &Scene) -> Option<[f32; 4]> {
    let (rect, xf, clip, reach) = match prim {
        Prim::Quad(quad) => (quad.rect, quad.xf, quad.clip, quad.outset(scene) + 1.0),
        Prim::Text(text) => {
            let [left, right] = text.shaped.across;
            let r = [text.origin[0] + left, text.origin[1], right - left, text.shaped.height];
            (r, text.xf, text.clip, 4.0)
        }
        Prim::Picture(picture) => (picture.rect, picture.xf, picture.clip, 1.0),
        Prim::Texture(texture) => (texture.rect, texture.xf, texture.clip, 1.0),
        Prim::Vector(vector) => (vector.rect, vector.xf, vector.clip, 1.0),
        Prim::Layer(layer) => return Some(layer.bounds),
        Prim::EndLayer => return None,
    };
    let grown = [rect[0] - reach, rect[1] - reach, rect[2] + 2.0 * reach, rect[3] + 2.0 * reach];
    let mut b = xf.bounds(grown);
    if let Some(clip) = clip {
        let c = clip.bounds();
        let x0 = b[0].max(c[0]);
        let y0 = b[1].max(c[1]);
        let x1 = (b[0] + b[2]).min(c[0] + c[2]);
        let y1 = (b[1] + b[3]).min(c[1] + c[3]);
        b = [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)];
    }
    Some(b)
}

/// The rect around both.
fn hull(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

/// How far a node's own transform can still carry it past the boxes it is
/// between, on its way to the look `target`. `None` while it turns.
fn travel(entry: &Presented, target: &[f32]) -> Option<f32> {
    let at = target.len().checked_sub(7).filter(|_| entry.params.len() == target.len())?;
    let off = |i: usize| (entry.params[at + i].value - target[at + i]).abs();
    if (4..7).any(|i| off(i) > 1e-3) {
        return None;
    }
    let size = entry.rect[2].value.max(entry.rect[3].value);
    Some(off(0).max(off(1)) + size * off(2).max(off(3)))
}

/// End the group that starts at `start`: its bounds are everything drawn in
/// it.
/// Whether a box is at least partly inside its clip.
fn visible_hint(clip: Option<crate::scene::Clip>, xf: Affine, rect: [f32; 4]) -> bool {
    clip.is_none_or(|c| c.rect[2] > 0.0 && c.rect[3] > 0.0 && c.overlaps(xf.bounds(rect)))
}

fn close_layer(scene: &mut Scene, start: usize) {
    let mut bounds: Option<[f32; 4]> = None;
    for prim in &scene.prims[start + 1..] {
        if let Some(b) = prim_bounds(prim, scene) {
            bounds = Some(match bounds {
                None => b,
                Some(u) => {
                    let x0 = u[0].min(b[0]);
                    let y0 = u[1].min(b[1]);
                    let x1 = (u[0] + u[2]).max(b[0] + b[2]);
                    let y1 = (u[1] + u[3]).max(b[1] + b[3]);
                    [x0, y0, x1 - x0, y1 - y0]
                }
            });
        }
    }
    if let Prim::Layer(layer) = &mut scene.prims[start] {
        layer.bounds = bounds.unwrap_or([0.0; 4]);
    }
    scene.prims.push(Prim::EndLayer);
}

fn len(value: Len, grid: Grid) -> Dimension {
    match value {
        Len::Auto => Dimension::auto(),
        Len::Px(px) => Dimension::length(grid.authored(px)),
        Len::Fill => Dimension::percent(1.0),
        Len::Frac(f) => Dimension::percent(f),
    }
}

fn limit(value: Len, grid: Grid) -> LengthPercentageAuto {
    match value {
        Len::Auto => LengthPercentageAuto::auto(),
        Len::Px(px) => LengthPercentageAuto::length(grid.authored(px)),
        Len::Fill => LengthPercentageAuto::percent(1.0),
        Len::Frac(f) => LengthPercentageAuto::percent(f),
    }
}

fn edge(value: Option<f32>, grid: Grid) -> LengthPercentageAuto {
    value.map_or(LengthPercentageAuto::auto(), |v| LengthPercentageAuto::length(grid.authored(v)))
}

struct Parent {
    index: Option<usize>,
    path: String,
    dir: Dir,
    scope: Rc<str>,
    pass_through: bool,
    /// Laid out from the right.
    mirrored: bool,
}

/// The key of the drag preview, a child of the root.
const PREVIEW_KEY: &str = "__drag";
const PREVIEW: &str = "root/__drag";

/// Every combination of an element's state restyles, applied in the order
/// focused, hover, pressed; `None` without any.
fn state_looks(base: &Look, states: &States) -> Option<Box<[Look; 8]>> {
    if states.hover.is_none() && states.focused.is_none() && states.pressed.is_none() {
        return None;
    }
    Some(Box::new(std::array::from_fn(|mask| {
        let mut look = base.clone();
        // Later restyles win: focus over hover (a focused field keeps its
        // focus edge under the pointer), press over both.
        let order = [(1, &states.hover), (2, &states.focused), (4, &states.pressed)];
        for (bit, restyle) in order {
            if let (true, Some(restyle)) = (mask & bit != 0, restyle) {
                look = restyle(El::with_look(look)).look;
            }
        }
        look
    })))
}

/// Turn the element tree into a flat, paint-ordered node list and a taffy
/// tree. Children are consumed; handlers move into the retained nodes.
fn flatten(
    mut el: El,
    parent: Parent,
    store: &Store,
    tree: &mut crate::layout_tree::LayoutTree,
    out: &mut Vec<(Node, NodeId)>,
    problems: &mut Vec<String>,
    lifted: &mut Vec<Lifted>,
    keep: &mut Keep,
) -> Option<NodeId> {
    let grid = Grid(tree.units);
    let in_stack = parent.dir == Dir::Stack;
    let path = parent.path;
    let scroll_axis = el.scroll.then_some(if el.dir == Dir::Row { Axis::X } else { Axis::Y });
    let mut style = Style {
        display: Display::Flex,
        // Every box is the containing block for its layered children.
        position: Position::Relative,
        flex_direction: match el.dir {
            Dir::Row => FlexDirection::Row,
            Dir::Column | Dir::Stack => FlexDirection::Column,
        },
        size: Size { width: len(el.width, grid), height: len(el.height, grid) },
        flex_grow: el.grow,
        flex_shrink: if el.grow > 0.0 { 1.0 } else { 0.0 },
        padding: Rect {
            left: LengthPercentage::length(grid.authored(el.padding[0])),
            top: LengthPercentage::length(grid.authored(el.padding[1])),
            right: LengthPercentage::length(grid.authored(el.padding[2])),
            bottom: LengthPercentage::length(grid.authored(el.padding[3])),
        },
        gap: Size {
            width: LengthPercentage::length(grid.authored(el.gap)),
            height: LengthPercentage::length(grid.authored(el.gap)),
        },
        align_items: match el.align {
            Align::Start => AlignItems::START,
            Align::Center => AlignItems::CENTER,
            Align::End => AlignItems::END,
            Align::Stretch => AlignItems::STRETCH,
        },
        justify_content: match el.justify {
            Justify::Start => JustifyContent::START,
            Justify::Center => JustifyContent::CENTER,
            Justify::End => JustifyContent::END,
            Justify::Between => JustifyContent::SPACE_BETWEEN,
        },
        ..Style::default()
    };
    let layout = el.layout;
    let mirrored = layout.mirrored.unwrap_or(parent.mirrored);
    // What scrolls or is sorted sideways counts from the left, and so does
    // everything that moves it: it starts there in every language.
    let sideways = scroll_axis == Some(Axis::X) || el.dir == Dir::Row && el.pointer.sort.is_some();
    let turned = mirrored && layout.turns;
    if mirrored && !sideways {
        style.direction = taffy::Direction::Rtl;
    }
    if let (true, Some(text)) = (mirrored, &mut el.text) {
        text.style.align = match text.style.align {
            crate::text::TextAlign::Start => crate::text::TextAlign::Right,
            crate::text::TextAlign::End => crate::text::TextAlign::Left,
            align => align,
        };
    }
    if el.grow > 0.0 {
        // Share leftover space evenly rather than by content size, and let a
        // growing box shrink below its content instead of overflowing its
        // parent (the CSS `min-width: auto` trap). Unless told not to
        // shrink: then its content is its least size (CSS `flex: 1 0 auto`),
        // so it fills what is left and, in a scroll area, scrolls when its
        // content is taller.
        style.flex_basis = Dimension::length(0.0);
        if layout.shrink != Some(0.0) {
            style.min_size = Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            };
        }
    }
    if let Some(shrink) = layout.shrink {
        style.flex_shrink = shrink;
    }
    if let Some(basis) = layout.basis {
        style.flex_basis = len(basis, grid);
    }
    if let Some(min) = layout.min[0] {
        style.min_size.width = limit(min, grid);
    }
    if let Some(min) = layout.min[1] {
        style.min_size.height = limit(min, grid);
    }
    if let Some(max) = layout.max[0] {
        style.max_size.width = limit(max, grid);
    }
    if let Some(max) = layout.max[1] {
        style.max_size.height = limit(max, grid);
    }
    style.margin = Rect {
        left: edge(layout.margin[0], grid),
        top: edge(layout.margin[1], grid),
        right: edge(layout.margin[2], grid),
        bottom: edge(layout.margin[3], grid),
    };
    style.aspect_ratio = layout.aspect;
    if layout.wrap {
        style.flex_wrap = FlexWrap::Wrap;
    }
    if el.clip && scroll_axis.is_none() {
        // Clipped content does not hold the box open.
        style.overflow = taffy::Point { x: taffy::Overflow::Hidden, y: taffy::Overflow::Hidden };
        style.scrollbar_width = 0.0;
    }
    if let Some(axis) = scroll_axis {
        // Content larger than the box scrolls instead of growing it.
        style.overflow = match axis {
            Axis::X => taffy::Point { x: taffy::Overflow::Scroll, y: taffy::Overflow::Visible },
            Axis::Y => taffy::Point { x: taffy::Overflow::Visible, y: taffy::Overflow::Scroll },
        };
        style.scrollbar_width = 0.0;
        let (own, capped, parent_main) = match axis {
            Axis::X => (el.width, layout.max[0].is_some(), parent.dir == Dir::Row),
            Axis::Y => (el.height, layout.max[1].is_some(), parent.dir == Dir::Column),
        };
        // A cap bounds it too: it grows with its content up to the cap,
        // then scrolls (a list of results under a field).
        if own == Len::Auto && !capped && el.grow == 0.0 && !in_stack && parent_main {
            let side = if axis == Axis::X { "width" } else { "height" };
            problems.push(format!(
                "`.scroll()` on `{path}` has no bounded {side}, so it grows with its content and \
                 never scrolls. Give it `.{side}(..)`, `.grow()` or `.fill_{side}()`."
            ));
        }
    }
    let pinned = layout.inset.iter().any(Option::is_some);
    if pinned {
        style.position = Position::Absolute;
        style.inset = Rect {
            left: edge(layout.inset[0], grid),
            top: edge(layout.inset[1], grid),
            right: edge(layout.inset[2], grid),
            bottom: edge(layout.inset[3], grid),
        };
    } else if in_stack {
        style.position = Position::Absolute;
        match el.offset {
            Some((x, y)) => {
                style.inset = Rect {
                    left: LengthPercentageAuto::length(grid.authored(x)),
                    top: LengthPercentageAuto::length(grid.authored(y)),
                    right: LengthPercentageAuto::auto(),
                    bottom: LengthPercentageAuto::auto(),
                };
            }
            None => {
                let zero = LengthPercentageAuto::length(0.0);
                let free = LengthPercentageAuto::auto();
                // Fill the stack on any axis that has no explicit size.
                let sized = el.width != Len::Auto;
                style.inset = Rect {
                    left: if sized && parent.mirrored { free } else { zero },
                    top: zero,
                    right: if sized && !parent.mirrored { free } else { zero },
                    bottom: if el.height == Len::Auto { zero } else { free },
                };
            }
        }
    }
    for problem in &el.misuse {
        problems.push(format!("`{path}`: {problem}"));
    }
    let mut shortcuts = Vec::new();
    let mut shortcut_specs = Vec::new();
    for shortcut in el.shortcuts {
        match shortcut.chord {
            Ok(chord) => {
                shortcuts.push((chord, shortcut.handler, shortcut.through));
                shortcut_specs.push(shortcut.spec);
            }
            Err(problem) => problems.push(format!("`{path}`: {problem}")),
        }
    }
    let scope = el.scope.unwrap_or(parent.scope);

    let index = out.len();
    let field = el.field.map(|spec| NodeField {
        value: spec.value,
        placeholder: spec.placeholder,
        placeholder_shaped: Rc::new(ShapedText::default()),
        placeholder_ink: spec.placeholder_ink,
        multiline: spec.multiline,
        style: if store.device.preferences.bold_text { TextStyle { weight: bolder(spec.style.weight), ..spec.style } } else { spec.style },
        on_submit: spec.on_submit,
        on_edit: spec.on_edit,
        spans: spec.spans,
        options: spec.options,
    });
    let mut looks = if el.disabled { None } else { state_looks(&el.look, &el.states) };
    for (name, restyle) in [("hover", &el.states.hover), ("focused", &el.states.focused), ("pressed", &el.states.pressed)] {
        if let Some(restyle) = restyle
            && let Some(what) = restyle(El::with_look(el.look.clone())).layout_changes(&El::with_look(el.look.clone()))
        {
            problems.push(format!(
                "the `.{name}(..)` restyle on `{path}` changes its {what}; restyles change how a box \
                 looks (fill, border, ink, shadow, opacity, transform), never its layout, so that part \
                 was ignored. Size the element for both states, use `.scale(..)` for a grow effect, or \
                 read the state in the view and build a different element.",
            ));
        }
    }
    let disabled = el.disabled;
    let mut pointer = el.pointer;
    pointer.pass_through |= parent.pass_through;
    let pass_through = pointer.pass_through;
    if disabled {
        let keep = PointerSpec {
            pass_through,
            group: pointer.group.take(),
            group_hover: pointer.group_hover.take(),
            report: pointer.report.take(),
            ..PointerSpec::default()
        };
        pointer = keep;
        // Nothing reaches a disabled element.
        el.on_press = None;
        el.on_press_down = None;
        el.on_key = None;
        el.on_key_up = None;
        el.focusable = false;
        shortcuts.clear();
        shortcut_specs.clear();
    }
    if let (Some(tip), true) = (&el.tooltip, store.tooltip.as_deref() == Some(path.as_str())) {
        // Never hit: `pass_through` below.
        let mut tip = tip();
        tip.layer.get_or_insert(crate::layer::Place::TOOLTIP);
        tip.role.get_or_insert(Role::Tooltip);
        lifted.push(Lifted { el: tip, path: format!("{path}/__tooltip"), scope: scope.clone(), owner: index, pass_through: true, mirrored });
    }
    if store.device.preferences.bold_text {
        let heavier = |spans: &mut Rc<[ShapeSpan]>| {
            if spans.iter().any(|span| span.weight != 0) {
                let bold = |span: &ShapeSpan| if span.weight == 0 { 0 } else { bolder(f32::from_bits(span.weight)).to_bits() };
                *spans = spans.iter().map(|span| ShapeSpan { weight: bold(span), ..*span }).collect();
            }
        };
        if let Some(text) = &mut el.text {
            text.style.weight = bolder(text.style.weight);
            if let Some(rich) = &mut text.rich {
                heavier(&mut rich.shape);
            }
        }
    }
    let picture_measure = el
        .picture
        .as_ref()
        .map(|p| {
            let (w, h) = p.source.size();
            Measure::Picture(w as f32, h as f32)
        })
        .or_else(|| el.vector.as_ref().map(|icon| Measure::Picture(icon.view()[2], icon.view()[3])));
    let restyled = |restyle: &Option<crate::el::Restyle>| restyle.as_ref().map(|r| Box::new(r(El::with_look(el.look.clone())).look));
    let (mut enter, mut exit) = (restyled(&el.enter), restyled(&el.exit));
    if turned {
        let states = looks.iter_mut().flat_map(|looks| looks.iter_mut());
        for look in states.chain(enter.as_deref_mut()).chain(exit.as_deref_mut()).chain([&mut el.look]) {
            look.transform.scale[0] = -look.transform.scale[0];
        }
    }
    // Text given an explicit max_width without truncate/fade wraps by default
    // instead of overflowing past its width cap.
    if let Some(text) = &mut el.text
        && el.layout.max[0].is_some()
        && !text.style.truncate
        && text.style.fade <= 0.0
    {
        text.style.wrap = true;
    }
    if let Some(text) = &mut el.text
        && text.style.truncate
    {
        one_line(&mut text.content);
    }
    let node = Node {
        path: path.clone(),
        parent: parent.index,
        end: index + 1,
        written: 0,
        rect: [0.0; 4],
        padding: el.padding.map(|p| grid.authored(p) / grid.per_point()),
        look: el.look,
        looks,
        cut: el.cut,
        ink_band: el.ink_band,
        held: el.held,
        line: el.line,
        disabled,
        selected: el.selected,
        expanded: el.expanded,
        focus_ring: el.focus_ring,
        theme: el.theme,
        picture: el.picture,
        vector: el.vector,
        role: el.role,
        label: el.label.or_else(|| el.text.as_ref().map(|text| text.content.clone())),
        a11y: el.a11y,
        on_press: el.on_press,
        press_through: el.press_through,
        menu_press: el.menu_press,
        on_press_down: el.on_press_down,
        off_walk: el.off_walk,
        press_keeps_focus: el.press_keeps_focus,
        keeps_focus_inside: el.keeps_focus_inside,
        page_keys: el.page_keys,
        window_drag: el.window_drag,
        lane: el.lane,
        lands: el.lands,
        on_hover: el.on_hover,
        spring: el.spring,
        paint_spring: el.paint_spring,
        bound: el.bound,
        look_only: el.look_only,
        cycle: el.cycle,
        text: el.text.as_ref().map(|text| NodeText {
            content: text.content.clone(),
            style: text.style,
            shaped: Rc::new(ShapedText::default()),
            rich: text.rich.clone(),
            backgrounds: Vec::new(),
            decorations: Vec::new(),
            pins: Vec::new(),
        }),
        clip: el.clip,
        scroll: scroll_axis,
        scroll_indicator: el.scroll_indicator,
        focusable: el.focusable,
        focus_scope: el.focus_scope,
        on_key: el.on_key,
        on_key_up: el.on_key_up,
        shortcuts,
        shortcut_specs,
        cursor: el.cursor,
        native_cursor: el.native_cursor && !el.disabled,
        field,
        pointer,
        horizontal: el.dir == Dir::Row,
        wraps: el.layout.wrap,
        scope: scope.clone(),
        layer: None,
        modal: el.modal,
        tooltip: el.tooltip.is_some(),
        enter,
        exit,
        shared: el.shared.map(|id| id.0),
        ghost: false,
        target: el.target,
        layout: NodeId::from(0u64),
        memo: None,
        kept: false,
        vacant: false,
    };
    let field_measure = node.field.as_ref().map(|field| field_measure(store, field));
    // Reserve this node's slot before its children so the list stays in
    // paint order; the taffy id is filled in once the children exist.
    out.push((node, NodeId::from(0u64)));
    if field_measure.is_some() && !el.children.is_empty() {
        problems.push(format!(
            "`{path}`: a `field(..)` cannot have children; they are not shown. Put the field and \
             the other elements side by side in a `row()`."
        ));
    }
    // A memoized view's output: its root is made again (its caller may have
    // moved or restyled it), and where the view was reused the nodes below
    // it are last build's, kept as they are.
    let memo = el.memo.take();
    // A kept root arrives without its original children. Any extra children
    // belong to this caller and must not be spliced into the next build.
    let extended = memo.as_ref().is_some_and(|mark| {
        el.children.len() != if mark.kept { 0 } else { mark.child_count }
    });
    let (problems_before, lifted_before, spares_before) = (problems.len(), lifted.len(), tree.spares());
    let mut kept_ids = None;
    if let Some(mark) = memo.as_ref().filter(|mark| mark.kept) {
        let alone = el.children.is_empty() && el.text.is_none() && field_measure.is_none();
        if alone {
            let root = Root { index, path: &path, dir: el.dir, pass_through, mirrored, scope: &scope };
            kept_ids = keep.splice(&mark.path, root, store, tree, out, problems);
        }
        if kept_ids.is_none() {
            // Made again, from a copy of what the view built.
            match store.memo_children(&mark.path) {
                Some(mut children) => {
                    children.append(&mut el.children);
                    el.children = children;
                }
                None => problems.push(format!(
                    "`{path}` is the output of the memoized view `{}`, which is no longer in the \
                     tree, so what was inside it is not shown. Build an element in the build that \
                     shows it instead of keeping it from an earlier one.",
                    mark.path
                )),
            }
        }
    }
    let mut child_ids = Vec::with_capacity(el.children.len());
    if let Some(ids) = kept_ids {
        child_ids = ids;
    } else if field_measure.is_none() {
        // Paint order is `z` order (stable); layout keeps the written order.
        let mut children: Vec<(usize, El)> = el.children.into_iter().enumerate().collect();
        {
            // Siblings with one key share a path, and so their state.
            let mut seen = std::collections::HashSet::new();
            let mut told = std::collections::HashSet::new();
            for (_, child) in &children {
                if let Some(key) = &child.key
                    && !seen.insert(key.0.as_str())
                    && told.insert(key.0.as_str())
                {
                    problems.push(format!("two children of `{path}` are both keyed `{}`; give each its own key", key.0));
                }
            }
        }
        let segment = |i: usize, child: &El| match &child.key {
            Some(key) => key.0.clone(),
            None => format!("#{i}"),
        };
        // The element being dragged draws above its siblings.
        let dragged = store.dragged.as_deref().and_then(|d| d.strip_prefix(path.as_str())).and_then(|d| d.strip_prefix('/'));
        let z = |i: usize, child: &El| {
            if dragged.is_some_and(|d| d == segment(i, child)) { i32::MAX } else { child.layout.z }
        };
        let layered = children.iter().any(|(i, c)| z(*i, c) != 0);
        if layered {
            children.sort_by_key(|(i, c)| z(*i, c));
        }
        let mut placed: Vec<(usize, NodeId)> = Vec::with_capacity(children.len());
        for (i, child) in children {
            let segment = segment(i, &child);
            if child.layer.is_some() {
                // Drawn above everything, laid out on its own: see `layer`.
                let path = format!("{path}/{segment}");
                lifted.push(Lifted { el: child, path, scope: scope.clone(), owner: index, pass_through, mirrored });
                continue;
            }
            let child_parent = Parent {
                index: Some(index),
                path: format!("{path}/{segment}"),
                dir: el.dir,
                scope: scope.clone(),
                pass_through,
                mirrored,
            };
            let at = out.len();
            if let Some(id) = flatten(child, child_parent, store, tree, out, problems, lifted, keep) {
                if layered {
                    out[at].0.written = i;
                }
                placed.push((i, id));
            }
        }
        if layered {
            placed.sort_by_key(|&(i, _)| i);
        }
        child_ids.extend(placed.into_iter().map(|(_, id)| id));
    }
    out[index].0.end = out.len();
    if let Some(mark) = memo {
        out[index].0.memo = Some(mark.path.clone());
        // Layers written inside are flattened elsewhere, and a path met
        // twice has a layout node that does not last: neither is kept.
        let whole = !extended && lifted.len() == lifted_before && tree.spares() == spares_before;
        let record = Flattened { index, dir: el.dir, pass_through, mirrored, whole, problems: problems[problems_before..].to_vec() };
        keep.now.insert(mark.path, record);
    }
    let measure = match (el.text, field_measure) {
        (_, Some(measure)) => Some(measure),
        (None, None) if picture_measure.is_some() && child_ids.is_empty() => picture_measure,
        (Some(text), None) => {
            if text.style.truncate {
                // Let layout squeeze the box; the text is cut to fit it.
                style.flex_shrink = 1.0;
                style.min_size.width = LengthPercentageAuto::length(0.0);
            }
            let spans = text.rich.map(|rich| rich.shape);
            Some(Measure::Text(text.content, text.style, spans))
        }
        (None, None) => None,
    };
    let children: &[NodeId] = if measure.is_some() { &[] } else { &child_ids };
    let id = tree.node(&path, style, measure, children)?;
    out[index].1 = id;
    Some(id)
}

/// Truncated text stays on one line, also when it comes with line breaks of
/// its own. Each becomes as many spaces as it has bytes, so spans still fit.
fn one_line(content: &mut String) {
    let breaks = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
    if content.contains(breaks) {
        *content = content.chars().fold(String::with_capacity(content.len()), |mut line, c| {
            if breaks.contains(&c) { line.extend(std::iter::repeat_n(' ', c.len_utf8())) } else { line.push(c) }
            line
        });
    }
}

/// What a field is measured by now: its text changes without its view.
fn field_measure(store: &Store, field: &NodeField) -> Measure {
    let content = store.get_ref::<String>(field.value).cloned().unwrap_or_default();
    let content = if content.is_empty() { field.placeholder.clone() } else { content };
    Measure::Field { content, style: field.style, multiline: field.multiline, lines: field.options.lines }
}

/// Where a memoized view's output was flattened, and what the nodes below
/// its root were made from besides its elements.
struct Flattened {
    /// Its root in `nodes`.
    index: usize,
    dir: Dir,
    pass_through: bool,
    mirrored: bool,
    /// The nodes below the root are one run in `nodes`, each with a layout
    /// node that lasts.
    whole: bool,
    /// What flattening them had to say, said again when they are kept.
    problems: Vec<String>,
}

/// The root a kept run of nodes goes under.
struct Root<'a> {
    index: usize,
    path: &'a str,
    dir: Dir,
    pass_through: bool,
    mirrored: bool,
    scope: &'a Rc<str>,
}

/// The last build's nodes, for the memoized views this build reused.
///
/// A reused view's root is flattened like any element. What was below it
/// is the same elements as last time, so its nodes are moved over from the
/// last build's list rather than made again, with their layout nodes left
/// as they are: no element is copied, no style or look built, no text
/// shaped. That holds only while everything else those nodes were made
/// from is the same: where they are in the tree, the direction and scope
/// of their root, and no tooltip or dragged element among them. Otherwise
/// they are made again from a copy of the view's elements, as before.
struct Keep<'a> {
    on: bool,
    old: &'a mut Vec<Node>,
    /// Where each memoized view's output was in `old`.
    before: HashMap<Rc<str>, Flattened>,
    /// Where each is in this build.
    now: HashMap<Rc<str>, Flattened>,
    tooltip_before: Option<&'a str>,
    dragged_before: Option<&'a str>,
    /// An empty scope, for the gaps left in `old`.
    blank: Rc<str>,
    /// The runs moved: where from in `old`, where to, how many.
    moved: Vec<(usize, usize, usize)>,
    kept: u64,
}

impl Keep<'_> {
    /// Move the nodes below the reused memo `memo`'s root from the last
    /// build into `out`, under `root`. Returns the root's children in the
    /// layout tree, or `None` (nothing moved) when they cannot be kept.
    fn splice(
        &mut self,
        memo: &Rc<str>,
        root: Root,
        store: &Store,
        tree: &mut LayoutTree,
        out: &mut Vec<(Node, NodeId)>,
        problems: &mut Vec<String>,
    ) -> Option<Vec<NodeId>> {
        // A view that is gone has nothing below its root any more, whatever
        // is still in the last build's nodes: that is said, not papered over.
        if !self.on || !store.has_memo(memo) {
            return None;
        }
        let record = self.before.remove(memo)?;
        let was = self.old.get(record.index)?;
        let (start, end) = (record.index + 1, was.end);
        let same = !was.vacant
            && was.path == root.path
            && was.scope == *root.scope
            && record.dir == root.dir
            && record.pass_through == root.pass_through
            && record.mirrored == root.mirrored
            && record.whole
            && start <= end
            && end <= self.old.len();
        if !same {
            return None;
        }
        // A tooltip showing inside adds a layer; the element dragged is
        // drawn above its siblings. Both when the nodes were made and now.
        let inside = |other: Option<&str>| other.and_then(|other| other.strip_prefix(root.path)).is_some_and(|rest| rest.starts_with('/'));
        if inside(store.tooltip.as_deref()) || inside(store.dragged.as_deref()) || inside(self.tooltip_before) || inside(self.dragged_before) {
            return None;
        }
        let ids = tree.kept_children(root.path, was.layout)?;
        for node in &self.old[start..end] {
            let measure = node.field.as_ref().map(|field| field_measure(store, field));
            if node.vacant || !tree.keep(&node.path, node.layout, measure) {
                return None;
            }
        }
        let to = out.len();
        debug_assert_eq!(to, root.index + 1);
        let moved = |index: usize| index - start + to;
        out.reserve(end - start);
        for at in start..end {
            let mut node = std::mem::replace(&mut self.old[at], Node::vacant(self.blank.clone()));
            // The root is one before both runs, so one shift moves it too.
            node.parent = node.parent.map(|parent| parent + to - start);
            node.end = moved(node.end);
            node.kept = true;
            if let Some(inner) = &node.memo
                && let Some(mut record) = self.before.remove(inner)
            {
                record.index = moved(at);
                self.now.insert(inner.clone(), record);
            }
            let id = node.layout;
            out.push((node, id));
        }
        self.moved.push((start, to, end - start));
        self.kept += (end - start) as u64;
        problems.extend(record.problems.iter().cloned());
        Some(ids)
    }

    /// Put every moved node back in the last build's list: this build is
    /// abandoned.
    fn undo(&mut self, out: &mut [(Node, NodeId)]) {
        for (start, to, count) in std::mem::take(&mut self.moved).into_iter().rev() {
            for offset in 0..count {
                let (Some((slot, _)), Some(home)) = (out.get_mut(to + offset), self.old.get_mut(start + offset)) else { continue };
                let mut node = std::mem::replace(slot, Node::vacant(self.blank.clone()));
                node.parent = node.parent.map(|parent| parent + start - to);
                node.end = node.end + start - to;
                node.kept = false;
                *home = node;
            }
        }
        self.now.clear();
        self.kept = 0;
    }
}

// What the accessibility tree (`a11y.rs`) reads of a node and of the
// surface, kept here so the node's fields stay private to the runtime.
impl Node {
    pub(crate) fn a11y_role(&self) -> Option<Role> {
        self.role
    }

    pub(crate) fn a11y_disabled(&self) -> bool {
        self.disabled
    }

    pub(crate) fn a11y_selected(&self) -> Option<bool> {
        self.selected
    }

    /// The whole text of a text node (not cut short by truncation).
    pub(crate) fn a11y_text(&self) -> Option<&str> {
        self.text.as_ref().map(|text| text.content.as_str())
    }

    /// Its `on_adjust`, unless it is disabled.
    pub(crate) fn a11y_adjust(&self) -> Option<crate::el::AdjustHandler> {
        self.a11y.as_ref()?.adjust.clone().filter(|_| !self.disabled)
    }

    /// A named hole: a view of the host's shows through it.
    pub(crate) fn is_hole(&self) -> bool {
        self.cut && self.pointer.report.is_some()
    }

    /// Whether a menu press on it opens a menu of its own.
    pub(crate) fn a11y_has_menu(&self) -> bool {
        self.pointer.context.is_some() && !self.disabled
    }

    /// Kept on screen only for its exit animation: no longer in the UI.
    pub(crate) fn a11y_leaving(&self) -> bool {
        self.ghost
    }
}

impl Painted {
    /// The node's bounds on the target, transforms and scrolling applied.
    pub(crate) fn a11y_bounds(&self) -> [f32; 4] {
        self.on_screen()
    }
}

impl Ui {
    /// The surface size of the last frame, logical pixels.
    pub(crate) fn a11y_size(&self) -> (f32, f32) {
        self.size
    }

    /// What the handlers of the last frame asked to be read out
    /// ([`Act::announce`]), and those of the input before it. The next frame
    /// replaces it. [`a11y::Bridge`](crate::a11y::Bridge) passes it on; a
    /// host with announcements of its own reads it here.
    pub fn announcements(&self) -> &[crate::a11y::Announcement] {
        &self.said
    }

    fn collect_announcements(&mut self) {
        self.said.clear();
        for (text, urgent) in self.store.announce.drain(..) {
            self.said_before += 1;
            self.said.push(crate::a11y::Announcement { text, urgent, number: self.said_before });
        }
    }

    /// Everything the pointer's menu press would run at the element's
    /// middle. False if nothing there has a menu.
    pub(crate) fn a11y_menu(&mut self, index: usize) -> bool {
        let chain = self.logical_chain(&[index]);
        if !chain.iter().any(|&i| self.nodes[i].pointer.context.is_some()) {
            return false;
        }
        let Some(painted) = self.painted.get(index) else { return false };
        let [x, y, w, h] = painted.on_screen();
        let at = Pointer { button: Button::Secondary, ..Pointer::at(x + w / 2.0, y + h / 2.0) };
        self.bubble(&chain, |p| p.context.clone(), at);
        true
    }
}

#[cfg(test)]
mod grid_tests {
    use super::{Grid, Rounding};

    /// The three rules, one by one, at 1.5x; and points untouched by
    /// default.
    #[test]
    fn device_pixel_units_follow_the_three_rules() {
        let grid = Grid::of(Rounding::DevicePixels { scale: 1.5 });
        // Authored: round, midpoints toward zero (1 pt = 1.5 px -> 1 px).
        assert_eq!(grid.authored(1.0), 1.0);
        assert_eq!(grid.authored(263.5), 395.0);
        assert_eq!(grid.authored(-1.0), -1.0);
        // Measured: up to the next device pixel, from the exact size (67 pt
        // is 100.5 px: 101, where whole points then scale would give 100.5).
        assert_eq!(grid.measured(67.0), 101.0);
        assert_eq!(grid.measured(28.3), 43.0);
        // Edges: absolute, midpoints toward zero, reported in points.
        assert_eq!(grid.rect([0.5, 1.5], [3.0, 1.0]).map(|v| v * 1.5), [0.0, 1.0, 3.0, 1.0]);
        let points = Grid::of(Rounding::AtPaint);
        assert_eq!((points.authored(263.5), points.measured(28.3)), (263.5, 29.0));
        assert_eq!(points.rect([0.5, 1.5], [3.0, 1.0]), [0.5, 1.5, 3.0, 1.0]);
        // A nonsense scale is no rounding at all, never a division by zero.
        assert_eq!(Grid::of(Rounding::DevicePixels { scale: 0.0 }).per_point(), 1.0);
    }
}
