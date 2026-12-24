//! The site menu: the popover behind the top bar's sliders button.
//! Four page keys, the extensions, "this site"'s settings (permissions
//! and cookies, then zoom), and a footer with the connection
//! and Site Settings. Every fact on it is the host's (what it knows of
//! the page it opened on) and every control reports back rather than
//! changing anything itself: a switch moves when the host passes the new
//! state back.
//!
//! The panel hangs from a beak pointing at its button. Its glass (the
//! panel, without the beak) is keyed [`SITE_MENU_GLASS`]: a host that
//! draws the blur behind it asks `ui.rect_of_key(SITE_MENU_GLASS)`.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

use super::{Glyph, glaze, loader, mark};
use crate::behave::Popup;
use crate::{Kit, Themed};

type Handler = Rc<dyn Fn(&mut Act)>;
type Named = Rc<dyn Fn(&mut Act, &str)>;

/// The key the panel's glass answers to.
pub const SITE_MENU_GLASS: &str = "site-menu-glass";

/// Popover width: 12pt padding each side, four 65.75pt keys and three 7pt gaps.
pub const SITE_MENU_WIDTH: f32 = 308.0;
const PANEL_W: f32 = SITE_MENU_WIDTH;
const PAD: f32 = 12.0;
const GAP: f32 = 7.0;
/// The panel's corner radius.
pub const POINTED_PANEL_RADIUS: f32 = 10.0;
/// The beak: 18 wide at its base, 9 tall.
const BEAK_HALF: f32 = 9.0;
pub(super) const BEAK_H: f32 = 9.0;
const BEAK_SHOULDER: f32 = 3.0;
/// How far the beak's square reaches under the panel's facing edge.
const BEAK_JOIN: f32 = 2.0;
/// The panel floats three steps up.
const PANEL_LEVEL: u8 = 3;
const KEY_W: f32 = (PANEL_W - 2.0 * PAD - 3.0 * GAP) / 4.0;
const KEY_H: f32 = 36.0;
/// Compact flat frosted tile for extensions and "+".
const EXT_TILE: f32 = 38.0;
/// A key rounds as a favourite tile does.
const KEY_RADIUS: f32 = 8.5;
/// A setting row: two lines beside a disc with comfortable breathing room.
const ROW_H: f32 = 42.0;
/// A row's hover plate reaches this far past the content edge.
const ROW_BLEED: f32 = 6.0;
const DISC: f32 = 28.0;
const FOOTER_H: f32 = 27.0;
const ROW_RADIUS: f32 = 8.0;
/// The knob's travel once the host confirms a flip: 200 ms, eased out.
const TOGGLE: motion::Spring = motion::Spring::new(0.20, 0.0);
const HUE_WARNING: f32 = 72.0;
const HUE_DANGER: f32 = 27.0;
/// macOS's privacy indicators: green for the camera, orange for the mic.
pub const HUE_CAMERA: f32 = 150.0;
pub const HUE_MIC: f32 = 58.0;
/// Arrival: 160 ms on the house ease-out, coming
/// down 6 points from its button.
const ARRIVE: f64 = 0.160;
const RISE: f32 = 6.0;

/// The four page keys, each a command of the browser's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKey {
    CopyLink,
    Find,
    Print,
    DeveloperTools,
}

impl SiteKey {
    pub const ALL: [SiteKey; 4] = [SiteKey::CopyLink, SiteKey::Find, SiteKey::Print, SiteKey::DeveloperTools];

    /// Its key.
    pub fn key(self) -> &'static str {
        match self {
            SiteKey::CopyLink => "site-key-copy-link",
            SiteKey::Find => "site-key-find",
            SiteKey::Print => "site-key-print",
            SiteKey::DeveloperTools => "site-key-inspect",
        }
    }

    /// Its name, on its tooltip and to assistive technology.
    pub fn label(self) -> &'static str {
        match self {
            SiteKey::CopyLink => "Copy Link",
            SiteKey::Find => "Find in Page",
            SiteKey::Print => "Print",
            SiteKey::DeveloperTools => "Developer Tools",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            SiteKey::CopyLink => Glyph::Link,
            SiteKey::Find => Glyph::Search,
            SiteKey::Print => Glyph::Printer,
            SiteKey::DeveloperTools => Glyph::Code,
        }
    }
}

/// The page's security level, as the footer pill reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteSecurity {
    Secure,
    /// "Not secure", in amber.
    Warning,
    /// "Dangerous", in red.
    Dangerous,
    /// Internal pages, files, localhost: no word claiming either.
    Neutral,
}

