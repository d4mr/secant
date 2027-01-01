//! What a window is: its size, title bar, translucency and appearance, and
//! the handle hooks get to change it.

use std::rc::Rc;

use secant::{Handled, KeyPress, Ui};

use crate::remote::Remote;

/// What shows through where the app paints nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Translucency {
    /// An opaque window in the theme's surface color.
    #[default]
    None,
    /// The system's blur of what is behind the window (NSVisualEffectView
    /// under a transparent layer), in the window's [`SystemMaterial`].
    SystemBlur,
    /// The newer system glass (NSGlassEffectView) where the OS has it,
    /// detected at run time; elsewhere the same as `SystemBlur`, with a
    /// note on stderr saying so.
    Glass,
}

/// Which system blur: the `NSVisualEffectMaterial` the window's blur uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SystemMaterial {
    Titlebar,
    Menu,
    Popover,
    Sidebar,
    HeaderView,
    Sheet,
    WindowBackground,
    /// The dark, strongly blurred HUD material: the default, and what the
    /// depth demo was tuned over.
    #[default]
    HudWindow,
    FullScreenUi,
    ToolTip,
    ContentBackground,
    UnderWindowBackground,
    UnderPageBackground,
    /// Any `NSVisualEffectMaterial` by number.
    Raw(i64),
}

impl SystemMaterial {
    /// The materials worth cycling through behind an app's own tint.
    pub const CYCLE: [SystemMaterial; 7] = [
        SystemMaterial::HudWindow,
        SystemMaterial::Sidebar,
        SystemMaterial::UnderWindowBackground,
        SystemMaterial::Popover,
        SystemMaterial::Menu,
        SystemMaterial::WindowBackground,
        SystemMaterial::FullScreenUi,
    ];

    /// The `NSVisualEffectMaterial` value.
    pub fn code(self) -> i64 {
        match self {
            SystemMaterial::Titlebar => 3,
            SystemMaterial::Menu => 5,
            SystemMaterial::Popover => 6,
            SystemMaterial::Sidebar => 7,
            SystemMaterial::HeaderView => 10,
            SystemMaterial::Sheet => 11,
            SystemMaterial::WindowBackground => 12,
            SystemMaterial::HudWindow => 13,
            SystemMaterial::FullScreenUi => 15,
            SystemMaterial::ToolTip => 17,
            SystemMaterial::ContentBackground => 18,
            SystemMaterial::UnderWindowBackground => 21,
            SystemMaterial::UnderPageBackground => 22,
            SystemMaterial::Raw(code) => code,
        }
    }

    pub fn name(self) -> String {
        match self {
            SystemMaterial::Titlebar => "titlebar".into(),
            SystemMaterial::Menu => "menu".into(),
            SystemMaterial::Popover => "popover".into(),
            SystemMaterial::Sidebar => "sidebar".into(),
            SystemMaterial::HeaderView => "header".into(),
            SystemMaterial::Sheet => "sheet".into(),
            SystemMaterial::WindowBackground => "window".into(),
            SystemMaterial::HudWindow => "hud".into(),
            SystemMaterial::FullScreenUi => "fullscreen".into(),
            SystemMaterial::ToolTip => "tooltip".into(),
            SystemMaterial::ContentBackground => "content".into(),
            SystemMaterial::UnderWindowBackground => "under-window".into(),
            SystemMaterial::UnderPageBackground => "under-page".into(),
            SystemMaterial::Raw(code) => code.to_string(),
        }
    }

    /// By name (`hud`, `sidebar`, `under-window`, ..) or number.
    pub fn from_name(name: &str) -> Option<SystemMaterial> {
        const NAMED: [SystemMaterial; 13] = [
            SystemMaterial::Titlebar,
            SystemMaterial::Menu,
            SystemMaterial::Popover,
            SystemMaterial::Sidebar,
            SystemMaterial::HeaderView,
            SystemMaterial::Sheet,
            SystemMaterial::WindowBackground,
            SystemMaterial::HudWindow,
            SystemMaterial::FullScreenUi,
            SystemMaterial::ToolTip,
            SystemMaterial::ContentBackground,
            SystemMaterial::UnderWindowBackground,
            SystemMaterial::UnderPageBackground,
        ];
        let name = name.trim().to_lowercase();
        NAMED.into_iter().find(|m| m.name() == name).or_else(|| name.parse().ok().map(SystemMaterial::Raw))
    }

