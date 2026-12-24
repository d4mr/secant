//! Completion for the prompt editor: providers offer replacements for the
//! word at the caret (or the whole line). Two ship here: paths under the
//! shell's directory, and commands from history.

use std::ops::Range;
use std::path::{Path, PathBuf};

use super::history::History;

/// What a completion offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    File,
    Directory,
    History,
}

/// One offer: replace `replace` (bytes of the prompt's text) with `insert`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// What the menu shows.
    pub label: String,
    pub replace: Range<usize>,
    pub insert: String,
    pub kind: CompletionKind,
}

/// What a provider completes against.
pub struct CompletionContext<'a> {
    /// The prompt's whole text.
    pub text: &'a str,
    /// The caret, a byte offset into `text`.
    pub cursor: usize,
    /// The shell word that ends at the caret.
    pub word: Range<usize>,
    /// The shell's working directory, when it reported one.
    pub cwd: Option<&'a Path>,
    pub history: &'a History,
}

impl CompletionContext<'_> {
    /// The word at the caret, unescaped (`a\ b` is `a b`; quotes dropped).
    pub fn word_text(&self) -> String {
        unescape(&self.text[self.word.clone()])
    }
}

/// Something that offers completions. Called on the UI thread when the user
/// asks (Tab): keep it quick.
pub trait CompletionProvider {
    fn complete(&self, cx: &CompletionContext) -> Vec<Completion>;
}

/// The shell word that ends at `cursor`: back to the previous unescaped,
/// unquoted blank or command separator.
pub fn word_before(text: &str, cursor: usize) -> Range<usize> {
    let cursor = cursor.min(text.len());
    let head = &text[..cursor];
    // Walk forward through the head tracking quotes and escapes; remember
    // where the last word started.
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in head.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\\') => escaped = true,
            (None, '\'' | '"') => quote = Some(c),
            (None, ' ' | '\t' | '\n' | ';' | '|' | '&' | '(' | ')' | '<' | '>') => start = i + c.len_utf8(),
            _ => {}
        }
    }
    start..cursor
}

/// A word as the shell reads it: backslashes and quotes removed.
pub fn unescape(word: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => out.push(c),
            (None, '\\') => out.extend(chars.next()),
            (None, '\'' | '"') => quote = Some(c),
            (None, c) => out.push(c),
        }
    }
    out
}

/// A path written so the shell reads it back as is.
pub fn escape(path: &str) -> String {
    let mut out = String::new();
    for c in path.chars() {
        if c.is_whitespace() || "\\'\"$`!&|;()<>*?[]{}#~".contains(c) && !(c == '~' && out.is_empty()) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Files and directories for the word at the caret, relative to the
/// shell's directory; `~` is the home directory. Hidden entries only when
/// the word's last part starts with a dot.
#[derive(Clone, Debug, Default)]
pub struct PathCompletion {
    /// At most this many offers (0: no limit).
    pub limit: usize,
}

impl CompletionProvider for PathCompletion {
    fn complete(&self, cx: &CompletionContext) -> Vec<Completion> {
        let word = cx.word_text();
        let (dir_part, file_part) = match word.rfind('/') {
            Some(i) => (&word[..=i], &word[i + 1..]),
            None => ("", word.as_str()),
        };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let dir: PathBuf = if let Some(rest) = dir_part.strip_prefix("~/") {
            match &home {
                Some(h) => h.join(rest),
                None => return Vec::new(),
            }
        } else if dir_part.starts_with('/') {
            PathBuf::from(dir_part)
        } else {
            match cx.cwd {
                Some(cwd) => cwd.join(dir_part),
                None => return Vec::new(),
            }
        };
        let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out: Vec<Completion> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.starts_with(file_part) || name.starts_with('.') && !file_part.starts_with('.') {
                    return None;
                }
                let is_dir = std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir());
                let insert = format!("{}{}{}", escape(dir_part), escape(&name), if is_dir { "/" } else { "" });
                let label = if is_dir { format!("{name}/") } else { name };
                Some(Completion { label, replace: cx.word.clone(), insert, kind: if is_dir { CompletionKind::Directory } else { CompletionKind::File } })
            })
            .collect();
        out.sort_by_key(|c| c.label.to_lowercase());
        if self.limit > 0 {
            out.truncate(self.limit);
        }
        out
    }
}

/// Whole commands from history that start with what is typed (only when
/// the caret is at the end and something is typed), newest first.
#[derive(Clone, Debug)]
pub struct HistoryCompletion {
    pub limit: usize,
}

impl Default for HistoryCompletion {
    fn default() -> Self {
        HistoryCompletion { limit: 8 }
    }
}

