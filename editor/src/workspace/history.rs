//! Commands run before: walked with up and down (by prefix), searched with
//! ctrl-r, offered by completion.

use std::path::Path;

/// Commands, oldest first, each once (running one again moves it to the
/// end).
#[derive(Clone, Debug)]
pub struct History {
    entries: Vec<String>,
    max: usize,
}

impl Default for History {
    /// Keeps the last 10,000 commands.
    fn default() -> Self {
        History::new(10_000)
    }
}

impl History {
    /// An empty history keeping at most `max` commands.
    pub fn new(max: usize) -> History {
        History { entries: Vec::new(), max: max.max(1) }
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        self.entries.get(index).map(String::as_str)
    }

    /// Remember a command. Blank ones are not kept; one run before moves
    /// to the end.
    pub fn push(&mut self, command: &str) {
        let command = command.trim_end();
        if command.trim().is_empty() {
            return;
        }
        if let Some(i) = self.entries.iter().position(|e| e == command) {
            self.entries.remove(i);
        }
        self.entries.push(command.to_string());
        if self.entries.len() > self.max {
            let extra = self.entries.len() - self.max;
            self.entries.drain(..extra);
        }
    }

    /// The newest entry before `before` (all entries when `None`) that
    /// starts with `prefix` and differs from `skip`.
    pub fn older(&self, prefix: &str, before: Option<usize>, skip: &str) -> Option<usize> {
        let end = before.unwrap_or(self.entries.len()).min(self.entries.len());
        (0..end).rev().find(|&i| self.entries[i].starts_with(prefix) && self.entries[i] != skip)
    }

    /// The oldest entry after `after` that starts with `prefix` and differs
    /// from `skip`.
    pub fn newer(&self, prefix: &str, after: usize, skip: &str) -> Option<usize> {
        (after + 1..self.entries.len()).find(|&i| self.entries[i].starts_with(prefix) && self.entries[i] != skip)
    }

    /// Entries matching `query`, best first: those containing it as typed
    /// (newest first), then those containing its characters in order
    /// (tighter matches first). Case-insensitive unless `query` has a
    /// capital. An empty query lists every entry, newest first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<usize> {
        let fold = !query.chars().any(char::is_uppercase);
        let norm = |s: &str| if fold { s.to_lowercase() } else { s.to_string() };
        let q = norm(query);
        let mut exact: Vec<usize> = Vec::new();
        let mut loose: Vec<(usize, usize)> = Vec::new();
        for i in (0..self.entries.len()).rev() {
            let entry = norm(&self.entries[i]);
            if entry.contains(&q) {
                exact.push(i);
            } else if let Some(spread) = subsequence_spread(&entry, &q) {
                loose.push((spread, i));
            }
        }
        // Stable: equal spreads stay newest first.
        loose.sort_by_key(|&(spread, _)| spread);
        exact.into_iter().chain(loose.into_iter().map(|(_, i)| i)).take(limit).collect()
    }

    /// Add the commands in a shell's history file (zsh extended or plain
    /// lines, bash, fish), oldest first, before the ones run here.
    /// Unreadable files add nothing.
    pub fn load_file(&mut self, path: &Path) {
        let Ok(bytes) = std::fs::read(path) else { return };
        let text = String::from_utf8_lossy(&bytes);
        let mut loaded = History::new(self.max);
        if path.file_name().is_some_and(|n| n.to_string_lossy().contains("fish")) {
            for line in text.lines() {
                if let Some(cmd) = line.strip_prefix("- cmd: ") {
                    loaded.push(&cmd.replace("\\n", "\n").replace("\\\\", "\\"));
                }
            }
        } else {
            let mut pending: Option<String> = None;
            for line in text.lines() {
                // zsh writes multi-line commands with a backslash before each newline.
                let (body, more) = match line.strip_suffix('\\') {
                    Some(b) => (b, true),
                    None => (line, false),
                };
                let mut cmd = match pending.take() {
                    Some(mut p) => {
                        p.push('\n');
                        p.push_str(body);
                        p
                    }
                    // zsh extended history: ": <start>:<elapsed>;<command>".
                    None => match body.strip_prefix(": ").and_then(|r| r.split_once(';')) {
                        Some((meta, cmd)) if meta.split(':').all(|p| p.chars().all(|c| c.is_ascii_digit())) => cmd.to_string(),
                        _ => body.to_string(),
                    },
                };
                if more {
                    pending = Some(std::mem::take(&mut cmd));
                } else if !(cmd.len() > 1 && cmd.starts_with('#') && cmd[1..].chars().all(|c| c.is_ascii_digit())) {
                    // bash timestamps ("#1700000000") are not commands.
                    loaded.push(&cmd);
                }
            }
        }
        for entry in std::mem::take(&mut self.entries) {
            loaded.push(&entry);
        }
        self.entries = loaded.entries;
    }
}