    /// The next material in [`SystemMaterial::CYCLE`].
    pub fn next(self) -> SystemMaterial {
        let at = SystemMaterial::CYCLE.iter().position(|m| *m == self).map_or(0, |i| i + 1);
        SystemMaterial::CYCLE[at % SystemMaterial::CYCLE.len()]
    }
}

/// The title bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Titlebar {
    /// The system's title bar, with the title.
    #[default]
    Standard,
    /// Content runs under a transparent title bar; only the traffic lights
    /// show. The app leaves room for them (about 28 points at the top).
    Transparent,
}

/// Light or dark: follow the system, or hold one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppearanceMode {
    /// Follow the system, switching the theme when it switches.
    #[default]
    System,
    Light,
    Dark,
}

pub(crate) type KeyHook = Rc<dyn Fn(&mut Host, KeyPress) -> Handled>;
pub(crate) type Setup = Box<dyn FnOnce(&mut Ui)>;
pub(crate) type ShowHook = Rc<dyn Fn(&mut Host)>;
pub(crate) type MovedHook = Rc<dyn Fn(&mut Host, (f64, f64))>;
pub(crate) type BenchMotion = Rc<dyn Fn(&mut Ui, f32)>;

/// A window to open.
///
/// ```
/// use secant_shell::{Window, Translucency, Titlebar};
/// let window = Window::new("Depth")
///     .size(900.0, 700.0)
///     .min_size(480.0, 360.0)
///     .titlebar(Titlebar::Transparent)
///     .translucent(Translucency::SystemBlur);
/// # let _ = window;
/// ```
pub struct Window {
    pub(crate) title: String,
    pub(crate) size: (f64, f64),
    pub(crate) min_size: Option<(f64, f64)>,
    pub(crate) resizable: bool,
    pub(crate) translucency: Translucency,
    pub(crate) material: SystemMaterial,
    pub(crate) titlebar: Titlebar,
    /// Where the close button goes: `(x, y, centred)`, `y` its top or,
    /// when `centred`, its centre line.
    pub(crate) traffic_lights: Option<(f64, f64, bool)>,
    pub(crate) appearance: AppearanceMode,
    pub(crate) host_band: Option<fn(bool) -> (f32, f32)>,
    pub(crate) position: Option<(f64, f64)>,
    pub(crate) setup: Option<Setup>,
    pub(crate) on_key: Option<KeyHook>,
    pub(crate) panel: bool,
    pub(crate) hidden: bool,
    pub(crate) remote: Option<Remote>,
    #[cfg(target_vendor = "apple")]
    pub(crate) feeds: Vec<crate::Feed>,
    pub(crate) on_show: Option<ShowHook>,
    pub(crate) on_hide: Option<ShowHook>,
    pub(crate) homing: bool,
    pub(crate) away: (f64, f64),
    pub(crate) on_moved: Option<MovedHook>,
    pub(crate) bench_motion: Option<BenchMotion>,
}

impl Window {
    /// Whether it comes and goes, rather than being there from the start.
    pub(crate) fn summoned(&self) -> bool {
        self.panel || self.hidden
    }

    pub fn new(title: impl Into<String>) -> Window {
        Window {
            title: title.into(),
            size: (800.0, 600.0),
            min_size: None,
            resizable: true,
            translucency: Translucency::None,
            material: SystemMaterial::default(),
            titlebar: Titlebar::Standard,
            traffic_lights: None,
            appearance: AppearanceMode::System,
            host_band: None,
            position: None,
            setup: None,
            on_key: None,
            panel: false,
            hidden: false,
            remote: None,
            #[cfg(target_vendor = "apple")]
            feeds: Vec::new(),
            on_show: None,
            on_hide: None,
            homing: false,
            away: (0.0, 0.0),
            on_moved: None,
            bench_motion: None,
        }
    }

