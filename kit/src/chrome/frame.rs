//! The window's frame and the sidebar on it, the palettes chrome is shown
//! in, and the glaze: how chrome washes the frame.

use secant::paint::Gradient;
use secant::prelude::*;
use secant::theme::Theme;

use super::bars::{TOOLBAR_HEIGHT, TRAFFIC_LIGHTS_X, WINDOW_INSET};
use crate::{Kit, Material, Themed};

/// A theme a browser ships: a seed on Secant's manifold (lightness,
/// saturation dial, hue).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub name: &'static str,
    pub l: f32,
    pub s: f32,
    pub h: f32,
}

impl Palette {
    /// This palette's theme in `appearance`.
    pub fn spec(&self, appearance: Appearance) -> ThemeSpec {
        ThemeSpec { seed: Seed::new(self.l, self.s, self.h), appearance }
    }
}

/// A ring of presets, for galleries and tests: Midnight (the default),
/// Deep Sea, Pine, Merlot and Linen. Every part is checked in each, light
/// and dark.
pub const PALETTES: [Palette; 5] = [
    Palette { name: "midnight", l: 0.18, s: 0.52, h: 280.0 },
    Palette { name: "deep-sea", l: 0.27, s: 0.90, h: 235.0 },
    Palette { name: "pine", l: 0.28, s: 0.85, h: 152.0 },
    Palette { name: "merlot", l: 0.26, s: 0.85, h: 15.0 },
    Palette { name: "linen", l: 0.90, s: 0.70, h: 85.0 },
];

/// How chrome washes the frame it sits on. In dark themes a favorite tile
/// is white at 10%, 14% under the pointer and 22.5% when selected; a
/// selected tab row is the
/// same 22% white. Light themes lift with white instead of darkening, by
/// fixed steps of lightness above the frame, so a pale frame
/// and a mid one show the same hierarchy; the white each step takes is
/// [`lift_alpha`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glaze {
    pub tile: Paint,
    pub tile_hover: Paint,
    pub tile_press: Paint,
    pub tile_selected: Paint,
    pub row_hover: Paint,
    pub row_press: Paint,
    /// A selected row: the frame's own hue near
    /// white at 14% (dark; at 50% on light frames, see [`glaze`]), so it
    /// keeps the frame's color where a neutral wash would grey it.
    pub row_selected: Paint,
    /// Flat track behind a sliding selection. Only the selection is raised.
    pub track: Paint,
    /// Fields and pills in the frame (the URL pill, the find field).
    pub well: Paint,
    pub well_hover: Paint,
    /// Hairline rules and resting rims.
    pub rule: Paint,
    /// The shadow a selected tile or row sits on.
    pub contact: Paint,
}

/// The lightness steps of a light theme's glaze, above the frame.
struct Lift;

impl Lift {
    const ROW_PRESS: f32 = 0.025;
    const ROW_HOVER: f32 = 0.04;
    const TILE_PRESS: f32 = 0.05;
    const TILE: f32 = 0.07;
    const TILE_HOVER: f32 = 0.10;
    const ROW_SELECTED: f32 = 0.13;
}

/// The most white a step may take: past it a glaze stops reading as glass
/// on the frame and reads as a sticker.
const LIFT_MAX: f32 = 0.9;

/// The alpha of white that lifts a surface of lightness `l` by `step`.
pub(crate) fn lift_alpha(step: f32, l: f32) -> f32 {
    (step / (1.0 - l).max(1e-3)).min(LIFT_MAX)
}

/// What a window frame leaves of the host's blur by default.
const TRANSLUCENCY: f32 = 0.46;

/// How much of the host's blur a frame's tint covers.
fn frame_cover(dark: bool, translucency: f32) -> f32 {
    // Light frames hold more of their tint: a pale frame over a busy
    // desktop otherwise reads as the desktop.
    if dark { 1.0 - 0.82 * translucency } else { 1.0 - 0.6 * translucency }
}

/// The lightness chrome actually sits on: the frame's tint over the middle
/// of the host's blur.
pub(crate) fn effective_surface_l(theme: &Theme) -> f32 {
    let (lo, hi) = crate::host_band(theme.dark);
    let cover = frame_cover(theme.dark, TRANSLUCENCY);
    theme.surface.l * cover + (lo + hi) * 0.5 * (1.0 - cover)
}

/// The top-lit edge of a raised thing on the frame (a favorite tile, the
/// selected row, the rail's active plate): bright along its top, gone by
/// its middle.
pub(crate) fn candy_rim(theme: &Theme) -> Gradient {
    if theme.dark {
        Gradient::vertical().stop(0.0, Paint::white(0.16)).stop(0.45, Paint::white(0.0)).stop(1.0, Paint::white(0.03))
    } else {
        Gradient::vertical().stop(0.0, Paint::white(0.7)).stop(1.0, Paint::black(0.05))
    }
}

