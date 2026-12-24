//! The prompt editor: a real editor buffer (selections, carets, undo, word
//! motions, shell highlighting) with what a shell prompt adds on top:
//! Enter runs, up and down walk history by prefix, Tab completes, ctrl-r
//! searches history.

use std::path::Path;
use std::rc::Rc;

use secant::{Key, KeyPress};

use super::complete::{Completion, CompletionContext, CompletionProvider, HistoryCompletion, PathCompletion, common_prefix, word_before};
use super::history::History;
use crate::editor::Editor;
use crate::syntax::Language;
use crate::view::EditorHandle;

/// What a key did, for the pane to act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not a prompt key: the editor's own bindings take it.
    Ignored,
    /// Handled here.
    Handled,
    /// Run this command. `confirmed`: the user already agreed to run
    /// several lines one by one.
    Submit { text: String, confirmed: bool },
    /// ctrl-d on an empty prompt: end the shell's input.
    EndOfInput,
    /// ctrl-l: clear the blocks.
    Clear,
}

/// The completion menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub items: Vec<Completion>,
    pub selected: usize,
}

/// The history search panel (ctrl-r).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub query: String,
    /// History indexes, best first.
    pub results: Vec<usize>,
    pub selected: usize,
}

/// Walking history with up and down.
#[derive(Clone, Debug)]
struct Walk {
    /// The history entry shown (`None`: the draft).
    index: Option<usize>,
    /// What was typed when the walk started: entries must start with it.
    prefix: String,
    draft: String,
    /// The text last shown, to notice edits.
    shown: String,
}

/// The prompt editor's state.
pub struct PromptInput {
    pub editor: EditorHandle,
    walk: Option<Walk>,
    menu: Option<Menu>,
    search: Option<Search>,
    /// Lines the user was asked to confirm running one by one.
    confirm: Option<usize>,
    providers: Vec<Rc<dyn CompletionProvider>>,
}

impl Default for PromptInput {
    fn default() -> Self {
        PromptInput::new()
    }
}

impl PromptInput {
    /// An empty prompt with shell highlighting, completing paths and
    /// history.
    pub fn new() -> PromptInput {
        let editor = Editor::new("").with_language(Language::Shell);
        PromptInput {
            editor: EditorHandle::new(editor),
            walk: None,
            menu: None,
            search: None,
            confirm: None,
            providers: vec![Rc::new(PathCompletion { limit: 200 }), Rc::new(HistoryCompletion::default())],
        }
    }

    /// Replace the completion providers (asked in order; offers are listed
    /// in that order).
    pub fn set_providers(&mut self, providers: Vec<Rc<dyn CompletionProvider>>) {
        self.providers = providers;
    }

    pub fn text(&self) -> String {
        self.editor.with(|e| e.text())
    }

    /// Replace the text, caret at the end.
    pub fn set_text(&mut self, text: &str) {
        self.editor.update(|e| {
            e.set_text(text);
            let end = e.buffer().len();
            e.set_selections([end..end]);
            e.autoscroll();
        });
    }

    pub fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    pub fn search(&self) -> Option<&Search> {
        self.search.as_ref()
    }

    /// Lines waiting for the user to confirm running them one by one.
    pub fn confirming(&self) -> Option<usize> {
        self.confirm
    }

    /// The pane could not run several lines as one: ask (the next Enter
    /// confirms).
    pub fn ask_confirm(&mut self, lines: usize) {
        self.confirm = Some(lines);
    }

    /// The command ran: start over.
    pub fn submitted(&mut self) {
        self.set_text("");
        self.editor.update(|e| e.sync());
        self.walk = None;
        self.menu = None;
        self.search = None;
        self.confirm = None;
    }

    /// Typed text: goes to the search query while searching (else the
    /// editor inserts it). Returns whether it was taken.
    pub fn typed(&mut self, text: &str, history: &History) -> bool {
        self.confirm = None;
        self.menu = None;
        if let Some(search) = &mut self.search {
            search.query.push_str(text);
            search.results = history.search(&search.query, 50);
            search.selected = 0;
            return true;
        }
        false
    }

