//! The bar over the page (back, forward, reload, the address, toolbar
//! buttons) and the find bar.

use std::cell::Cell;
use std::rc::Rc;

use secant::paint::Gradient;
use secant::Id;
use secant::prelude::*;
use secant::theme::Theme;

use super::{Glyph, glaze, mark};
use crate::{Kit, Material, Themed};

type Handler = Rc<dyn Fn(&mut Act)>;
type MenuHandler = Rc<dyn Fn(&mut Act, MenuAnchor)>;

/// The originating toolbar button's bottom center, in surface coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuAnchor {
    pub x: f32,
    pub y: f32,
    /// A primary hold or pull selects on release. A context click stays open.
    pub tracking: bool,
}

/// A toolbar button: a 16-point glyph in a clear
/// 28-point square (radius 4, squircle) that washes under the pointer, with
/// its label as a tooltip. A disabled one is faint and cannot be pressed;
/// an active one (a panel it opens is open) keeps its wash.
pub struct ToolbarButton {
    theme: Theme,
    glyph: Glyph,
    label: String,
    enabled: bool,
    active: bool,
    key: Option<Id>,
    on_press: Option<Handler>,
    hold: Option<MenuHandler>,
    /// What the pointer's press does as the button goes down.
    down: Option<Handler>,
    /// The press that went down here ended, wherever the pointer is.
    release: Option<Handler>,
    /// The glyph's own gesture: shifted sideways, turned clockwise.
    glyph_shift: f32,
    glyph_turn: f32,
    expanded: Option<bool>,
    claims: bool,
    focus_stop: bool,
    compact: bool,
    shortcut: &'static [&'static str],
}

pub fn toolbar_button(cx: &impl Themed, glyph: Glyph, label: impl Into<String>) -> ToolbarButton {
    ToolbarButton {
        theme: cx.kit_theme().clone(),
        glyph,
        label: label.into(),
        enabled: true,
        active: false,
        key: None,
        on_press: None,
        hold: None,
        down: None,
        release: None,
        glyph_shift: 0.0,
        glyph_turn: 0.0,
        expanded: None,
        claims: false,
        focus_stop: true,
        compact: false,
        shortcut: &[],
    }
}

impl ToolbarButton {
    /// Keyboard shortcut keycaps shown beside the tooltip label (e.g. `&["⌘", "S"]`).
    pub fn shortcut(mut self, keys: &'static [&'static str]) -> Self {
        self.shortcut = keys;
        self
    }

    /// Compact 24×24 footprint (14.5pt glyph) for tight clusters such as the
    /// sidebar header's navigation buttons beside the traffic lights.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// It opens something (a menu, a popover): whether that is open now.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    /// Hold for the history menu. A short click still runs the press.
    pub fn on_hold(mut self, handler: impl Fn(&mut Act, MenuAnchor) + 'static) -> Self {
        self.hold = Some(Rc::new(handler));
        self
    }

    /// Whether its press is its own. Not by default: it acts, and the host
    /// still sees the press, going down and coming up, as not taken.
    pub fn claims(mut self, claims: bool) -> Self {
        self.claims = claims;
        self
    }

    /// Whether it takes focus. Without it (a sidebar toggle) Tab passes it
    /// by, and pressing it focuses what holds it (the sidebar), as a press
    /// on its bare space does.
    pub fn focus_stop(mut self, stop: bool) -> Self {
        self.focus_stop = stop;
        self
    }

    /// With the pointer, run `down` (the action and its gesture) as the
    /// button goes down: a browser's history and reload buttons never wait
    /// for the release. Enter or Space on the focused button runs
    /// `on_press`.
    pub fn on_down(mut self, down: Rc<dyn Fn(&mut Act)>) -> Self {
        self.down = Some(down);
        self
    }

    pub fn on_release(mut self, handler: Rc<dyn Fn(&mut Act)>) -> Self {
        self.release = Some(handler);
        self
    }

    /// Live glyph motion in points (horizontal nudge) and clockwise degrees.
    pub fn glyph_motion(mut self, shift: f32, turn: f32) -> Self {
        self.glyph_shift = shift;
        self.glyph_turn = turn;
        self
    }
}

/// The toolbar button's and its glyph's sizes.
const BUTTON: f32 = 28.0;
const BUTTON_GLYPH: f32 = 16.0;
/// Tighter visual hover plate inset inside the 28pt hit box (23x23pt visual pill).
const BUTTON_PLATE_INSET: f32 = 2.5;
const COMPACT_BUTTON: f32 = 24.0;
const COMPACT_BUTTON_GLYPH: f32 = 14.5;
const COMPACT_BUTTON_PLATE_INSET: f32 = 1.5;
const TOOLBAR_BUTTON_GROUP: &str = "kit-toolbar-button";

impl From<ToolbarButton> for El {
    fn from(b: ToolbarButton) -> El {
        let g = glaze(&b.theme);
        let tip_theme = b.theme.clone();
        let tip = b.label.clone();
        let keys = b.shortcut;
        let (btn_size, glyph_size, plate_inset, plate_radius) = if b.compact {
            (COMPACT_BUTTON, COMPACT_BUTTON_GLYPH, COMPACT_BUTTON_PLATE_INSET, 5.0)
        } else {
            (BUTTON, BUTTON_GLYPH, BUTTON_PLATE_INSET, 6.0)
        };
        let mut plate = el()
            .key("plate")
            .inset(plate_inset)
            .radius(plate_radius)
            .squircle()
            .fill(if b.active { g.tile_hover } else { Paint::Clear })
            .pass_through()
            .decorative();
        if b.enabled {
            plate = plate
                .group_hover(TOOLBAR_BUTTON_GROUP, |s| s.fill(Tok::Hover))
                .pressed(|s| s.fill(Tok::Press));
        }
        let mut el = row()
            .size(btn_size, btn_size)
            .group(TOOLBAR_BUTTON_GROUP)
            .press_scale(0.94)
            .align(Align::Center)
            .justify(Justify::Center)
            .role(Role::Button)
            .label(b.label.clone())
            .tooltip(move || crate::tooltip_with_keys(&tip_theme, tip.clone(), keys).layer(Place::TOOLTIP))
            .child(plate)
            .child(mark(b.glyph, glyph_size, if b.enabled { Ink::Quiet } else { Ink::Faint }).key("glyph").translate(b.glyph_shift, 0.0).rotate(b.glyph_turn));
        if let Some(key) = b.key {
            el = el.key(key);
        }
        if let Some(expanded) = b.expanded {
            el = el.expanded(expanded);
        }
        if b.enabled {
            if b.focus_stop {
                el = el.focusable();
            }
            el = el.cursor(Cursor::Pointer);
            let claims = b.claims;
            let press = move |el: El, handler: Handler| if claims { el.on_press(move |act| handler(act)) } else { el.on_press_through(move |act| handler(act)) };
            let waits_for_release = b.hold.is_some();
            if let Some(hold) = b.hold {
                let open = move |act: &mut Act, p: Pointer| {
                    hold(act, MenuAnchor {
                        x: p.x - p.local.0 + btn_size / 2.0,
                        y: p.y - p.local.1 + btn_size,
                        tracking: p.button == Button::Primary && !p.modifiers.ctrl,
                    });
                };
                el = el.on_hold_or_pull_down(0.35, 4.0, open.clone()).on_context_menu(move |act, p| {
                    act.stop();
                    open(act, p);
                });
            }
            match (b.on_press, b.down) {
                (Some(keys), Some(down)) => {
                    el = el
                        .on_pointer_down(move |act, p| {
                            if p.button == Button::Primary && !p.modifiers.ctrl {
                                down(act);
                            }
                        });
                    // The keyboard's or assistive technology's.
                    el = press(el, Rc::new(move |act: &mut Act| {
                        if waits_for_release || !act.by_pointer() {
                            keys(act);
                        }
                    }));
                }
                (Some(handler), None) => el = press(el, handler),
                _ => {}
            }
            if let Some(release) = b.release {
                el = el.on_release(move |act, _| release(act));
            }
        } else {
            el = el.disabled(true).opacity(0.4);
        }
        el.animate_look(motion::SNAPPY)
    }
}

/// What the address says about the page's connection, just before the
/// host: a lock, a file, or a warning with
/// its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteMarker {
    Secure,
    File,
    NotSecure,
    Dangerous,
}

impl SiteMarker {
    /// The words beside the glyph: a warning says what it warns about.
    pub fn label(self) -> Option<&'static str> {
        match self {
            SiteMarker::NotSecure => Some("Not secure"),
            SiteMarker::Dangerous => Some("Dangerous"),
            SiteMarker::Secure | SiteMarker::File => None,
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            SiteMarker::Secure => Glyph::Lock,
            SiteMarker::File => Glyph::File,
            SiteMarker::NotSecure | SiteMarker::Dangerous => Glyph::TriangleAlert,
        }
    }

    fn says(self) -> &'static str {
        match self {
            SiteMarker::Secure => "Secure",
            SiteMarker::File => "File",
            SiteMarker::NotSecure => "Not secure",
            SiteMarker::Dangerous => "Dangerous",
        }
    }
}

type AnchorHandler = Rc<dyn Fn(&mut Act, [f32; 4])>;

/// The address: a compact pill (26 points high, up to 520
/// points wide, shrinking smoothly with an ellipsis when space is tight, fully
/// rounded) centred in the bar, clear at rest and washed under the pointer,
/// holding a copy-link button, the site's marker, and the host in small quiet
/// type that brightens while the pointer is on the pill. Pressing it calls
/// `on_press` (which may open the command bar on the whole address).
pub struct UrlPill {
    theme: Theme,
    shown: String,
    marker: Option<SiteMarker>,
    page_info: Option<AnchorHandler>,
    on_press: Option<Handler>,
    on_copy: Option<Handler>,
    /// How far the pill has turned to "Copied", 0..1.
    copied: Option<f32>,
}

pub fn url_pill(cx: &impl Themed, shown: impl Into<String>) -> UrlPill {
    UrlPill { theme: cx.kit_theme().clone(), shown: shown.into(), marker: None, page_info: None, on_press: None, on_copy: None, copied: None }
}