impl SiteSecurity {
    fn badge(self) -> (Glyph, Option<&'static str>, Option<f32>) {
        match self {
            SiteSecurity::Secure => (Glyph::Lock, Some("Secure"), None),
            SiteSecurity::Warning => (Glyph::ShieldAlert, Some("Not secure"), Some(HUE_WARNING)),
            SiteSecurity::Dangerous => (Glyph::TriangleAlert, Some("Dangerous"), Some(HUE_DANGER)),
            SiteSecurity::Neutral => (Glyph::Info, None, None),
        }
    }
}

/// The zoom stepper's three buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteZoom {
    Out,
    In,
    /// Back to 100% (shown only while zoomed).
    Reset,
}

/// One of the page's extensions, a key in the grid.
#[derive(Clone)]
pub struct SiteExtension {
    id: String,
    title: String,
    icon: Option<Bitmap>,
    badge: String,
    pinned: bool,
    pending: bool,
}

/// An extension key: its id (what the handlers are told) and its title.
pub fn site_extension(id: impl Into<String>, title: impl Into<String>) -> SiteExtension {
    SiteExtension { id: id.into(), title: title.into(), icon: None, badge: String::new(), pinned: false, pending: false }
}

impl SiteExtension {
    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// The badge text the extension set ("3"); empty shows none.
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = badge.into();
        self
    }

    /// Pinned to the toolbar: the pin shows on its corner.
    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Its action is running: the key spins until the popup shows.
    pub fn pending(mut self, pending: bool) -> Self {
        self.pending = pending;
        self
    }
}

/// One "this site" row: a title over its state, beside a disc.
#[derive(Clone)]
pub struct SiteSetting {
    id: String,
    glyph: Glyph,
    title: String,
    state: String,
    in_use: Option<f32>,
    switch: Option<bool>,
}

/// A setting row keyed `id` ("site-permission-0" or "site-cookies", say).
pub fn site_setting(id: impl Into<String>, glyph: Glyph, title: impl Into<String>, state: impl Into<String>) -> SiteSetting {
    SiteSetting { id: id.into(), glyph, title: title.into(), state: state.into(), in_use: None, switch: None }
}

impl SiteSetting {
    /// The page is using it right now: the disc and glyph take this hue
    /// ([`HUE_CAMERA`], [`HUE_MIC`]) and wear a dot.
    pub fn in_use(mut self, hue: f32) -> Self {
        self.in_use = Some(hue);
        self
    }

    /// Settable: the row is a switch showing `on`.
    pub fn switch(mut self, on: bool) -> Self {
        self.switch = Some(on);
        self
    }
}

/// The site menu.
pub struct SiteMenu {
    frost_fallback: bool,
    theme: Theme,
    site: Option<String>,
    extensions: Vec<SiteExtension>,
    settings: Vec<SiteSetting>,
    zoom: i32,
    security: Option<SiteSecurity>,
    tip: Option<f32>,
    visibility: f32,
    on_key: Option<Rc<dyn Fn(&mut Act, SiteKey)>>,
    on_extension: Option<Named>,
    on_extension_menu: Option<Rc<dyn Fn(&mut Act, &str, Pointer)>>,
    on_pin: Option<Named>,
    on_add_extensions: Option<Handler>,
    on_manage: Option<Handler>,
    on_toggle: Option<Named>,
    on_zoom: Option<Rc<dyn Fn(&mut Act, SiteZoom)>>,
    on_security: Option<Handler>,
    on_settings: Option<Handler>,
    on_dismiss: Option<Handler>,
}

pub fn site_menu(cx: &impl Themed) -> SiteMenu {
    SiteMenu {
        theme: cx.kit_theme().clone(),
        frost_fallback: cx.frost_fallback(),
        site: None,
        extensions: Vec::new(),
        settings: Vec::new(),
        zoom: 100,
        security: None,
        tip: None,
        visibility: 1.0,
        on_key: None,
        on_extension: None,
        on_extension_menu: None,
        on_pin: None,
        on_add_extensions: None,
        on_manage: None,
        on_toggle: None,
        on_zoom: None,
        on_security: None,
        on_settings: None,
        on_dismiss: None,
    }
}

impl SiteMenu {
    /// The site the settings are for ("example.com"), their section's
    /// header; "This site" until the host knows.
    pub fn site(mut self, site: impl Into<String>) -> Self {
        let site = site.into();
        self.site = (!site.is_empty()).then_some(site);
        self
    }

    pub fn extension(mut self, extension: SiteExtension) -> Self {
        self.extensions.push(extension);
        self
    }

