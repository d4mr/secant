//! Scripted runs, for agents and tests: run frames, drive input by label,
//! capture the window and the tree, exit.
//!
//! ```no_run
//! use secant_shell::{Script, Shell, Window};
//! # use secant::prelude::*;
//! # fn app(_: &mut Cx) -> El { el() }
//! # let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, 275.0), appearance: Appearance::Dark };
//! let outcome = Shell::new()
//!     .window(Window::new("Demo"), theme, app)
//!     .script(Script::new().frames(10).click("New tab").settle().capture("out/demo.png").tree("out/demo.json"))
//!     .run()
//!     .unwrap();
//! assert_eq!(outcome.captures.len(), 1);
//! ```

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use secant::{Button, Input, Key, Modifiers, ScrollPhase, Ui};

use crate::window::Host;

type HostFn = Rc<dyn Fn(&mut Host)>;

/// One thing a script does.
#[derive(Clone)]
pub enum Step {
    /// Let this many frames pass.
    Frames(u32),
    /// Run frames until nothing in the target window moves (at most 600).
    Settle,
    /// Later steps act on this window (in the order windows were added).
    Target(usize),
    /// Show only the target window.
    Solo,
    /// Move the target window: `(0, 0)` puts it at the top-left of the main
    /// screen's visible area, `(1, 1)` at the bottom-right.
    Place(f64, f64),
    /// Resize the target window's content to `(width, height)` points, as a
    /// step of a resize by its edge would (the window draws at the new
    /// size at once).
    Resize(f64, f64),
    Hover(String),
    Click(String),
    /// Pointer down on the label, and held.
    Press(String),
    /// Press at a point in the window (points), as a real press would: if
    /// a real one would move the window there, it reaches nothing and is
    /// recorded in [`Outcome::window_moves`].
    PressAt(f32, f32),
    /// Let go of a held press.
    Release,
    /// A click on the label with any button, click count and modifiers
    /// (a secondary click, a double click, a command-click), as the
    /// window's own mouse events deliver it.
    ClickWith { label: String, button: Button, clicks: u8, modifiers: Modifiers },
    /// Move the pointer over the label, `(dx, dy)` from its center.
    MoveOver(String, f32, f32),
    /// One notch of a mouse wheel over the label (`dy` points; positive
    /// scrolls the content down, as a wheel turned towards you).
    Wheel(String, f32),
    /// Text, as an input method commits it.
    Type(String),
    /// An input method's composition, shown but not yet committed.
    Compose(String),
    Key(Key, Modifiers),
    /// A trackpad flick over the label: fingers, then momentum.
    Flick(String, f32),
    /// Anything else, with the window's handle.
    With(HostFn),
    /// Save what is on screen around the target window (the system's blur
    /// of what is behind it included), `margin` points beyond its frame.
    Capture { path: PathBuf, margin: f64 },
    /// Save the target window alone: transparent where it is translucent.
    CaptureWindow(PathBuf),
    /// Save the target window's tree as JSON.
    Tree(PathBuf),
    /// Move the pointer to a point (logical pixels in the window).
    Move(f32, f32),
    /// The pointer leaves the window.
    Leave,
    /// A real-time drag from the label by `(dx, dy)` points over `seconds`:
    /// pointer down, a move every script tick (120 a second), pointer up.
    /// In a [`Script::live`] run on AppKit the events are posted to the
    /// window as the system's own, so they take the real path. With `hold`
    /// it is still down at the end, until [`Step::Release`].
    Drag { label: String, dx: f32, dy: f32, seconds: f32, hold: bool },
    /// Start recording every frame of the region around a label (its rect
    /// now, grown by `pad` = left, top, right, bottom points) into a
    /// contact sheet `columns` wide, read left to right then down.
    Record { label: String, pad: [f32; 4], columns: u32, path: PathBuf },
    /// Stop recording and write the sheet.
    StopRecord,
}