impl UrlPill {
    /// A secure page: the lock ([`SiteMarker::Secure`]).
    pub fn secure(mut self, secure: bool) -> Self {
        self.marker = secure.then_some(SiteMarker::Secure);
        self
    }

    /// The site's marker before the host.
    pub fn marker(mut self, marker: Option<SiteMarker>) -> Self {
        self.marker = marker;
        self
    }

    /// Pressing the marker opens the page's info, hung from `anchor` (an
    /// 18-point square on the pointer, in surface points), as the button
    /// goes down; the pill around it does not hear that press. Without
    /// this the marker only shows (a Peek's bar).
    pub fn on_page_info(mut self, handler: impl Fn(&mut Act, [f32; 4]) + 'static) -> Self {
        self.page_info = Some(Rc::new(handler));
        self
    }

    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    /// The copy-link button at the pill's start ("Copy link").
    pub fn on_copy(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_copy = Some(Rc::new(handler));
        self
    }

    /// The address was copied at host time `at` (`act.now()` in whatever
    /// copied it: this pill's button, a menu, a shortcut), so every copy is
    /// confirmed in one place: the pill turns to "Copied"
    /// (the address fades under it, keeping the pill's width, and the words
    /// rise 3 points in over 160 ms), holds, and turns back over 100 ms,
    /// 1.2 s in all. Under Reduce Motion the words change and nothing moves.
    pub fn copied(mut self, cx: &mut Cx, at: Option<f64>) -> Self {
        let now = cx.now();
        let reduced = cx.reduced_motion();
        let t = at.map(|at| now - at).filter(|t| (0.0..COPIED_HOLD + COPIED_OUT).contains(t));
        cx.animate_while(t.is_some());
        self.copied = t.map(|t| if reduced { 1.0 } else { transient_turn(t, COPIED_HOLD) });
        self
    }
}

/// The marker chip's padding either side of its glyph.
const MARKER_PAD: f32 = 2.0;

/// The "Copied" turn: in over 160 ms, held to 1.1 s, out over 100 ms.
const COPIED_IN: f64 = 0.16;
const COPIED_OUT: f64 = 0.10;
const COPIED_HOLD: f64 = 1.1;

fn transient_turn(t: f64, hold: f64) -> f32 {
    if t < hold { super::ease_out_cubic((t / COPIED_IN) as f32) } else { 1.0 - super::ease_out_cubic(((t - hold) / COPIED_OUT) as f32) }
}

const URL_PILL: &str = "kit-url-pill";