    pub fn extensions(mut self, extensions: impl IntoIterator<Item = SiteExtension>) -> Self {
        self.extensions.extend(extensions);
        self
    }

    /// A "this site" row, in order; zoom always comes last.
    pub fn setting(mut self, setting: SiteSetting) -> Self {
        self.settings.push(setting);
        self
    }

    pub fn settings(mut self, settings: impl IntoIterator<Item = SiteSetting>) -> Self {
        self.settings.extend(settings);
        self
    }

    /// The page's zoom, in percent (100 by default: "Default").
    pub fn zoom(mut self, percent: i32) -> Self {
        self.zoom = percent;
        self
    }

    /// The host's reading of the connection: the footer pill. Without it
    /// (the host's facts not in yet) there is no pill.
    pub fn security(mut self, security: SiteSecurity) -> Self {
        self.security = Some(security);
        self
    }

    /// Where the beak points, in points from the panel's left edge (the
    /// sliders button's centre); kept clear of the corners. Near the right
    /// corner by default.
    pub fn tip(mut self, x: f32) -> Self {
        self.tip = x.is_finite().then_some(x);
        self
    }

    /// A page key pressed (the host closes the menu and runs the command).
    pub fn on_key(mut self, handler: impl Fn(&mut Act, SiteKey) + 'static) -> Self {
        self.on_key = Some(Rc::new(handler));
        self
    }

    /// An extension's key pressed: run its action (the menu stays up, the
    /// key spinning, until its popup shows).
    pub fn on_extension(mut self, handler: impl Fn(&mut Act, &str) + 'static) -> Self {
        self.on_extension = Some(Rc::new(handler));
        self
    }

    /// A secondary press on an extension's key: its own menu (the host
    /// closes this one first).
    pub fn on_extension_menu(mut self, handler: impl Fn(&mut Act, &str, Pointer) + 'static) -> Self {
        self.on_extension_menu = Some(Rc::new(handler));
        self
    }

    /// The pin on an extension's corner pressed: pin or unpin it.
    pub fn on_pin(mut self, handler: impl Fn(&mut Act, &str) + 'static) -> Self {
        self.on_pin = Some(Rc::new(handler));
        self
    }

    /// The "+" key: where to get more extensions.
    pub fn on_add_extensions(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_add_extensions = Some(Rc::new(handler));
        self
    }

    /// "Manage": the extensions page.
    pub fn on_manage(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_manage = Some(Rc::new(handler));
        self
    }

    /// A setting's switch flipped, by its id: ask the host to change it.
    pub fn on_toggle(mut self, handler: impl Fn(&mut Act, &str) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn on_zoom(mut self, handler: impl Fn(&mut Act, SiteZoom) + 'static) -> Self {
        self.on_zoom = Some(Rc::new(handler));
        self
    }

    /// The connection pill: what the browser knows of the connection.
    pub fn on_security(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_security = Some(Rc::new(handler));
        self
    }

    /// The sliders button opens Site Settings.
    pub fn on_settings(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_settings = Some(Rc::new(handler));
        self
    }

    /// Escape, or a press (either button) outside it: close it.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// The arrival, read from the clock (build the menu only while
    /// it is open, and call this last): it comes down 6 points into place
    /// and fades in over 160 ms, complete at once under Reduce Motion.
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        let now = cx.now();
        let opened = cx.component("site-menu", |cx| cx.state("opened", || now)).get(cx);
        let t = if cx.reduced_motion() { 1.0 } else { ((now - opened) / ARRIVE).min(1.0) };
        cx.animate_while(t < 1.0);
        self.visibility = super::ease_out_cubic(t as f32);
        self
    }

    /// The arrival driven by the host instead of the kit's clock: `progress`
    /// runs 0 (closed) to 1 (open), linear, for a host whose open and close
    /// live elsewhere (an embedder's own animation). Eased and shown exactly
    /// as [`motion`](Self::motion) shows its own; the host owns Reduce
    /// Motion (pass 1). Use one or the other.
    pub fn arrival(mut self, progress: f32) -> Self {
        let t = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 1.0 };
        self.visibility = super::ease_out_cubic(t);
        self
    }
}

/// A signal colour at `hue` that reads on the menu: one lightness per
/// appearance and a fixed share of the gamut, so amber and red weigh the
/// same.
fn signal(theme: &Theme, hue: f32) -> Oklch {
    let l = if theme.dark { 0.80 } else { 0.55 };
    Oklch::new(l, 0.82 * secant::color::gamut_max_chroma(l, hue), hue)
}

