//! Performance gates. The `#[ignore]`d tests are the real ones; run them in
//! release and read the printed timings:
//!
//!   cargo test -p secant-editor --release --test perf -- --ignored --nocapture --test-threads 1
//!
//! The others are debug-build smoke versions at a smaller scale that check
//! the same shape (nothing quadratic, nothing that hangs) in the normal suite.

#![allow(clippy::single_range_in_vec_init)]

use std::time::{Duration, Instant};

use secant::prelude::*;
use secant_editor::{EditorHandle, EditorStyle, Editor, Language, Viewport, editor_with};

const VIEW: Viewport = Viewport { rows: 50, cols: 120 };

fn rust_source(lines: usize) -> String {
    let body = [
        "pub fn handle_{n}(input: &str, limit: usize) -> Result<Vec<u32>, String> {",
        "    // Parse every number below the limit; /* inline */ comments too.",
        "    let mut out = Vec::with_capacity(limit);",
        "    for (i, part) in input.split(',').enumerate() {",
        "        let value: u32 = part.trim().parse().map_err(|e| format!(\"{i}: {e:?}\"))?;",
        "        if value as usize > limit { break; }",
        "        out.push(value * 0x1F + 'a' as u32);",
        "    }",
        "    Ok(out)",
        "}",
    ];
    let mut s = String::with_capacity(lines * 48);
    for i in 0..lines {
        let line = body[i % body.len()];
        if i % body.len() == 0 {
            s.push_str(&line.replace("{n}", &i.to_string()));
        } else {
            s.push_str(line);
        }
        s.push('\n');
    }
    s
}

/// Everything a first frame needs from the model: visible display rows and
/// their highlight spans.
fn touch_visible(editor: &Editor) -> usize {
    let rows = editor.display().rows(editor.visible_rows(), 0..u32::MAX);
    let mut n = 0;
    for r in &rows {
        n += editor.highlighter().spans(r.line).len();
    }
    n + rows.len()
}

fn time<R>(f: impl FnOnce() -> R) -> (R, Duration) {
    let t = Instant::now();
    let r = f();
    (r, t.elapsed())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Open a document and lay out its first frame, at the top or (the worst
/// case: everything above must be lexed for the right state) the middle.
fn open(lines: usize, middle: bool) -> (Duration, Duration, Duration) {
    let text = rust_source(lines);
    let ((editor, model), total_model) = time(|| {
        let (mut editor, _) = time(|| Editor::new(&text).with_language(Language::Rust));
        editor.set_viewport(VIEW);
        if middle {
            editor.set_scroll_top((lines / 2) as f32);
        }
        let (_, t) = time(|| touch_visible(&editor));
        (editor, t)
    });
    // The first frame's layout through the real view.
    let handle = EditorHandle::new(editor);
    let view = handle.clone();
    let (_, frame) = time(|| {
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.22, 0.5, 265.0), appearance: Appearance::Dark }, move |cx| {
            editor_with(cx, &view, &EditorStyle::default())
        });
        ui.frame(1000.0, 1040.0, 0.0);
    });
    (total_model, model, frame)
}

fn mid_edits(lines: usize, edits: usize) -> Vec<Duration> {
    let mut editor = Editor::new(&rust_source(lines)).with_language(Language::Rust);
    editor.set_viewport(VIEW);
    let line = lines / 2;
    let at = editor.buffer().line_start(line) + 4;
    editor.set_selections([at..at]);
    editor.autoscroll();
    touch_visible(&editor);
    let mut out = Vec::new();
    for i in 0..edits {
        let (_, t) = time(|| {
            // Typing, with a block comment opened and closed now and then:
            // the worst case for highlighting (the rest of the file changes).
            let text = match i % 50 {
                10 => "/*",
                11 => "*/",
                _ => "x",
            };
            editor.insert(text);
            touch_visible(&editor);
        });
        out.push(t);
    }
    out
}