impl CompletionProvider for HistoryCompletion {
    fn complete(&self, cx: &CompletionContext) -> Vec<Completion> {
        if cx.cursor != cx.text.len() || cx.text.trim().is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut before = None;
        while let Some(i) = cx.history.older(cx.text, before, cx.text) {
            let entry = cx.history.get(i).unwrap_or_default();
            out.push(Completion { label: entry.to_string(), replace: 0..cx.text.len(), insert: entry.to_string(), kind: CompletionKind::History });
            if out.len() >= self.limit {
                break;
            }
            before = Some(i);
        }
        out
    }
}

/// The longest text every completion inserts at the start, when they all
/// replace the same range.
pub fn common_prefix(items: &[Completion]) -> Option<(Range<usize>, String)> {
    let first = items.first()?;
    if items.iter().any(|c| c.replace != first.replace) {
        return None;
    }
    let mut prefix = first.insert.clone();
    for c in &items[1..] {
        let n = prefix.char_indices().zip(c.insert.chars()).take_while(|((_, a), b)| a == b).count();
        let end = prefix.char_indices().nth(n).map_or(prefix.len(), |(i, _)| i);
        prefix.truncate(end);
    }
    Some((first.replace.clone(), prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_at_the_caret_follows_shell_quoting() {
        let w = |t: &str| t[word_before(t, t.len())].to_string();
        assert_eq!(w("ls src/ma"), "src/ma");
        assert_eq!(w("cat my\\ fi"), "my\\ fi", "an escaped blank is in the word");
        assert_eq!(w("cat 'my fi"), "'my fi", "so is a quoted one");
        assert_eq!(w("make && ./run"), "./run");
        assert_eq!(w("make&&./run"), "./run");
        assert_eq!(w("ls|grep fo"), "fo");
        assert_eq!(w("(cd sr"), "sr");
        assert_eq!(w("a;b"), "b");
        assert_eq!(w("echo "), "");
        assert_eq!(unescape("my\\ fi"), "my fi");
        assert_eq!(unescape("'my fi'"), "my fi");
        assert_eq!(escape("a b(1).txt"), "a\\ b\\(1\\).txt");
        assert_eq!(escape("~/x"), "~/x", "a leading tilde stays");
    }

    fn scratch(files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("secant-complete-{}-{}", std::process::id(), files.len()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in files {
            let p = dir.join(f);
            if let Some(d) = f.strip_suffix('/') {
                std::fs::create_dir_all(dir.join(d)).unwrap();
            } else {
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, "").unwrap();
            }
        }
        dir
    }

    fn complete(provider: &dyn CompletionProvider, text: &str, cwd: &Path, history: &History) -> Vec<Completion> {
        let cx = CompletionContext { text, cursor: text.len(), word: word_before(text, text.len()), cwd: Some(cwd), history };
        provider.complete(&cx)
    }

    #[test]
    fn paths_complete_from_the_shells_directory() {
        let dir = scratch(&["src/main.rs", "src/my file.rs", "Cargo.toml", ".hidden", "sub dir/"]);
        let h = History::default();
        let p = PathCompletion::default();
        let labels = |text: &str| complete(&p, text, &dir, &h).into_iter().map(|c| (c.label, c.insert)).collect::<Vec<_>>();
        assert_eq!(labels("cat src/m"), [("main.rs".into(), "src/main.rs".into()), ("my file.rs".into(), "src/my\\ file.rs".into())]);
        assert_eq!(labels("cd s"), [("src/".into(), "src/".into()), ("sub dir/".into(), "sub\\ dir/".into())], "directories end in a slash");
        assert_eq!(labels("ls ")[0].0, "Cargo.toml", "hidden entries left out");
        assert_eq!(labels("ls ").len(), 3);
        assert_eq!(labels("ls .h"), [(".hidden".into(), ".hidden".into())]);
        assert_eq!(labels("cat src/my\\ f"), [("my file.rs".into(), "src/my\\ file.rs".into())], "an escaped word still completes");
        let replaced = complete(&p, "cat src/m", &dir, &h);
        assert_eq!(replaced[0].replace, 4..9);
        assert_eq!(common_prefix(&replaced), Some((4..9, "src/m".into())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_completes_whole_commands_by_prefix() {
        let mut h = History::default();
        for c in ["git status", "git log --oneline", "ls", "git log --oneline"] {
            h.push(c);
        }
        let p = HistoryCompletion::default();
        let dir = std::env::temp_dir();
        let got: Vec<String> = complete(&p, "git", &dir, &h).into_iter().map(|c| c.insert).collect();
        assert_eq!(got, ["git log --oneline", "git status"], "newest first, each once");
        assert!(complete(&p, "", &dir, &h).is_empty(), "nothing typed, nothing offered");
        let mid = CompletionContext { text: "git", cursor: 1, word: 0..1, cwd: None, history: &h };
        assert!(p.complete(&mid).is_empty(), "only with the caret at the end");
        assert!(complete(&p, "git log --oneline", &dir, &h).is_empty(), "the typed command itself is not offered");
    }
}