impl From<UrlPill> for El {
    fn from(p: UrlPill) -> El {
        let g = glaze(&p.theme);
        // The pill's own content, faded while it says "Copied".
        let content = p.copied.map_or(1.0, |turn| 1.0 - turn);
        let mut el = row()
            .min_width(0.0)
            .max_width(520.0)
            .shrink(1.0)
            .clip()
            .height(26.0)
            .padding_sides([8.0, 0.0, 10.0, 0.0])
            .gap(4.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .radius(13.0)
            .squircle()
            .fill(Paint::Clear)
            .hover(move |s| s.fill(g.row_hover))
            .pressed(move |s| s.fill(g.tile))
            .press_scale(0.985)
            .animate_look(motion::SNAPPY)
            .group(URL_PILL)
            // A text input: pressing it edits the address (in the command
            // bar).
            .role(Role::TextField)
            .label("Address")
            .value(p.shown.clone())
            .focusable()
            .cursor(Cursor::Pointer);
        if let Some(copy) = p.on_copy {
            let copy_theme = p.theme.clone();
            el = el.child(
                row()
                    .key("copy")
                    .size(18.0, 18.0)
                    .radius(3.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .hover(move |s| s.fill(g.row_hover))
                    .pressed(|s| s.fill(Tok::Press))
                    .press_scale(0.94)
                    .animate_look(motion::SNAPPY)
                    .role(Role::Button)
                    .label("Copy link")
                    .tooltip(move || crate::tooltip_with_keys(&copy_theme, "Copy link", &["⇧", "⌘", "C"]).layer(Place::TOOLTIP))
                    .focusable()
                    .cursor(Cursor::Pointer)
                    // It copies as the button goes down and keeps
                    // that press (the pill around it does not hear it); the
                    // release is the host's.
                    .on_press_down({
                        let copy = copy.clone();
                        move |act| copy(act)
                    })
                    .on_press(move |act| copy(act))
                    // Link and Lock share the same optical grid and stroke weight.
                    .child(mark(Glyph::Link, 14.5, Ink::Quiet).opacity(content)),
            );
        }
        if let Some(marker) = p.marker {
            // Balanced with the copy-link glyph; danger warning uses full ink.
            let ink = if marker == SiteMarker::Dangerous { Ink::Primary } else { Ink::Quiet };
            let glyph_size = 14.5;
            let mut chip = row()
                .key("marker")
                .height(18.0)
                .padding_xy(MARKER_PAD, 0.0)
                .gap(4.0)
                .radius(3.0)
                .align(Align::Center)
                .opacity(content)
                .child(mark(marker.glyph(), glyph_size, ink))
                .children(marker.label().map(|words| text(words).font_size(11.0).ink(ink)));
            if let Some(info) = p.page_info {
                const SIDE: f32 = 18.0;
                chip = chip
                    .fill(Paint::Clear)
                    .hover(move |s| s.fill(g.row_hover))
                    .pressed(|s| s.fill(Tok::Press))
                    .press_scale(0.94)
                    .animate_look(motion::SNAPPY)
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label("Site information")
                    .on_press_down(move |act| {
                        if let Some((x, y)) = act.pressed_at() {
                            info(act, [(x - SIDE / 2.0).round(), (y - SIDE / 2.0).round(), SIDE, SIDE]);
                        }
                    });
            }
            el = el.description(marker.says()).child(chip);
        }
        el = el.child(
            text(p.shown)
                .key("shown")
                .font_size(11.0)
                .ink(Ink::Quiet)
                .group_hover(URL_PILL, |s| s.ink(Ink::Primary))
                .opacity(content)
                .truncate(),
        );
        if let Some(turn) = p.copied {
            let rise = 3.0 * (1.0 - turn);
            el = el.child(
                row()
                    .key("copied")
                    .left(0.0)
                    .right(0.0)
                    .top(rise)
                    .bottom(-rise)
                    .gap(5.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .opacity(turn)
                    .pass_through()
                    // The confirmation has no accessible name: the
                    // words are for the eye.
                    .decorative()
                    .child(mark(Glyph::Check, 13.0, Ink::Primary))
                    .child(text("Copied").font_size(11.0).ink(Ink::Primary)),
            );
        }
        if let Some(press) = p.on_press {
            // The address acts and leaves the press to the host.
            el = el.on_press_through(move |act| press(act));
        }
        el
    }
}

/// Height of the compact sidebar URL bar capsule (`SidebarUrlBar`).
pub const SIDEBAR_URL_BAR_HEIGHT: f32 = 34.0;
const SIDEBAR_ACTION_SIZE: f32 = 22.0;
const SIDEBAR_ACTION_GAP: f32 = 4.0;
const SIDEBAR_ACTION_STEP: f32 = SIDEBAR_ACTION_SIZE + SIDEBAR_ACTION_GAP;

const SIDEBAR_URL_BAR: &str = "kit-sidebar-url-bar";

/// The sidebar's address capsule: a recessed frosted well sitting at
/// the top of the sidebar directly beneath the traffic lights, holding the
/// site's lock/marker, the truncated host (or placeholder when empty),
/// pinned extensions, a Copy URL button and the Site settings sliders.
pub struct SidebarUrlBar {
    actions: Vec<PinnedAction>,
    pin_hover_group: &'static str,
    theme: Theme,
    shown: String,
    placeholder: String,
    marker: Option<SiteMarker>,
    page_info: Option<AnchorHandler>,
    on_press: Option<Handler>,
    on_copy: Option<Handler>,
    site: Option<(bool, Handler)>,
    loading: bool,
    copied: Option<f32>,
}

pub fn sidebar_url_bar(cx: &impl Themed, shown: impl Into<String>) -> SidebarUrlBar {
    SidebarUrlBar {
        theme: cx.kit_theme().clone(),
        actions: Vec::new(),
        pin_hover_group: SIDEBAR_URL_BAR,
        shown: shown.into(),
        placeholder: "Search or enter URL...".to_string(),
        marker: None,
        page_info: None,
        on_press: None,
        on_copy: None,
        site: None,
        loading: false,
        copied: None,
    }
}

impl SidebarUrlBar {
    /// Reveal pinned actions on hover, by default over the address capsule.
    /// Keep room for the host and fixed controls. Overflow stays available
    /// from Site settings.
    pub fn pinned_actions(mut self, width: f32, actions: impl Iterator<Item = PinnedAction>) -> Self {
        let controls = usize::from(self.marker.is_some() || self.shown.is_empty())
            + usize::from(self.on_copy.is_some()) + usize::from(self.site.is_some());
        let available = width - 12.0 - controls as f32 * SIDEBAR_ACTION_STEP;
        // Keep one action even in a 200pt sidebar, with a 68pt host label.
        let count = ((available - 88.0) / SIDEBAR_ACTION_STEP).floor() as usize;
        let first = usize::from(available >= 68.0 + SIDEBAR_ACTION_STEP);
        self.actions = actions.take(count.max(first)).collect();
        self
    }

    /// Reveal the pins and clear space in the address while this ancestor
    /// hover group is active.
    pub fn pin_hover_group(mut self, group: &'static str) -> Self {
        self.pin_hover_group = group;
        self
    }

    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }

    pub fn marker(mut self, marker: Option<SiteMarker>) -> Self {
        self.marker = marker;
        self
    }

    pub fn on_page_info(mut self, handler: impl Fn(&mut Act, [f32; 4]) + 'static) -> Self {
        self.page_info = Some(Rc::new(handler));
        self
    }

    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    pub fn on_copy(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_copy = Some(Rc::new(handler));
        self
    }

    /// The Site settings button at the trailing end inside the
    /// capsule (`open` highlights it while the site menu popover is visible).
    pub fn site_menu(mut self, open: bool, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.site = Some((open, Rc::new(handler)));
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Cross-fades the capsule to a centered "Copied" confirmation on copy.
    pub fn copied(mut self, cx: &mut Cx, at: Option<f64>) -> Self {
        let now = cx.now();
        let reduced = cx.reduced_motion();
        let t = at.map(|at| now - at).filter(|t| (0.0..COPIED_HOLD + COPIED_OUT).contains(t));
        cx.animate_while(t.is_some());
        self.copied = t.map(|t| if reduced { 1.0 } else { transient_turn(t, COPIED_HOLD) });
        self
    }
}

impl From<SidebarUrlBar> for El {
    fn from(p: SidebarUrlBar) -> El {
        let g = glaze(&p.theme);
        let content = p.copied.map_or(1.0, |turn| 1.0 - turn);
        let empty = p.shown.is_empty();
        let mut inner = row()
            .inset(0.0)
            .padding_sides([7.0, 0.0, 5.0, 0.0])
            .gap(SIDEBAR_ACTION_GAP)
            .align(Align::Center);

        if let Some(marker) = p.marker {
            let ink = if matches!(marker, SiteMarker::Dangerous | SiteMarker::NotSecure) {
                Ink::Primary
            } else {
                Ink::Quiet
            };
            let tip_theme = p.theme.clone();
            let tip_text = match marker.label() {
                Some(warn) => format!("{warn} — Site information"),
                None => "Site information".to_string(),
            };
            let mut chip = row()
                .key("marker")
                .size(SIDEBAR_ACTION_SIZE, SIDEBAR_ACTION_SIZE)
                .radius(5.0)
                .squircle()
                .align(Align::Center)
                .justify(Justify::Center)
                .opacity(content)
                .child(mark(marker.glyph(), 14.5, ink));
            if let Some(info) = p.page_info {
                const SIDE: f32 = 22.0;
                let info_keys = info.clone();
                chip = chip
                    .fill(Paint::Clear)
                    .hover(move |s| s.fill(g.row_hover))
                    .pressed(|s| s.fill(Tok::Press))
                    .press_scale(0.94)
                    .animate_look(motion::SNAPPY)
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label("Site information")
                    .tooltip(move || crate::tooltip(&tip_theme, tip_text.clone()).layer(Place::TOOLTIP))
                    .focusable()
                    .on_press_down(move |act| {
                        if let Some((x, y)) = act.pressed_at() {
                            info(act, [(x - SIDE / 2.0).round(), (y - SIDE / 2.0).round(), SIDE, SIDE]);
                        }
                    })
                    .on_press(move |act| {
                        if !act.by_pointer() {
                            info_keys(act, [0.0, 0.0, SIDE, SIDE]);
                        }
                    });
            }
            inner = inner.child(chip);
        } else if empty {
            inner = inner.child(
                row()
                    .size(SIDEBAR_ACTION_SIZE, SIDEBAR_ACTION_SIZE)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .opacity(content)
                    .decorative()
                    .child(mark(Glyph::Search, 14.0, Ink::Faint)),
            );
        }

        let (ink, hover_ink) = if empty { (Ink::Faint, Ink::Quiet) } else { (Ink::Quiet, Ink::Primary) };
        let label = text(if empty { p.placeholder } else { p.shown.clone() })
            .key("shown")
            .grow()
            .min_width(0.0)
            .font_size(12.0)
            .weight(if empty { 400.0 } else { 500.0 })
            .ink(ink)
            .opacity(content);
        if p.actions.is_empty() {
            inner = inner.child(label.truncate().group_hover(SIDEBAR_URL_BAR, move |s| s.ink(hover_ink)));
        } else {
            // Float the pins over the end of the host, like a tab's close
            // button. At rest the host can use the full width of the slot.
            let clearance = p.actions.len() as f32 * SIDEBAR_ACTION_STEP;
            let label = label.fade_end(16.0).group_hover(p.pin_hover_group, move |s| {
                s.ink(hover_ink).fade_end_inset(16.0, clearance)
            });
            // Give the group the reveal so each button keeps its own hover wash.
            let mut pins = row()
                .key("sidebar-pins")
                .right(0.0)
                .top(0.0)
                .bottom(0.0)
                .align(Align::Center)
                .gap(SIDEBAR_ACTION_GAP)
                .opacity(0.0)
                .group_hover(p.pin_hover_group, |s| s.opacity(1.0))
                .animate_look(motion::SNAPPY);
            for (i, action) in p.actions.into_iter().enumerate() {
                pins = pins.child(pinned_button(&p.theme, i, action, SIDEBAR_ACTION_SIZE).opacity(content));
            }
            inner = inner.child(row().grow().min_width(0.0).fill_height().align(Align::Center).child(label).child(pins));
        }

        if let Some(copy) = p.on_copy {
            let copy_theme = p.theme.clone();
            let copy_down = copy.clone();
            inner = inner.child(
                row()
                    .key("copy")
                    .size(SIDEBAR_ACTION_SIZE, SIDEBAR_ACTION_SIZE)
                    .radius(5.0)
                    .squircle()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(Paint::Clear)
                    .hover(move |s| s.fill(g.row_hover))
                    .pressed(|s| s.fill(Tok::Press))
                    .press_scale(0.94)
                    .animate_look(motion::SNAPPY)
                    .role(Role::Button)
                    .label("Copy link")
                    .tooltip(move || crate::tooltip_with_keys(&copy_theme, "Copy link", &["⇧", "⌘", "C"]).layer(Place::TOOLTIP))
                    .focusable()
                    .cursor(Cursor::Pointer)
                    .on_press_down(move |act| copy_down(act))
                    .on_press(move |act| {
                        if !act.by_pointer() {
                            copy(act);
                        }
                    })
                    .child(mark(Glyph::Link, 14.5, Ink::Quiet).opacity(content)),
            );
        }

        if let Some((open, handler)) = p.site {
            let site_theme = p.theme.clone();
            let down = handler.clone();
            inner = inner.child(
                row()
                    .key("site-settings")
                    .size(SIDEBAR_ACTION_SIZE, SIDEBAR_ACTION_SIZE)
                    .radius(5.0)
                    .squircle()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(if open { g.tile_hover } else { Paint::Clear })
                    .hover(move |s| s.fill(g.row_hover))
                    .pressed(|s| s.fill(Tok::Press))
                    .press_scale(0.94)
                    .animate_look(motion::SNAPPY)
                    .role(Role::Button)
                    .label("Site settings")
                    .expanded(open)
                    .tooltip(move || crate::tooltip(&site_theme, "Site options & extensions").layer(Place::TOOLTIP))
                    .focusable()
                    .cursor(Cursor::Pointer)
                    .on_press_down(move |act| down(act))
                    .on_press(move |act| {
                        if !act.by_pointer() {
                            handler(act);
                        }
                    })
                    .child(mark(Glyph::Sliders, 16.0, if open { Ink::Primary } else { Ink::Quiet }).opacity(content)),
            );
        }

        let mut shell = stack()
            .fill_width()
            .height(SIDEBAR_URL_BAR_HEIGHT)
            .radius(10.0)
            .squircle()
            .clip()
            .fill(g.well)
            .hairline(g.rule)
            .border_place(BorderPlace::Inside)
            .hover(move |s| s.fill(g.well_hover))
            .pressed(move |s| s.fill(g.row_press))
            .press_scale(0.985)
            .animate_look(motion::SNAPPY)
            .group(SIDEBAR_URL_BAR)
            .role(Role::TextField)
            .label("Address")
            .value(p.shown)
            .focusable()
            .cursor(Cursor::Pointer)
            .child(inner);

        if let Some(marker) = p.marker {
            shell = shell.description(marker.says());
        }

        if let Some(turn) = p.copied {
            let rise = 3.0 * (1.0 - turn);
            shell = shell.child(
                row()
                    .key("copied")
                    .left(0.0)
                    .right(0.0)
                    .top(rise)
                    .bottom(-rise)
                    .gap(5.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .opacity(turn)
                    .pass_through()
                    .decorative()
                    .child(mark(Glyph::Check, 13.0, Ink::Primary))
                    .child(text("Copied").font_size(11.5).weight(500.0).ink(Ink::Primary)),
            );
        }

        if let Some(press) = p.on_press {
            shell = shell.on_press_through(move |act| press(act));
        }
        shell
    }
}

/// The window's gutter around the page card (top, right and bottom).
/// The card's top edge sits this far below the
/// window's top, so it rises above the sidebar's favorites.
pub const WINDOW_INSET: f32 = 8.0;

/// The toolbar row at the top of the page card, and the sidebar's
/// traffic-light row beside it: one height, one centre line. With the
/// 8-point gutter above this 36-point row, the page starts 44 points below
/// the window's top and the toolbar's glyphs are centred 26 down.
pub const TOOLBAR_HEIGHT: f32 = 36.0;

/// The line every window control is centred on, in points below the
/// window's top: the traffic lights, the sidebar toggle, the navigation
/// glyphs, the address and the toolbar buttons. Put the system's buttons
/// on it (`Window::traffic_lights_centered(TRAFFIC_LIGHTS_X, CONTROL_AXIS)`
/// in the shell).
pub const CONTROL_AXIS: f32 = WINDOW_INSET + TOOLBAR_HEIGHT / 2.0;

/// Where the close button's left edge goes, in points from the window's
/// left: its dot lines up with the sidebar's favorites.
pub const TRAFFIC_LIGHTS_X: f32 = 7.0;

/// The page card's corner radius.
pub const CARD_RADIUS: f32 = 10.0;

/// The page's own color, which the card's toolbar row shares: web content,
/// opaque (near-black on dark themes, white on light ones), so the
/// translucent frame around it reads as depth.
pub fn page_fill(theme: &impl Themed) -> Paint {
    let t = theme.kit_theme();
    if t.dark { Paint::Raw(Oklch::new(0.13, 0.004, t.seed().h_deg), 1.0) } else { Paint::Raw(Oklch::new(0.995, 0.0, 0.0), 1.0) }
}

/// The plate an empty space's strip is:
/// the frame's own colour with a tenth of white in it, at the frame's
/// cover, so it reads as a lighter plate on the frame, not a page.
pub fn page_plate(theme: &impl Themed) -> Paint {
    let t = theme.kit_theme();
    let (r, g, b) = t.surface.to_srgb();
    let cover = if t.dark { 1.0 - 0.82 * 0.46 } else { 1.0 - 0.6 * 0.46 };
    Paint::Raw(Oklch::from_srgb(r * 0.9 + 0.1, g * 0.9 + 0.1, b * 0.9 + 0.1), cover)
}

/// The toolbar row the page card wears at its top: back, forward (each
/// enabled only when the app says there is somewhere to go) and reload
/// (stop while loading) at the start, the address centred on the card,
/// and the app's toolbar buttons (extensions, split, menu) at the end. All
/// of it is centred on [`CONTROL_AXIS`] when the card sits at the window's
/// top. Its bare space moves the window. Give it to a [`page_card`]; on its
/// own (as in a gallery) it is the bare row over the loading gutter.
pub struct TopBar {
    theme: Theme,
    strip_theme: Option<(Theme, f32)>,
    back: Option<Handler>,
    back_hold: Option<MenuHandler>,
    forward_hold: Option<MenuHandler>,
    forward: Option<Handler>,
    loading: bool,
    reload: Option<Handler>,
    stop: Option<Handler>,
    address: Option<El>,
    site: Option<(bool, Handler)>,
    leading: Vec<El>,
    trailing: Vec<El>,
    zoom: Option<(i32, Handler)>,
    actions: Vec<PinnedAction>,
    notice: Option<(String, f64)>,
    surface: StripSurface,
    recede: f32,
    reload_pulse: u64,
    live: Option<Live>,
    inert_gutter: bool,
}

/// What the bar's strip is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StripSurface {
    /// A page: the strip wears the page's own colour.
    #[default]
    Page,
    /// An empty space (Landing): the strip is the frame's lightened plate,
    /// and with no page to name, reload, the address and Site settings are
    /// gone (Landing's own field is where to type).
    Landing,
    /// A new space being drafted: no strip at all, only the gutter, and no
    /// page feedback (no glint, no notice of the page's).
    Draft,
}

/// An extension's action pinned to the bar, just before Site settings.
pub struct PinnedAction {
    title: String,
    icon: Option<Bitmap>,
    badge: String,
    run: Rc<dyn Fn(&mut Act, f32)>,
    menu: Option<Handler>,
    menu_press: MenuPress,
}

/// A pinned action named `title`. Pressing it runs `run(act, right)` as the
/// button goes down, `right` being where its popup's right edge goes (in
/// surface points); the bar does not
/// hear that press.
pub fn pinned_action(title: impl Into<String>, run: impl Fn(&mut Act, f32) + 'static) -> PinnedAction {
    PinnedAction { title: title.into(), icon: None, badge: String::new(), run: Rc::new(run), menu: None, menu_press: MenuPress::TakenDown }
}

impl PinnedAction {
    /// Its own icon (a puzzle piece without one).
    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// The count or word the extension shows on it ("3"); none when empty.
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = badge.into();
        self
    }

    /// A secondary press: the extension's menu.
    pub fn on_context_menu(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.menu = Some(Rc::new(handler));
        self
    }

    /// How its menu press answers the host: by default, the
    /// down taken and the release left.
    pub fn menu_press(mut self, answer: MenuPress) -> Self {
        self.menu_press = answer;
        self
    }
}

pub fn top_bar(cx: &impl Themed) -> TopBar {
    TopBar {
        theme: cx.kit_theme().clone(),
        strip_theme: None,
        back: None,
        back_hold: None,
        forward_hold: None,
        forward: None,
        loading: false,
        reload: None,
        stop: None,
        address: None,
        site: None,
        leading: Vec::new(),
        trailing: Vec::new(),
        zoom: None,
        actions: Vec::new(),
        notice: None,
        surface: StripSurface::Page,
        recede: 0.0,
        reload_pulse: 0,
        live: None,
        inert_gutter: false,
    }
}

impl TopBar {
    /// Override the theme and Oklab lightness the strip row paints against
    /// (leaving the loading gutter above it in the window frame's theme), for
    /// a page whose own background color differs from the frame's polarity.
    /// The gutter above the strip still shows the loading glint but takes
    /// no input and does not move the window: a bar standing inside a card
    /// stack (a stacked split's lower pane), whose gutter is the gap a
    /// divider owns.
    pub fn inert_gutter(mut self) -> Self {
        self.inert_gutter = true;
        self
    }

    pub fn strip_theme(mut self, theme: &Theme, surface_l: f32) -> Self {
        self.strip_theme = Some((theme.clone(), surface_l.clamp(0.0, 1.0)));
        self
    }

    /// Back is possible: pressing it calls `handler`. Without this the
    /// button is shown disabled.
    pub fn on_back(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.back = Some(Rc::new(handler));
        self
    }

    pub fn on_back_hold(mut self, handler: impl Fn(&mut Act, MenuAnchor) + 'static) -> Self {
        self.back_hold = Some(Rc::new(handler));
        self
    }

    pub fn on_forward_hold(mut self, handler: impl Fn(&mut Act, MenuAnchor) + 'static) -> Self {
        self.forward_hold = Some(Rc::new(handler));
        self
    }

    pub fn on_forward(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.forward = Some(Rc::new(handler));
        self
    }

    /// The page is loading: the glint runs in the gutter over the card and
    /// reload stops instead.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Incrementing this counter (e.g. on `⌘R` / `⌘⇧R` or View -> Reload)
    /// triggers a short clockwise flick without a pointer hold.
    pub fn reload_pulse(mut self, pulse: u64) -> Self {
        self.reload_pulse = pulse;
        self
    }

    pub fn on_reload(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.reload = Some(Rc::new(handler));
        self
    }

    pub fn on_stop(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.stop = Some(Rc::new(handler));
        self
    }

    /// What sits in the middle: a [`url_pill`].
    pub fn address(mut self, address: impl Into<El>) -> Self {
        self.address = Some(address.into());
        self
    }

    /// The "Site settings" button after the address, `open` while its
    /// menu is: it acts as the button goes down, and shows held while
    /// open.
    pub fn site_settings(mut self, open: bool, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.site = Some((open, Rc::new(handler)));
        self
    }

    /// Before the navigation buttons (a sidebar toggle while the sidebar
    /// is hidden).
    pub fn leading(mut self, child: impl Into<El>) -> Self {
        self.leading.push(child.into());
        self
    }

    /// At the end ([`toolbar_button`]s: extensions, split, the menu).
    pub fn trailing(mut self, child: impl Into<El>) -> Self {
        self.trailing.push(child.into());
        self
    }

    /// The page's zoom, in percent: shown (only when not 100) as a chip
    /// first in the end cluster, "Zoom 150%, reset"; pressing it resets.
    pub fn zoom(mut self, percent: i32, on_reset: impl Fn(&mut Act) + 'static) -> Self {
        self.zoom = Some((percent, Rc::new(on_reset)));
        self
    }

    /// An extension's pinned action, after the zoom chip and before Site
    /// settings (in the order given).
    pub fn pinned(mut self, action: PinnedAction) -> Self {
        self.actions.push(action);
        self
    }

    /// A notice from the app (a refusal), posted at host time `at`: a glass
    /// pill at the card's top right, just under the strip, rising 6 points
    /// in over 160 ms, held to 5.9 s, gone over 100 ms;
    /// under Reduce Motion it shows in place at once and
    /// goes as a cut. It shows over a draft too.
    pub fn notice(mut self, text: impl Into<String>, at: Option<f64>) -> Self {
        self.notice = at.map(|at| (text.into(), at));
        self
    }

    /// What the strip is over: a page, an empty space, or a draft.
    pub fn surface(mut self, surface: StripSurface) -> Self {
        self.surface = surface;
        self
    }

    /// How far a Peek has receded the window, 0..1: the strip drops 9
    /// points with it and its controls fade out (the Peek's own stand over
    /// them); the address's words and the gutter stay put.
    pub fn recede(mut self, recede: f32) -> Self {
        self.recede = if recede.is_finite() { recede.clamp(0.0, 1.0) } else { 0.0 };
        self
    }

    /// The bar's motions, read from the clock (call it last, once per
    /// scope): the glint waits 150 ms into a load, fades in over 200 and out
    /// over 120 (a still line under Reduce Motion); back and forward act as
    /// the button goes down and lean 1.5 points the way they go while held;
    /// reload winds while held and unwinds on release, and turns to stop only
    /// once a load outlives the twirl. Without it the bar is still (a
    /// gallery's).
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        let now = cx.now();
        let reduced = cx.reduced_motion();
        let loading = self.loading;
        // The bar's own names: `born`; each load, when it began (a turn
        // from idle starts a new one, even during the last one's fade) and
        // when it ended, a load already running at the bar's first build
        // having begun then; and the buttons' leans.
        let (born, track, back, forward) = cx.component("top-bar", |cx| {
            (
                cx.state("born", || now).get(cx),
                cx.state("load", || Rc::new(std::cell::Cell::new(LoadTrack { loading, start: now, end: None }))).get(cx),
                cx.state("back", Nudge::default),
                cx.state("forward", Nudge::default),
            )
        });
        let (lean_back, lean_forward) = (back.get(cx), forward.get(cx));
        let mut t = track.get();
        if loading && !t.loading {
            t = LoadTrack { loading, start: now, end: None };
        } else if !loading && t.loading {
            t = LoadTrack { loading, start: t.start, end: Some(now) };
        }
        track.set(t);
        let idle = (!loading).then(|| t.end.unwrap_or(born));
        let load = if loading { Some(t.start) } else { t.end.filter(|&end| now - end <= GLINT_FADE_OUT).map(|_| t.start) };
        let fading = idle.is_some() && load.is_some();
        // A draft has no page feedback.
        let draft = self.surface == StripSurface::Draft;
        let glint = load.filter(|_| !draft).and_then(|start| glint_pose(now - start, idle.map(|end| now - end), reduced));
        // Under Reduce Motion it shows in place and goes as a cut.
        let notice_end = if reduced { NOTICE_HOLD } else { NOTICE_HOLD + COPIED_OUT };
        let notice = self.notice.as_ref().map(|(_, at)| now - at).filter(|t| (0.0..notice_end).contains(t));
        // Frames while something moves: the live 4-stage loading animation
        // (breathing -> bloom -> sliding -> exit), the delay under Reduce
        // Motion, and the lean.
        let glint_animating = load.filter(|_| !draft).is_some_and(|start| {
            let dt = now - start;
            if reduced { self.loading && dt <= GLINT_DELAY } else { self.loading || fading }
        });
        cx.animate_while(glint_animating || notice.is_some() || !lean_back.settled(now) || !lean_forward.settled(now));
        let earliest_stop = load.filter(|&start| loading && start > born).map(|start| start + RELOAD_TAIL);
        let reload = ReloadMotion::sample(cx, loading, self.reload_pulse, earliest_stop);
        self.live = Some(Live {
            glint,
            reload,
            lean: (lean_back.value(now), lean_forward.value(now)),
            notice: notice.map(|t| {
                if reduced {
                    (1.0, 0.0)
                } else {
                    (transient_turn(t, NOTICE_HOLD), PANEL_RISE * (1.0 - super::ease_out_cubic((t / COPIED_IN) as f32)))
                }
            }),
            back,
            forward,
        });
        self
    }

    /// The loading gutter, the row (none over a draft) and the notice.
    fn parts(self) -> BarParts {
        let t = &self.theme;
        let strip_override = self.strip_theme.clone();
        let s = strip_override.as_ref().map_or(t, |(theme, _)| theme);
        let live = self.live;
        let surface = self.surface;
        // Whether there is a page to name, reload and set up.
        let page_shown = surface == StripSurface::Page;
        let notice = self.notice.as_ref().and_then(|(words, _)| {
            let (opacity, rise) = match &live {
                Some(l) => l.notice?,
                None => (1.0, 0.0),
            };
            Some(notice_pill(t, words.clone(), opacity, rise))
        });
        let nav = |glyph: Glyph, label: &str, key: &str, handler: Option<Handler>| -> ToolbarButton {
            let mut button = toolbar_button(s, glyph, label).key(key.to_string()).enabled(handler.is_some());
            if let Some(h) = handler {
                button = button.on_press(move |act| h(act));
            }
            button
        };
        let reload = match &live {
            Some(l) => l.reload.button(s, self.reload, self.stop),
            None if self.loading => nav(Glyph::Close, "Stop", "reload", self.stop).shortcut(&["⎋"]),
            None => nav(Glyph::Reload, "Reload", "reload", self.reload).shortcut(&["⌘", "R"]),
        };
        let gutter = row().key("gutter").fill_width().height(WINDOW_INSET).align(Align::Center).justify(Justify::Center);
        let mut gutter = if self.inert_gutter { gutter.pass_through() } else { gutter.window_drag() };
        match &live {
            Some(l) => {
                if let Some(pose) = l.glint {
                    gutter = gutter.child(glint_at(pose));
                }
            }
            None if self.loading && surface != StripSurface::Draft => gutter = gutter.child(glint()),
            None => {}
        }
        let mut back = nav(Glyph::Back, "Back", "back", self.back.clone()).shortcut(&["⌘", "←"]);
        let mut forward = nav(Glyph::Forward, "Forward", "forward", self.forward.clone()).shortcut(&["⌘", "→"]);
        back.hold = self.back_hold;
        forward.hold = self.forward_hold;
        if let Some(l) = live {
            // Back and forward: on the press, and leaning while held (not
            // under Reduce Motion, and not from the keyboard).
            let lean = |button: ToolbarButton, handler: Option<Handler>, nudge: State<Nudge>, toward: f32, shift: f32| -> ToolbarButton {
                let Some(h) = handler else { return button };
                let immediate = button.hold.is_none();
                let button = button.glyph_motion(shift, 0.0).on_down(Rc::new(move |act: &mut Act| {
                    if immediate {
                        h(act);
                    }
                    if !act.reduced_motion() {
                        let now = act.now();
                        nudge.update(act, |n| n.retarget(now, toward, LEAN_IN));
                    }
                }));
                button.on_release(Rc::new(move |act: &mut Act| {
                    let now = act.now();
                    if nudge.get(act).to != 0.0 {
                        nudge.update(act, |n| n.retarget(now, 0.0, LEAN_OUT));
                    }
                }))
            };
            back = lean(back, self.back, l.back, -NAV_LEAN, l.lean.0);
            forward = lean(forward, self.forward, l.forward, NAV_LEAN, l.lean.1);
        }
        // The address is centred between the clusters; with no end cluster
        // an invisible three-button mirror holds its place, so an empty right
        // side does not push the address right.
        let site = self.site.filter(|_| page_shown).map(|(open, h)| {
            let keys = h.clone();
            El::from(toolbar_button(s, Glyph::Sliders, "Site settings").key("site-settings").expanded(open).active(open).on_press(move |act| keys(act)).on_down(h))
        });
        let zoom = self.zoom.filter(|(percent, _)| *percent != 100).map(|(percent, reset)| zoom_chip(s, percent, reset));
        let actions: Vec<El> = self.actions.into_iter().enumerate().map(|(i, a)| pinned_button(s, i, a, 28.0)).collect();
        // Equal-flex `start` and `end` wings (`grow().basis(0.0).shrink(0.0)`)
        // keep the address pill dead-centre on the page strip regardless of
        // how many buttons sit on the left vs right, while shrinking `middle`
        // smoothly on narrow windows without ever colliding with either wing.
        let start = row()
            .key("start")
            .grow()
            .basis(0.0)
            .shrink(0.0)
            .gap(2.0)
            .align(Align::Center)
            .justify(Justify::Start)
            .children(self.leading)
            .child(back)
            .child(forward)
            .children(page_shown.then_some(reload))
            // A Peek receding the window fades its controls (its own stand
            // over them).
            .opacity(1.0 - self.recede);
        let end = row()
            .key("end")
            .grow()
            .basis(0.0)
            .shrink(0.0)
            .gap(2.0)
            .align(Align::Center)
            .justify(Justify::End)
            .children(zoom)
            .children(actions)
            .children(site)
            .children(self.trailing)
            .opacity(1.0 - self.recede);
        let address = self.address.filter(|_| page_shown);
        let strip = row()
            .key("toolbar")
            .fill_width()
            .height(TOOLBAR_HEIGHT)
            .padding_xy(TOOLBAR_PAD, 0.0)
            .gap(TOOLBAR_GAP)
            .clip()
            .align(Align::Center)
            .role(Role::Toolbar)
            // What assistive technology calls the window's bar.
            .label("Navigation")
            // Its bare space moves the window, as a title bar's does.
            .window_drag()
            .child(start)
            .child(row().key("middle").min_width(0.0).shrink(1.0).clip().justify(Justify::Center).children(address))
            .child(end)
            // The strip rides the window's recede under a Peek; the gutter
            // above it stays put.
            .margin_sides([0.0, PEEK_RECEDE_INSET * self.recede, 0.0, 0.0]);
        let strip = match strip_override {
            Some((theme, l)) => strip.theme(&theme).ink_band(l, l),
            None => strip,
        };
        BarParts { gutter, strip: (surface != StripSurface::Draft).then_some(strip), notice, surface }
    }
}

/// A top bar's pieces, as its card places them.
struct BarParts {
    gutter: El,
    strip: Option<El>,
    notice: Option<El>,
    surface: StripSurface,
}

/// How far the strip drops as a Peek recedes the window.
pub const PEEK_RECEDE_INSET: f32 = 9.0;
/// How long a notice holds before it goes, and how far it rises in.
const NOTICE_HOLD: f64 = 5.9;
const PANEL_RISE: f32 = 6.0;

/// The zoom chip: the page's zoom, quiet until the pointer is on it; a
/// press resets it as the button goes down (and Enter or Space), leaving
/// the press to the host as the bar's buttons do.
fn zoom_chip(theme: &Theme, percent: i32, reset: Handler) -> El {
    const ZOOM: &str = "kit-zoom-chip";
    let g = glaze(theme);
    let keys = reset.clone();
    row()
        .key("zoom")
        .height(24.0)
        .padding_xy(6.0, 0.0)
        .radius(4.0)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .group(ZOOM)
        .fill(Paint::Clear)
        .hover(move |s| s.fill(g.row_hover))
        .pressed(|s| s.fill(Tok::Press))
        .press_scale(0.94)
        .animate_look(motion::SNAPPY)
        .role(Role::Button)
        .label(format!("Zoom {percent}%, reset"))
        .focusable()
        .cursor(Cursor::Pointer)
        .on_pointer_down(move |act, p| {
            if p.button == Button::Primary && !p.modifiers.ctrl {
                reset(act);
            }
        })
        .on_press_through(move |act| {
            if !act.by_pointer() {
                keys(act);
            }
        })
        .child(text(format!("{percent}%")).font_size(10.0).ink(Ink::Faint).group_hover(ZOOM, |s| s.ink(Ink::Primary)))
}

/// A pinned extension action's button: its icon (or a puzzle piece) and
/// badge; it runs as the button goes down and keeps that press.
fn pinned_button(theme: &Theme, i: usize, a: PinnedAction, size: f32) -> El {
    let g = glaze(theme);
    let run = a.run;
    let mut el = row()
        .key(format!("pinned-{i}"))
        .size(size, size)
        .radius(4.0)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .fill(Paint::Clear)
        .hover(move |s| s.fill(g.row_hover))
        .pressed(|s| s.fill(Tok::Press))
        .press_scale(0.94)
        .animate_look(motion::SNAPPY)
        .role(Role::Button)
        .label(a.title)
        .cursor(Cursor::Pointer)
        .on_press_down(move |act| {
            if let Some((x, _)) = act.pressed_at() {
                run(act, (x + size / 2.0).round());
            }
        })
        .child(match &a.icon {
            Some(icon) => image(icon).size(17.0, 17.0).radius(3.0).decorative(),
            None => mark(Glyph::Puzzle, 15.0, Ink::Quiet),
        });
    if let Some(menu) = a.menu {
        el = el
            .on_context_menu(move |act, _| {
                act.stop();
                menu(act)
            })
            .menu_press(a.menu_press);
    }
    if !a.badge.is_empty() {
        // The badge: red, white semibold words.
        let red = Oklch::from_srgb(0.86, 0.188, 0.14);
        el = el.description(a.badge.clone()).child(
            row()
                .key("badge")
                .right(-2.0)
                .bottom(-1.0)
                .min_width(14.0)
                .height(14.0)
                .padding_xy(2.0, 0.0)
                .radius(7.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .fill(Paint::Raw(red, 1.0))
                .decorative()
                // Solved on the red: white.
                .child(text(a.badge).font_size(9.0).weight(600.0).ink(Ink::Primary)),
        );
    }
    el
}

/// The notice pill: glass at a menu row's height, an info glyph and the
/// words, fully rounded.
fn notice_pill(theme: &Theme, words: String, opacity: f32, rise: f32) -> El {
    row()
        .key("notice")
        .top(TOOLBAR_HEIGHT + 10.0 - rise)
        .right(12.0)
        .height(34.0)
        .padding_xy(14.0, 0.0)
        .gap(4.0)
        .align(Align::Center)
        .radius(17.0)
        .squircle()
        .material(theme, crate::Material::Regular)
        .elevation(theme, 3)
        .opacity(opacity)
        .pass_through()
        .child(mark(Glyph::Info, 13.0, Ink::Quiet))
        .child(text(words).font_size(13.0).ink(Ink::Primary))
}

/// The bar's load, as its motion follows it.
#[derive(Clone, Copy, Default)]
struct LoadTrack {
    loading: bool,
    start: f64,
    end: Option<f64>,
}

/// The space between the card's edge and its first and last buttons.
const TOOLBAR_PAD: f32 = 8.0;
/// Between the nav cluster, the address and the right cluster.
const TOOLBAR_GAP: f32 = 4.0;

// --- Motion -------------------

/// How far a held back or forward glyph leans toward where it goes.
pub const NAV_LEAN: f32 = 1.5;
/// The lean comes in fast and settles back with a little more time.
const LEAN_IN: f64 = 0.090;
const LEAN_OUT: f64 = 0.240;
/// Under Reduce Motion, a load that ends inside this delay shows no line.
pub const GLINT_DELAY: f64 = 0.15;
/// Stage 1: one full inhale-exhale breath of the centered loading pill.
const GLINT_BREATHE_CYCLE: f64 = 1.50;
/// Stage 1 ends after two full breaths (3.0 s) and morphs into the sliding rail.
const GLINT_BREATHE_TOTAL: f64 = GLINT_BREATHE_CYCLE * 2.0;
/// Stage 2a: symmetrical bloom from breathing pill to full sliding rail width.
const GLINT_BLOOM_IN: f64 = 0.35;
/// Stage 2b: initial sweep off the right edge to hand off to Stage 3.
const GLINT_BLOOM_DRAIN: f64 = 0.35;
const GLINT_SLIDE_START: f64 = GLINT_BREATHE_TOTAL + GLINT_BLOOM_IN + GLINT_BLOOM_DRAIN;
/// Stage 3: indeterminate sliding track cycle (pause + grow-in + drain-out).
const GLINT_SWEEP_PAUSE: f64 = 0.35;
const GLINT_SWEEP_GROW: f64 = 0.375;
const GLINT_SWEEP_DRAIN: f64 = 0.375;
const GLINT_SWEEP_CYCLE: f64 = GLINT_SWEEP_PAUSE + GLINT_SWEEP_GROW + GLINT_SWEEP_DRAIN;
/// Stage 4: graceful exit durations (breathing exhale vs sliding contraction).
const GLINT_LEAVE_BREATHE: f64 = 0.32;
const GLINT_FADE_OUT: f64 = 0.42;
/// Geometry of the gutter's loading capsule (points).
const GLINT_BREATHE_MIN_W: f32 = 60.0;
const GLINT_BREATHE_MAX_W: f32 = 68.0;
const GLINT_TRACK_W: f32 = 160.0;
const GLINT_CONTRACT_END_W: f32 = 56.0;
const GLINT_BREATHE_PEAK: f32 = 0.78;
const GLINT_TRACK_ALPHA: f32 = 0.24;
const GLINT_SWEEP_ALPHA: f32 = 0.84;
const GLINT_FINISH_ALPHA: f32 = 0.88;
/// Pointer presses travel farther the longer they last. Keep a short
/// outward stroke even when down and up arrive in a single frame.
const RELOAD_WIND: f64 = 0.150;
const RELOAD_MIN_WIND: f64 = 0.045;
/// Keyboard and menu reloads have no hold interval.
const RELOAD_UP: f64 = 0.066;
const RELOAD_DOWN: f64 = 0.118;
const RELOAD_TAIL: f64 = RELOAD_UP + RELOAD_DOWN;
const RELOAD_PEAK_DEG: f32 = 78.0;
/// Upright settle beat after the flick returns to `0°` before Reload turns to
/// Stop (`×`): about 300 ms in all.
const RELOAD_SETTLE: f64 = 0.116;
/// Total duration from flick start until Reload may transition to Stop (`×`).
pub const RELOAD_SPIN_HOLD: f64 = RELOAD_TAIL + RELOAD_SETTLE;

/// A one-axis motion that can be retargeted mid-flight: it departs from
/// wherever it is, so a press during the last release continues smoothly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Nudge {
    from: f32,
    to: f32,
    at: f64,
    duration: f64,
}

impl Default for Nudge {
    /// At rest, long settled.
    fn default() -> Nudge {
        Nudge { from: 0.0, to: 0.0, at: f64::NEG_INFINITY, duration: 1.0 }
    }
}

impl Nudge {

