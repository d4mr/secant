//! Replay a recorded pty stream through the terminal view and render it to
//! a PNG headlessly: no window, no shell.
//!
//!   cargo run -p secant-editor --features term --example terminal_replay -- \
//!       stream.bin --cols 100 --rows 30 --out shot.png [--scale 2] [--font "Hack Nerd Font Mono"]
//!
//! The stream is the bytes a program wrote to its terminal (record one with
//! `script -q -F out.bin <command>` or any pty logger), replayed into a grid
//! of the size it was written for.

use secant::prelude::*;
use secant_editor::terminal::{TerminalHandle, TerminalStyle, terminal_with};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let input = args.first().filter(|a| !a.starts_with("--")).ok_or("usage: terminal_replay <stream> [--cols N] [--rows N] [--out PNG]")?;
    let bytes = std::fs::read(input).map_err(|e| format!("{input}: {e}"))?;
    let cols: u16 = value("--cols").and_then(|v| v.parse().ok()).unwrap_or(100);
    let rows: u16 = value("--rows").and_then(|v| v.parse().ok()).unwrap_or(30);
    let scale: f32 = value("--scale").and_then(|v| v.parse().ok()).unwrap_or(2.0);
    let out = value("--out").unwrap_or_else(|| "terminal.png".into());
    let mut style = TerminalStyle::default();
    if let Some(font) = value("--font") {
        // Font families are named for the life of the program.
        style.fonts = Box::leak(vec![&*Box::leak(font.into_boxed_str())].into_boxed_slice());
    }

    let handle = TerminalHandle::new(cols, rows).map_err(|e| format!("{e:?}"))?;
    let (cw, ch) = style.cell_size();
    let (w, h) = (cols as f32 * cw + 2.0 * style.padding + 0.5, rows as f32 * ch + 2.0 * style.padding + 0.5);
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.4, 250.0), appearance: Appearance::Dark };
    let view = handle.clone();
    let shown = style.clone();
    let mut ui = Ui::new(theme, move |cx| terminal_with(cx, &view, &shown));
    ui.frame(w, h, 0.0);
    ui.frame(w, h, 0.016);
    if handle.size() != (cols, rows) {
        return Err(format!("the view fit {:?}, not {cols}x{rows}", handle.size()));
    }
    handle.write(&bytes);
    handle.notify(&mut ui);
    ui.frame(w, h, 0.032);
    let image = secant::gpu::snapshot(ui.scene(), w, h, scale)?;
    image.write_png(&out)?;
    eprintln!("wrote {out} ({}x{})", image.width, image.height);
    for problem in ui.diagnostics() {
        eprintln!("diagnostic: {problem}");
    }
    Ok(())
}