/// The window's theme turned to `hue`: what a signal glyph or word is
/// painted in, as its accent ink, so core still solves it for legibility.
fn signal_theme(theme: &Theme, hue: f32) -> Theme {
    let seed = theme.seed();
    let appearance = if theme.dark { Appearance::Dark } else { Appearance::Light };
    Theme::resolve(ThemeSpec { seed: Seed::new(seed.l, 0.82, hue), appearance })
}

/// A pressable control with its own hover group, so its glyph brightens
/// with it alone.
fn control(base: El, key: &str, label: &str, on_press: Handler) -> El {
    base.key(key.to_string())
        .group(key)
        .role(Role::Button)
        .label(label.to_string())
        .focusable()
        .cursor(Cursor::Pointer)
        .align(Align::Center)
        .justify(Justify::Center)
        .on_press(move |act| on_press(act))
}

/// The keys' material: a lit body from `top` to
/// `bottom` in the window's hue, a sculpted rim, and a shadow under it. Hover
/// lifts it lighter; a press sinks it darker and gives.
fn raised(el: El, theme: &Theme, radius: f32) -> El {
    let base = theme.surface;
    let at = move |l: f32| Oklch::new(l.clamp(0.0, 1.0), base.c.min(0.012), base.h_deg);
    let (top, bottom) = if theme.dark {
        // Keep the bottom stop lifted cleanly above the dark glass panel floor
        // (`(base.l + 0.025).clamp(0.18, 0.23)`) so the sculpted gradient stays
        // lush at the crown without melting into the panel at its base.
        let panel_l = (base.l + 0.025).clamp(0.18, 0.23);
        ((panel_l + 0.105).clamp(0.29, 0.34), (panel_l + 0.042).clamp(0.225, 0.275))
    } else {
        (0.995, 0.94)
    };
    let body = move |shift: f32| Gradient::vertical().stop(0.0, Paint::Raw(at(top + shift), 1.0)).stop(1.0, Paint::Raw(at(bottom + shift), 1.0));
    let rim: Fill = if theme.dark {
        // Applied AFTER `.elevation(theme, 1)` so the keycap keeps elevation's
        // soft drop shadow while drawing a subtle all-around light catch-rim
        // instead of elevation's black bottom edge.
        Gradient::vertical()
            .stop(0.0, Paint::white(0.22))
            .stop(0.45, Paint::white(0.09))
            .stop(1.0, Paint::white(0.075))
            .into()
    } else {
        Paint::black(0.13).into()
    };
    el.radius(radius)
        .squircle()
        .fill(body(0.0))
        .elevation(theme, 1)
        .hairline(rim)
        .border_place(BorderPlace::Inside)
        .hover(move |s| s.fill(body(0.03)))
        .press_scale(0.97)
        .pressed(move |s| s.fill(body(-0.04)))
        .animate(motion::STATE_OUT)
}

/// The favourite tile's neutral wash:
/// at rest, and under the pointer.
fn tile_wash(theme: &Theme, hover: bool) -> Paint {
    match (theme.dark, hover) {
        (true, false) => Paint::Raw(Oklch::new(0.94, 0.0, 0.0), 0.16),
        (true, true) => Paint::Raw(Oklch::new(0.94, 0.0, 0.0), 0.23),
        (false, false) => Paint::Raw(Oklch::new(0.25, 0.0, 0.0), 0.11),
        (false, true) => Paint::Raw(Oklch::new(0.25, 0.0, 0.0), 0.16),
    }
}

/// A glyph that brightens while its control (`group`) is hovered.
fn lit_glyph(which: Glyph, size: f32, group: &str) -> El {
    mark(which, size, Ink::Quiet).group_hover(group, |s| s.ink(Ink::Primary))
}

fn with_tip(el: El, theme: &Theme, tip: &str) -> El {
    let (theme, tip) = (theme.clone(), tip.to_string());
    el.tooltip(move || crate::tooltip(&theme, tip.clone()).layer(Place::TOOLTIP))
}

/// One key of the top page-action row.
fn key(theme: &Theme, key: &str, label: &str, on_press: Handler) -> El {
    let el = raised(control(el(), key, label, on_press), theme, KEY_RADIUS).size(KEY_W, KEY_H);
    with_tip(el, theme, label)
}

/// A simple frosted square tile for extensions and "+": no heavy 3D button
/// gradient or shadow, as the sidebar's own tiles have none.
fn extension_tile(theme: &Theme, id: &str, label: &str, on_press: Handler) -> El {
    let g = glaze(theme);
    let tile = control(el(), id, label, on_press)
        .size(EXT_TILE, EXT_TILE)
        .radius(KEY_RADIUS)
        .squircle()
        .fill(g.tile)
        .hairline(g.rule)
        .border_place(BorderPlace::Inside)
        .hover(move |s| s.fill(g.tile_hover))
        .press_scale(0.95)
        .pressed(move |s| s.fill(g.tile_press))
        .animate(motion::STATE_OUT);
    with_tip(tile, theme, label)
}

