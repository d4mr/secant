//! An agent's terminal: a tool-output stream (a colored build log, a
//! progress bar redrawn in place, a diff, wide and emoji text, a link) fed
//! to the terminal view in small chunks that split escape sequences and
//! UTF-8 anywhere, then a real shell on a pty. Prints per-chunk costs.
//!
//! Headless by default, writing PNGs (dark and light):
//!
//!   cargo run -p secant-editor --features term --release --example agent_terminal -- --out-dir out/editor
//!
//! `--window` runs the shell in a real window, scripted, and captures it.
//! The window opens only on the off-screen display (start one with
//! `tools/vdisplay/ensure.sh` and export `SECANT_OFFSCREEN_DISPLAY`); without
//! it the run refuses.

use std::process::Command;
use std::time::Instant;

use secant::prelude::*;
use secant_editor::terminal::{TerminalHandle, terminal};
use secant_shell::args::{Args, Flag};
use secant_shell::{Script, Shell, Window};

const FLAGS: &[Flag] = &[
    Flag::value("--out-dir", "DIR", "write PNGs here"),
    Flag::value("--repeat", "N", "how many times the tool output repeats (default 40)"),
    Flag::switch("--window", "run a shell in a window on the off-screen display and capture it"),
];

const W: f32 = 820.0;
const H: f32 = 520.0;

fn tool_output(round: usize) -> String {
    let mut out = String::new();
    out.push_str(&format!("\x1b[1;32m$\x1b[0m cargo test -p secant-term \x1b[2m# run {}\x1b[0m\r\n", round + 1));
    for (i, krate) in ["libc v0.2.177", "bindgen v0.72.1", "secant-term v0.0.1 (/src/editor/term)"].iter().enumerate() {
        out.push_str(&format!("\x1b[1;32m   Compiling\x1b[0m {krate}\r\n"));
        // A progress bar redrawn in place, as cargo does.
        for step in 0..=4 {
            let done = (i * 5 + step) * 40 / 15;
            out.push_str(&format!("\r\x1b[1;36m    Building\x1b[0m [{:=>done$}>{:width$}] {}/15\x1b[K", "", "", i * 5 + step, width = 40 - done));
        }
        out.push_str("\r\x1b[K");
    }
    out.push_str("\x1b[1;32m    Finished\x1b[0m `test` profile [unoptimized + debuginfo] in 2.41s\r\n");
    out.push_str("test vt::wide_characters_take_two_cells ... \x1b[32mok\x1b[0m\r\n");
    out.push_str("test vt::grapheme_clusters_stay_in_one_cell ... \x1b[32mok\x1b[0m\r\n");
    out.push_str("test pty::drop_hangs_up_the_program ... \x1b[31;1mFAILED\x1b[0m\r\n");
    out.push_str("\x1b[1mdiff --git a/editor/term/src/pty.rs b/editor/term/src/pty.rs\x1b[0m\r\n");
    out.push_str("\x1b[36m@@ -211,6 +211,7 @@\x1b[0m impl Drop for Pty {\r\n");
    out.push_str("\x1b[31m-        unsafe { libc::kill(pid, libc::SIGHUP) };\x1b[0m\r\n");
    out.push_str("\x1b[32m+        unsafe { libc::kill(-pid, libc::SIGHUP) };\x1b[0m\r\n");
    out.push_str("summary: 中文 wide text, e\u{301} combined, 👩‍💻 emoji, \x1b[3mitalic\x1b[0m, \x1b[4munderlined\x1b[0m, \x1b[9mstruck\x1b[0m\r\n");
    out.push_str("docs: \x1b]8;;https://ghostty.org/docs\x1b\\ghostty.org/docs\x1b]8;;\x1b\\ \x1b[7m inverse \x1b[0m \x1b[48;5;24m 256-color \x1b[0m \x1b[38;2;255;140;0mtruecolor\x1b[0m\r\n");
    out
}

fn theme(appearance: Appearance) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(if appearance == Appearance::Dark { 0.2 } else { 0.96 }, 0.4, 250.0), appearance }
}

