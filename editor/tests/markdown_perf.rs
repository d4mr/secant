//! Streaming markdown performance. The `#[ignore]`d gate is the real one:
//!
//!   cargo test -p secant-editor --release --test markdown_perf -- --ignored --nocapture
//!
//! The smoke test checks the same shape at a smaller scale in debug.

use std::time::Instant;

use secant::prelude::*;
use secant_editor::markdown::{MarkdownHandle, MarkdownStyle, markdown_with};

const TURN: &str = include_str!("../examples/agent_turn.md");

struct Run {
    lines: usize,
    chunks: usize,
    model_first: f64,
    model_last: f64,
    frame_first: f64,
    frame_last: f64,
    frame_p99_last: f64,
}

fn stream(lines_wanted: usize, frames_at_ends: usize) -> Run {
    let turn_lines = TURN.lines().count();
    let turns = lines_wanted.div_ceil(turn_lines);
    let mut text = String::with_capacity(turns * TURN.len());
    for t in 0..turns {
        text.push_str(&format!("### Turn {t}\n\n"));
        text.push_str(TURN);
    }
    let handle = MarkdownHandle::default();
    let view = handle.clone();
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.2, 0.4, 250.0), appearance: Appearance::Dark }, move |cx| {
        column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default()))
    });
    ui.frame(800.0, 900.0, 0.0);
    let bytes = text.as_bytes();
    let mut cuts = Vec::new();
    let (mut at, mut k) = (0usize, 0usize);
    while at < bytes.len() {
        let end = (at + 4 + (k * 37) % 40).min(bytes.len());
        cuts.push((at, end));
        at = end;
        k += 1;
    }
    let n = cuts.len();
    let mut model = Vec::with_capacity(n);
    let mut frames_first = Vec::new();
    let mut frames_last = Vec::new();
    for (i, &(a, b)) in cuts.iter().enumerate() {
        let t = Instant::now();
        handle.push_bytes(&bytes[a..b]);
        model.push(t.elapsed().as_secs_f64() * 1000.0);
        // A frame per chunk at both ends; in between the host coalesces
        // chunks into frames (one every 64 chunks here).
        let at_end = i < frames_at_ends || i >= n - frames_at_ends;
        if at_end || i % 64 == 0 {
            let t = Instant::now();
            handle.notify(&mut ui);
            ui.frame(800.0, 900.0, 1.0 / 120.0);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if i < frames_at_ends {
                frames_first.push(ms);
            } else if i >= n - frames_at_ends {
                frames_last.push(ms);
            }
        }
    }
    assert!(handle.following());
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len().max(1) as f64;
    let mut sorted = frames_last.clone();
    sorted.sort_by(f64::total_cmp);
    Run {
        lines: text.lines().count(),
        chunks: n,
        model_first: mean(&model[..n / 10]),
        model_last: mean(&model[n - n / 10..]),
        frame_first: mean(&frames_first),
        frame_last: mean(&frames_last),
        frame_p99_last: sorted.get(sorted.len() * 99 / 100).copied().unwrap_or(0.0),
    }
}

#[test]
fn streaming_cost_is_flat_smoke() {
    let r = stream(3000, 200);
    assert!(r.model_last < r.model_first * 3.0 + 0.05, "model per chunk grew: {:.4} -> {:.4} ms", r.model_first, r.model_last);
    assert!(r.frame_last < r.frame_first * 3.0 + 1.0, "frame per chunk grew: {:.3} -> {:.3} ms", r.frame_first, r.frame_last);
}

#[test]
#[ignore]
fn streaming_100k_lines() {
    let r = stream(100_000, 2000);
    println!(
        "{} lines in {} chunks: model per chunk first 10% {:.4} ms, last 10% {:.4} ms; push + rebuild + layout per chunk, first 2000 {:.3} ms, last 2000 {:.3} ms (p99 {:.3})",
        r.lines, r.chunks, r.model_first, r.model_last, r.frame_first, r.frame_last, r.frame_p99_last
    );
    assert!(r.model_last < r.model_first * 2.0 + 0.01);
    assert!(r.frame_last < r.frame_first * 2.0 + 0.5);
}
