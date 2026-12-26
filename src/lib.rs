//! Secant: an embed-first, GPU-rendered UI framework.
//!
//! * A view is a plain function: `fn(&mut Cx) -> El`.
//! * State lives outside views and has a name, so it survives reloads and
//!   shows up in the inspector.
//! * Handlers run between frames, never during a build.
//! * Color is a system, not a value: views name roles, and every theme that
//!   can be expressed resolves to legible, in-gamut colors.
//! * The host owns the surface and the clock; Secant has no run loop.
//!
//! ```
//! use secant::prelude::*;
//!
//! #[derive(Clone, Default)]
//! struct Counter { count: u32 }
//!
//! fn counter(cx: &mut Cx) -> El {
//!     let _count = cx.read::<Counter>().count;
//!     el().fill(Tok::Surface).padding(12.0).child(
//!         el().size(120.0, 36.0)
//!             .radius(10.0)
//!             .fill(Tok::Accent)
//!             .role(Role::Button)
//!             .label("Add one")
//!             .on_press(|act| act.update::<Counter>(|c| c.count += 1)),
//!     )
//! }
//!
//! let theme = ThemeSpec { seed: Seed::new(0.30, 0.6, 265.0), appearance: Appearance::Dark };
//! let mut ui = Ui::new(theme, counter);
//! ui.frame(320.0, 200.0, 1.0 / 120.0);
//! let (x, y) = ui.find_label("Add one").unwrap();
//! ui.input(Input::PointerDown { x, y });
//! ui.input(Input::PointerUp { x, y });
//! ui.frame(320.0, 200.0, 1.0 / 120.0);
//! assert_eq!(ui.read::<Counter>().count, 1);
//! ```

pub mod a11y;
mod clock;
pub mod color;
pub mod device;
pub mod drag;
pub mod layer;
pub mod vector;
pub mod list;
mod el;
mod field;
pub mod gesture;
mod focus;
#[cfg(any(doc, doctest))]
pub mod guide;
#[cfg(feature = "gpu")]
pub mod gpu;
#[cfg(feature = "gpu")]
mod gpu_shaders;
/// What changed between two scenes ([`gpu::Redraw`] draws only that).
/// Public for tests that bound its cost on real scenes.
#[cfg(feature = "gpu")]
#[doc(hidden)]
pub mod damage;
#[cfg(all(unix, feature = "hot-reload"))]
mod hot;
mod image;
mod input;
mod look;
pub mod macos_input;
pub mod motion;
pub mod paint;
pub mod pixel;
mod pointer;
pub mod scene;
mod layout_tree;
pub mod live;
mod scroll;
mod store;
mod task;
pub mod text;
pub mod theme;
mod touch;
mod ui;
mod waker;

pub use field::spell::{Misspelling, Speller};
pub use field::composing::Fillable;
pub use field::host::SelectedBox;
pub use field::ComposeStyle;
pub use gesture::{Gesture, GesturePhase, Pan, PanAxis, Pinch, ScreenEdge, ScrollMotion, Snap};
pub use live::{Drive, Driver, Live, Prop};
pub use a11y::Announcement;
pub use el::{Adjust, Align, El, Id, Justify, MenuPress, Role, column, each, el, field, icon, image, rich_text, row, stack, text, texture};
pub use image::{Bitmap, ExternalTexture};
pub use pointer::{Button, Pointer, Report, ScrollDelta, TextInput};
pub use device::{Capitals, FieldContent, Haptic, Keyboard, KeyboardDismiss, Preferences, Reserved, ReservedKind, ReturnKey, TextKind, TextTraits};
pub use drag::{DragSource, Ghost, Sorting, reorder};
pub use input::{Clipboard, Cursor, Handled, Input, Key, KeyPress, Modifiers, ScrollPhase, Touch, TouchClaim, TouchPhase};
pub use scroll::{ScrollEdge, ScrollEdges, ScrollState};
pub use store::{Act, Cx, Model, ModelHandle, Models, Reads, State, Target, Writes};
pub use task::{Cancel, Task, TaskState};
pub use ui::{FrameTimes, Rounding, Stats, Ui};
pub use waker::{WakeHost, Waker};
/// `Ui::tree_json` returns `serde_json` values; re-exported so callers can
/// name them without depending on the same version themselves.
pub use serde_json;

pub mod prelude {
    pub use crate::color::{Oklch, Seed};
    pub use crate::device::{Capitals, FieldContent, Haptic, Keyboard, KeyboardDismiss, ReturnKey, TextKind};
    pub use crate::gesture::{Gesture, GesturePhase, Pan, PanAxis, Pinch, ScreenEdge, ScrollMotion, Snap};
    pub use crate::layer::{Along, Place, Side};
    pub use crate::live::{Drive, Driver, Live, Prop};
    pub use crate::vector::{Icon, Path};
    pub use crate::motion::{self, Cycle, Spring};
    pub use crate::paint::{Backdrop, BorderPlace, Falloff, Fill, Fit, Gradient, Interpolation, OpacityMask, Shadow};
    pub use crate::text::{Cut, Font, LineStyle, Span, TextAlign};
    pub use crate::theme::{Appearance, Ink, Paint, ThemeSpec, Tok};
    pub use crate::{
        Act, Adjust, Align, Bitmap, Button, Cursor, Cx, El, ExternalTexture, Handled, Input, Justify, Key, KeyPress, MenuPress, Modifiers,
        ModelHandle, Models, Pointer, Role, ScrollDelta, ScrollEdge, ScrollEdges, ScrollPhase, ScrollState, State, Target, Task, TaskState, TextInput, Touch, TouchPhase, Ui, column, each, el, field,
        icon, image, rich_text, row, stack, text, texture,
    };
}
