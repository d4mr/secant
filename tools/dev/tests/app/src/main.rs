//! The program `tests/hot.rs` edits while it runs. No window: it prints the
//! text of its frame whenever that changes, and presses what it is told to
//! on its standard input.

use std::cell::Cell;
use std::io::BufRead;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use secant::prelude::*;

#[derive(Clone, Default)]
struct Count {
    n: u32,
}

#[derive(Clone)]
struct Settings {
    width: u32,
    height: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { width: 1, height: 2 }
    }
}

/// Presses, whoever handled them.
static PRESSES: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static BY_THREAD: Cell<u32> = const { Cell::new(0) };
}

fn note(cx: &mut Cx, start: u32) -> El {
    cx.memo("note", start, |_, start| text(format!("memo one {start}")))
}

fn slow(cx: &mut Cx) -> El {
    let started = cx.state("started", || ());
    let _ = started;
    let task: Task<u32, String> = cx.task("slow", (), |_| {
        println!("task one");
        std::future::pending::<Result<u32, String>>()
    });
    text(if task.get(cx).is_pending() { "waiting" } else { "done" })
}

fn app(cx: &mut Cx) -> El {
    let count = cx.read::<Count>();
    let settings = cx.read::<Settings>();
    let local = cx.state("local", || 0u8);
    column()
        .child(text(format!("one {}", count.n)))
        .child(text(format!("local {}", local.get(cx))))
        .child(text(format!("width {} height {}", settings.width, settings.height)))
        .child(text(format!("statics {} {}", PRESSES.load(Ordering::Relaxed), BY_THREAD.get())))
        .child(note(cx, 7))
        .child(slow(cx))
        .child(hot_views::banner())
        .child(text("add").label("add").on_press(move |act| {
            act.update::<Count>(|count| count.n += 1);
            local.update(act, |local| *local += 1);
            PRESSES.fetch_add(1, Ordering::Relaxed);
            BY_THREAD.set(BY_THREAD.get() + 1);
        }))
        .child(text("grow").label("grow").on_press(|act| act.update::<Settings>(|s| (s.width, s.height) = (50, 60))))
}

fn main() {
    let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, app);
    let (say, said) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if say.send(line).is_err() {
                return;
            }
        }
    });
    let mut before = Vec::new();
    let plain = {
        ui.frame(400.0, 300.0, 0.0);
        ui.scene().prims.len()
    };
    loop {
        match said.recv_timeout(Duration::from_millis(8)) {
            Ok(line) if line == "quit" => return,
            Ok(label) => {
                if let Some((x, y)) = ui.find_label(&label) {
                    ui.input(Input::PointerDown { x, y });
                    ui.input(Input::PointerUp { x, y });
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        ui.frame(400.0, 300.0, 1.0 / 120.0);
        let tree = ui.tree_json();
        let mut shown: Vec<String> = tree["nodes"].as_array().unwrap().iter().filter_map(|n| n["text"].as_str().map(str::to_string)).collect();
        if ui.scene().prims.len() > plain {
            shown.push("overlay".into());
        }
        if shown != before {
            println!("SHOWN {}", shown.join(" | "));
            before = shown;
        }
    }
}