    /// A key press. `cwd` is where paths complete from.
    pub fn key(&mut self, press: KeyPress, history: &History, cwd: Option<&Path>) -> Outcome {
        let m = press.modifiers;
        let plain = !m.shift && !m.alt && !m.cmd && !m.ctrl;
        let ctrl = |c: char| m.ctrl && !m.alt && !m.cmd && matches!(press.key, Key::Char(k) if k.eq_ignore_ascii_case(&c));

        if self.search.is_some() {
            return self.search_key(press, plain, ctrl('r'), history);
        }
        if let Some(menu) = &mut self.menu {
            match press.key {
                Key::Up if plain => {
                    menu.selected = (menu.selected + menu.items.len() - 1) % menu.items.len();
                    return Outcome::Handled;
                }
                Key::Down if plain => {
                    menu.selected = (menu.selected + 1) % menu.items.len();
                    return Outcome::Handled;
                }
                Key::Tab | Key::Enter if plain => {
                    let item = menu.items[menu.selected].clone();
                    self.menu = None;
                    self.apply(&item);
                    return Outcome::Handled;
                }
                Key::Escape => {
                    self.menu = None;
                    return Outcome::Handled;
                }
                // Anything else closes the menu and does what it does.
                _ => self.menu = None,
            }
        }
        if !matches!(press.key, Key::Enter) {
            self.confirm = None;
        }
        match press.key {
            Key::Enter if plain => {
                let text = self.text();
                if text.trim().is_empty() {
                    return Outcome::Handled;
                }
                let lines = text.lines().count();
                let confirmed = self.confirm == Some(lines);
                Outcome::Submit { text, confirmed }
            }
            Key::Up if plain && self.on_edge(true) => {
                self.walk(true, history);
                Outcome::Handled
            }
            Key::Down if plain && self.on_edge(false) => {
                if self.walk.is_some() {
                    self.walk(false, history);
                    Outcome::Handled
                } else {
                    Outcome::Ignored
                }
            }
            Key::Tab if plain => {
                self.complete(history, cwd);
                Outcome::Handled
            }
            _ if ctrl('r') => {
                self.search = Some(Search { query: String::new(), results: history.search("", 50), selected: 0 });
                Outcome::Handled
            }
            _ if ctrl('c') => {
                self.set_text("");
                self.walk = None;
                Outcome::Handled
            }
            _ if ctrl('d') && self.text().is_empty() => Outcome::EndOfInput,
            _ if ctrl('l') => Outcome::Clear,
            _ => Outcome::Ignored,
        }
    }

    fn search_key(&mut self, press: KeyPress, plain: bool, again: bool, history: &History) -> Outcome {
        let Some(search) = &mut self.search else { return Outcome::Ignored };
        match press.key {
            Key::Escape => self.search = None,
            Key::Enter | Key::Tab if plain => {
                let chosen = search.results.get(search.selected).and_then(|&i| history.get(i)).map(str::to_string);
                self.search = None;
                if let Some(text) = chosen {
                    self.set_text(&text);
                }
            }
            Key::Up if plain => search.selected = (search.selected + 1).min(search.results.len().saturating_sub(1)),
            Key::Down if plain => search.selected = search.selected.saturating_sub(1),
            _ if again => search.selected = (search.selected + 1).min(search.results.len().saturating_sub(1)),
            Key::Backspace => {
                search.query.pop();
                search.results = history.search(&search.query, 50);
                search.selected = 0;
            }
            _ if press.modifiers.ctrl && matches!(press.key, Key::Char('c' | 'g')) => self.search = None,
            // Typed characters arrive as text.
            Key::Char(_) if !press.modifiers.ctrl && !press.modifiers.cmd => return Outcome::Ignored,
            _ => {}
        }
        Outcome::Handled
    }

    /// Whether the only caret sits on the first (`up`) or last line.
    fn on_edge(&self, up: bool) -> bool {
        self.editor.with(|e| {
            let sels = e.selections();
            if sels.len() != 1 || !sels[0].is_empty() {
                return false;
            }
            let line = e.buffer().line_of(sels[0].head);
            if up { line == 0 } else { line + 1 >= e.buffer().line_count() }
        })
    }

    fn walk(&mut self, older: bool, history: &History) {
        let text = self.text();
        let walk = match self.walk.take() {
            Some(w) if w.shown == text => w,
            // Edited since (or not walking): start from what is typed.
            _ => Walk { index: None, prefix: if text.contains('\n') { String::new() } else { text.clone() }, draft: text.clone(), shown: text.clone() },
        };
        let mut walk = walk;
        let next = if older {
            history.older(&walk.prefix, walk.index, &text).map(Some)
        } else {
            match walk.index {
                Some(i) => Some(history.newer(&walk.prefix, i, &text)),
                None => None,
            }
        };
        match next {
            Some(Some(i)) => {
                walk.index = Some(i);
                walk.shown = history.get(i).unwrap_or_default().to_string();
            }
            // Past the newest: back to the draft.
            Some(None) if !older => {
                walk.index = None;
                walk.shown = walk.draft.clone();
            }
            _ => {}
        }
        if walk.shown != text {
            let shown = walk.shown.clone();
            self.set_text(&shown);
        }
        self.walk = (walk.index.is_some()).then_some(walk);
    }