fn headless(out_dir: Option<&str>, repeat: usize) -> Result<(), String> {
    for (name, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
        let handle = TerminalHandle::new(80, 24).map_err(|e| e.to_string())?;
        let view = handle.clone();
        let mut ui = Ui::new(theme(appearance), move |cx| terminal(cx, &view));
        ui.frame(W, H, 0.0);
        ui.frame(W, H, 0.016);
        let mut times = Vec::new();
        let mut k = 0usize;
        for round in 0..repeat {
            let bytes = tool_output(round).into_bytes();
            let mut at = 0;
            while at < bytes.len() {
                let end = (at + 7 + (k * 53) % 97).min(bytes.len());
                let t = Instant::now();
                handle.write(&bytes[at..end]);
                handle.notify(&mut ui);
                ui.frame(W, H, 1.0 / 120.0);
                times.push(t.elapsed().as_secs_f64() * 1000.0);
                at = end;
                k += 1;
            }
        }
        let n = times.len();
        let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len().max(1) as f64;
        let mut last = times[n - n / 10..].to_vec();
        last.sort_by(f64::total_cmp);
        let history = handle.with(|t, _| t.scrollback_rows());
        println!(
            "{name}: {n} chunks, {history} rows of history: per chunk (write + rebuild + layout) first 10% {:.3} ms, last 10% {:.3} ms (p99 {:.3}); {} rows built",
            mean(&times[..n / 10]),
            mean(&times[n - n / 10..]),
            last[(last.len() * 99 / 100).min(last.len() - 1)],
            handle.rows_built(),
        );
        if let Some(dir) = out_dir {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let path = format!("{dir}/terminal-{name}.png");
            secant::gpu::snapshot(ui.scene(), W, H, 2.0)?.write_png(&path)?;
            eprintln!("wrote {path}");
        }

        // A real shell on a pty: run a command, wait for its output.
        let mut command = Command::new("/bin/sh");
        command.env("PS1", "agent$ ").env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
        let shell = TerminalHandle::spawn(command).map_err(|e| e.to_string())?;
        let view = shell.clone();
        let mut ui = Ui::new(theme(appearance), move |cx| terminal(cx, &view));
        ui.frame(W, H, 0.0);
        ui.frame(W, H, 0.016);
        shell.send(b"printf '\\033[1;35mhello\\033[0m from a pty: %s cols\\n' \"$(tput cols)\"; ls /usr | head -4; echo done.\n");
        let t = Instant::now();
        while !shell.with(|_, g| g.text().contains("done.\n")) && t.elapsed().as_secs() < 10 {
            ui.frame(W, H, 0.016);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        ui.frame(W, H, 0.016);
        println!("{name}: pty round trip {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        if let Some(dir) = out_dir {
            let path = format!("{dir}/terminal-pty-{name}.png");
            secant::gpu::snapshot(ui.scene(), W, H, 2.0)?.write_png(&path)?;
            eprintln!("wrote {path}");
        }
        for problem in ui.diagnostics() {
            eprintln!("diagnostic: {problem}");
        }
    }
    Ok(())
}

fn windowed(out_dir: Option<&str>) -> Result<(), String> {
    let mut command = Command::new("/bin/sh");
    command.env("PS1", "agent$ ").env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
    let shell = TerminalHandle::spawn(command).map_err(|e| e.to_string())?;
    let view = shell.clone();
    let dir = out_dir.unwrap_or("out/editor");
    let mut script = Script::new()
        .frames(10)
        .click("Terminal")
        .type_text("printf '\\033[1;35mhello\\033[0m from a window: %s cols\\n' \"$(tput cols)\"; echo 中文 👩‍💻")
        .key(Key::Enter, Modifiers::NONE)
        // Give the shell a second and a half; its output wakes the view.
        .frames(90);
    script = script.capture_window(format!("{dir}/terminal-window.png")).tree(format!("{dir}/terminal-window.json"));
    let outcome = Shell::new()
        .window(Window::new("Agent terminal").size(W as f64, H as f64), theme(Appearance::Dark), move |cx| terminal(cx, &view))
        .script(script)
        .run()?;
    println!("{} frames on {}; captured {:?}", outcome.frames, outcome.backend, outcome.captures.iter().map(|c| &c.path).collect::<Vec<_>>());
    println!("{}", shell.with(|_, g| g.text()));
    Ok(())
}

fn main() -> Result<(), String> {
    let args = Args::from_env_or_exit("agent_terminal", FLAGS);
    let out_dir = args.get("--out-dir").map(str::to_string);
    if args.has("--window") {
        return windowed(out_dir.as_deref());
    }
    let repeat = args.number::<usize>("--repeat")?.unwrap_or(40);
    headless(out_dir.as_deref(), repeat)
}