impl std::fmt::Debug for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Step::With(_) => f.write_str("With(..)"),
            Step::Frames(n) => write!(f, "Frames({n})"),
            Step::Settle => f.write_str("Settle"),
            Step::Target(i) => write!(f, "Target({i})"),
            Step::Solo => f.write_str("Solo"),
            Step::Place(x, y) => write!(f, "Place({x}, {y})"),
            Step::Resize(w, h) => write!(f, "Resize({w}, {h})"),
            Step::Hover(l) => write!(f, "Hover({l:?})"),
            Step::Click(l) => write!(f, "Click({l:?})"),
            Step::Press(l) => write!(f, "Press({l:?})"),
            Step::PressAt(x, y) => write!(f, "PressAt({x}, {y})"),
            Step::Release => f.write_str("Release"),
            Step::ClickWith { label, button, clicks, modifiers } => write!(f, "ClickWith({label:?}, {button:?}, {clicks}, {modifiers:?})"),
            Step::MoveOver(l, dx, dy) => write!(f, "MoveOver({l:?}, {dx}, {dy})"),
            Step::Wheel(l, dy) => write!(f, "Wheel({l:?}, {dy})"),
            Step::Type(t) => write!(f, "Type({t:?})"),
            Step::Compose(t) => write!(f, "Compose({t:?})"),
            Step::Key(k, m) => write!(f, "Key({k:?}, {m:?})"),
            Step::Flick(l, dy) => write!(f, "Flick({l:?}, {dy})"),
            Step::Capture { path, margin } => write!(f, "Capture({}, margin {margin})", path.display()),
            Step::CaptureWindow(p) => write!(f, "CaptureWindow({})", p.display()),
            Step::Tree(p) => write!(f, "Tree({})", p.display()),
            Step::Move(x, y) => write!(f, "Move({x}, {y})"),
            Step::Leave => f.write_str("Leave"),
            Step::Drag { label, dx, dy, seconds, hold } => {
                write!(f, "Drag({label:?} by {dx}, {dy} over {seconds} s{})", if *hold { ", held" } else { "" })
            }
            Step::Record { label, path, .. } => write!(f, "Record({label:?} -> {})", path.display()),
            Step::StopRecord => f.write_str("StopRecord"),
        }
    }
}

/// A scripted run.
#[derive(Clone, Debug)]
pub struct Script {
    pub(crate) steps: Vec<Step>,
    pub(crate) stage: bool,
    pub(crate) live: bool,
    pub(crate) timeout: Duration,
    pub(crate) scale: f32,
    pub(crate) onscreen: bool,
}

impl Default for Script {
    fn default() -> Self {
        Script { steps: Vec::new(), stage: false, live: false, timeout: Duration::from_secs(20), scale: 2.0, onscreen: false }
    }
}

impl Script {
    pub fn new() -> Script {
        Script::default()
    }

    pub fn step(mut self, step: Step) -> Self {
        self.steps.push(step);
        self
    }

    /// Bring a colorful stand-in desktop under the windows. Without
    /// screen-recording permission a capture sees only this process's own
    /// windows, so a translucent window would otherwise blur plain
    /// wallpaper or nothing.
    pub fn stage(mut self) -> Self {
        self.stage = true;
        self
    }

    /// Let a windowed run open its windows on the person's real screen.
    /// Off by default: a scripted run's windows go to the off-screen
    /// display named by `SECANT_OFFSCREEN_DISPLAY` (start one with
    /// `tools/vdisplay/ensure.sh`), and without one the run refuses rather
    /// than appear in front of someone's work. Headless runs ignore this.
    pub fn onscreen(mut self, onscreen: bool) -> Self {
        self.onscreen = onscreen;
        self
    }

