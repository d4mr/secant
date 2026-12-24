//! Your own shell in a Secant window, emulated by libghostty.
//!
//!   cargo run --release -p secant-editor --features term --example play_terminal
//!
//! `SECANT_TERMINAL_FONT="Hack Nerd Font Mono"` sets the grid's font (a
//! comma-separated list, first installed wins); without it, SF Mono.
//! Characters it lacks come from the Nerd Font symbol fonts.

use std::process::Command;

use secant::prelude::*;
use secant_editor::terminal::{TerminalHandle, TerminalStyle, terminal_with};
use secant_shell::{Shell, Window};

fn main() -> Result<(), String> {
    let program = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut command = Command::new(program);
    command.arg("-l").env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
    if let Ok(home) = std::env::var("HOME") {
        command.current_dir(home);
    }
    let shell = TerminalHandle::spawn(command).map_err(|e| e.to_string())?;
    let mut style = TerminalStyle::default();
    if let Ok(fonts) = std::env::var("SECANT_TERMINAL_FONT") {
        // Font families are named for the life of the program.
        let names: Vec<&'static str> = fonts.split(',').map(|f| &*Box::leak(f.trim().to_string().into_boxed_str())).collect();
        style.fonts = Box::leak(names.into_boxed_slice());
    }
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.4, 250.0), appearance: Appearance::Dark };
    Shell::new()
        .window(Window::new("Secant terminal").size(980.0, 640.0).min_size(480.0, 300.0), theme, move |cx| terminal_with(cx, &shell, &style))
        .run()
        .map(|_| ())
}