    fn value(&self, now: f64) -> f32 {
        let t = ((now - self.at) / self.duration).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * super::ease_out_cubic(t)
    }

    fn settled(&self, now: f64) -> bool {
        now - self.at >= self.duration
    }

    fn retarget(&mut self, now: f64, to: f32, duration: f64) {
        *self = Nudge { from: self.value(now), to, at: now, duration };
    }
}

#[derive(Clone, Copy, Default)]
enum Twirl {
    #[default]
    Idle,
    Pointer { start: f64, from: f32, unwind: Option<f64> },
    Pulse(f64),
}

impl Twirl {
    fn held(self) -> bool {
        matches!(self, Self::Pointer { unwind: None, .. })
    }

    fn stop_at(self) -> Option<f64> {
        match self {
            Self::Pointer { unwind: Some(at), .. } => Some(at + RELOAD_DOWN + RELOAD_SETTLE),
            Self::Pulse(at) => Some(at + RELOAD_SPIN_HOLD),
            _ => None,
        }
    }

    /// Clockwise degrees and whether another animation frame is needed.
    fn pose(self, now: f64) -> (f32, bool) {
        match self {
            Self::Idle => (0.0, false),
            Self::Pulse(at) => reload_twirl_angle(now - at).map_or((0.0, false), |angle| (angle, true)),
            Self::Pointer { start, from, unwind } => {
                // Freeze the outward stroke at release, even if the next
                // frame arrives partway through the return.
                let wind_end = unwind.map_or(now, |at| now.min(at));
                let t = ((wind_end - start) / RELOAD_WIND).clamp(0.0, 1.0) as f32;
                let angle = from + (90.0 - from) * (1.0 - (1.0 - t).powi(2));
                if let Some(at) = unwind.filter(|&at| now >= at) {
                    (reload_return(angle, now - at), now - at < RELOAD_DOWN)
                } else {
                    (angle, t < 1.0)
                }
            }
        }
    }
}

fn reload_return(angle: f32, elapsed: f64) -> f32 {
    let u = (elapsed / RELOAD_DOWN).clamp(0.0, 1.0) as f32;
    let ease = if u < 0.5 { 2.0 * u * u } else { 1.0 - (-2.0 * u + 2.0).powi(2) / 2.0 };
    angle * (1.0 - ease)
}

/// Clockwise degrees for a keyboard or menu reload, until settled upright.
pub fn reload_twirl_angle(elapsed: f64) -> Option<f32> {
    if !(0.0..RELOAD_TAIL).contains(&elapsed) {
        return None;
    }
    Some(if elapsed < RELOAD_UP {
        let u = (elapsed / RELOAD_UP) as f32;
        RELOAD_PEAK_DEG * (1.0 - (1.0 - u).powf(2.2))
    } else {
        reload_return(RELOAD_PEAK_DEG, elapsed - RELOAD_UP)
    })
}

/// The same reload gesture in the page toolbar and compact sidebar.
struct ReloadMotion {
    turn: Rc<Cell<Twirl>>,
    angle: f32,
    show_stop: bool,
}

impl ReloadMotion {
    fn sample(cx: &mut Cx, loading: bool, pulse: u64, earliest_stop: Option<f64>) -> Self {
        cx.component("reload", |cx| {
            let now = cx.now();
            let turn = cx.state("turn", || Rc::new(Cell::new(Twirl::Idle))).get(cx);
            let seen = cx.state("pulse", || Rc::new(Cell::new(pulse))).get(cx);
            // Consume the host's echo without restarting the local gesture.
            let current = turn.get();
            if seen.replace(pulse) != pulse && !current.held() && current.stop_at().is_none_or(|at| now >= at) {
                turn.set(Twirl::Pulse(now));
            }
            let gesture = turn.get();
            let reduced = cx.reduced_motion();
            let (angle, moving) = if reduced { (0.0, false) } else { gesture.pose(now) };
            cx.animate_while(moving);
            let stop_at = if reduced { None } else { gesture.stop_at() };
            let can_stop = loading && !gesture.held();
            let wait = stop_at.into_iter().chain(earliest_stop).filter(|&at| can_stop && at > now).reduce(f64::max);
            cx.rebuild_at("stop", wait);
            Self { turn, angle, show_stop: can_stop && wait.is_none() }
        })
    }

