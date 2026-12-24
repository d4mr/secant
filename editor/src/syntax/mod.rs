//! Incremental syntax highlighting.
//!
//! The [`Highlighter`] keeps the lexer state at the start of every line.
//! States before the first edited line stay valid; after an edit it re-lexes
//! forward from the edited line only until a line ends in the same state the
//! old text had there, and then trusts every old state after it. States are
//! computed lazily, up to the last line anyone asked about, so opening a
//! million-line file lexes one screen.
//!
//! Spans come per line, on demand, and are cached until the next edit.

pub mod language;
pub mod lexer;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub use language::Language;
pub use lexer::{Highlight, LexState, Span, lex_line};

use crate::buffer::{Buffer, Snapshot};

/// Lines in a row longer than this are lexed only up to the visible
/// part for spans; the end state is still computed over the whole line.
const SPAN_CACHE_LIMIT: usize = 4096;

#[derive(Debug)]
struct Inner {
    /// `states[i]` is the state at the start of line `i`.
    states: Vec<LexState>,
    /// `states[..valid]` are correct.
    valid: usize,
    /// `states[valid..guess_to]` were correct for the old text; they are
    /// trusted again once a line at or after `dirty_to` ends in the state
    /// stored for the next line.
    guess_to: usize,
    dirty_to: usize,
    spans: HashMap<usize, Rc<[Span]>>,
    /// Lines lexed since creation, for tests that check work is not redone.
    lexed: u64,
}

/// Per-line syntax highlighting that updates incrementally from the
/// buffer's edit log.
#[derive(Debug)]
pub struct Highlighter {
    language: Language,
    version: u64,
    snapshot: Snapshot,
    inner: RefCell<Inner>,
}

