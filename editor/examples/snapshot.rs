//! Render the editor headlessly to a PNG: no window opens.
//!
//!   cargo run -p secant-editor --example snapshot -- --out editor.png --theme light
//!
//! Shows highlighting, the gutter (numbers, a fold, diff marks), several
//! carets, a selection, search matches, an inlay and a diagnostic block.

use secant::prelude::*;
use secant_editor::display::{BlockStyle, Placement};
use secant_editor::{EditorHandle, EditorStyle, Language, SearchQuery, editor_with};

const BASE: &str = r#"use std::collections::HashMap;

/// Count words in a text.
pub fn count(text: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}

fn main() {
    let text = "the quick brown fox jumps over the lazy dog";
    println!("{:?}", count(text));
}
"#;

const TEXT: &str = r#"use std::collections::HashMap;

/// Count words in a text, ignoring case.
pub fn count(text: &str) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        let word = word.to_lowercase();
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}

#[derive(Debug, Clone, Copy)]
struct Stats {
    words: usize,
    longest: usize,
}

fn stats(text: &str) -> Stats {
    let words = text.split_whitespace();
    Stats { words: words.clone().count(), longest: words.map(str::len).max().unwrap_or(0) }
}

fn main() {
    let text = "The quick brown fox jumps over the lazy dog";
    println!("{:?} {:?}", count(text), stats(text));
}
"#;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let appearance = match value("--theme").as_deref() {
        Some("light") => Appearance::Light,
        _ => Appearance::Dark,
    };
    let hue: f32 = value("--hue").and_then(|v| v.parse().ok()).unwrap_or(265.0);
    let out = value("--out").unwrap_or_else(|| "editor.png".into());
    let theme = ThemeSpec { seed: Seed::new(if appearance == Appearance::Light { 0.97 } else { 0.22 }, 0.5, hue), appearance };
    let (width, height) = (820.0, 560.0);

    let handle = EditorHandle::new(secant_editor::Editor::new(TEXT).with_language(Language::Rust));
    let style = EditorStyle { carets_unfocused: true, ..EditorStyle::default() };
    handle.fit(&style, width, height);
    handle.set_diff_base(Some(BASE.to_string()));
    handle.update(|e| {
        // Fold `stats`'s struct, show an inlay type hint and a diagnostic.
        let s = e.text();
        let open = s.find("struct Stats {").unwrap() + "struct Stats {".len();
        let close = s[open..].find('}').unwrap() + open;
        e.fold_range(open..close);
        let hint = s.find("let words = text").unwrap() + "let words".len();
        e.insert_inlay(hint, ": SplitWhitespace");
        let line = s[..s.find("fn main").unwrap()].lines().count();
        let at = e.buffer().line_start(line - 2);
        e.insert_block(at, Placement::Below, vec!["warning: `longest` is never read".into()], BlockStyle::Warning);
        let _ = e.set_search(SearchQuery::plain("text"));
        // Two carets and a selection.
        let a = s.find("counts.entry").unwrap();
        let b = s.find("Stats { words").unwrap();
        let c = s.find("lazy").unwrap();
        e.set_selections([a..a, b..b + 5, c + 4..c + 4]);
    });

    let view = handle.clone();
    let mut ui = Ui::new(theme, move |cx| column().fill(Tok::Surface).child(editor_with(cx, &view, &style)));
    ui.frame(width, height, 0.0);
    ui.settle(width, height, 1.0 / 120.0, 120);
    let image = secant::gpu::snapshot(ui.scene(), width, height, 2.0)?;
    image.write_png(&out)?;
    eprintln!("wrote {out} ({}x{})", image.width, image.height);
    for problem in ui.diagnostics() {
        eprintln!("diagnostic: {problem}");
    }
    Ok(())
}
