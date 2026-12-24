//! A streamed agent transcript: text arrives in small chunks that split
//! lines and words anywhere, the view stays pinned to the bottom, and each
//! chunk costs the same however long the transcript gets. Renders headless
//! to a PNG at the end (no window opens).
//!
//!   cargo run -p secant-editor --release --example transcript -- --out transcript.png

use std::time::Instant;

use secant::prelude::*;
use secant_editor::{Editor, EditorHandle, EditorStyle, Language, code_block, editor_with};

const REPLY: &str = "## Plan\n\nI'll read `src/buffer.rs`, then fix the anchor bias at insertions.\n\n\
```rust\nfn transform(o: usize, edit: &Edit, bias: Bias) -> usize {\n    if o < edit.old.start { return o; }\n    \
let n = edit.new_len();\n    match bias {\n        Bias::Left => edit.old.start,\n        Bias::Right => edit.old.start + n,\n    }\n}\n```\n\n\
- [x] read the buffer\n- [ ] add a property test\n\n> Running `cargo test -p secant-editor`...\n\n**test result: ok.** 42 passed\n\n";

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)).cloned();
    let turns: usize = args.iter().position(|a| a == "--turns").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(2000);

    let mut editor = Editor::new("").with_language(Language::Markdown);
    editor.set_read_only(true);
    editor.set_soft_wrap(Some(84));
    editor.set_follow_tail(true);
    let handle = EditorHandle::new(editor);
    let style = EditorStyle { gutter: false, current_line: false, indent_guides: false, ..EditorStyle::default() };
    let (width, height) = (720.0, 640.0);
    handle.fit(&style, width, height - 120.0);

    // The last code block of the reply, also shown on its own as a
    // read-only `code_block` that grows by appending.
    let snippet = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let view = handle.clone();
    let shown = snippet.clone();
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.5, 250.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, move |cx| {
        let code = shown.borrow().clone();
        column().fill(Tok::Surface).gap(8.0).child(editor_with(cx, &view, &style)).child(code_block(cx, &code, Language::Rust).margin_xy(8.0, 0.0))
    });

    let mut chunk_times = Vec::new();
    let mut k = 0usize;
    for turn in 0..turns {
        let text = format!("### Turn {}\n\n{REPLY}", turn + 1);
        let mut at = 0;
        while at < text.len() {
            let mut end = (at + 5 + (k * 31) % 41).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            let chunk = &text[at..end];
            let t = Instant::now();
            handle.update(|e| e.append(chunk));
            if turn + 1 == turns {
                // Stream the last code block into the code block too.
                let done = &text[..end];
                if let Some(open) = done.find("```rust\n") {
                    let body = &done[open + 8..];
                    *snippet.borrow_mut() = body.split("```").next().unwrap_or("").to_string();
                }
            }
            handle.notify(&mut ui);
            ui.frame(width, height, 1.0 / 120.0);
            chunk_times.push(t.elapsed());
            at = end;
            k += 1;
        }
    }
    let n = chunk_times.len();
    let mean = |s: &[std::time::Duration]| s.iter().map(|d| d.as_secs_f64()).sum::<f64>() / s.len() as f64 * 1000.0;
    let lines = handle.with(|e| e.buffer().line_count());
    println!(
        "{n} chunks, {lines} lines: per chunk (append + rebuild + layout) first 10% {:.3} ms, last 10% {:.3} ms",
        mean(&chunk_times[..n / 10]),
        mean(&chunk_times[n - n / 10..])
    );
    assert!(handle.with(|e| e.at_bottom()), "the view follows the tail");

    if let Some(out) = out {
        let image = secant::gpu::snapshot(ui.scene(), width, height, 2.0)?;
        image.write_png(&out)?;
        eprintln!("wrote {out} ({}x{})", image.width, image.height);
    }
    for problem in ui.diagnostics() {
        eprintln!("diagnostic: {problem}");
    }
    Ok(())
}