fn round_button(theme: &Theme, id: &str, label: &str, which: Glyph, size: f32, on_press: Handler) -> El {
    raised(control(el(), id, label, on_press), theme, size / 2.0).size(size, size).child(lit_glyph(which, 13.0, id))
}

/// A quiet inline text action ("Manage", "Reset").
fn text_button(theme: &Theme, id: &str, label: &str, on_press: Handler) -> El {
    let g = glaze(theme);
    control(row(), id, label, on_press)
        .height(22.0)
        .padding_xy(ROW_BLEED, 0.0)
        .radius(ROW_RADIUS)
        .squircle()
        .hover(move |s| s.fill(g.row_hover))
        .press_scale(0.96)
        .pressed(move |s| s.fill(g.row_press))
        .animate(motion::STATE_OUT)
        .child(text(label).font_size(12.0).weight(500.0).ink(Ink::Quiet).group_hover(id, |s| s.ink(Ink::Primary)))
}

fn section_header(title: &str) -> El {
    row().height(16.0).align(Align::Center).child(text(title).font_size(12.0).weight(600.0).ink(Ink::Quiet).truncate())
}

fn section(header: El, content: El) -> El {
    column().fill_width().gap(GAP).child(header).child(content)
}

fn noop() -> Handler {
    Rc::new(|_| {})
}

/// The switch: 30 by 18, its 14-point knob travelling once the host shows
/// the new state; the track lit in the space's accent hue at one lightness
/// (an achromatic accent lights blue), so it holds a white knob.
fn switch(theme: &Theme, on: bool) -> El {
    const W: f32 = 30.0;
    const H: f32 = 18.0;
    const KNOB: f32 = 14.0;
    let accent = theme.accent;
    let hue = if accent.c < 0.03 { 250.0 } else { accent.h_deg };
    let lit = Oklch::new(0.62, 0.85 * secant::color::gamut_max_chroma(0.62, hue), hue);
    let knob = el()
        .key("knob")
        .size(KNOB, KNOB)
        .left(2.0)
        .top((H - KNOB) / 2.0)
        .radius(KNOB / 2.0)
        .fill(Paint::Raw(Oklch::new(1.0, 0.0, 0.0), 1.0))
        .elevation(theme, 1)
        .translate(if on { W - KNOB - 4.0 } else { 0.0 }, 0.0)
        .animate(TOGGLE)
        .decorative();
    stack()
        .size(W, H)
        .radius(H / 2.0)
        .fill(if on { Paint::Raw(lit, 1.0) } else { tile_wash(theme, true) })
        .animate(TOGGLE)
        .decorative()
        .child(knob)
}