    /// Give up (with an error) after this long. 20 seconds by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Device pixels per point for headless runs (a real window uses its
    /// screen's). 2 by default.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale.max(0.25);
        self
    }

    pub fn frames(self, n: u32) -> Self {
        self.step(Step::Frames(n))
    }
    pub fn settle(self) -> Self {
        self.step(Step::Settle)
    }
    pub fn target(self, window: usize) -> Self {
        self.step(Step::Target(window))
    }
    pub fn solo(self) -> Self {
        self.step(Step::Solo)
    }
    pub fn resize(self, width: f64, height: f64) -> Self {
        self.step(Step::Resize(width, height))
    }
    pub fn place(self, x: f64, y: f64) -> Self {
        self.step(Step::Place(x, y))
    }
    pub fn hover(self, label: impl Into<String>) -> Self {
        self.step(Step::Hover(label.into()))
    }
    pub fn click(self, label: impl Into<String>) -> Self {
        self.step(Step::Click(label.into()))
    }
    pub fn press(self, label: impl Into<String>) -> Self {
        self.step(Step::Press(label.into()))
    }
    pub fn press_at(self, x: f32, y: f32) -> Self {
        self.step(Step::PressAt(x, y))
    }
    pub fn release(self) -> Self {
        self.step(Step::Release)
    }
    /// A click with `button`, `clicks` and `modifiers` held.
    pub fn click_with(self, label: impl Into<String>, button: Button, clicks: u8, modifiers: Modifiers) -> Self {
        self.step(Step::ClickWith { label: label.into(), button, clicks: clicks.max(1), modifiers })
    }
    /// A secondary (right) click.
    pub fn right_click(self, label: impl Into<String>) -> Self {
        self.click_with(label, Button::Secondary, 1, Modifiers::NONE)
    }
    pub fn double_click(self, label: impl Into<String>) -> Self {
        self.click_with(label, Button::Primary, 2, Modifiers::NONE)
    }
    pub fn move_over(self, label: impl Into<String>, dx: f32, dy: f32) -> Self {
        self.step(Step::MoveOver(label.into(), dx, dy))
    }
    pub fn wheel(self, label: impl Into<String>, dy: f32) -> Self {
        self.step(Step::Wheel(label.into(), dy))
    }
    pub fn type_text(self, text: impl Into<String>) -> Self {
        self.step(Step::Type(text.into()))
    }
    pub fn compose(self, text: impl Into<String>) -> Self {
        self.step(Step::Compose(text.into()))
    }
    pub fn key(self, key: Key, modifiers: Modifiers) -> Self {
        self.step(Step::Key(key, modifiers))
    }
    pub fn flick(self, label: impl Into<String>, dy: f32) -> Self {
        self.step(Step::Flick(label.into(), dy))
    }
    pub fn with(self, f: impl Fn(&mut Host) + 'static) -> Self {
        self.step(Step::With(Rc::new(f)))
    }
    /// The on-screen composite around the window, `margin` points out.
    pub fn capture_with_margin(self, path: impl AsRef<Path>, margin: f64) -> Self {
        self.step(Step::Capture { path: path.as_ref().to_path_buf(), margin })
    }
    /// The on-screen composite of exactly the window's frame.
    pub fn capture(self, path: impl AsRef<Path>) -> Self {
        self.capture_with_margin(path, 0.0)
    }
    pub fn capture_window(self, path: impl AsRef<Path>) -> Self {
        self.step(Step::CaptureWindow(path.as_ref().to_path_buf()))
    }
    pub fn tree(self, path: impl AsRef<Path>) -> Self {
        self.step(Step::Tree(path.as_ref().to_path_buf()))
    }
    pub fn move_to(self, x: f32, y: f32) -> Self {
        self.step(Step::Move(x, y))
    }
    pub fn leave(self) -> Self {
        self.step(Step::Leave)
    }
    /// See [`Step::Drag`].
    pub fn drag(self, label: impl Into<String>, dx: f32, dy: f32, seconds: f32) -> Self {
        self.step(Step::Drag { label: label.into(), dx, dy, seconds, hold: false })
    }
    /// A [`Script::drag`] that stays held where it ends, to look at what
    /// shows only during one. [`Script::release`] lets go.
    pub fn drag_and_hold(self, label: impl Into<String>, dx: f32, dy: f32, seconds: f32) -> Self {
        self.step(Step::Drag { label: label.into(), dx, dy, seconds, hold: true })
    }
    /// Run the windows on their own display clocks, as an app does, rather
    /// than one frame per script tick; pointer steps reach the windows' views
    /// as real events do (never through the application, which would
    /// activate it), and every window's frames are logged
    /// ([`Outcome::frames_report`]). For measuring pacing and latency. Runs
    /// only with `SECANT_LIVE=1`; the app never becomes active.
    pub fn live(mut self) -> Self {
        self.live = true;
        self
    }
    /// Record every frame around `label` (grown by `pad`: left, top, right,
    /// bottom) until [`Script::stop_record`], as a contact sheet.
    pub fn record(self, label: impl Into<String>, pad: [f32; 4], columns: u32, path: impl AsRef<Path>) -> Self {
        self.step(Step::Record { label: label.into(), pad, columns: columns.max(1), path: path.as_ref().to_path_buf() })
    }
    pub fn stop_record(self) -> Self {
        self.step(Step::StopRecord)
    }
}

