//! A browser-shaped scene: a tab strip beside a page card with a hole cut
//! through it. Renders headless to a PNG and prints the element tree.
//!
//!   cargo run --example tabs -- --out tabs.png --theme dark --hue 265
//!   cargo run --example tabs -- --tree
//!
//! Every label is an ink, resolved against the surface it sits on.

use secant::prelude::*;

#[path = "common/app.rs"]
mod demo;
use demo::app;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let appearance = match value("--theme").as_deref() {
        Some("light") => Appearance::Light,
        _ => Appearance::Dark,
    };
    let hue: f32 = value("--hue").and_then(|v| v.parse().ok()).unwrap_or(265.0);
    let theme = ThemeSpec { seed: Seed::new(0.26, 0.7, hue), appearance };
    let (width, height) = (760.0, 420.0);

    let mut ui = Ui::new(theme, app);
    ui.frame(width, height, 0.0);
    // Drive it the way an agent would: by label, not by coordinates.
    if let Some((x, y)) = ui.find_label("Inbox") {
        ui.input(Input::PointerMove { x, y });
    }
    if args.iter().any(|a| a == "--add")
        && let Some((x, y)) = ui.find_label("New tab")
    {
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
    }
    let frames = ui.settle(width, height, 1.0 / 120.0, 600);

    if args.iter().any(|a| a == "--tree") {
        let tree = serde_json::to_string_pretty(&ui.tree_json()).map_err(|e| e.to_string())?;
        println!("{tree}");
    }
    if let Some(out) = value("--out") {
        let image = secant::gpu::snapshot(ui.scene(), width, height, 2.0)?;
        image.write_png(&out)?;
        eprintln!("wrote {out} ({}x{}), settled in {frames} frames", image.width, image.height);
    }
    for problem in ui.diagnostics() {
        eprintln!("diagnostic: {problem}");
    }
    Ok(())
}