    fn complete(&mut self, history: &History, cwd: Option<&Path>) {
        let (text, cursor) = self.editor.with(|e| (e.text(), e.newest().head));
        let cx = CompletionContext { text: &text, cursor, word: word_before(&text, cursor), cwd, history };
        let mut items: Vec<Completion> = Vec::new();
        for p in &self.providers {
            for item in p.complete(&cx) {
                if !items.iter().any(|i| i.insert == item.insert && i.replace == item.replace) {
                    items.push(item);
                }
            }
        }
        match items.len() {
            0 => {}
            1 => self.apply(&items[0]),
            _ => {
                // Fill in what every offer shares, then show the menu.
                if let Some((range, prefix)) = common_prefix(&items)
                    && prefix.len() > range.len()
                    && text.get(range.clone()).is_some_and(|w| prefix.starts_with(w))
                {
                    self.replace(range.clone(), &prefix);
                    for item in &mut items {
                        item.replace = range.start..range.start + prefix.len();
                    }
                }
                self.menu = Some(Menu { items, selected: 0 });
            }
        }
    }

    fn apply(&mut self, item: &Completion) {
        self.replace(item.replace.clone(), &item.insert);
    }

    fn replace(&mut self, range: std::ops::Range<usize>, with: &str) {
        self.editor.update(|e| {
            let range = e.buffer().clip_range(range);
            let end = range.start + with.len();
            e.edit([(range, with)]);
            e.set_selections([end..end]);
            e.autoscroll();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secant::Modifiers;

    fn press(key: Key) -> KeyPress {
        KeyPress::new(key, Modifiers::default())
    }

    fn ctrl(c: char) -> KeyPress {
        KeyPress::new(Key::Char(c), Modifiers { ctrl: true, ..Modifiers::default() })
    }

    fn history(entries: &[&str]) -> History {
        let mut h = History::default();
        for e in entries {
            h.push(e);
        }
        h
    }

    #[test]
    fn enter_submits_and_blank_does_nothing() {
        let h = History::default();
        let mut p = PromptInput::new();
        assert_eq!(p.key(press(Key::Enter), &h, None), Outcome::Handled, "nothing to run");
        p.set_text("ls -la");
        assert_eq!(p.key(press(Key::Enter), &h, None), Outcome::Submit { text: "ls -la".into(), confirmed: false });
        p.submitted();
        assert_eq!(p.text(), "");
    }

    #[test]
    fn several_lines_are_confirmed_by_a_second_enter() {
        let h = History::default();
        let mut p = PromptInput::new();
        p.set_text("echo a\necho b");
        assert_eq!(p.key(press(Key::Enter), &h, None), Outcome::Submit { text: "echo a\necho b".into(), confirmed: false });
        p.ask_confirm(2);
        assert_eq!(p.confirming(), Some(2));
        assert_eq!(p.key(press(Key::Enter), &h, None), Outcome::Submit { text: "echo a\necho b".into(), confirmed: true });
        // Any other key withdraws the question.
        p.ask_confirm(2);
        let _ = p.key(press(Key::Left), &h, None);
        assert_eq!(p.confirming(), None);
    }

    #[test]
    fn up_and_down_walk_history_by_what_is_typed() {
        let h = history(&["git status", "ls", "git log", "make"]);
        let mut p = PromptInput::new();
        assert_eq!(p.key(press(Key::Up), &h, None), Outcome::Handled);
        assert_eq!(p.text(), "make");
        p.key(press(Key::Up), &h, None);
        assert_eq!(p.text(), "git log");
        p.key(press(Key::Down), &h, None);
        assert_eq!(p.text(), "make");
        p.key(press(Key::Down), &h, None);
        assert_eq!(p.text(), "", "back to the draft");
        assert_eq!(p.key(press(Key::Down), &h, None), Outcome::Ignored, "nothing newer");

        p.set_text("git");
        p.key(press(Key::Up), &h, None);
        assert_eq!(p.text(), "git log", "by prefix");
        p.key(press(Key::Up), &h, None);
        assert_eq!(p.text(), "git status");
        p.key(press(Key::Up), &h, None);
        assert_eq!(p.text(), "git status", "the oldest match stays");
        p.key(press(Key::Down), &h, None);
        p.key(press(Key::Down), &h, None);
        assert_eq!(p.text(), "git", "the draft comes back");
    }

    #[test]
    fn up_inside_several_lines_moves_the_caret_not_history() {
        let h = history(&["old"]);
        let mut p = PromptInput::new();
        p.set_text("a\nb");
        assert_eq!(p.key(press(Key::Up), &h, None), Outcome::Ignored, "the editor moves up a line");
        p.editor.update(|e| e.set_selections([0..0]));
        assert_eq!(p.key(press(Key::Up), &h, None), Outcome::Handled, "on the first line: history");
        assert_eq!(p.text(), "old");
    }

    #[test]
    fn tab_completes_one_offer_and_lists_several() {
        let dir = std::env::temp_dir().join(format!("secant-input-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for f in ["main.rs", "mod_a.rs", "mod_b.rs"] {
            std::fs::write(dir.join("src").join(f), "").unwrap();
        }
        let h = History::default();
        let mut p = PromptInput::new();
        p.set_text("cat sr");
        p.key(press(Key::Tab), &h, Some(&dir));
        assert_eq!(p.text(), "cat src/", "one offer: taken");
        assert!(p.menu().is_none());
        p.set_text("cat src/mo");
        p.key(press(Key::Tab), &h, Some(&dir));
        assert_eq!(p.text(), "cat src/mod_", "what both share is filled in");
        let menu = p.menu().expect("a menu");
        assert_eq!(menu.items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["mod_a.rs", "mod_b.rs"]);
        p.key(press(Key::Down), &h, Some(&dir));
        assert_eq!(p.menu().unwrap().selected, 1);
        p.key(press(Key::Enter), &h, Some(&dir));
        assert_eq!(p.text(), "cat src/mod_b.rs", "Enter takes the offer, it does not run");
        assert!(p.menu().is_none());
        // Escape closes without taking.
        p.set_text("cat src/mo");
        p.key(press(Key::Tab), &h, Some(&dir));
        p.key(press(Key::Escape), &h, Some(&dir));
        assert!(p.menu().is_none());
        assert_eq!(p.text(), "cat src/mod_");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_r_searches_history() {
        let h = history(&["cargo build", "git push", "cargo test", "ls"]);
        let mut p = PromptInput::new();
        p.key(ctrl('r'), &h, None);
        assert_eq!(p.search().unwrap().results.len(), 4);
        assert!(p.typed("car", &h), "typing goes to the query");
        assert_eq!(p.text(), "", "not the editor");
        let s = p.search().unwrap();
        assert_eq!(s.results.iter().map(|&i| h.get(i).unwrap()).collect::<Vec<_>>(), ["cargo test", "cargo build"]);
        p.key(ctrl('r'), &h, None);
        assert_eq!(p.search().unwrap().selected, 1, "ctrl-r again: the next match");
        p.key(press(Key::Backspace), &h, None);
        assert_eq!(p.search().unwrap().query, "ca");
        p.key(press(Key::Up), &h, None);
        p.key(press(Key::Enter), &h, None);
        assert_eq!(p.text(), "cargo build", "taken into the editor, not run");
        assert!(p.search().is_none());
        p.key(ctrl('r'), &h, None);
        p.key(press(Key::Escape), &h, None);
        assert!(p.search().is_none());
        assert!(!p.typed("x", &h), "typing goes to the editor again");
    }

    #[test]
    fn control_keys() {
        let h = History::default();
        let mut p = PromptInput::new();
        assert_eq!(p.key(ctrl('d'), &h, None), Outcome::EndOfInput);
        assert_eq!(p.key(ctrl('l'), &h, None), Outcome::Clear);
        p.set_text("half typed");
        assert_eq!(p.key(ctrl('d'), &h, None), Outcome::Ignored, "only on an empty prompt");
        assert_eq!(p.key(ctrl('c'), &h, None), Outcome::Handled);
        assert_eq!(p.text(), "", "ctrl-c drops what is typed");
        assert_eq!(p.key(press(Key::Char('x')), &h, None), Outcome::Ignored, "typing is the editor's");
    }
}
