//! Parts of the window that are neither sidebar nor bar: a download's row
//! and the divider between two panes of a split view.

use std::rc::Rc;

use secant::Id;
use secant::prelude::*;
use secant::theme::Theme;

use super::{Glyph, mark};
use crate::Themed;

type Handler = Rc<dyn Fn(&mut Act)>;

/// Where a download is.
#[derive(Clone, Debug, PartialEq)]
pub enum Download {
    /// Coming in: `fraction` done (None while the size is unknown), and a
    /// line about it ("12 MB of 40 MB, 2 minutes left").
    Running { fraction: Option<f32>, detail: String },
    Paused { fraction: f32, detail: String },
    Done { detail: String },
    Failed { detail: String },
}

/// A download in a list: the file's glyph, its name, a progress bar while
/// it comes in or a line about it, and the button that fits: cancel while
/// running, show in folder when done, retry when it failed. Pressing the
/// row opens a finished file.
pub struct DownloadRow {
    theme: Theme,
    name: String,
    state: Download,
    key: Option<Id>,
    on_open: Option<Handler>,
    on_cancel: Option<Handler>,
    on_reveal: Option<Handler>,
    on_retry: Option<Handler>,
}

pub fn download_row(cx: &impl Themed, name: impl Into<String>, state: Download) -> DownloadRow {
    DownloadRow { theme: cx.kit_theme().clone(), name: name.into(), state, key: None, on_open: None, on_cancel: None, on_reveal: None, on_retry: None }
}

impl DownloadRow {
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn on_open(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub fn on_reveal(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_reveal = Some(Rc::new(handler));
        self
    }

    pub fn on_retry(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_retry = Some(Rc::new(handler));
        self
    }
}

impl From<DownloadRow> for El {
    fn from(d: DownloadRow) -> El {
        let t = &d.theme;
        // A download sits on whatever holds it (a page, a popover): the
        // surface's own wash, not the frame's.
        let w = crate::wash(t);
        let (below, value, button): (El, String, Option<(Glyph, String, Option<Handler>)>) = match d.state {
            Download::Running { fraction, detail } => {
                let bar = match fraction {
                    Some(f) => crate::progress(t, format!("{} progress", d.name), f),
                    None => indeterminate(t),
                };
                let value = fraction.map_or("Downloading".to_string(), |f| format!("{}%", (f.clamp(0.0, 1.0) * 100.0).round()));
                (
                    column().fill_width().gap(4.0).child(bar).child(text(detail).font_size(11.5).ink(Ink::Faint).truncate()),
                    value,
                    Some((Glyph::Close, format!("Cancel {}", d.name), d.on_cancel)),
                )
            }
            Download::Paused { fraction, detail } => (
                column().fill_width().gap(4.0).child(crate::progress(t, format!("{} progress", d.name), fraction).opacity(0.6)).child(text(detail).font_size(11.5).ink(Ink::Faint).truncate()),
                "Paused".to_string(),
                Some((Glyph::Close, format!("Cancel {}", d.name), d.on_cancel)),
            ),
            Download::Done { detail } => (
                text(detail).font_size(11.5).ink(Ink::Faint).truncate(),
                "Done".to_string(),
                Some((Glyph::Search, format!("Show {} in folder", d.name), d.on_reveal)),
            ),
            Download::Failed { detail } => (
                text(detail).font_size(11.5).ink(Ink::Quiet).truncate(),
                "Failed".to_string(),
                Some((Glyph::Reload, format!("Retry {}", d.name), d.on_retry)),
            ),
        };
        let mut el = row()
            .fill_width()
            .height(52.0)
            .padding_xy(10.0, 0.0)
            .gap(10.0)
            .align(Align::Center)
            .radius(10.0)
            .squircle()
            .fill(Paint::Clear)
            .hover(move |s| s.fill(w.rest))
            .animate(motion::SNAPPY)
            .role(Role::ListItem)
            .label(d.name.clone())
            .value(value)
            .child(
                row()
                    .size(32.0, 32.0)
                    .radius(8.0)
                    .squircle()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(w.rest)
                    .child(mark(Glyph::File, 17.0, Ink::Quiet)),
            )
            .child(column().grow().gap(3.0).child(text(d.name.clone()).font_size(13.0).weight(600.0).fade_end(24.0)).child(below));
        if let Some(key) = d.key {
            el = el.key(key);
        }
        if let Some(open) = d.on_open {
            el = el.focusable().cursor(Cursor::Pointer).on_press(move |act| open(act));
        }
        if let Some((glyph, label, handler)) = button {
            let mut b = row()
                .key("action")
                .size(26.0, 26.0)
                .radius(13.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .fill(w.rest)
                .hover(move |s| s.fill(w.hover))
                .pressed(move |s| s.fill(w.press))
                .animate(motion::SNAPPY)
                .role(Role::Button)
                .label(label)
                .focusable()
                .cursor(Cursor::Pointer)
                .child(mark(glyph, 13.0, Ink::Quiet));
            if let Some(h) = handler {
                b = b.on_press(move |act| h(act));
            }
            el = el.child(b);
        }
        el
    }
}

/// A bar that sweeps while the size is unknown (a still one with Reduce
/// Motion, which leaves it a quiet track).
fn indeterminate(t: &Theme) -> El {
    let w = crate::wash(t);
    row()
        .fill_width()
        .height(6.0)
        .radius(3.0)
        .fill(w.rest)
        .clip()
        .role(Role::ProgressBar)
        .label("Downloading")
        .child(el().width(60.0).fill_height().radius(3.0).fill(Tok::Accent).cycle(Cycle::Sweep { period: 1.4, distance: 260.0 }).decorative())
}

/// The divider between the panes of a split view: a thin line in a wider
/// grip that brightens under the pointer. Dragging it calls `on_drag` with
/// the pointer's position along the split (surface coordinates, x for side
/// by side, y for stacked) so the app sets the panes' sizes; a double
/// click calls `on_reset`. It is a focusable separator: Left/Right (or
/// Up/Down) call `on_nudge` with -1 or 1 (×4 with Shift).
pub struct SplitDivider {
    theme: Theme,
    held: State<bool>,
    stacked: bool,
    on_drag: Option<Rc<dyn Fn(&mut Act, f32)>>,
    on_nudge: Option<Rc<dyn Fn(&mut Act, f32)>>,
    on_reset: Option<Handler>,
}

/// A divider named `name` in the current scope (whether it is held is
/// kept under that name).
pub fn split_divider(cx: &mut Cx, name: &str) -> SplitDivider {
    let held = cx.component("split-divider", |cx| cx.state(name, || false));
    SplitDivider { theme: cx.theme().clone(), held, stacked: false, on_drag: None, on_nudge: None, on_reset: None }
}

impl SplitDivider {
    /// The panes are above and below each other (the divider lies flat).
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    pub fn on_drag(mut self, handler: impl Fn(&mut Act, f32) + 'static) -> Self {
        self.on_drag = Some(Rc::new(handler));
        self
    }