fn scroll_cost(lines: usize) -> Duration {
    let mut editor = Editor::new(&rust_source(lines)).with_language(Language::Rust);
    editor.set_viewport(VIEW);
    // Jump to a far place once (lexing the way there is the one-time cost
    // of a jump), then measure scrolling around there.
    editor.set_scroll_top((lines as f32) * 0.75);
    touch_visible(&editor);
    let (_, t) = time(|| {
        for _ in 0..200 {
            editor.scroll_by(3.0);
            touch_visible(&editor);
        }
    });
    t / 200
}

fn stream(lines: usize) -> (Vec<Duration>, usize) {
    let mut editor = Editor::new("").with_language(Language::Markdown);
    editor.set_viewport(VIEW);
    editor.set_follow_tail(true);
    let source = rust_source(lines);
    let mut times = Vec::new();
    let mut at = 0;
    let mut k = 0usize;
    while at < source.len() {
        // Small, uneven chunks that split lines (and words) anywhere.
        let len = 7 + (k * 37) % 53;
        let mut end = (at + len).min(source.len());
        while !source.is_char_boundary(end) {
            end += 1;
        }
        let chunk = &source[at..end];
        let (_, t) = time(|| {
            editor.append(chunk);
            touch_visible(&editor);
        });
        times.push(t);
        at = end;
        k += 1;
    }
    assert_eq!(editor.buffer().line_count(), lines + 1);
    assert!(editor.at_bottom(), "streaming keeps the view pinned to the bottom");
    (times, editor.highlighter().lines_lexed() as usize)
}

fn long_line(bytes: usize) -> (Duration, Duration, Duration) {
    let mut line = String::with_capacity(bytes + 1);
    let word = "lorem ipsum \"dolor\" sit 42 amet, ";
    while line.len() < bytes {
        line.push_str(word);
    }
    let (mut editor, open) = time(|| {
        let mut e = Editor::new(&line).with_language(Language::Rust);
        e.set_viewport(VIEW);
        e.set_soft_wrap(Some(120));
        touch_visible(&e);
        e
    });
    let (_, end) = time(|| {
        editor.run(secant_editor::Command::Move(secant_editor::Motion::DocEnd));
        editor.autoscroll();
        touch_visible(&editor);
    });
    let mid = line.len() / 2;
    let (_, edit) = time(|| {
        editor.set_selections([mid..mid]);
        editor.insert("y");
        editor.autoscroll();
        touch_visible(&editor);
    });
    (open, end, edit)
}

fn summary(times: &[Duration]) -> (f64, f64, f64) {
    let mut v: Vec<f64> = times.iter().map(|&d| ms(d)).collect();
    v.sort_by(f64::total_cmp);
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    (mean, v[v.len() / 2], v[(v.len() * 99 / 100).min(v.len() - 1)])
}

// --- Release gates ---------------------------------------------------------

#[test]
#[ignore]
fn gate_open_million_lines() {
    for middle in [false, true] {
        let (model_total, visible, frame) = open(1_000_000, middle);
        let at = if middle { "scrolled to the middle" } else { "at the top" };
        println!(
            "open 1,000,000 lines {at}: model {:.1} ms (of which visible rows+spans {:.2} ms), first frame build+layout {:.1} ms, total {:.1} ms",
            ms(model_total),
            ms(visible),
            ms(frame),
            ms(model_total + frame)
        );
        assert!(model_total + frame < Duration::from_millis(500));
    }
}

#[test]
#[ignore]
fn gate_mid_file_edit() {
    let times = mid_edits(1_000_000, 500);
    let (mean, median, p99) = summary(&times);
    let max = times.iter().max().map(|&d| ms(d)).unwrap_or(0.0);
    println!("mid-file edit in 1,000,000 lines (incl. display map + highlight): mean {mean:.3} ms, median {median:.3} ms, p99 {p99:.3} ms, max {max:.3} ms");
    assert!(p99 < 8.3 / 4.0, "p99 must be well under a 120 Hz frame");
}