    fn button(&self, theme: &Theme, reload: Option<Handler>, stop: Option<Handler>) -> ToolbarButton {
        // The same key keeps focus as Reload becomes Stop.
        if self.show_stop {
            let button = toolbar_button(theme, Glyph::Close, "Stop").key("reload").shortcut(&["⎋"]);
            let Some(stop) = stop else { return button.enabled(false) };
            return button.on_down(stop.clone()).on_press(move |act| stop(act));
        }
        let button = toolbar_button(theme, Glyph::Reload, "Reload").key("reload").shortcut(&["⌘", "R"]).glyph_motion(0.0, self.angle);
        let Some(reload) = reload else { return button.enabled(false) };
        let keys = reload.clone();
        let (key, down, up) = (self.turn.clone(), self.turn.clone(), self.turn.clone());
        button
            .on_press(move |act| {
                if !key.get().held() {
                    key.set(Twirl::Pulse(act.now()));
                    act.request_frame();
                }
                keys(act);
            })
            .on_down(Rc::new(move |act| {
                let start = act.now();
                let from = down.get().pose(start).0;
                down.set(Twirl::Pointer { start, from, unwind: None });
                act.request_frame();
                reload(act);
            }))
            .on_release(Rc::new(move |act| {
                if let Twirl::Pointer { start, from, unwind: None } = up.get() {
                    let unwind = act.now().max(start + RELOAD_MIN_WIND);
                    up.set(Twirl::Pointer { start, from, unwind: Some(unwind) });
                    act.request_frame();
                }
            }))
    }
}

/// Standalone Reload/Stop button for a navigation cluster outside the top bar.
pub fn reload_button(cx: &mut Cx, loading: bool, pulse: u64, reload: impl Fn(&mut Act) + 'static, stop: impl Fn(&mut Act) + 'static) -> ToolbarButton {
    ReloadMotion::sample(cx, loading, pulse, None).button(cx.kit_theme(), Some(Rc::new(reload)), Some(Rc::new(stop)))
}

fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// One instant of the top gutter's 4-stage loading indicator:
/// 1. Breathing pill (`0.0s .. 3.0s`): centered 60..68pt pill, 2 full sine
///    breaths (`1.50s` each) rising smoothly from 0 so even quick loads show a
///    calm whisper breath and smoothly exhale on completion.
/// 2. Bloom morph (`3.0s .. 3.70s`): symmetrical expansion from `60pt -> 160pt`
///    revealing the subtle translucent track, then sweeping off to the right.
/// 3. Indeterminate track loop (`3.70s+`): persistent `160pt` translucent rail
///    with a `1.10s` cycle (`0.35s` pause, `0.375s` grow left->right, `0.375s`
///    drain left->right).
/// 4. Graceful exit (`since_end = Some(end)`):
///    - Ended during breathing: smoothly exhales opacity to 0 over `0.32s`.
///    - Ended during bloom/sliding: flashes full track and contracts
///      symmetrically back toward center (`160pt -> 56pt`) while fading over `0.42s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlintPose {
    pub width: f32,
    pub track_opacity: f32,
    pub fill_start: f32,
    pub fill_end: f32,
    pub fill_opacity: f32,
}