    /// Content size in points.
    pub fn size(mut self, width: f64, height: f64) -> Self {
        self.size = (width.max(1.0), height.max(1.0));
        self
    }

    pub fn min_size(mut self, width: f64, height: f64) -> Self {
        self.min_size = Some((width, height));
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Where the window's top-left goes, in points from the top-left of the
    /// main screen's visible area. Centered when not given.
    pub fn at(mut self, x: f64, y: f64) -> Self {
        self.position = Some((x, y));
        self
    }

    pub fn translucent(mut self, translucency: Translucency) -> Self {
        self.translucency = translucency;
        self
    }

    /// The system blur's material (for `SystemBlur`, and `Glass` where it
    /// falls back).
    pub fn material(mut self, material: SystemMaterial) -> Self {
        self.material = material;
        self
    }

    pub fn titlebar(mut self, titlebar: Titlebar) -> Self {
        self.titlebar = titlebar;
        self
    }

    /// Put the close button's top-left at `(x, y)` points from the window's
    /// top-left, the other two following at the system's spacing.
    pub fn traffic_lights(mut self, x: f64, y: f64) -> Self {
        self.traffic_lights = Some((x, y, false));
        self
    }

    /// Put the close button's left edge at `x` and all three buttons'
    /// centres on the line `y` points below the window's top: for a view
    /// whose controls share that centre line, whatever size the system
    /// draws the buttons at.
    pub fn traffic_lights_centered(mut self, x: f64, y: f64) -> Self {
        self.traffic_lights = Some((x, y, true));
        self
    }

    pub fn appearance(mut self, appearance: AppearanceMode) -> Self {
        self.appearance = appearance;
        self
    }

    /// For translucent windows: the band of Oklab lightness the system's
    /// blur stays inside, for dark (`true`) and light, so inks on `.cut()`
    /// holes are solved against it (`Ui::set_host_backdrop`). Pass a design
    /// system's measurement, like `secant_kit::host_band`. Without one a
    /// translucent window declares the whole range, which is always safe.
    pub fn host_band(mut self, band: fn(bool) -> (f32, f32)) -> Self {
        self.host_band = Some(band);
        self
    }

    /// Run once on the window's `Ui` before the first frame: provide
    /// models, set a clipboard, anything a host does at start.
    pub fn setup(mut self, setup: impl FnOnce(&mut Ui) + 'static) -> Self {
        self.setup = Some(Box::new(setup));
        self
    }

    /// What moves while `SECANT_BENCH=pacing` measures frame pacing: called
    /// before every frame with a phase that goes from 0 to 1 and back each
    /// second (the chrome sets its sidebar's width from it).
    pub fn bench_motion(mut self, motion: impl Fn(&mut Ui, f32) + 'static) -> Self {
        self.bench_motion = Some(Rc::new(motion));
        self
    }

    /// A panel to summon over whatever is in front: a launcher, a command
    /// palette, a picker.
    ///
    /// * It opens out of sight, drawn and ready, and comes up when asked:
    ///   [`Remote::show`], or [`Host::show`] from a hook.
    /// * It takes the keyboard without making its app the active one, so the
    ///   app in front stays in front and has the keyboard back when the
    ///   panel goes.
    /// * It floats over other windows, on whichever space and screen the
    ///   person is, full screen included, and has no title bar.
    /// * It goes when the keyboard goes elsewhere: a click outside it.
    ///
    /// An app with nothing but panels has no Dock icon and no menu bar.
    /// Off macOS, and headless, it is an ordinary window.
    pub fn panel(mut self) -> Self {
        self.panel = true;
        self.resizable = false;
        self.titlebar = Titlebar::Transparent;
        self
    }

    /// An ordinary window that is not there until it is asked for: the
    /// settings of an app that is otherwise a [`panel`](Window::panel) or a
    /// menu bar item.
    ///
    /// * [`Remote::show`], or [`Host::show`] from a hook, opens it, in front
    ///   and with its app the active one. Asked for again, it comes to the
    ///   front.
    /// * Closing it, by its button or by cmd-W, only puts it away. Its state
    ///   is kept, and so is where it was left.
    /// * The app has a Dock icon and a menu bar while one is open, so it is
    ///   found again with cmd-Tab like any window. When the last one goes,
    ///   both go with it, and the app that was in front before is again.
    ///   Cmd-Q puts them away too: the panel is not what it is meant for.
    ///
    /// The shell's run does not wait for one that is away. Headless, it is
    /// an ordinary window.
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    /// Show, hide and close this window from outside its hooks with `remote`.
    pub fn remote(mut self, remote: &Remote) -> Self {
        self.remote = Some(remote.clone());
        self
    }

    /// Take the frames of `feed`, for its picture in this window's view: a
    /// camera, a video. A window can have several.
    #[cfg(target_vendor = "apple")]
    pub fn feed(mut self, feed: &crate::Feed) -> Self {
        self.feeds.push(feed.clone());
        self
    }

    /// Run each time a [`panel`](Window::panel) or a
    /// [`hidden`](Window::hidden) window is about to come up, before its
    /// first frame is drawn: clear the last query, take the focus.
    pub fn on_show(mut self, hook: impl Fn(&mut Host) + 'static) -> Self {
        self.on_show = Some(Rc::new(hook));
        self
    }

    /// Run each time a [`panel`](Window::panel) or a
    /// [`hidden`](Window::hidden) window has gone out of sight, for whatever
    /// reason: asked to, closed, or the keyboard went elsewhere. Put back
    /// here what was taken only while it was up.
    pub fn on_hide(mut self, hook: impl Fn(&mut Host) + 'static) -> Self {
        self.on_hide = Some(Rc::new(hook));
        self
    }

    /// Give the window a home: where it opens, [`at`](Window::at) its
    /// position or a third of the way down the middle of the screen. Moved
    /// by hand (by what the view declares, `El::window_drag`), it
    ///
    /// * shows dashed lines along its home's sides and top, stronger the
    ///   nearer it is, and none far from it;
    /// * takes the last few points home by itself, across and down each on
    ///   its own, with a tap from a trackpad that can give one;
    /// * goes home on a double click (rather than fill the screen), or on
    ///   [`Host::go_home`] or [`Remote::go_home`].
    ///
    /// A [`panel`](Window::panel) comes up again as far from home as it was
    /// left, on whichever screen, and always wholly on it. To keep that
    /// from one run to the next, see [`on_moved`](Window::on_moved).
    pub fn homing(mut self) -> Self {
        self.homing = true;
        self
    }

    /// Start this far from home, in points right and down: what
    /// [`on_moved`](Window::on_moved) gave last time.
    pub fn away(mut self, across: f64, down: f64) -> Self {
        if across.is_finite() && down.is_finite() {
            self.away = (across, down);
        }
        self
    }

    /// Run when a [`homing`](Window::homing) window is let go somewhere
    /// else, or sent home, with how far from home it is now, in points
    /// right and down.
    pub fn on_moved(mut self, hook: impl Fn(&mut Host, (f64, f64)) + 'static) -> Self {
        self.on_moved = Some(Rc::new(hook));
        self
    }

    /// Keys the UI did not use come here, with a handle to the window.
    pub fn on_key(mut self, hook: impl Fn(&mut Host, KeyPress) -> Handled + 'static) -> Self {
        self.on_key = Some(Rc::new(hook));
        self
    }
}

/// What a hook asked the window to do; applied after the hook returns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    Appearance(AppearanceMode),
    Material(SystemMaterial),
    Close,
    /// See [`crate::remote::Ask::Show`].
    Show(Option<f64>),
    Hide,
    GoHome,
}