/// The small shadow that sets that raised thing on the frame.
pub(crate) fn contact_shadow(g: Glaze) -> Shadow {
    Shadow::drop(1.0, 2.0).paint(g.contact)
}

pub fn glaze(theme: &impl Themed) -> Glaze {
    let dark = theme.kit_theme().dark;
    let hue = theme.kit_theme().seed().h_deg;
    let plate = |l: f32, alpha: f32| Paint::Raw(secant::color::constrain(l, 0.22, hue), alpha);
    if dark {
        Glaze {
            tile: Paint::white(0.10),
            tile_hover: Paint::white(0.14),
            tile_press: Paint::white(0.08),
            tile_selected: Paint::white(0.225),
            row_hover: Paint::white(0.07),
            row_press: Paint::white(0.05),
            row_selected: plate(0.97, 0.14),
            track: Paint::white(0.055),
            well: Paint::white(0.07),
            well_hover: Paint::white(0.11),
            rule: Paint::white(0.08),
            contact: Paint::black(0.28),
        }
    } else {
        let l = effective_surface_l(theme.kit_theme());
        let lift = |step: f32| Paint::white(lift_alpha(step, l));
        Glaze {
            tile: lift(Lift::TILE),
            tile_hover: lift(Lift::TILE_HOVER),
            tile_press: lift(Lift::TILE_PRESS),
            tile_selected: Paint::white(LIFT_MAX),
            row_hover: lift(Lift::ROW_HOVER),
            row_press: lift(Lift::ROW_PRESS),
            // Dark ink at 9% over light frames (down to L 0.62 behind the
            // blur) would take row text under the quiet contrast floor, so
            // the plate lifts instead: the frame's hue near white.
            row_selected: plate(0.97, lift_alpha(Lift::ROW_SELECTED, l)),
            track: Paint::black(0.055),
            well: Paint::white(0.45),
            well_hover: Paint::white(0.60),
            rule: Paint::black(0.08),
            contact: Paint::black(0.10),
        }
    }
}

/// The frame's gradient at `cover` (0..1, how much of it covers the
/// host's blur): from its top it drifts a step lighter and 17° on in hue
/// toward the bottom, both taken from the theme's own surface so every
/// seed has one. Light
/// themes drift a step darker instead.
pub fn frame_gradient(theme: &impl Themed, cover: f32) -> Gradient {
    let [top, bottom] = frame_stops(theme.kit_theme());
    let cover = cover.clamp(0.0, 1.0);
    Gradient::vertical().stop(0.0, Paint::Raw(top, cover)).stop(1.0, Paint::Raw(bottom, cover))
}

/// The frame's two stops, top and bottom.
fn frame_stops(theme: &Theme) -> [Oklch; 2] {
    let top = theme.surface;
    let step = if theme.dark { 0.012 } else { -0.012 };
    [top, Oklch::new(top.l + step, top.c * 1.03, top.h_deg + if theme.dark { 17.0 } else { 10.0 })]
}

/// The frame's colour travelling from `from`'s to `to`'s at `t`, for a
/// space switch: a crossfade of
/// each stop through OKLCH (the shorter way round the hue, chroma kept in
/// gamut), the gradient's geometry fixed. At 0 it is `from`'s exactly, at
/// 1 `to`'s.
pub fn frame_gradient_between(from: &impl Themed, to: &impl Themed, t: f32, cover: f32) -> Gradient {
    let (a, b) = (frame_stops(from.kit_theme()), frame_stops(to.kit_theme()));
    let cover = cover.clamp(0.0, 1.0);
    let stop = |i: usize| Paint::Raw(secant::color::lerp(a[i], b[i], t), cover);
    Gradient::vertical().stop(0.0, stop(0)).stop(1.0, stop(1))
}

/// The deep translucent frame a browser window is made of: cut through to
/// the host's own blur (the system material) and tinted with
/// [`frame_gradient`]. Put it first in a full-window `stack()`; the
/// sidebar, top bar and page go over it. The host declares its blur's band
/// with `Ui::set_host_backdrop` ([`host_band`](crate::host_band)).
pub struct WindowFrame {
    theme: Theme,
    travel: Option<(Theme, f32)>,
    translucency: f32,
}

pub fn window_frame(cx: &impl Themed) -> WindowFrame {
    WindowFrame { theme: cx.kit_theme().clone(), travel: None, translucency: TRANSLUCENCY }
}