#[test]
#[ignore]
fn gate_scroll_independent_of_size() {
    let small = scroll_cost(10_000);
    let big = scroll_cost(1_000_000);
    println!("scroll step (3 rows, visible rows+spans): 10k lines {:.3} ms, 1M lines {:.3} ms", ms(small), ms(big));
    assert!(big.as_secs_f64() < small.as_secs_f64() * 3.0 + 0.0002);
}

#[test]
#[ignore]
fn gate_stream_hundred_thousand_lines() {
    let (times, lexed) = stream(100_000);
    let n = times.len();
    let (first, _, _) = summary(&times[..n / 10]);
    let (last, _, last_p99) = summary(&times[n - n / 10..]);
    println!("stream 100,000 lines in {n} chunks: first 10% mean {first:.4} ms, last 10% mean {last:.4} ms (p99 {last_p99:.4} ms), lines lexed {lexed}");
    assert!(last < first * 3.0 + 0.01, "per-chunk cost must stay flat");
    assert!(lexed < 100_000 * 2, "earlier lines are never re-lexed");
}

#[test]
#[ignore]
fn gate_five_megabyte_line() {
    let (open, end, edit) = long_line(5 * 1024 * 1024);
    println!("5 MB single line (soft wrap 120): open {:.1} ms, jump to end {:.1} ms, edit in the middle {:.1} ms", ms(open), ms(end), ms(edit));
    assert!(open + end + edit < Duration::from_secs(2));
}

// --- Debug smoke versions ----------------------------------------------------

#[test]
#[ignore]
fn gate_view_build() {
    let handle = EditorHandle::new(Editor::new(&rust_source(1000)).with_language(Language::Rust));
    handle.update(|e| e.set_viewport(Viewport { rows: 60, cols: 100 }));
    let view = handle.clone();
    let theme = ThemeSpec { seed: Seed::new(0.22, 0.5, 265.0), appearance: Appearance::Dark };
    let mut ui = Ui::new(theme, move |cx| editor_with(cx, &view, &EditorStyle::default()));
    ui.frame(1000.0, 1300.0, 0.0);
    let mut times = Vec::new();
    for i in 0..600 {
        handle.update(|e| e.set_selections([40 + i..90 + i]));
        handle.notify(&mut ui);
        times.push(time(|| ui.frame(1000.0, 1300.0, 0.016)).1);
    }
    let (mean, median, p99) = summary(&times[100..]);
    println!("60 rows built and drawn again: mean {mean:.4} ms, median {median:.4} ms, p99 {p99:.4} ms");
    assert!(median < 4.0, "{median:.3} ms");
}

#[test]
fn smoke_open() {
    let (model, _, frame) = open(20_000, true);
    assert!(model + frame < Duration::from_secs(5));
}

#[test]
fn smoke_mid_edit() {
    let times = mid_edits(20_000, 60);
    assert!(times.iter().all(|t| *t < Duration::from_millis(250)));
}

#[test]
fn smoke_scroll() {
    let small = scroll_cost(2_000);
    let big = scroll_cost(40_000);
    assert!(big.as_secs_f64() < small.as_secs_f64() * 4.0 + 0.002, "small {small:?} big {big:?}");
}

#[test]
fn smoke_stream() {
    let (times, lexed) = stream(5_000);
    let n = times.len();
    let first: Duration = times[..n / 10].iter().sum();
    let last: Duration = times[n - n / 10..].iter().sum();
    assert!(last < first * 4 + Duration::from_millis(20), "first {first:?} last {last:?}");
    assert!(lexed < 5_000 * 2);
}

#[test]
fn smoke_long_line() {
    let (open, end, edit) = long_line(256 * 1024);
    assert!(open + end + edit < Duration::from_secs(10));
}
