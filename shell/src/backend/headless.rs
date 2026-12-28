//! No OS windows at all: each window is a `Ui` of its size, frames run as
//! fast as they go, and captures are rendered offscreen. For tests, CI and
//! agents on machines without a window server. A translucent window's
//! composite is rendered over the stage with a stand-in for the system's
//! blur (a full-window backdrop blur squeezed into the window's host band).

use std::time::Instant;

use secant::gpu::{Headless as Gpu, Image};
use secant::prelude::*;

use crate::script::{Driver, Outcome, Runner};
use crate::stage;
use crate::window::{Command, Host, Translucency, apply_appearance, route_key, run_on_hide, run_on_show};
use crate::{Backend, Pane, Shell};

const DT: f32 = 1.0 / 60.0;

pub(crate) struct HeadlessBackend;

struct Panes {
    panes: Vec<Pane>,
    dark: Vec<bool>,
    closed: Vec<bool>,
    scale: f32,
    gpu: Option<Gpu>,
}

impl Panes {
    fn gpu(&mut self) -> Result<&mut Gpu, String> {
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new()?);
        }
        Ok(self.gpu.as_mut().expect("just made"))
    }

    fn apply(&mut self, window: usize, commands: Vec<Command>) {
        for command in commands {
            match command {
                Command::Appearance(mode) => {
                    let dark = match mode {
                        crate::AppearanceMode::Dark => true,
                        crate::AppearanceMode::Light => false,
                        crate::AppearanceMode::System => self.dark[window],
                    };
                    self.dark[window] = dark;
                    let pane = &mut self.panes[window];
                    apply_appearance(&mut pane.ui, &pane.window, dark);
                }
                Command::Material(material) => self.panes[window].material = material,
                Command::Close => self.closed[window] = true,
                // Every window is in sight here: only the hook is left.
                Command::Show(_) => {
                    let (dark, pane) = (self.dark[window], &mut self.panes[window]);
                    let asked = run_on_show(&mut pane.ui, &pane.window, window, dark, pane.material);
                    self.apply(window, asked);
                }
                Command::Hide => {
                    let (dark, pane) = (self.dark[window], &mut self.panes[window]);
                    let asked = run_on_hide(&mut pane.ui, &pane.window, window, dark, pane.material);
                    self.apply(window, asked);
                }
                // Nor is any of them anywhere.
                Command::GoHome => {}
            }
        }
    }
}

#[cfg(target_vendor = "apple")]
impl Panes {
    /// Hand the frames that came for each window to the renderer.
    fn take_feeds(&mut self) -> Result<(), String> {
        for i in 0..self.panes.len() {
            for feed in self.panes[i].window.feeds.clone() {
                let gpu = self.gpu()?;
                let news = feed.bind(|texture, frame| match frame {
                    // SAFETY: the feed holds what keeps the surface alive.
                    Some(frame) => unsafe { gpu.set_io_surface(texture, frame) },
                    None => {
                        gpu.remove_texture(texture);
                        Ok(*texture)
                    }
                });
                if news == crate::feed::News::Shape {
                    self.panes[i].ui.waker().wake();
                }
            }
        }
        Ok(())
    }
}

impl Driver for Panes {
    fn count(&self) -> usize {
        self.panes.len()
    }

    fn moves_window(&mut self, window: usize, x: f32, y: f32) -> bool {
        let pane = &self.panes[window];
        crate::script::moves_window(&pane.ui, pane.window.titlebar, secant::Button::Primary, x, y)
    }

    fn ui(&mut self, window: usize) -> &mut Ui {
        &mut self.panes[window].ui
    }

    fn host(&mut self, window: usize, f: &dyn Fn(&mut Host)) {
        let mut commands = Vec::new();
        let (dark, pane) = (self.dark[window], &mut self.panes[window]);
        let mut host = Host { ui: &mut pane.ui, index: window, dark, material: pane.material, commands: &mut commands };
        f(&mut host);
        self.apply(window, commands);
    }