/// An image a script saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Captured {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub captures: Vec<Captured>,
    pub trees: Vec<PathBuf>,
    /// Frames the script ran.
    pub frames: u64,
    /// Name of the backend that ran it.
    pub backend: &'static str,
    /// Scripted presses that landed where a real one would have moved the
    /// window instead (so they reached nothing), in window points.
    pub window_moves: Vec<(f32, f32)>,
    /// Frame pacing and input latency of the target window over a
    /// [`Script::live`] run (or with `SECANT_FRAME_LOG` set).
    pub frames_report: Option<crate::FrameReport>,
    /// Where the system put the first window's traffic lights (the first that
    /// has them) at the end
    /// of the run: each button's centre, in window points from the top-left
    /// (empty where there are none, as headless).
    pub traffic_lights: Vec<(f32, f32)>,
}

/// Whether a press moves the window instead of reaching the UI: under a
/// transparent title bar, only areas the view declares (`El::window_drag`)
/// do; a press on anything that takes the pointer never does. Real and
/// scripted presses both ask this.
pub(crate) fn moves_window(ui: &secant::Ui, titlebar: crate::Titlebar, button: secant::Button, x: f32, y: f32) -> bool {
    button == secant::Button::Primary && titlebar == crate::Titlebar::Transparent && ui.window_drag_at(x, y)
}

/// What the script runner needs from a backend.
pub(crate) trait Driver {
    fn count(&self) -> usize;
    fn ui(&mut self, window: usize) -> &mut Ui;
    fn host(&mut self, window: usize, f: &dyn Fn(&mut Host));
    /// A key, routed as a real one would be: the UI, then the window's hook.
    fn key(&mut self, window: usize, press: secant::KeyPress);
    fn solo(&mut self, window: usize);
    fn place(&mut self, window: usize, x: f64, y: f64);
    /// Resize the window's content, in points.
    fn resize(&mut self, window: usize, width: f64, height: f64);
    /// The composite (`margin` Some) or the window alone.
    fn grab(&mut self, window: usize, margin: Option<f64>) -> Result<secant::gpu::Image, String>;
    /// The window's content size in points.
    fn logical_size(&self, window: usize) -> (f32, f32);
    /// Whether a primary press at this point would move the window
    /// ([`moves_window`]) instead of reaching the UI.
    fn moves_window(&mut self, window: usize, x: f32, y: f32) -> bool;
    /// Post a pointer event through the window system, as the system's
    /// own (a live run on a real window). False when this backend cannot;
    /// the runner then gives it to the UI directly.
    fn native_pointer(&mut self, _window: usize, _kind: NativePointer, _x: f32, _y: f32) -> bool {
        false
    }
}

/// A pointer event for [`Driver::native_pointer`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NativePointer {
    Down,
    Drag,
    Up,
}

/// A [`Step::Drag`] under way.
struct Dragging {
    from: (f32, f32),
    by: (f32, f32),
    seconds: f32,
    started: std::time::Instant,
    hold: bool,
}

/// A sheet being recorded.
struct Recording {
    window: usize,
    /// Region in points, within the window.
    rect: [f32; 4],
    columns: u32,
    path: PathBuf,
    frames: Vec<secant::gpu::Image>,
}

/// Runs a script a step at a time, one call per frame.
pub(crate) struct Runner {
    steps: Vec<Step>,
    at: usize,
    target: usize,
    wait: u32,
    settling: u32,
    /// Where the held button is, and whether its press went to moving the
    /// window rather than to the UI.
    held: Option<(f32, f32, bool)>,
    flick: Option<(f32, f32, u32, f32)>,
    dragging: Option<Dragging>,
    /// Where a drag that is done moving is still held.
    dragged: Option<(f32, f32)>,
    recording: Option<Recording>,
    pub(crate) outcome: Outcome,
}

impl Runner {
    /// A primary press at `(x, y)`, held: to the UI, or, where a real
    /// press would move the window, to nothing (recorded).
    fn press(&mut self, driver: &mut dyn Driver, target: usize, x: f32, y: f32) {
        driver.ui(target).input(Input::PointerMove { x, y });
        let moving = driver.moves_window(target, x, y);
        if moving {
            self.outcome.window_moves.push((x, y));
        } else {
            driver.ui(target).input(Input::PointerDown { x, y });
        }
        self.held = Some((x, y, moving));
    }