impl From<SiteMenu> for El {
    fn from(m: SiteMenu) -> El {
        let t = m.theme.clone();
        let g = glaze(&t);
        let on_key = m.on_key.clone().unwrap_or_else(|| Rc::new(|_, _| {}));

        // The four page keys.
        let mut keys = row().key("keys").gap(GAP);
        for which in SiteKey::ALL {
            let on_key = on_key.clone();
            keys = keys.child(key(&t, which.key(), which.label(), Rc::new(move |act| on_key(act, which))).child(lit_glyph(which.glyph(), 15.5, which.key())));
        }

        // The extensions, then "+", as simple compact frosted tiles.
        let mut grid = row().key("extension-keys").wrap().gap(GAP);
        for ext in &m.extensions {
            let id = ext.id.clone();
            let name = format!("site-ext-{}", ext.id);
            let title = if ext.title.is_empty() { "Extension".to_string() } else { ext.title.clone() };
            let run = m.on_extension.clone();
            let mut k = extension_tile(&t, &name, &title, Rc::new(move |act| {
                if let Some(run) = &run {
                    run(act, &id)
                }
            }));
            if let Some(menu) = m.on_extension_menu.clone() {
                let id = ext.id.clone();
                k = k.on_context_menu(move |act, p| menu(act, &id, p));
            }
            k = if ext.pending {
                k.child(loader(16.0))
            } else if let Some(icon) = &ext.icon {
                k.child(image(icon).size(18.0, 18.0).radius(4.0).squircle().decorative())
            } else {
                k.child(lit_glyph(Glyph::Puzzle, 16.0, &name))
            };
            if !ext.badge.is_empty() {
                k = k.child(crate::badge(&t, ext.badge.clone()).top(2.0).right(2.0));
            }
            // The pin on its corner: shown while pinned, and under the
            // pointer as the way to pin.
            let pinned = ext.pinned;
            let pin_id = ext.id.clone();
            let pin = m.on_pin.clone();
            let pin_press = {
                let (pin, pin_id) = (pin.clone(), pin_id.clone());
                move |act: &mut Act| {
                    if let Some(pin) = &pin {
                        pin(act, &pin_id)
                    }
                }
            };
            let pin_keys = pin_press.clone();
            let mut dot = el()
                .key(format!("site-ext-pin-{}", ext.id))
                .size(15.0, 15.0)
                .bottom(-3.0)
                .right(-3.0)
                .radius(7.5)
                .align(Align::Center)
                .justify(Justify::Center)
                .fill(if pinned { Paint::Raw(Oklch::new(if t.dark { 0.96 } else { 0.22 }, 0.0, 0.0), 1.0) } else { Paint::Tok(Tok::Surface) })
                .elevation(&t, 1)
                .role(Role::Button)
                .label(if pinned { "Unpin" } else { "Pin" })
                .cursor(Cursor::Pointer)
                .on_press_down(move |act| pin_press(act))
                // Assistive technology presses it.
                .on_press(move |act| {
                    if !act.by_pointer() {
                        pin_keys(act)
                    }
                })
                .child(mark(Glyph::Pin, 9.0, if pinned { Ink::Primary } else { Ink::Quiet }));
            if !pinned {
                dot = dot.opacity(0.0).group_hover(&name, |s| s.opacity(1.0));
            }
            grid = grid.child(k.child(dot));
        }
        let add = m.on_add_extensions.clone().unwrap_or_else(noop);
        grid = grid.child(extension_tile(&t, "site-ext-add", "Add Extensions", add).child(lit_glyph(Glyph::Plus, 16.0, "site-ext-add")));
        let manage = text_button(&t, "site-ext-manage", "Manage", m.on_manage.clone().unwrap_or_else(noop)).margin_sides([0.0, 0.0, -ROW_BLEED, 0.0]);
        let extensions = section(
            row().fill_width().height(16.0).align(Align::Center).justify(Justify::Between).child(text("Extensions").font_size(12.0).weight(600.0).ink(Ink::Quiet)).child(manage),
            grid,
        )
        .key("extensions");

        // "This site": the host's rows, then zoom.
        let mut rows = column().key("settings").fill_width().margin_sides([0.0, -(ROW_H - DISC) / 2.0, 0.0, -(ROW_H - DISC) / 2.0]);
        let zoom_state = if m.zoom == 100 { "Default".to_string() } else { format!("{}%", m.zoom) };
        let zoom_row = site_setting("site-zoom", Glyph::ZoomIn, "Zoom", zoom_state);
        for (s, is_zoom) in m.settings.iter().cloned().map(|s| (s, false)).chain(std::iter::once((zoom_row, true))) {
            let ink = s.in_use.map(|hue| signal(&t, hue));
            let mut disc = stack()
                .size(DISC, DISC)
                .radius(DISC / 2.0)
                .fill(ink.map_or(tile_wash(&t, false), |ink| Paint::Raw(ink, 0.16)))
                .child(
                    row().size(DISC, DISC).align(Align::Center).justify(Justify::Center).child(match s.in_use {
                        Some(hue) => mark(s.glyph, 14.0, Ink::Accent).theme(&signal_theme(&t, hue)),
                        None => mark(s.glyph, 14.0, Ink::Primary),
                    }),
                );
            if let Some(ink) = ink {
                disc = disc.child(el().size(8.0, 8.0).top(0.0).right(0.0).radius(4.0).fill(Paint::Raw(ink, 1.0)).border(1.0, Tok::Surface).decorative());
            }
            let words = column()
                .grow()
                .shrink(1.0)
                .min_width(0.0)
                .gap(1.5)
                .child(text(s.title.clone()).font_size(12.5).weight(500.0).line_height(1.26).ink(Ink::Primary).wrap())
                .child(text(s.state.clone()).font_size(11.5).line_height(1.26).ink(Ink::Quiet).wrap());
            let mut line = row()
                .key(s.id.clone())
                .fill_width()
                .min_height(ROW_H)
                .margin_sides([-ROW_BLEED, 0.0, -ROW_BLEED, 0.0])
                .padding_xy(ROW_BLEED, 5.0)
                .gap(10.0)
                .align(Align::Center)
                .radius(ROW_RADIUS)
                .squircle()
                .child(disc)
                .child(words);
            if let Some(on) = s.switch.filter(|_| !is_zoom) {
                let id = s.id.clone();
                let toggle = m.on_toggle.clone();
                line = line
                    .group(&s.id)
                    .role(Role::Switch)
                    .label(s.title.clone())
                    .description(s.state.clone())
                    .selected(on)
                    .focusable()
                    .cursor(Cursor::Pointer)
                    .hover(move |r| r.fill(g.row_hover))
                    .animate(motion::STATE_OUT)
                    .on_press(move |act| {
                        if let Some(toggle) = &toggle {
                            toggle(act, &id)
                        }
                    })
                    .child(switch(&t, on));
            } else {
                line = line.role(Role::Group).label(s.title.clone()).description(s.state.clone());
            }
            if is_zoom {
                let step = |id: &str, label: &str, which: Glyph, z: SiteZoom| {
                    let on_zoom = m.on_zoom.clone();
                    round_button(&t, id, label, which, 22.0, Rc::new(move |act| {
                        if let Some(on_zoom) = &on_zoom {
                            on_zoom(act, z)
                        }
                    }))
                };
                let mut stepper = row().key("zoom").gap(GAP).align(Align::Center).child(step("site-zoom-out", "Zoom Out", Glyph::Minus, SiteZoom::Out));
                if m.zoom != 100 {
                    let on_zoom = m.on_zoom.clone();
                    stepper = stepper.child(text_button(&t, "site-zoom-reset", "Reset", Rc::new(move |act| {
                        if let Some(on_zoom) = &on_zoom {
                            on_zoom(act, SiteZoom::Reset)
                        }
                    })));
                }
                line = line.child(stepper.child(step("site-zoom-in", "Zoom In", Glyph::Plus, SiteZoom::In)));
            }
            rows = rows.child(line);
        }
        let settings = section(section_header(m.site.as_deref().unwrap_or("This site")), rows).key("this-site");

        // The footer: the connection, and Site Settings.
        let mut footer = row().key("footer").fill_width().height(FOOTER_H).align(Align::Center);
        if let Some(security) = m.security {
            let (which, word, hue) = security.badge();
            let glyph_el = mark(which, 13.0, if hue.is_some() { Ink::Accent } else { Ink::Primary });
            let mut pill = raised(control(row(), "site-security", word.unwrap_or("Connection"), m.on_security.clone().unwrap_or_else(noop)), &t, FOOTER_H / 2.0)
                .height(FOOTER_H)
                .padding_xy(if word.is_some() { 11.0 } else { 7.0 }, 0.0)
                .gap(6.0)
                .child(glyph_el);
            if let Some(word) = word {
                pill = pill.child(text(word).font_size(12.0).weight(500.0).ink(if hue.is_some() { Ink::Accent } else { Ink::Primary }));
            }
            // A warning's glyph and word in its hue (amber, red).
            if let Some(hue) = hue {
                pill = pill.theme(&signal_theme(&t, hue));
            }
            footer = footer.child(pill);
        }
        footer = footer.child(el().grow()).child(round_button(&t, "site-settings", "Site Settings", Glyph::Sliders, FOOTER_H, m.on_settings.clone().unwrap_or_else(noop)));

        let panel = column()
            .key(SITE_MENU_GLASS)
            .padding(PAD)
            .gap(12.0)
            .child(keys)
            .child(extensions)
            .child(settings)
            .child(crate::divider(&t))
            .child(footer)
            .role(Role::Dialog).label("Site controls");
        let panel = pointed_panel(&t, PANEL_W, m.tip, m.frost_fallback, panel).key("site-menu");
        let mut menu = Popup::MENU.wrap(panel, m.on_dismiss.clone());
        if m.visibility < 1.0 {
            menu = menu.opacity(m.visibility).translate(0.0, -RISE * (1.0 - m.visibility));
        }
        menu
    }
}