    fn key(&mut self, window: usize, press: KeyPress) {
        let (dark, pane) = (self.dark[window], &mut self.panes[window]);
        let (_, commands) = route_key(&mut pane.ui, &pane.window, window, dark, pane.material, press);
        self.apply(window, commands);
    }

    fn solo(&mut self, _: usize) {}

    fn place(&mut self, _: usize, _: f64, _: f64) {}

    fn resize(&mut self, window: usize, width: f64, height: f64) {
        self.panes[window].window.size = (width.max(1.0), height.max(1.0));
    }

    fn logical_size(&self, window: usize) -> (f32, f32) {
        let size = self.panes[window].window.size;
        (size.0 as f32, size.1 as f32)
    }

    fn grab(&mut self, window: usize, margin: Option<f64>) -> Result<Image, String> {
        let scale = self.scale;
        let (w, h) = (self.panes[window].window.size.0 as f32, self.panes[window].window.size.1 as f32);
        let translucency = self.panes[window].window.translucency;
        let spec = self.panes[window].ui.theme().spec;
        let surface = self.panes[window].ui.theme().surface;
        let band = self.panes[window].window.host_band.map_or((0.0, 1.0), |band| band(self.dark[window]));
        let top = {
            let scene = self.panes[window].ui.scene().clone();
            self.gpu()?.render(&scene, w, h, scale)?
        };
        let image = match margin {
            None => top,
            Some(_) => {
                // What a window server would show under the window.
                let under: Box<dyn Fn(&mut Cx) -> El> = match translucency {
                    Translucency::None => Box::new(move |_| el().fill_width().fill_height().fill(Paint::Raw(surface, 1.0))),
                    _ => Box::new(move |cx| {
                        stack().fill_width().fill_height().child(stage::view(cx)).child(
                            el().fill_width().fill_height().backdrop(Backdrop::blur(30.0).saturate(1.8).lightness(band.0, band.1)),
                        )
                    }),
                };
                let mut host = Ui::new(spec, under);
                host.frame(w, h, 0.0);
                let bottom = self.gpu()?.render(host.scene(), w, h, scale)?;
                stage::over(&top, &bottom)
            }
        };
        Ok(image)
    }
}

impl Backend for HeadlessBackend {
    fn name(&self) -> &'static str {
        "headless"
    }

    fn run(&mut self, shell: Shell) -> Result<Outcome, String> {
        let Shell { panes, script } = shell;
        let script = script.unwrap_or_default();
        let dark = panes.iter().map(|p| p.ui.theme().dark).collect();
        let closed = vec![false; panes.len()];
        let mut driver = Panes { panes, dark, closed, scale: script.scale, gpu: None };
        for (i, pane) in driver.panes.iter_mut().enumerate() {
            let dark = driver.dark[i];
            apply_appearance(&mut pane.ui, &pane.window, dark);
        }
        let mut runner = Runner::new(&script);
        let started = Instant::now();
        loop {
            #[cfg(target_vendor = "apple")]
            driver.take_feeds()?;
            for pane in &mut driver.panes {
                let (w, h) = (pane.window.size.0 as f32, pane.window.size.1 as f32);
                pane.ui.set_pixel_scale(driver.scale);
                pane.ui.frame(w, h, DT);
            }
            if runner.tick(&mut driver)? {
                break;
            }
            // One that comes and goes keeps nothing running by itself.
            let away = |i: usize| driver.panes[i].window.hidden && driver.closed.contains(&true);
            if (0..driver.closed.len()).all(|i| driver.closed[i] || away(i)) {
                break;
            }
            if started.elapsed() > script.timeout {
                return Err(format!(
                    "the script did not finish within {:?} ({} frames). Shorten it, or raise `Script::timeout`.",
                    script.timeout, runner.outcome.frames
                ));
            }
        }
        for pane in &driver.panes {
            for d in pane.ui.diagnostics() {
                eprintln!("shell: diagnostic in {:?}: {d}", pane.window.title);
            }
        }
        let mut outcome = runner.outcome;
        outcome.backend = "headless";
        Ok(outcome)
    }
}