impl WindowFrame {
    /// How much of the desktop shows through, 0 (none: the tint is opaque)
    /// to 1 (most). In dark themes the tint covers `1 - 0.82 *
    /// translucency` of the blur; 0.46 by default (62% cover). Light
    /// themes keep more tint (`1 - 0.6 * translucency`).
    pub fn translucency(mut self, translucency: f32) -> Self {
        self.translucency = if translucency.is_finite() { translucency.clamp(0.0, 1.0) } else { TRANSLUCENCY };
        self
    }

    /// Travelling toward `to`'s frame, `t` of the way (a space switch: a
    /// swipe's `|progress|`, or a slide's eased progress). See
    /// [`frame_gradient_between`].
    pub fn travel(mut self, to: &impl Themed, t: f32) -> Self {
        self.travel = Some((to.kit_theme().clone(), if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 }));
        self
    }
}

impl From<WindowFrame> for El {
    fn from(f: WindowFrame) -> El {
        let cover = frame_cover(f.theme.dark, f.translucency);
        let fill = match &f.travel {
            Some((to, t)) => frame_gradient_between(&f.theme, to, *t, cover),
            None => frame_gradient(&f.theme, cover),
        };
        el().fill_width().fill_height().material(&f.theme, Material::System).fill(fill).decorative()
    }
}

/// The sidebar: a column on the frame, wide enough for four favorites
/// across, with room at the top for the window's controls.
/// Its children (favorites, the space's name) stay put at the top, its body
/// (saved rows, folders, New Tab, Today) scrolls as one surface below them,
/// and its footer sits at the bottom whatever the height.
pub struct Sidebar {
    width: f32,
    controls: Vec<El>,
    children: Vec<El>,
    body: Vec<El>,
    footer: Vec<El>,
    sheet: Option<El>,
    edge: Option<El>,
}

pub fn sidebar(_cx: &impl Themed) -> Sidebar {
    Sidebar { width: 200.0, controls: Vec::new(), children: Vec::new(), body: Vec::new(), footer: Vec::new(), sheet: None, edge: None }
}

impl Sidebar {
    /// The sidebar's width, padding included (200 by default).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(120.0);
        self
    }

    /// A control in the traffic-light row, after the system's buttons (the
    /// sidebar toggle): centred on [`CONTROL_AXIS`](super::CONTROL_AXIS)
    /// with them and the page card's toolbar.
    pub fn control(mut self, control: impl Into<El>) -> Self {
        self.controls.push(control.into());
        self
    }

    pub fn child(mut self, child: impl Into<El>) -> Self {
        self.children.push(child.into());
        self
    }

    pub fn children<I: IntoIterator<Item = E>, E: Into<El>>(mut self, children: I) -> Self {
        self.children.extend(children.into_iter().map(Into::into));
        self
    }

    /// Add `child` to the body, the part that scrolls when the tabs are
    /// taller than the sidebar.
    pub fn body(mut self, child: impl Into<El>) -> Self {
        self.body.push(child.into());
        self
    }

    /// While spaces slide: a [`space_sheet`](super::space_sheet) in place
    /// of the body (its columns hold each space's rows), filling the same
    /// room and clipped to it.
    pub fn sheet(mut self, sheet: impl Into<El>) -> Self {
        self.sheet = Some(sheet.into());
        self
    }

    /// Pin `child` to the bottom: the update notice, the space switcher.
    pub fn footer(mut self, child: impl Into<El>) -> Self {
        self.footer.push(child.into());
        self
    }

    /// Make it resizable from its trailing edge: a [`sidebar_edge`].
    pub fn edge(mut self, edge: SidebarEdge) -> Self {
        self.edge = Some(edge.into());
        self
    }

    /// The width inside the padding: what [`favorites`](super::favorites)
    /// lays its tiles out in.
    pub fn inner_width(&self) -> f32 {
        self.width - 2.0 * SIDE_PAD
    }
}