/// How far apart `q`'s characters lie in `s` when matched in order as
/// early as possible, or `None` if they are not all there.
fn subsequence_spread(s: &str, q: &str) -> Option<usize> {
    let mut chars = s.char_indices();
    let mut first = None;
    let mut last = 0;
    for c in q.chars() {
        let (i, _) = chars.by_ref().find(|&(_, x)| x == c)?;
        first.get_or_insert(i);
        last = i;
    }
    Some(last - first.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(entries: &[&str]) -> History {
        let mut h = History::new(100);
        for e in entries {
            h.push(e);
        }
        h
    }

    #[test]
    fn running_again_moves_to_the_end_and_blanks_are_dropped() {
        let h = history(&["ls", "git status", "  ", "ls", "make"]);
        assert_eq!(h.entries(), ["git status", "ls", "make"]);
        let mut small = History::new(2);
        for e in ["a", "b", "c"] {
            small.push(e);
        }
        assert_eq!(small.entries(), ["b", "c"], "the oldest go first");
    }

    #[test]
    fn walking_by_prefix_skips_others_and_the_current_text() {
        let h = history(&["git log", "ls", "git status", "git log"]);
        // ["ls", "git status", "git log"]
        assert_eq!(h.older("git", None, ""), Some(2));
        assert_eq!(h.older("git", Some(2), ""), Some(1));
        assert_eq!(h.older("git", Some(1), ""), None);
        assert_eq!(h.older("git", None, "git log"), Some(1), "what is already typed is skipped");
        assert_eq!(h.newer("git", 1, ""), Some(2));
        assert_eq!(h.newer("", 0, ""), Some(1));
        assert_eq!(h.newer("git", 2, ""), None);
    }

    #[test]
    fn search_puts_whole_matches_first_then_tight_scattered_ones() {
        let h = history(&["cargo test", "cat Cargo.toml", "git commit -m test", "cd target", "echo"]);
        let found: Vec<&str> = h.search("test", 10).iter().map(|&i| h.get(i).unwrap()).collect();
        assert_eq!(found, ["git commit -m test", "cargo test"], "newest first");
        let found: Vec<&str> = h.search("ct", 10).iter().map(|&i| h.get(i).unwrap()).collect();
        assert_eq!(found, ["cat Cargo.toml", "cd target", "git commit -m test", "cargo test"], "scattered, tightest first");
        assert_eq!(history(&["Make"]).search("make", 10), [0], "lower case matches any case");
        assert_eq!(h.search("Cargo", 10).iter().map(|&i| h.get(i).unwrap()).collect::<Vec<_>>(), ["cat Cargo.toml"], "a capital matches case");
        assert_eq!(h.search("", 2), [4, 3]);
    }

    #[test]
    fn history_files_load_before_this_sessions_commands() {
        let dir = std::env::temp_dir().join(format!("secant-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zsh = dir.join(".zsh_history");
        std::fs::write(&zsh, ": 1700000000:0;git status\n: 1700000001:3;for x in a b; do\\\n  echo $x\\\ndone\nplain line\n").unwrap();
        let mut h = history(&["make"]);
        h.load_file(&zsh);
        assert_eq!(h.entries(), ["git status", "for x in a b; do\n  echo $x\ndone", "plain line", "make"]);
        let bash = dir.join(".bash_history");
        std::fs::write(&bash, "#1700000000\nls -la\nmake\n").unwrap();
        let mut h = history(&["make"]);
        h.load_file(&bash);
        assert_eq!(h.entries(), ["ls -la", "make"], "timestamps skipped; this session's make stays last");
        h.load_file(&dir.join("missing"));
        assert_eq!(h.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