fn glint_active_pose(t: f64) -> GlintPose {
    let t = t.max(0.0);
    if t < GLINT_BREATHE_TOTAL {
        let p = ((t % GLINT_BREATHE_CYCLE) / GLINT_BREATHE_CYCLE) as f32;
        let breath = 0.5 * (1.0 - (p * std::f32::consts::TAU).cos());
        return GlintPose {
            width: GLINT_BREATHE_MIN_W + (GLINT_BREATHE_MAX_W - GLINT_BREATHE_MIN_W) * breath,
            track_opacity: 0.0,
            fill_start: 0.0,
            fill_end: 1.0,
            fill_opacity: GLINT_BREATHE_PEAK * breath,
        };
    }
    let morph_t = t - GLINT_BREATHE_TOTAL;
    if morph_t < GLINT_BLOOM_IN {
        let u = super::ease_out_cubic((morph_t / GLINT_BLOOM_IN) as f32);
        return GlintPose {
            width: GLINT_BREATHE_MIN_W + (GLINT_TRACK_W - GLINT_BREATHE_MIN_W) * u,
            track_opacity: GLINT_TRACK_ALPHA * u,
            fill_start: 0.0,
            fill_end: 1.0,
            fill_opacity: GLINT_SWEEP_ALPHA * u,
        };
    }
    if morph_t < GLINT_BLOOM_IN + GLINT_BLOOM_DRAIN {
        let u = ease_in_out_cubic(((morph_t - GLINT_BLOOM_IN) / GLINT_BLOOM_DRAIN) as f32);
        return GlintPose {
            width: GLINT_TRACK_W,
            track_opacity: GLINT_TRACK_ALPHA,
            fill_start: u,
            fill_end: 1.0,
            fill_opacity: GLINT_SWEEP_ALPHA,
        };
    }
    let c = (t - GLINT_SLIDE_START) % GLINT_SWEEP_CYCLE;
    if c < GLINT_SWEEP_PAUSE {
        GlintPose {
            width: GLINT_TRACK_W,
            track_opacity: GLINT_TRACK_ALPHA,
            fill_start: 0.0,
            fill_end: 0.0,
            fill_opacity: 0.0,
        }
    } else if c < GLINT_SWEEP_PAUSE + GLINT_SWEEP_GROW {
        let u = ease_in_out_cubic(((c - GLINT_SWEEP_PAUSE) / GLINT_SWEEP_GROW) as f32);
        GlintPose {
            width: GLINT_TRACK_W,
            track_opacity: GLINT_TRACK_ALPHA,
            fill_start: 0.0,
            fill_end: u,
            fill_opacity: GLINT_SWEEP_ALPHA,
        }
    } else {
        let u = ease_in_out_cubic(((c - GLINT_SWEEP_PAUSE - GLINT_SWEEP_GROW) / GLINT_SWEEP_DRAIN) as f32);
        GlintPose {
            width: GLINT_TRACK_W,
            track_opacity: GLINT_TRACK_ALPHA,
            fill_start: u,
            fill_end: 1.0,
            fill_opacity: GLINT_SWEEP_ALPHA,
        }
    }
}