/// A glass panel above its anchor. The tip is measured from the left edge.
/// Keep the panel's own key on its rectangular body for host glass and hit tests.
pub fn panel_above(cx: &impl Themed, width: f32, tip: f32, panel: El) -> El {
    glass_panel(cx.kit_theme(), width, Some(tip), cx.frost_fallback(), panel, true)
}

/// The site menu and toolbar history hang below their anchors.
pub(super) fn pointed_panel(t: &Theme, width: f32, tip: Option<f32>, frost_fallback: bool, panel: El) -> El {
    glass_panel(t, width, tip, frost_fallback, panel, false)
}

fn glass_panel(t: &Theme, width: f32, tip: Option<f32>, frost_fallback: bool, panel: El, above: bool) -> El {
    // The beak: the glass's own, pointing at the button, and one
    // piece with the panel. Its square reaches under the panel's facing
    // edge (its side corners well under it), and the panel, painted
    // after it, glass over glass, replaces that part whole: no seam
    // where they meet, even mid-pixel while the menu rises. Its two
    // edges are lit as the panel's top edge is, and that edge is open
    // across the beak's base, so the rim runs up one side of the beak
    // and down the other with no line across it.
    let reach = BEAK_HALF + BEAK_SHOULDER;
    let (lo, hi) = (POINTED_PANEL_RADIUS + reach, width - POINTED_PANEL_RADIUS - reach);
    let tip = if hi < lo { width * 0.5 } else { tip.unwrap_or(hi).clamp(lo, hi) };
    // At the panel's edge, BEAK_H from the apex, it is 2 *
    // BEAK_HALF wide (45 degree sides, so BEAK_H == BEAK_HALF).
    let half_diagonal = BEAK_H + BEAK_JOIN + 2.0;
    let side = half_diagonal * std::f32::consts::SQRT_2;
    let rim = crate::elevation::floating_rim(t, PANEL_LEVEL);
    let edge = if above { rim.stops.last() } else { rim.stops.first() };
    let lit = edge.map_or(Paint::Clear, |&(_, paint)| paint);
    // One tinted blur for the panel and its pointer. Limit the backdrop's
    // lightness so the same ink works across the sidebar and a white page.
    let (l, band, grain) = if t.dark {
        ((t.surface.l + 0.04).clamp(0.21, 0.26), (0.17, 0.47), 0.055)
    } else {
        (0.97, (0.62, 1.0), 0.015)
    };
    let hue = t.seed().h_deg;
    let chroma = t.surface.c.min(0.85 * secant::color::gamut_max_chroma(l, hue));
    let tint = Paint::Raw(Oklch::new(l, chroma, hue), if frost_fallback { 0.96 } else { 0.48 });
    let glass = Backdrop::blur(18.0).saturate(0.85).lightness(band.0, band.1).refract(2.0).tint(tint);
    let beak = stack().key("beak").size(width, BEAK_H).pass_through().decorative().child(
        stack().key("pointer").size(2.0 * BEAK_HALF, BEAK_H + BEAK_JOIN).left(tip - BEAK_HALF).top(if above { -BEAK_JOIN } else { 0.0 }).clip().child(
            el().size(side, side)
                .left(BEAK_HALF - side / 2.0)
                .top(if above { BEAK_H + BEAK_JOIN - half_diagonal } else { half_diagonal } - side / 2.0)
                .radius(2.0)
                .rotate(45.0)
                .backdrop(glass)
                .grain(grain)
                .hairline(lit),
        ),
    );

    // The panel's rim, in three clipped copies of one frame (so its
    // gradient is the same everywhere): left of the beak, right of it,
    // and between them all but the edge that meets the pointer.
    let (open_l, open_r) = (tip - BEAK_HALF, tip + BEAK_HALF);
    let frame = |left: f32, gap: f32, right: f32| {
        let (top, bottom) = if above { (0.0, gap) } else { (gap, 0.0) };
        stack().left(left).top(top).right(right).bottom(bottom).clip().pass_through().decorative().child(
            el().left(-left)
                .top(-top)
                .right(-right)
                .bottom(-bottom)
                .radius(POINTED_PANEL_RADIUS)
                .squircle()
                .hairline(rim.clone())
                .border_place(BorderPlace::Inside),
        )
    };

    let panel = panel
        .width(width)
        .radius(POINTED_PANEL_RADIUS)
        .squircle()
        .ink_band(0.0, 1.0)
        .backdrop(glass)
        .grain(grain)
        .child(frame(0.0, 0.0, width - open_l))
        .child(frame(open_l, BEAK_JOIN, width - open_r))
        .child(frame(open_r, 0.0, 0.0));
    // The panel's shadow, cast before the beak is drawn: under the beak,
    // not over its base.
    let shadow = el()
        .key("panel-shadow")
        .left(0.0)
        .top(if above { 0.0 } else { BEAK_H })
        .right(0.0)
        .bottom(if above { BEAK_H } else { 0.0 })
        .radius(POINTED_PANEL_RADIUS)
        .squircle()
        .shadows(crate::floating_shadows(t, PANEL_LEVEL))
        .decorative();

    let shell = column().width(width).child(shadow);
    if above {
        shell.child(beak.bottom(0.0)).child(panel.margin_sides([0.0, 0.0, 0.0, BEAK_H]))
    } else {
        shell.child(beak).child(panel)
    }
}