    pub(crate) fn new(script: &Script) -> Runner {
        Runner {
            steps: script.steps.clone(),
            at: 0,
            target: 0,
            wait: 0,
            settling: 0,
            held: None,
            flick: None,
            dragging: None,
            dragged: None,
            recording: None,
            outcome: Outcome::default(),
        }
    }

    /// Called after every frame. Returns `Ok(true)` when the script is done.
    pub(crate) fn tick(&mut self, driver: &mut dyn Driver) -> Result<bool, String> {
        self.outcome.frames += 1;
        if let Some(recording) = &mut self.recording {
            let image = driver.grab(recording.window, Some(0.0))?;
            let (w, _) = driver.logical_size(recording.window);
            recording.frames.push(crop(&image, recording.rect, image.width as f32 / w));
        }
        if self.wait > 0 {
            self.wait -= 1;
            return Ok(false);
        }
        if let Some((x, y, frame, dy)) = self.flick.take() {
            // 1 began, 2..=14 fingers, 15 lifted, 16..=29 momentum, 30 done.
            let (phase, d) = match frame {
                0 => (ScrollPhase::Began, 0.0),
                1..=14 => (ScrollPhase::Changed, dy),
                15 => (ScrollPhase::Ended, 0.0),
                16..=29 => (ScrollPhase::Momentum, dy * (1.0 - (frame - 15) as f32 / 15.0)),
                _ => (ScrollPhase::MomentumEnded, 0.0),
            };
            driver.ui(self.target).input(Input::Scroll { x, y, dx: 0.0, dy: d, precise: true, phase });
            if frame < 30 {
                self.flick = Some((x, y, frame + 1, dy));
            }
            return Ok(false);
        }
        if let Some(drag) = self.dragging.take() {
            let t = (drag.started.elapsed().as_secs_f32() / drag.seconds.max(0.001)).min(1.0);
            let (x, y) = (drag.from.0 + drag.by.0 * t, drag.from.1 + drag.by.1 * t);
            let kind = if t >= 1.0 && !drag.hold { NativePointer::Up } else { NativePointer::Drag };
            if !driver.native_pointer(self.target, kind, x, y) {
                let ui = driver.ui(self.target);
                ui.input(Input::PointerMove { x, y });
                if kind == NativePointer::Up {
                    ui.input(Input::PointerUp { x, y });
                }
            }
            if t < 1.0 {
                self.dragging = Some(drag);
            } else if drag.hold {
                self.dragged = Some((x, y));
            }
            return Ok(false);
        }
        if self.settling > 0 {
            self.settling -= 1;
            if driver.ui(self.target).animating() && self.settling > 0 {
                return Ok(false);
            }
            self.settling = 0;
        }
        while let Some(step) = self.steps.get(self.at).cloned() {
            self.at += 1;
            let target = self.target;
            if target >= driver.count() {
                return Err(format!(
                    "script step {} ({step:?}) targets window {target}, but there are {} windows. Windows are numbered from 0 in the order they were added.",
                    self.at,
                    driver.count()
                ));
            }
            match step {
                Step::Frames(n) => {
                    self.wait = n.saturating_sub(1);
                    if n > 0 {
                        return Ok(false);
                    }
                }
                Step::Settle => {
                    self.settling = 600;
                    return Ok(false);
                }
                Step::Target(window) => self.target = window,
                Step::Solo => driver.solo(target),
                Step::Place(x, y) => driver.place(target, x, y),
                Step::Resize(w, h) => driver.resize(target, w, h),
                Step::Hover(label) => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    driver.ui(target).input(Input::PointerMove { x, y });
                }
                Step::Click(label) => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    driver.ui(target).input(Input::PointerMove { x, y });
                    if driver.moves_window(target, x, y) {
                        self.outcome.window_moves.push((x, y));
                    } else {
                        let ui = driver.ui(target);
                        ui.input(Input::PointerDown { x, y });
                        ui.input(Input::PointerUp { x, y });
                    }
                }
                Step::Press(label) => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    self.press(driver, target, x, y);
                }
                Step::PressAt(x, y) => self.press(driver, target, x, y),
                Step::ClickWith { label, button, clicks, modifiers } => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    driver.ui(target).input(Input::PointerMove { x, y });
                    if button == Button::Primary && driver.moves_window(target, x, y) {
                        self.outcome.window_moves.push((x, y));
                    } else {
                        let ui = driver.ui(target);
                        for down in [true, false] {
                            ui.input(Input::PointerButton { x, y, button, down, clicks, modifiers });
                        }
                    }
                }
                Step::MoveOver(label, dx, dy) => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    let (x, y) = (x + dx, y + dy);
                    if let Some((_, _, moving)) = self.held {
                        self.held = Some((x, y, moving));
                    }
                    driver.ui(target).input(Input::PointerMove { x, y });
                }
                Step::Wheel(label, dy) => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    driver.ui(target).input(Input::PointerMove { x, y });
                    driver.ui(target).input(Input::Scroll { x, y, dx: 0.0, dy, precise: false, phase: ScrollPhase::Wheel });
                }
                Step::Drag { label, dx, dy, seconds, hold } => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    if !driver.native_pointer(target, NativePointer::Down, x, y) {
                        let ui = driver.ui(target);
                        ui.input(Input::PointerMove { x, y });
                        ui.input(Input::PointerDown { x, y });
                    }
                    self.dragging = Some(Dragging { from: (x, y), by: (dx, dy), seconds, started: std::time::Instant::now(), hold });
                    return Ok(false);
                }
                Step::Release if self.dragged.is_some() => {
                    let (x, y) = self.dragged.take().expect("just seen");
                    if !driver.native_pointer(target, NativePointer::Up, x, y) {
                        driver.ui(target).input(Input::PointerUp { x, y });
                    }
                }
                Step::Release => {
                    let Some((x, y, moving)) = self.held.take() else {
                        return Err(format!("script step {}: `release` with nothing pressed. Use `press(label)` first.", self.at));
                    };
                    if !moving {
                        driver.ui(target).input(Input::PointerUp { x, y });
                    }
                }
                Step::Type(text) => {
                    let ui = driver.ui(target);
                    if ui.text_input_rect().is_none() {
                        return Err(format!(
                            "script step {}: typing {text:?}, but no field in window {target} has focus. Click the field first.",
                            self.at
                        ));
                    }
                    ui.input(Input::Commit { text });
                }
                Step::Compose(text) => {
                    let len = text.len();
                    driver.ui(target).input(Input::Compose { text, selection: Some((len, len)) });
                }
                Step::Key(key, modifiers) => {
                    driver.key(target, secant::KeyPress::new(key, modifiers));
                    driver.ui(target).input(Input::KeyUp { key, modifiers });
                }
                Step::Flick(label, dy) => {
                    let (x, y) = find(driver.ui(target), &label, target)?;
                    self.flick = Some((x, y, 0, dy));
                    return Ok(false);
                }
                Step::With(f) => driver.host(target, &*f),
                Step::Move(x, y) => {
                    if let Some((_, _, moving)) = self.held {
                        self.held = Some((x, y, moving));
                    }
                    driver.ui(target).input(Input::PointerMove { x, y });
                }
                Step::Leave => drop(driver.ui(target).input(Input::PointerLeave)),
                Step::Record { label, pad, columns, path } => {
                    let rect = rect_of_label(driver.ui(target), &label, target)?;
                    let (w, h) = driver.logical_size(target);
                    let x0 = (rect[0] - pad[0]).max(0.0);
                    let y0 = (rect[1] - pad[1]).max(0.0);
                    let x1 = (rect[0] + rect[2] + pad[2]).min(w);
                    let y1 = (rect[1] + rect[3] + pad[3]).min(h);
                    self.recording = Some(Recording { window: target, rect: [x0, y0, x1 - x0, y1 - y0], columns, path, frames: Vec::new() });
                }
                Step::StopRecord => {
                    let Some(recording) = self.recording.take() else {
                        return Err(format!("script step {}: `stop_record` with no recording. Start one with `record(..)`.", self.at));
                    };
                    make_parent(&recording.path)?;
                    let sheet = sheet(&recording.frames, recording.columns);
                    sheet.write_png(&recording.path).map_err(|e| format!("could not write {}: {e}", recording.path.display()))?;
                    println!("shell: {} frames of window {} -> {} ({}x{})", recording.frames.len(), recording.window, recording.path.display(), sheet.width, sheet.height);
                    self.outcome.captures.push(Captured { path: recording.path, width: sheet.width, height: sheet.height });
                }
                Step::Capture { path, margin } => self.save(driver, target, &path, Some(margin))?,
                Step::CaptureWindow(path) => self.save(driver, target, &path, None)?,
                Step::Tree(path) => {
                    make_parent(&path)?;
                    let json = secant::serde_json::to_string_pretty(&driver.ui(target).tree_json()).map_err(|e| e.to_string())?;
                    std::fs::write(&path, json).map_err(|e| format!("could not write the tree to {}: {e}", path.display()))?;
                    println!("shell: tree of window {target} -> {}", path.display());
                    self.outcome.trees.push(path);
                }
            }
        }
        Ok(true)
    }

    fn save(&mut self, driver: &mut dyn Driver, target: usize, path: &Path, margin: Option<f64>) -> Result<(), String> {
        make_parent(path)?;
        let image = driver.grab(target, margin)?;
        image.write_png(path).map_err(|e| format!("could not write {}: {e}", path.display()))?;
        let (width, height) = (image.width, image.height);
        println!("shell: window {target} -> {} ({width}x{height})", path.display());
        self.outcome.captures.push(Captured { path: path.to_path_buf(), width, height });
        Ok(())
    }
}