impl From<Sidebar> for El {
    fn from(s: Sidebar) -> El {
        // The traffic-light row: the window's own buttons, then the sidebar's
        // controls, on the card toolbar's centre line. Its bare space moves
        // the window.
        let lights = row()
            .key("lights")
            .fill_width()
            .height(WINDOW_INSET + TOOLBAR_HEIGHT)
            .padding_sides([LIGHTS_ROOM, WINDOW_INSET, SIDE_PAD, 0.0])
            .align(Align::Center)
            .window_drag()
            .children(s.controls);
        // The lights row is the window's, not the sidebar's: outside its
        // navigation (and its Tab walk).
        let content = column()
            .width(s.width)
            .fill_height()
            .child(lights)
            .child(
                column()
                    .fill_width()
                    .grow()
                    .padding_sides([SIDE_PAD, 0.0, SIDE_PAD, super::spacing::SECTION_GAP])
                    .key(SIDEBAR_NAV)
                    .role(Role::Navigation)
                    .label("Sidebar")
                    // A press on a part that takes no focus of its own (a
                    // favourite, a space) focuses the sidebar; Tab passes it
                    // by.
                    .focus_on_press()
                    .child(column().fill_width().gap(super::spacing::SECTION_GAP).children(s.children))
                    .child(match (s.sheet, s.body.is_empty()) {
                        (Some(sheet), _) => column().grow().fill_width().clip().child(sheet),
                        (None, true) => el().grow().decorative(),
                        (None, false) => column().key(SIDEBAR_BODY).grow().fill_width().scroll().label("Tabs").children(s.body),
                    })
                    .child(column().fill_width().gap(super::spacing::FOOTER_GAP).margin_sides([0.0, super::spacing::FOOTER_GAP, 0.0, 0.0]).children(s.footer)),
            );
        match s.edge {
            // The handle straddles the sidebar's edge, half over the page,
            // so the sidebar is drawn (and hit) above what follows it.
            Some(edge) => stack().width(s.width).fill_height().z(1).child(content).child(edge.offset(s.width - EDGE / 2.0, 0.0)),
            None => content,
        }
    }
}

/// The key on the sidebar's navigation (what a press on a part with no
/// focus of its own focuses): `act.focus_key(SIDEBAR_NAV)` sends focus
/// there, as a sidebar toggle does.
pub const SIDEBAR_NAV: &str = "sidebar-nav";

/// The key on the sidebar's scrolling body, for a host's
/// [`Ui::rect_of_key`](secant::Ui::rect_of_key).
pub const SIDEBAR_BODY: &str = "sidebar-body";

/// The sidebar's padding at each side.
const SIDE_PAD: f32 = super::spacing::SIDEBAR_INSET;

/// Where the first control after the traffic lights starts, from the
/// window's left: past the zoom button (three 14-point buttons 23 apart
/// from [`TRAFFIC_LIGHTS_X`], as macOS 26 sets them) and a gap.
const LIGHTS_ROOM: f32 = TRAFFIC_LIGHTS_X + 2.0 * 23.0 + 14.0 + 10.0;

/// How wide the sidebar's resize handle is, straddling its edge.
const EDGE: f32 = 12.0;

/// The handle on the sidebar's trailing edge: an
/// invisible strip 12 points wide straddling the edge, with the
/// column-resize cursor. Dragging it reports the width the pointer asks
/// for, rounded and clamped to `range` (160 to 420), through
/// `on_resize`; the app keeps the width and passes it back to
/// [`Sidebar::width`], and in that frame everything the new width moves
/// lands at once ([`Act::instantly`]) rather than springing after the
/// pointer. It never moves the window.
pub struct SidebarEdge {
    held: State<bool>,
    range: (f32, f32),
    on_resize: Option<std::rc::Rc<dyn Fn(&mut Act, f32)>>,
}

/// A sidebar edge whose drag is tracked under `name`.
pub fn sidebar_edge(cx: &mut Cx, name: &str) -> SidebarEdge {
    SidebarEdge { held: cx.component("sidebar-edge", |cx| cx.state(name, || false)), range: (160.0, 420.0), on_resize: None }
}

impl SidebarEdge {
    /// The narrowest and widest the sidebar may be.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.range = (min.min(max), max.max(min));
        self
    }

    pub fn on_resize(mut self, handler: impl Fn(&mut Act, f32) + 'static) -> Self {
        self.on_resize = Some(std::rc::Rc::new(handler));
        self
    }
}

impl From<SidebarEdge> for El {
    fn from(e: SidebarEdge) -> El {
        let held = e.held;
        let (min, max) = e.range;
        let mut el = el()
            .key("sidebar-edge")
            .width(EDGE)
            .fill_height()
            .role(Role::Separator)
            .label("Resize sidebar")
            .cursor(Cursor::ResizeColumn)
            .capture()
            .on_pointer_down(move |act, _| held.set(act, true))
            .on_pointer_up(move |act, _| held.set(act, false));
        if let Some(resize) = e.on_resize {
            el = el.on_pointer_move(move |act, p| {
                if held.get(act) {
                    // The width follows the hand: nothing springs after it.
                    act.instantly();
                    resize(act, p.x.round().clamp(min, max));
                }
            });
        }
        el
    }
}
