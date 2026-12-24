//! A streamed agent transcript in the markdown view: prose, a task list, a
//! table, code and a diff, arriving in small chunks that split words,
//! delimiters and UTF-8 anywhere. The view follows the end. Prints per-chunk
//! costs and writes headless PNGs (dark and light; no window opens).
//!
//!   cargo run -p secant-editor --release --example agent_transcript -- --out-dir out/editor --turns 400

use std::time::Instant;

use secant::prelude::*;
use secant_editor::markdown::{MarkdownHandle, MarkdownStyle, markdown_with};

pub const TURN: &str = include_str!("agent_turn.md");

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let out_dir = arg("--out-dir");
    let turns: usize = arg("--turns").and_then(|v| v.parse().ok()).unwrap_or(200);
    let (width, height) = (780.0, 900.0);

    for (name, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
        let handle = MarkdownHandle::default();
        let view = handle.clone();
        let theme = ThemeSpec { seed: Seed::new(if appearance == Appearance::Dark { 0.2 } else { 0.95 }, 0.4, 250.0), appearance };
        let mut ui = Ui::new(theme, move |cx| column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default())));
        ui.frame(width, height, 0.0);
        let mut times = Vec::new();
        let mut k = 0usize;
        let mut t_clock = 0.0;
        for turn in 0..turns {
            let text = format!("### Turn {}\n\n{TURN}", turn + 1);
            let bytes = text.as_bytes();
            let mut at = 0;
            while at < bytes.len() {
                let end = (at + 3 + (k * 37) % 29).min(bytes.len());
                let t = Instant::now();
                handle.push_bytes(&bytes[at..end]);
                handle.notify(&mut ui);
                t_clock += 1.0 / 120.0;
                ui.frame(width, height, 1.0 / 120.0);
                times.push(t.elapsed().as_secs_f64() * 1000.0);
                at = end;
                k += 1;
            }
        }
        let _ = t_clock;
        let n = times.len();
        let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len().max(1) as f64;
        let mut sorted = times[n - n / 10..].to_vec();
        sorted.sort_by(f64::total_cmp);
        let lines = handle.with(|d| d.source().lines().count());
        println!(
            "{name}: {n} chunks, {lines} lines, {} blocks: per chunk (push + rebuild + layout) first 10% {:.3} ms, last 10% {:.3} ms (p99 {:.3})",
            handle.with(|d| d.len()),
            mean(&times[..n / 10]),
            mean(&times[n - n / 10..]),
            sorted[(sorted.len() * 99 / 100).min(sorted.len() - 1)],
        );
        assert!(handle.following(), "the view follows the end");
        handle.finish();
        handle.notify(&mut ui);
        ui.frame(width, height, 1.0 / 120.0);
        if let Some(dir) = &out_dir {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let path = format!("{dir}/markdown-{name}.png");
            secant::gpu::snapshot(ui.scene(), width, height, 2.0)?.write_png(&path)?;
            eprintln!("wrote {path}");
            // Mid-stream: half a turn in, an open fence and half a table.
            let handle = MarkdownHandle::default();
            let view = handle.clone();
            let mut ui = Ui::new(theme, move |cx| column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default())));
            let cut = TURN.find("        Bias::Right").unwrap_or(TURN.len() / 2);
            handle.push_str(&TURN[..cut]);
            ui.frame(width, height, 0.0);
            ui.frame(width, height, 0.016);
            let path = format!("{dir}/markdown-midstream-{name}.png");
            secant::gpu::snapshot(ui.scene(), width, height, 2.0)?.write_png(&path)?;
            eprintln!("wrote {path}");
        }
        for problem in ui.diagnostics() {
            eprintln!("diagnostic: {problem}");
        }
    }
    Ok(())
}
