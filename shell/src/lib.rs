//! Secant Shell: a window host, so a Secant app or demo is one `cargo run`.
//!
//! ```no_run
//! use secant::prelude::*;
//! use secant_shell::{Translucency, Window};
//!
//! fn app(_: &mut Cx) -> El {
//!     column().padding(24.0).child(text("Hello"))
//! }
//!
//! let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
//! secant_shell::run(Window::new("Depth").size(900.0, 700.0).translucent(Translucency::SystemBlur), theme, app);
//! ```
//!
//! The shell owns what core leaves to the host: windows, the `CAMetalLayer`
//! surface, a display-link clock that stops when nothing animates, resize
//! and backing-scale changes, pointer, scroll and key forwarding, the input
//! method (`NSTextInputClient`), cursors, the clipboard, window drags from
//! bare chrome, light and dark following the system, and translucency.
//!
//! A window can also be a [`panel`](Window::panel): out of sight until it is
//! summoned with a [`Remote`], over the app in front and without taking its
//! place, as a launcher or a palette needs. An ordinary one can be
//! [`hidden`](Window::hidden) until it is asked for the same way, as an
//! app's settings are. One that is
//! [`homing`](Window::homing) can be moved, shows where it came from while
//! it is, and holds on there.
//!
//! * Embedders (a browser) never depend on this crate, and core does not:
//!   it is one host built on core's public API, like any other.
//! * [`Script`] runs a window for agents and tests: frames, input by label,
//!   captures of the on-screen composite, the tree as JSON, then exit.
//! * Backends: AppKit on macOS; [`Shell::headless`] everywhere (offscreen,
//!   no window server). A Windows or Linux backend implements [`Backend`]
//!   and is chosen in [`Shell::run`]; nothing above it changes.

/// The README's examples, compiled with the crate's.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

pub mod args;
mod backend;
mod bench;
#[cfg(target_vendor = "apple")]
mod feed;
mod frames;
#[doc(hidden)]
pub mod gpu_load;
mod home;
mod hud;
mod remote;
mod script;
pub mod stage;
mod window;

#[cfg(target_vendor = "apple")]
pub use feed::Feed;
pub use frames::{FrameReport, ShownSeconds};

/// Why a live run cannot work now: the session's screen is locked, which
/// marks every window occluded, so none gets a drawable.
pub const SCREEN_LOCKED: &str = "the screen is locked; live runs need an unlocked session";

/// Whether the login session's screen is locked (live runs then show no
/// frames; their tests skip, saying [`SCREEN_LOCKED`]).
pub fn screen_locked() -> bool {
    #[cfg(target_os = "macos")]
    return backend::screen_locked();
    #[cfg(not(target_os = "macos"))]
    false
}
pub use remote::Remote;
pub use script::{Captured, Outcome, Script, Step};
pub use window::{AppearanceMode, Host, SystemMaterial, Titlebar, Translucency, Window};

use secant::prelude::*;

/// A window and the `Ui` that draws it.
pub(crate) struct Pane {
    pub(crate) window: Window,
    pub(crate) ui: Ui,
    pub(crate) material: SystemMaterial,
}

/// A platform's way of running windows. One per platform, plus headless.
pub trait Backend {
    fn name(&self) -> &'static str;
    /// Open the windows and run until they close, or the script ends.
    fn run(&mut self, shell: Shell) -> Result<Outcome, String>;
}

/// Windows to open, and optionally a script to drive them.
#[derive(Default)]
pub struct Shell {
    pub(crate) panes: Vec<Pane>,
    pub(crate) script: Option<Script>,
}

/// Whether the person asked for less motion: `SECANT_REDUCE_MOTION=1` (or
/// `0`) when set, else the system's Reduce Motion setting where there is one.
pub fn reduce_motion() -> bool {
    match std::env::var("SECANT_REDUCE_MOTION") {
        Ok(v) => !(v.is_empty() || v == "0" || v.eq_ignore_ascii_case("false")),
        Err(_) => system_reduce_motion(),
    }
}

#[cfg(target_os = "macos")]
fn system_reduce_motion() -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let Some(class) = AnyClass::get(c"NSWorkspace") else { return false };
    // SAFETY: `sharedWorkspace` and `accessibilityDisplayShouldReduceMotion`
    // exist on every macOS Secant runs on, take no arguments, and return an
    // object and a BOOL.
    unsafe {
        let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
        if workspace.is_null() {
            return false;
        }
        msg_send![workspace, accessibilityDisplayShouldReduceMotion]
    }
}

#[cfg(not(target_os = "macos"))]
fn system_reduce_motion() -> bool {
    false
}

/// Whether `SECANT_SHELL=headless` asks every run to be headless.
fn headless_from_env() -> bool {
    std::env::var("SECANT_SHELL").is_ok_and(|v| v.eq_ignore_ascii_case("headless"))
}

impl Shell {
    pub fn new() -> Shell {
        Shell::default()
    }

    /// Add a window drawing `view` in `theme`. A window that holds light or
    /// dark ([`AppearanceMode`]) overrides the theme's appearance; one that
    /// follows the system takes the system's.
    pub fn window(mut self, mut window: Window, theme: ThemeSpec, view: impl Fn(&mut Cx) -> El + 'static) -> Shell {
        let mut theme = theme;
        match window.appearance {
            AppearanceMode::Light => theme.appearance = Appearance::Light,
            AppearanceMode::Dark => theme.appearance = Appearance::Dark,
            AppearanceMode::System => {}
        }
        let mut ui = Ui::new(theme, view);
        ui.set_reduced_motion(reduce_motion());
        if let Some(setup) = window.setup.take() {
            setup(&mut ui);
        }
        let material = window.material;
        self.panes.push(Pane { window, ui, material });
        self
    }

    pub fn script(mut self, script: Script) -> Shell {
        self.script = Some(script);
        self
    }

    /// Run on the offscreen backend whatever the platform.
    pub fn headless(self) -> HeadlessShell {
        HeadlessShell(self)
    }

    /// Open the windows and run. Returns when every window has closed, or
    /// when the script is done; a script's mistakes come back as `Err`
    /// saying what to fix. `SECANT_SHELL=headless` in the environment makes
    /// every run headless.
    pub fn run(self) -> Result<Outcome, String> {
        if self.panes.is_empty() {
            return Err("the shell has no windows to run. Add one with `.window(Window::new(..), theme, view)`.".into());
        }
        if headless_from_env() {
            return backend::headless::HeadlessBackend.run(self);
        }
        backend::platform()?.run(self)
    }
}

/// A [`Shell`] that will run headless.
pub struct HeadlessShell(Shell);

impl HeadlessShell {
    pub fn run(self) -> Result<Outcome, String> {
        if self.0.panes.is_empty() {
            return Err("the shell has no windows to run. Add one with `.window(Window::new(..), theme, view)`.".into());
        }
        backend::headless::HeadlessBackend.run(self.0)
    }
}

/// Open one window and run until it closes. Exits the process with a
/// message if the platform cannot open windows.
pub fn run(window: Window, theme: ThemeSpec, view: impl Fn(&mut Cx) -> El + 'static) {
    if let Err(problem) = Shell::new().window(window, theme, view).run() {
        eprintln!("secant-shell: {problem}");
        std::process::exit(1);
    }
}
