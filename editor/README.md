# Secant Editor

Text for Secant: a code editor, read-only code blocks, streaming markdown and a
terminal. The models are headless and can be tested on their own. The views use
only Secant's public API.

```rust
use secant::prelude::*;
use secant_editor::{Editor, EditorHandle, EditorStyle, Language, editor_with};

let handle = EditorHandle::new(Editor::new("fn main() {}\n").with_language(Language::Rust));
let style = EditorStyle::default();
handle.fit(&style, 800.0, 600.0);                 // rows and columns for the space given
handle.set_diff_base(Some("fn old() {}\n".into())); // marks in the gutter

let theme = ThemeSpec { seed: Seed::new(0.24, 0.6, 281.0), appearance: Appearance::Dark };
let view = handle.clone();
let mut ui = Ui::new(theme, move |cx| column().child(editor_with(cx, &view, &style)));
ui.frame(800.0, 600.0, 0.0);
```

## Layers

| Module | What it is |
|---|---|
| `buffer` | A rope with anchors, transactions, grouped undo and an edit log |
| `display` | `DisplayMap`: folds, inlays, tabs, soft wrap and blocks, updated only for the lines an edit touched |
| `syntax` | A line-state lexer for each language (Rust, TypeScript and JavaScript, Python, JSON, Markdown, shell, TOML), run only for the lines shown |
| `theme` | Inks for code, solved for the surface like core's own |
| `editor` | Several selections, every editing command, find and replace, folding, following the end |
| `keymap` | The keys of a macOS text view |
| `diff` | Line hunks with the changed words, unified and side by side, applied or reverted as one undo step |
| `view` | `editor`, `code_block`, and `editor_card` with the `kit` feature |
| `markdown` | A streaming model and its view |
| `terminal` | A terminal on libghostty-vt, with the `term` feature |
| `workspace` | Commands as blocks, an editor for the prompt, and shell integration, with the `workspace` feature |

## Text that streams

Appending to an editor or a markdown view costs the same however long it is.

```rust
use secant::prelude::*;
use secant_editor::markdown::{MarkdownHandle, MarkdownStyle, markdown_with};

let theme = ThemeSpec { seed: Seed::new(0.24, 0.6, 281.0), appearance: Appearance::Light };
let handle = MarkdownHandle::default();
let view = handle.clone();
let mut ui = Ui::new(theme, move |cx| {
    column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default()))
});

for chunk in ["## Tide ta", "bles\n\nHigh water at **six", "**.\n"] {
    handle.push_bytes(chunk.as_bytes());     // chunks may split a character anywhere
    handle.notify(&mut ui);
}
handle.finish();
ui.frame(600.0, 400.0, 0.0);
```

- A block that has ended is parsed once and never again. Only the last one is
  parsed again as text arrives.
- Markup that is not closed yet is shown as if it were, so words do not flip
  between styles when the closing mark comes.
- Only the blocks in view are built. The view follows the end until someone
  scrolls up, and then holds still.
- Text can be selected across blocks and copied as plain text or as markdown.

## The terminal

libghostty-vt does the emulation: parsing, screens, scrollback, selection and the
encoding of keys. The view draws the grid and runs the program on a pty.

Build the library once. It needs Zig 0.17:

```sh
CARGO_TARGET_DIR="$PWD/target" editor/term/fetch-libghostty.sh
cargo run --release -p secant-editor --features term --example play_terminal
```

- The 16 ANSI colors are solved for the surface, so they read in light and dark.
- Pasted text that could run a command is refused. The host can ask, then call
  `paste(text, true)`.
- Output is read on another thread, which wakes the view. Nothing polls.
- VoiceOver reads the screen as text and follows the cursor.

## Performance

Release build on an Apple Silicon Mac:

| | |
|---|---|
| Open 1,000,000 lines, to the first frame | 97 ms |
| Open them scrolled to the middle | 371 ms |
| Edit in the middle of 1,000,000 lines | 0.14 ms mean, 0.34 ms at worst |
| Append a chunk to a 100,000-line stream | 0.09 ms at the start, 0.10 ms at the end |

```sh
cargo test -p secant-editor --release --test perf -- --ignored --nocapture --test-threads 1
cargo test -p secant-editor --release --test markdown_perf -- --ignored --nocapture
```

## Limits

- The editor does not draw a composition while an input method is composing. It
  inserts the text when it is committed.
- Folds follow indentation and brackets, not a syntax tree.
- Lines wrap at a column, not at a width in points.
- Opening a file scrolled to the middle lexes everything above it.
- Markdown shows images as placeholders and raw HTML as text. It has no footnotes
  or math, and it wraps prose from left to right only.
- Shell integration has tests for zsh and bash, not for fish.