/// The loading indicator at `since_start` seconds into a load (and `since_end`
/// after it ended). Returns `None` when completely invisible/settled.
pub(crate) fn glint_pose(since_start: f64, since_end: Option<f64>, reduced: bool) -> Option<GlintPose> {
    if reduced {
        let shown = since_start >= GLINT_DELAY && since_end.is_none();
        return shown.then_some(GlintPose {
            width: 88.0,
            track_opacity: 0.0,
            fill_start: 0.0,
            fill_end: 1.0,
            fill_opacity: 0.40,
        });
    }
    if let Some(end) = since_end {
        let at_end = (since_start - end).max(0.0);
        let snap = glint_active_pose(at_end);
        if at_end < GLINT_BREATHE_TOTAL {
            if snap.fill_opacity < 0.015 || end >= GLINT_LEAVE_BREATHE {
                return None;
            }
            let u = (end / GLINT_LEAVE_BREATHE).clamp(0.0, 1.0) as f32;
            let fade = (1.0 - u).powi(2);
            let opacity = snap.fill_opacity * fade;
            return (opacity > 0.002).then_some(GlintPose {
                width: GLINT_BREATHE_MIN_W + (snap.width - GLINT_BREATHE_MIN_W) * fade,
                track_opacity: 0.0,
                fill_start: 0.0,
                fill_end: 1.0,
                fill_opacity: opacity,
            });
        }
        if end >= GLINT_FADE_OUT {
            return None;
        }
        let u = (end / GLINT_FADE_OUT).clamp(0.0, 1.0) as f32;
        let ease_u = super::ease_out_cubic(u);
        let fade = (1.0 - u).powf(1.8);
        let fill_opacity = GLINT_FINISH_ALPHA * fade;
        let track_opacity = snap.track_opacity * (1.0 - u).powi(2);
        return (fill_opacity > 0.002 || track_opacity > 0.002).then_some(GlintPose {
            width: snap.width + (GLINT_CONTRACT_END_W - snap.width) * ease_u,
            track_opacity,
            fill_start: 0.0,
            fill_end: 1.0,
            fill_opacity,
        });
    }
    let pose = glint_active_pose(since_start);
    (pose.track_opacity > 0.002 || pose.fill_opacity > 0.002).then_some(pose)
}

/// What the clock says the bar shows this build.
struct Live {
    glint: Option<GlintPose>,
    reload: ReloadMotion,
    lean: (f32, f32),
    /// The notice's opacity and how far it still has to rise.
    notice: Option<(f32, f32)>,
    back: State<Nudge>,
    forward: State<Nudge>,
}

/// The 4-stage page-loading capsule centred in the top frame gutter.
fn glint_at(pose: GlintPose) -> El {
    let mut track = stack()
        .key("glint")
        .width(pose.width)
        .height(3.0)
        .radius(1.5)
        .clip()
        .role(Role::ProgressBar)
        .label("Loading");
    if pose.track_opacity > 0.002 {
        track = track.child(
            el().key("glint-track")
                .inset(0.0)
                .radius(1.5)
                .fill(Paint::Ink(Ink::Primary))
                .opacity(pose.track_opacity)
                .decorative(),
        );
    }
    let span = (pose.fill_end - pose.fill_start).clamp(0.0, 1.0);
    let fill_w = pose.width * span;
    if pose.fill_opacity > 0.002 && fill_w > 0.25 {
        track = track.child(
            el().key("glint-fill")
                .left(pose.width * pose.fill_start)
                .top(0.0)
                .width(fill_w)
                .height(3.0)
                .radius(1.5)
                .fill(Paint::Ink(Ink::Primary))
                .opacity(pose.fill_opacity)
                .decorative(),
        );
    }
    track
}