/// A window, as hooks and scripts see it: its `Ui`, and requests to the
/// window itself, applied when the hook returns.
pub struct Host<'a> {
    pub(crate) ui: &'a mut Ui,
    pub(crate) index: usize,
    pub(crate) dark: bool,
    pub(crate) material: SystemMaterial,
    pub(crate) commands: &'a mut Vec<Command>,
}

impl Host<'_> {
    pub fn ui(&mut self) -> &mut Ui {
        self.ui
    }

    /// Which window, in the order they were added.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Whether the window is showing its dark appearance.
    pub fn dark(&self) -> bool {
        self.dark
    }

    pub fn material(&self) -> SystemMaterial {
        self.material
    }

    /// Switch the system blur's material.
    pub fn set_material(&mut self, material: SystemMaterial) {
        self.material = material;
        self.commands.push(Command::Material(material));
    }

    /// Follow the system, or hold light or dark. The theme follows.
    pub fn set_appearance(&mut self, appearance: AppearanceMode) {
        self.commands.push(Command::Appearance(appearance));
    }

    pub fn close(&mut self) {
        self.commands.push(Command::Close);
    }

    /// Bring a [`panel`](Window::panel) or a [`hidden`](Window::hidden)
    /// window up, with the keyboard.
    pub fn show(&mut self) {
        self.commands.push(Command::Show(None));
    }

    /// Put a [`panel`](Window::panel) or a [`hidden`](Window::hidden) window
    /// out of sight. The keyboard goes back to the app in front.
    pub fn hide(&mut self) {
        self.commands.push(Command::Hide);
    }

    /// Put a [`homing`](Window::homing) window back where it came from.
    pub fn go_home(&mut self) {
        self.commands.push(Command::GoHome);
    }
}

