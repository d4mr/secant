//! The pointer model: buttons, click counts, modifiers, bubbling handlers
//! that can stop propagation, presses outside, release anywhere, capture,
//! hover groups, occlusion and element rects reported to the host.
//!
//! What is under the pointer is decided by occlusion: the topmost element
//! at the point that paints something or handles input is *the* target
//! (plain text and `.pass_through()` subtrees do not count), and events
//! bubble from it to its ancestors. Nothing below it is reached, even when
//! it does not handle the event itself.

use std::rc::Rc;

use crate::input::Modifiers;
use crate::scene::{Affine, Clip};
use crate::store::Act;

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Primary,
    Secondary,
    Middle,
    Other(u8),
}

/// One pointer event, as a handler sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// Surface position, logical pixels.
    pub x: f32,
    pub y: f32,
    /// Position inside the element whose handler runs, from its top-left,
    /// in its own (untransformed) space.
    pub local: (f32, f32),
    pub button: Button,
    /// 1 for a single click, 2 for a double click, as the host counted.
    pub clicks: u8,
    pub modifiers: Modifiers,
}

/// Text for an element that takes text itself (`.on_text(..)`): what a
/// focused field would get from [`Input::Commit`](crate::Input) and
/// [`Input::Compose`](crate::Input).
#[derive(Clone, Debug, PartialEq)]
pub enum TextInput {
    /// Final text: typed characters, an accepted composition, dictation.
    Commit(String),
    /// An input method's in-progress text, to show (underlined) at the
    /// caret until it is committed or cancelled (an empty `text`).
    /// `selection` is a byte range within `text`. A press, or focus going
    /// elsewhere, ends it with a [`Commit`](TextInput::Commit) of the text as
    /// it stands.
    Compose { text: String, selection: Option<(usize, usize)> },
}

/// A wheel or trackpad scroll, for an element that scrolls itself
/// (`.on_scroll(..)`). `dx`/`dy` are how far the content should move, as
/// [`Input::Scroll`](crate::Input) carries them: positive `dy` moves the
/// content down. With `precise` they are pixels, without, lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollDelta {
    pub dx: f32,
    pub dy: f32,
    pub precise: bool,
    pub phase: crate::input::ScrollPhase,
    /// The pointer inside the element, from its top-left.
    pub local: (f32, f32),
}

impl ScrollDelta {
    /// The vertical delta in pixels, lines counted as `line` pixels.
    pub fn pixels_y(&self, line: f32) -> f32 {
        if self.precise { self.dy } else { self.dy * line }
    }
}

pub(crate) type TextHandler = Rc<dyn Fn(&mut Act, TextInput) -> crate::input::Handled>;
pub(crate) type ScrollHandler = Rc<dyn Fn(&mut Act, ScrollDelta) -> crate::input::Handled>;
impl Pointer {
    /// A primary-button event at a surface point, before `local` is known.
    pub(crate) fn at(x: f32, y: f32) -> Pointer {
        Pointer { x, y, local: (0.0, 0.0), button: Button::Primary, clicks: 1, modifiers: Modifiers::NONE }
    }
}

pub(crate) type PointerHandler = Rc<dyn Fn(&mut Act, Pointer)>;
pub(crate) type PlainHandler = Rc<dyn Fn(&mut Act)>;
pub(crate) type ReportHook = Box<dyn FnMut(&[Report])>;

/// The pointer side of an element: rarer handlers and flags kept together.
#[derive(Clone, Default)]
pub(crate) struct PointerSpec {
    pub down: Option<PointerHandler>,
    pub up: Option<PointerHandler>,
    pub click: Option<PointerHandler>,
    pub hold: Option<(f64, PointerHandler)>,
    pub pull_down: Option<f32>,
    pub moved: Option<PointerHandler>,
    pub context: Option<PointerHandler>,
    pub release: Option<PointerHandler>,
    pub outside: Option<PlainHandler>,
    /// A drag of this element has lifted (passed the threshold).
    pub lift: Option<PlainHandler>,
    pub capture: bool,
    pub pass_through: bool,
    pub local_states: bool,
    pub instant_hover_exit: bool,
    pub press_scale: Option<f32>,
    pub group: Option<Rc<str>>,
    pub group_hover: Option<Rc<str>>,
    pub report: Option<Rc<str>>,
    pub drag: Option<crate::drag::DragSpec>,
    pub drops: Vec<crate::drag::DropSpec>,
    pub sort: Option<crate::drag::SortSpec>,
    pub focus_leave: Option<PlainHandler>,
    /// Focus came into (true) or left (false) the element or its subtree.
    pub focus_change: Option<crate::el::HoverHandler>,
    pub text: Option<TextHandler>,
    /// Where text input is drawn, element-local: for the candidate window.
    pub text_rect: Option<[f32; 4]>,
    pub scroll: Option<ScrollHandler>,
    pub dismiss: Option<PlainHandler>,
    pub gestures: Vec<crate::gesture::Gesture>,
}

impl PointerSpec {
    pub fn handles(&self) -> bool {
        self.handles_presses()
            || self.scroll.is_some()
            // An edge pan takes its strip of the surface, not the element.
            || self.gestures.iter().any(|g| !matches!(g.kind, crate::gesture::Kind::Edge(..)))
    }

    /// Whether it wants a finger from the moment it comes down, whatever the
    /// finger then does: not only what a movement or a rest makes sure.
    pub fn handles_presses(&self) -> bool {
        self.down.is_some()
            || self.up.is_some()
            || self.click.is_some()
            || self.moved.is_some()
            || self.context.is_some()
            || self.release.is_some()
            || self.capture
            || self.drag.is_some()
            || !self.drops.is_empty()
            || self.text.is_some()
    }
}

/// An element's box as the host should see it this frame: where `.report`
/// named it, in surface coordinates (the bounds of its transformed box).
///
/// A host that puts a view of its own there does as the element does: gives
/// it the size of `layout`, and moves, scales and turns it with `transform`.
/// A page in an element that `.scale(..)` shrinks is then drawn smaller; at
/// the size of `rect` it would be laid out again on every frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub name: String,
    /// The bounds of the box as it shows.
    pub rect: [f32; 4],
    /// Its box before any transform: its own and those around it.
    pub layout: [f32; 4],
    /// From where `layout` is to the surface. The identity for an element
    /// that nothing scales, turns or translates.
    pub transform: Affine,
    /// What cuts it, when that is not all of it: the clip of a scroll area
    /// or a rounded card around it.
    pub clip: Option<Clip>,
    /// Its corner radii this frame, before the transform, as
    /// [`El::radii`](crate::El::radii) orders them.
    pub radii: [f32; 4],
    /// Its corners are [squircles](crate::El::squircle).
    pub squircle: bool,
    /// Whether any of it is visible through its clips.
    pub visible: bool,
}