impl Highlighter {
    pub fn new(buffer: &Buffer, language: Language) -> Highlighter {
        let lines = buffer.line_count();
        Highlighter {
            language,
            version: buffer.version(),
            snapshot: buffer.snapshot(),
            inner: RefCell::new(Inner {
                states: vec![LexState::default(); lines],
                valid: 1,
                guess_to: 1,
                dirty_to: 0,
                spans: HashMap::new(),
                lexed: 0,
            }),
        }
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn set_language(&mut self, buffer: &Buffer, language: Language) {
        if language != self.language {
            *self = Highlighter::new(buffer, language);
        }
    }

    /// Lines lexed so far (a counter for tests and benchmarks).
    pub fn lines_lexed(&self) -> u64 {
        self.inner.borrow().lexed
    }

    /// Lines whose start state is known to be correct.
    pub fn valid_lines(&self) -> usize {
        self.inner.borrow().valid
    }

    /// Catch up with the buffer's edits.
    pub fn sync(&mut self, buffer: &Buffer) {
        let changes = buffer.edits_since(self.version);
        if changes.is_empty() {
            return;
        }
        let inner = self.inner.get_mut();
        inner.spans.clear();
        let shift = |l: usize, start: usize, old: usize, new: usize| {
            if l <= start {
                l
            } else if l >= start + old {
                l + new - old
            } else {
                start + new
            }
        };
        for change in changes {
            let le = change.lines;
            // The start states of lines start+1 ..= start+old-1 belonged to
            // replaced lines; the line after keeps its (now a guess) state.
            let a = (le.start + 1).min(inner.states.len());
            let b = (le.start + le.old_lines).min(inner.states.len()).max(a);
            inner.states.splice(a..b, std::iter::repeat_n(LexState::default(), le.new_lines - 1));
            if inner.valid > le.start + 1 {
                // Everything from here on is a guess.
                inner.guess_to = inner.guess_to.max(inner.valid);
                inner.valid = le.start + 1;
            }
            inner.guess_to = shift(inner.guess_to, le.start, le.old_lines, le.new_lines);
            inner.dirty_to = shift(inner.dirty_to, le.start, le.old_lines, le.new_lines).max(le.start + le.new_lines);
        }
        inner.guess_to = inner.guess_to.min(inner.states.len());
        self.snapshot = buffer.snapshot();
        self.version = buffer.version();
        debug_assert_eq!(inner.states.len(), self.snapshot.line_count());
    }

    /// The lexer state at the start of `line`, lexing forward as needed.
    pub fn state_at(&self, line: usize) -> LexState {
        let mut inner = self.inner.borrow_mut();
        let line = line.min(inner.states.len().saturating_sub(1));
        let mut scratch = Vec::new();
        while inner.valid <= line {
            let i = inner.valid - 1;
            let start = inner.states[i];
            scratch.clear();
            let end = self.lex(i, start, &mut scratch, usize::MAX);
            inner.lexed += 1;
            let next = i + 1;
            if next >= inner.dirty_to && next < inner.guess_to && inner.states[next] == end {
                inner.valid = inner.guess_to;
                continue;
            }
            inner.states[next] = end;
            inner.valid = next + 1;
            if inner.valid >= inner.guess_to {
                inner.guess_to = inner.valid;
            }
        }
        inner.states[line]
    }

    fn lex(&self, line: usize, state: LexState, spans: &mut Vec<Span>, _limit: usize) -> LexState {
        let slice = self.snapshot.line_slice(line);
        match slice.as_str() {
            Some(text) => lex_line(self.language, state, text, spans),
            None => lex_line(self.language, state, &slice.to_string(), spans),
        }
    }

    /// The spans of a line (byte ranges within the line).
    pub fn spans(&self, line: usize) -> Rc<[Span]> {
        if line >= self.snapshot.line_count() {
            return Rc::from(Vec::new());
        }
        if let Some(spans) = self.inner.borrow().spans.get(&line) {
            return spans.clone();
        }
        let state = self.state_at(line);
        let mut spans = Vec::new();
        self.lex(line, state, &mut spans, SPAN_CACHE_LIMIT);
        let spans: Rc<[Span]> = spans.into();
        let mut inner = self.inner.borrow_mut();
        if inner.spans.len() > 1024 {
            inner.spans.clear();
        }
        inner.spans.insert(line, spans.clone());
        spans
    }

    /// The highlight at a byte offset in the buffer (for tests and agents).
    pub fn highlight_at(&self, offset: usize) -> Highlight {
        let line = self.snapshot.line_of(offset);
        let col = (offset - self.snapshot.line_start(line)) as u32;
        self.spans(line)
            .iter()
            .find(|s| s.start <= col && col < s.end)
            .map(|s| s.highlight)
            .unwrap_or(Highlight::Plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;

    /// Lex every line from scratch.
    fn reference(text: &str, language: Language) -> Vec<Vec<Span>> {
        let mut state = LexState::default();
        text.split('\n')
            .map(|line| {
                let mut spans = Vec::new();
                state = lex_line(language, state, line, &mut spans);
                spans
            })
            .collect()
    }

    #[test]
    fn incremental_matches_from_scratch() {
        let pieces = ["/*", "*/", "\"", "'", "\n", "fn x", " ", "`", "\"\"\"", "#", "```rust\n", "```\n", "a", "\\"];
        for language in Language::ALL {
            for seed in 0..12 {
                let mut rng = Rng::new(seed);
                let mut buffer = Buffer::new("");
                let mut h = Highlighter::new(&buffer, language);
                for _ in 0..60 {
                    let len = buffer.len();
                    let a = buffer.clip(rng.below(len + 1), crate::Bias::Left);
                    let b = buffer.clip((a + rng.below(4)).min(len), crate::Bias::Left);
                    let text: String = (0..rng.below(4)).map(|_| *rng.pick(&pieces)).collect();
                    buffer.edit([(a..b, text.as_str())]);
                    h.sync(&buffer);
                    // Look at a random line first, as a view scrolled there would.
                    let probe = rng.below(buffer.line_count());
                    let _ = h.spans(probe);
                    let want = reference(&buffer.text(), language);
                    for (line, spans) in want.iter().enumerate() {
                        assert_eq!(&*h.spans(line), spans.as_slice(), "{language:?} seed {seed} line {line}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_edit_below_the_view_lexes_nothing_above_it() {
        let text = "let a = 1;\n".repeat(1000);
        let mut buffer = Buffer::new(&text);
        let mut h = Highlighter::new(&buffer, Language::Rust);
        let _ = h.spans(999);
        let before = h.lines_lexed();
        let o = buffer.line_start(500);
        buffer.edit([(o..o, "x")]);
        h.sync(&buffer);
        let _ = h.spans(999);
        // Line 500 is re-lexed, its end state matches, and the rest is trusted.
        assert_eq!(h.lines_lexed() - before, 1);
        // Opening a block comment re-lexes until it closes (here: never).
        let o = buffer.line_start(10);
        buffer.edit([(o..o, "/*")]);
        h.sync(&buffer);
        let _ = h.spans(999);
        assert!(h.highlight_at(buffer.line_start(999)) == Highlight::Comment);
    }
}