/// A key press: to the UI first, then, if it did not want it, to the
/// window's `on_key` hook. Returns whether anything used it and what the
/// hook asked of the window.
pub(crate) fn route_key(
    ui: &mut Ui,
    window: &Window,
    index: usize,
    dark: bool,
    material: SystemMaterial,
    press: KeyPress,
) -> (Handled, Vec<Command>) {
    let mut commands = Vec::new();
    if ui.input(secant::Input::Key(press)).yes() {
        return (Handled::Yes, commands);
    }
    let Some(hook) = window.on_key.clone() else { return (Handled::No, commands) };
    let mut host = Host { ui, index, dark, material, commands: &mut commands };
    let handled = hook(&mut host, press);
    (handled, commands)
}

/// Run a window's `on_show` hook. Returns what it asked of the window, but
/// for being shown, which it already is.
pub(crate) fn run_on_show(ui: &mut Ui, window: &Window, index: usize, dark: bool, material: SystemMaterial) -> Vec<Command> {
    let mut commands = Vec::new();
    if let Some(hook) = window.on_show.clone() {
        hook(&mut Host { ui, index, dark, material, commands: &mut commands });
    }
    commands.retain(|command| !matches!(command, Command::Show(_)));
    commands
}

/// Run a window's `on_hide` hook. Returns what it asked of the window, but
/// for being hidden, which it already is.
pub(crate) fn run_on_hide(ui: &mut Ui, window: &Window, index: usize, dark: bool, material: SystemMaterial) -> Vec<Command> {
    let mut commands = Vec::new();
    if let Some(hook) = window.on_hide.clone() {
        hook(&mut Host { ui, index, dark, material, commands: &mut commands });
    }
    commands.retain(|command| !matches!(command, Command::Hide));
    commands
}

/// Tell a window's `on_moved` hook. Returns what it asked of the window.
pub(crate) fn run_on_moved(ui: &mut Ui, window: &Window, index: usize, dark: bool, material: SystemMaterial) -> Vec<Command> {
    let mut commands = Vec::new();
    if let Some(hook) = window.on_moved.clone() {
        hook(&mut Host { ui, index, dark, material, commands: &mut commands }, window.away);
    }
    // It has just gone there.
    commands.retain(|command| !matches!(command, Command::GoHome));
    commands
}

/// Set the theme's appearance and the host band to match `dark`.
pub(crate) fn apply_appearance(ui: &mut Ui, window: &Window, dark: bool) {
    let mut spec = ui.theme().spec;
    let appearance = if dark { secant::theme::Appearance::Dark } else { secant::theme::Appearance::Light };
    if spec.appearance != appearance {
        spec.appearance = appearance;
        ui.set_theme(spec);
    }
    if window.translucency != Translucency::None {
        let (lo, hi) = window.host_band.map_or((0.0, 1.0), |band| band(dark));
        ui.set_host_backdrop(lo, hi);
    }
}
