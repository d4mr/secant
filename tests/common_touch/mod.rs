//! A hand in front of a screen: fingers sampled on their own clock, frames
//! on another, as on a device.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;

use secant::prelude::*;

pub const W: f32 = 400.0;
pub const H: f32 = 800.0;

thread_local!(static KEPT: RefCell<HashMap<String, Live>> = RefCell::default());

/// Remember a live value declared in a view, for the test to look at.
pub fn keep(name: impl Into<String>, live: Live) -> Live {
    KEPT.with(|kept| kept.borrow_mut().insert(name.into(), live));
    live
}

pub fn kept(name: &str) -> Live {
    KEPT.with(|kept| *kept.borrow().get(name).unwrap_or_else(|| panic!("`{name}` was declared")))
}

pub struct Hand {
    pub ui: Ui,
    /// The clock of both, seconds.
    pub now: f64,
    /// When the next frame is, and how long one is.
    pub next: f64,
    pub dt: f64,
    /// The time between two samples of a finger.
    pub sample: f64,
    pub at: HashMap<u64, (f32, f32)>,
    /// What to write down after every frame, and what was.
    pub probe: Option<Box<dyn Fn(&Ui) -> f32>>,
    pub seen: Vec<(f64, f32)>,
}

impl Hand {
    pub fn new(root: impl Fn(&mut Cx) -> El + 'static) -> Hand {
        Hand::at_rate(120.0, root)
    }

    pub fn at_rate(hz: f64, root: impl Fn(&mut Cx) -> El + 'static) -> Hand {
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.5, 265.0), appearance: Appearance::Dark }, root);
        let dt = 1.0 / hz;
        for _ in 0..3 {
            ui.frame(W, H, dt as f32);
        }
        // The samples arrive in the middle between two frames.
        Hand { ui, now: 100.0, next: 100.0 + dt / 2.0, dt, sample: 1.0 / 120.0, at: HashMap::new(), probe: None, seen: Vec::new() }
    }

    pub fn probe(mut self, probe: impl Fn(&Ui) -> f32 + 'static) -> Hand {
        self.probe = Some(Box::new(probe));
        self
    }

    pub fn frame(&mut self) {
        self.now = self.now.max(self.next);
        self.next += self.dt;
        self.ui.frame(W, H, self.dt as f32);
        if let Some(probe) = &self.probe {
            self.seen.push((self.now, probe(&self.ui)));
        }
    }

    /// Let time pass, with the frames in it.
    pub fn wait(&mut self, seconds: f64) {
        let until = self.now + seconds;
        while self.next <= until + 1e-9 {
            self.frame();
        }
        self.now = until;
    }

    fn send(&mut self, id: u64, phase: TouchPhase, at: (f32, f32)) -> Handled {
        self.ui.input(Input::Touch(Touch::new(id, phase, at.0, at.1, self.now)))
    }

    pub fn down(&mut self, id: u64, x: f32, y: f32) -> Handled {
        self.at.insert(id, (x, y));
        self.send(id, TouchPhase::Began, (x, y))
    }

    pub fn to(&mut self, id: u64, x: f32, y: f32) {
        self.at.insert(id, (x, y));
        self.send(id, TouchPhase::Moved, (x, y));
    }

    /// Lift it where it is.
    pub fn up(&mut self, id: u64) {
        let at = self.at.remove(&id).unwrap();
        self.send(id, TouchPhase::Ended, at);
    }

    pub fn cancel(&mut self, id: u64) {
        let at = self.at.remove(&id).unwrap();
        self.send(id, TouchPhase::Cancelled, at);
    }

    /// Move fingers along `path` (from where they are, by) for `seconds`.
    pub fn along(&mut self, ids: &[u64], seconds: f64, path: impl Fn(u64, f64) -> (f32, f32)) {
        let from: Vec<_> = ids.iter().map(|id| self.at[id]).collect();
        let began = self.now;
        let n = (seconds / self.sample).round().max(1.0) as usize;
        for i in 1..=n {
            let due = began + i as f64 * self.sample;
            self.wait(due - self.now);
            for (id, from) in ids.iter().zip(&from) {
                let (dx, dy) = path(*id, i as f64 * self.sample);
                self.to(*id, from.0 + dx, from.1 + dy);
            }
        }
    }

    /// Move a finger by (dx, dy) at a steady speed.
    pub fn by(&mut self, id: u64, dx: f32, dy: f32, seconds: f64) {
        let n = (seconds / self.sample).round().max(1.0) * self.sample;
        self.along(&[id], seconds, |_, t| ((dx as f64 * t / n) as f32, (dy as f64 * t / n) as f32));
    }

    /// Down, by (dx, dy), and up while still going.
    pub fn flick(&mut self, id: u64, from: (f32, f32), by: (f32, f32), seconds: f64) {
        self.down(id, from.0, from.1);
        self.by(id, by.0, by.1, seconds);
        self.up(id);
    }

    pub fn tap(&mut self, x: f32, y: f32) {
        self.down(99, x, y);
        self.wait(0.03);
        self.up(99);
        self.frame();
    }

    pub fn offset(&self, area: &str) -> f32 {
        self.ui.scroll_state(area).unwrap_or_else(|| panic!("`{area}` scrolls")).offset
    }

    pub fn live(&self, name: &str) -> f32 {
        kept(name).get(&self.ui)
    }

    pub fn last(&self) -> f32 {
        self.seen.last().unwrap().1
    }
}

pub fn close(a: f32, b: f32, by: f32, what: &str) {
    assert!((a - b).abs() <= by, "{what}: {a} is not {b} (within {by})");
}