/// The page-loading capsule centred in the 8pt top gutter above the page
/// card (used by both [`TopBar`] and frameless Sidebar URL Bar mode so loading
/// stays at the top of the frame).
pub fn loading_gutter(cx: &mut Cx, loading: bool) -> El {
    let now = cx.now();
    let reduced = cx.reduced_motion();
    let (born, track) = cx.component("loading-gutter", |cx| {
        let born = cx.state("born", || now).get(cx);
        let track = cx.state("load", || Rc::new(std::cell::Cell::new(LoadTrack { loading, start: now, end: None }))).get(cx);
        (born, track)
    });
    let mut t = track.get();
    if loading && !t.loading {
        t = LoadTrack { loading, start: now, end: None };
    } else if !loading && t.loading {
        t = LoadTrack { loading, start: t.start, end: Some(now) };
    }
    track.set(t);
    let idle = (!loading).then(|| t.end.unwrap_or(born));
    let load = if loading { Some(t.start) } else { t.end.filter(|&end| now - end <= GLINT_FADE_OUT).map(|_| t.start) };
    let fading = idle.is_some() && load.is_some();
    let glint = load.and_then(|start| glint_pose(now - start, idle.map(|end| now - end), reduced));
    let animating = load.is_some_and(|start| {
        let dt = now - start;
        if reduced { loading && dt <= GLINT_DELAY } else { loading || fading }
    });
    cx.animate_while(animating);
    let mut gutter = row()
        .key("gutter")
        .fill_width()
        .height(WINDOW_INSET)
        .align(Align::Center)
        .justify(Justify::Center)
        .pass_through();
    if let Some(pose) = glint {
        gutter = gutter.child(glint_at(pose));
    }
    gutter
}

/// Static/gallery fallback loading capsule: a crisp 68×3pt centered pill that
/// gently breathes in and out.
fn glint() -> El {
    row()
        .key("glint")
        .width(GLINT_BREATHE_MAX_W)
        .height(3.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .role(Role::ProgressBar)
        .label("Loading")
        .enter(|e| e.opacity(0.0))
        .exit(|e| e.opacity(0.0))
        .animate(motion::SNAPPY)
        .child(
            el().fill_width()
                .fill_height()
                .radius(1.5)
                .fill(Paint::Ink(Ink::Primary))
                .opacity(GLINT_BREATHE_PEAK)
                .cycle(motion::Cycle::Pulse { period: GLINT_BREATHE_CYCLE as f32, low: 0.25 })
                .decorative(),
        )
}

impl From<TopBar> for El {
    fn from(b: TopBar) -> El {
        let parts = b.parts();
        column().fill_width().child(parts.gutter).children(parts.strip).children(parts.notice)
    }
}

/// The page card, the whole content area as one piece: one opaque
/// card whose top row is the [`top_bar`] and whose page fills the rest,
/// with no seam, strip or second rim between them. It fills what the
/// sidebar leaves, inset [`WINDOW_INSET`] from the window's top, right and
/// bottom, and the gutter above it carries the loading glint and moves the
/// window.
///
/// In a split the toolbar row spans the card and the panes sit
/// side by side under it, an 8-point gap apart (the [`split_divider`]
/// that sits in the gap), the first pane holding the card's bottom-left
/// corner and the last its bottom-right. Panes clip their content to the
/// card. Things that hang under the toolbar (the find bar, a downloads
/// panel) go in a pane, over its page.
pub struct PageCard {
    theme: Theme,
    toolbar: Option<TopBar>,
    panes: Vec<(f32, El)>,
    divider: Option<El>,
}

pub fn page_card(cx: &impl Themed) -> PageCard {
    PageCard { theme: cx.kit_theme().clone(), toolbar: None, panes: Vec::new(), divider: None }
}

impl PageCard {
    pub fn toolbar(mut self, bar: TopBar) -> Self {
        self.toolbar = Some(bar);
        self
    }

    /// A pane, taking `weight` of the width the panes share (as
    /// [`El::grow_by`]).
    pub fn pane(mut self, weight: f32, content: impl Into<El>) -> Self {
        self.panes.push((weight, content.into()));
        self
    }

    /// What goes in the gap between the first two panes: a
    /// [`split_divider`](super::split_divider).
    pub fn divider(mut self, divider: impl Into<El>) -> Self {
        self.divider = Some(divider.into());
        self
    }
}

impl From<PageCard> for El {
    fn from(c: PageCard) -> El {
        let t = &c.theme;
        let fill = page_fill(t);
        let r = CARD_RADIUS;
        let (gutter, strip, notice) = match c.toolbar {
            Some(bar) => {
                let parts = bar.parts();
                // An empty space's strip is the frame's lightened plate.
                let strip_fill = if parts.surface == StripSurface::Landing { page_plate(t) } else { fill.clone() };
                (parts.gutter, parts.strip.map(|strip| strip.fill(strip_fill).radii([r, r, 0.0, 0.0]).squircle()), parts.notice)
            }
            None => (row().key("gutter").fill_width().height(WINDOW_INSET).window_drag(), None, None),
        };
        let top = if strip.is_some() { 0.0 } else { r };
        let n = c.panes.len();
        let mut panes = row().key("panes").grow().fill_width();
        let mut divider = c.divider;
        for (i, (weight, content)) in c.panes.into_iter().enumerate() {
            let (first, last) = (i == 0, i + 1 == n);
            panes = panes.child(
                column()
                    .key(format!("pane-{i}"))
                    .grow_by(weight)
                    .fill_height()
                    .radii([if first { top } else { 0.0 }, if last { top } else { 0.0 }, if last { r } else { 0.0 }, if first { r } else { 0.0 }])
                    .squircle()
                    .clip()
                    .fill(fill.clone())
                    .child(content),
            );
            if first && n > 1 {
                panes = panes.child(divider.take().unwrap_or_else(|| el().width(8.0).decorative()));
            }
        }
        let card = column().key("card").fill_width().fill_height().children(strip).child(panes);
        // The shadow is the whole card's (knocked out under it, so the gap
        // between panes stays clear frame), and the rim of light runs along
        // its top, fading out before the panes' foot.
        let caster = el().key("shadow").fill_width().fill_height().radius(r).squircle().shadows(crate::elevation_shadows(t, 3)).decorative();
        let strength = if t.dark { 0.81 } else { 0.59 };
        let light = if t.dark { 0.30 } else { 0.95 };
        let rim = Gradient::vertical().stop(0.0, Paint::white(light * strength)).stop(0.04, Paint::white(0.15 * light * strength)).stop(0.4, Paint::Clear).stop(1.0, Paint::Clear);
        let edge = el().key("rim").fill_width().fill_height().radius(r).squircle().hairline(rim).border_place(secant::paint::BorderPlace::Inside).decorative().pass_through();
        column()
            .grow()
            .fill_height()
            .padding_sides([0.0, 0.0, WINDOW_INSET, WINDOW_INSET])
            .child(gutter)
            .child(stack().grow().fill_width().child(caster).child(card).child(edge).children(notice))
    }
}

/// The find bar: a field for the words, how many matches and which one
/// is shown ("3 of 12"), previous and next, and close. Enter goes to the
/// next match, Shift-Enter to the previous, Escape closes. It floats over
/// the page's top corner on thick glass.
pub struct FindBar {
    theme: Theme,
    query: State<String>,
    found: Option<(usize, usize)>,
    on_next: Option<Handler>,
    on_previous: Option<Handler>,
    on_close: Option<Handler>,
}

/// A find bar editing `query` (the app reads it to search).
pub fn find_bar(cx: &impl Themed, query: State<String>) -> FindBar {
    FindBar { theme: cx.kit_theme().clone(), query, found: None, on_next: None, on_previous: None, on_close: None }
}

impl FindBar {
    /// Showing match `current` (1-based) of `total`; `total` 0 for none.
    pub fn found(mut self, current: usize, total: usize) -> Self {
        self.found = Some((current, total));
        self
    }

    pub fn on_next(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_next = Some(Rc::new(handler));
        self
    }

    pub fn on_previous(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_previous = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl From<FindBar> for El {
    fn from(f: FindBar) -> El {
        let t = &f.theme;
        let g = glaze(t);
        let noop: Handler = Rc::new(|_| {});
        let (next, previous, close) =
            (f.on_next.unwrap_or_else(|| noop.clone()), f.on_previous.unwrap_or_else(|| noop.clone()), f.on_close.unwrap_or(noop));
        let counted = match f.found {
            Some((_, 0)) => "No matches".to_string(),
            Some((current, total)) => format!("{current} of {total}"),
            None => String::new(),
        };
        let (n, p, c) = (next.clone(), previous.clone(), close.clone());
        let words = field(f.query)
            .key("find-field")
            .grow()
            .height(26.0)
            .padding_xy(8.0, 4.0)
            .radius(7.0)
            .fill(g.well)
            .focus_ring(false)
            .placeholder("Find in page")
            .label("Find in page")
            .on_submit(move |act| n(act))
            .shortcut("shift-enter", move |act| p(act))
            .shortcut("escape", move |act| c(act));
        let button = |glyph: Glyph, label: &str, handler: Handler| -> El {
            toolbar_button(t, glyph, label).key(label.to_lowercase()).on_press(move |act| handler(act)).into()
        };
        row()
            .width(360.0)
            .height(40.0)
            .padding_sides([7.0, 0.0, 5.0, 0.0])
            .gap(4.0)
            .align(Align::Center)
            .radius(12.0)
            .squircle()
            .material(t, Material::Thick)
            .floating(t, 3)
            .role(Role::Search)
            .label("Find in page")
            .child(words)
            .child(text(counted.clone()).key("found").font_size(12.0).ink(Ink::Quiet).padding_xy(6.0, 0.0).role(Role::Status).label(counted))
            .child(button(Glyph::ChevronUp, "Previous match", previous))
            .child(button(Glyph::ChevronDown, "Next match", next))
            .child(button(Glyph::Close, "Close find", close))
    }
}