fn make_parent(path: &Path) -> Result<(), String> {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))
        }
        _ => Ok(()),
    }
}

/// Where a label is, or an error listing the labels that can be seen.
fn find(ui: &Ui, label: &str, window: usize) -> Result<(f32, f32), String> {
    if let Some(at) = ui.find_label(label) {
        return Ok(at);
    }
    let tree = ui.tree_json();
    let mut seen: Vec<String> = tree["nodes"]
        .as_array()
        .map(|nodes| nodes.iter().filter_map(|n| n["label"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    seen.dedup();
    seen.truncate(24);
    Err(format!(
        "no element labelled {label:?} can be seen in window {window}. Labels there: {}. Give the element `.label(..)`, or scroll it into view first.",
        if seen.is_empty() { "none".to_string() } else { seen.join(", ") }
    ))
}

/// The rect of the first visible node with this label.
fn rect_of_label(ui: &Ui, label: &str, window: usize) -> Result<[f32; 4], String> {
    find(ui, label, window)?;
    let tree = ui.tree_json();
    tree["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|n| n["label"] == label))
        .and_then(|n| n["rect"].as_array().map(|r| r.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect::<Vec<_>>()))
        .and_then(|r| <[f32; 4]>::try_from(r).ok())
        .ok_or_else(|| format!("the tree has no rect for {label:?} in window {window}"))
}

/// `rect` (points) out of an image at `scale` device pixels per point.
pub(crate) fn crop(image: &secant::gpu::Image, rect: [f32; 4], scale: f32) -> secant::gpu::Image {
    let x0 = ((rect[0] * scale).round() as u32).min(image.width);
    let y0 = ((rect[1] * scale).round() as u32).min(image.height);
    let w = ((rect[2] * scale).round() as u32).min(image.width - x0);
    let h = ((rect[3] * scale).round() as u32).min(image.height - y0);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y0 + h {
        let start = ((y * image.width + x0) * 4) as usize;
        rgba.extend_from_slice(&image.rgba[start..start + (w * 4) as usize]);
    }
    secant::gpu::Image { width: w, height: h, rgba }
}

/// Frames in a grid `columns` wide with a 4 px gutter, on black.
pub(crate) fn sheet(frames: &[secant::gpu::Image], columns: u32) -> secant::gpu::Image {
    let gutter = 4;
    let (fw, fh) = frames.first().map_or((1, 1), |f| (f.width, f.height));
    let columns = columns.min(frames.len().max(1) as u32);
    let rows = (frames.len() as u32).div_ceil(columns).max(1);
    let width = columns * fw + (columns - 1) * gutter;
    let height = rows * fh + (rows - 1) * gutter;
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 255;
    }
    for (i, frame) in frames.iter().enumerate() {
        let (cx, cy) = ((i as u32 % columns) * (fw + gutter), (i as u32 / columns) * (fh + gutter));
        for y in 0..frame.height.min(fh) {
            for x in 0..frame.width.min(fw) {
                let from = ((y * frame.width + x) * 4) as usize;
                let to = (((cy + y) * width + cx + x) * 4) as usize;
                let a = frame.rgba[from + 3] as u32;
                for c in 0..3 {
                    rgba[to + c] = ((frame.rgba[from + c] as u32 * a) / 255) as u8;
                }
            }
        }
    }
    secant::gpu::Image { width, height, rgba }
}