    pub fn on_nudge(mut self, handler: impl Fn(&mut Act, f32) + 'static) -> Self {
        self.on_nudge = Some(Rc::new(handler));
        self
    }

    pub fn on_reset(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_reset = Some(Rc::new(handler));
        self
    }
}

/// How much of the split gap the frame's tint covers.
const GAP_COVER: f32 = 0.92;

impl From<SplitDivider> for El {
    fn from(d: SplitDivider) -> El {
        let stacked = d.stacked;
        let held = d.held;
        let dark = d.theme.dark;
        let line = |a: f32| if dark { Paint::white(a) } else { Paint::black(a) };
        let (rest, lit) = (line(0.12), line(0.34));
        let grip = el().key("grip").radius(1.5).fill(rest).group_hover(SPLIT, move |s| s.fill(lit)).animate(motion::SNAPPY).decorative();
        let grip = if stacked { grip.width(36.0).height(3.0) } else { grip.width(3.0).height(36.0) };
        let mut el = row()
            .align(Align::Center)
            .justify(Justify::Center)
            .group(SPLIT)
            .role(Role::Separator)
            .label("Resize split")
            .focusable()
            .cursor(if stacked { Cursor::ResizeRow } else { Cursor::ResizeColumn })
            .capture()
            .on_pointer_down(move |act, _| held.set(act, true))
            .on_pointer_up(move |act, _| held.set(act, false))
            .child(grip);
        // The gap between split panes is quiet frame: the frame's
        // own tint, nearly opaque, so what is behind the window (a bright
        // wallpaper through the blur) does not show as a coloured stripe
        // between the panes.
        el = if stacked { el.fill_width().height(8.0) } else { el.width(8.0).fill_height() };
        el = el.fill(super::frame_gradient(&d.theme, GAP_COVER));
        if let Some(drag) = d.on_drag {
            el = el.on_pointer_move(move |act, p| {
                if held.get(act) {
                    // The panes follow the hand: nothing springs after it.
                    act.instantly();
                    drag(act, if stacked { p.y } else { p.x });
                }
            });
        }
        if let Some(reset) = d.on_reset {
            el = el.on_click(move |act, p| {
                if p.clicks == 2 {
                    reset(act);
                }
            });
        }
        if let Some(nudge) = d.on_nudge {
            el = el.on_key(move |act, press| {
                let step = if press.modifiers.shift { 4.0 } else { 1.0 };
                let dir = match (press.key, stacked) {
                    (Key::Left, false) | (Key::Up, true) => -1.0,
                    (Key::Right, false) | (Key::Down, true) => 1.0,
                    _ => return Handled::No,
                };
                nudge(act, dir * step);
                Handled::Yes
            });
        }
        el
    }
}

/// The hover group a divider names, for its grip.
const SPLIT: &str = "kit-split";
