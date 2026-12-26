//! Which types an edit changed.
//!
//! A type keeps its identity when its definition changes, so a value of it
//! that the program stored would be read as something it is not. Rust says
//! nothing about it at run time, so the sources are compared: a type is
//! changed when the text of its definition is, or of anything its
//! definition names.
//!
//! This goes by last names, not by paths: two types called the same are one
//! here, which can only drop more than it has to. Types a macro defines are
//! not seen; the runtime still notices when their size changes.

use std::collections::{BTreeMap, BTreeSet};

/// Each name defined, and the words of all its definitions. A static counts
/// with its type only: it keeps its value when its first value is edited.
pub type Definitions = BTreeMap<String, Vec<String>>;

/// What an edit changed.
#[derive(Default, Debug, PartialEq)]
pub struct Changed {
    pub types: Vec<String>,
    pub statics: Vec<String>,
}

/// Break Rust source into words and signs, without comments. A string is
/// one word.
fn words(source: &str) -> Vec<String> {
    let bytes: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let at = |i: usize| bytes.get(i).copied().unwrap_or('\0');
    while i < bytes.len() {
        let c = bytes[i];
        let start = i;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && at(i + 1) == '/' {
            while i < bytes.len() && bytes[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 || i >= bytes.len() {
                    break;
                }
            }
            continue;
        }
        // Raw strings: r"..", r#".."#, br#".."#.
        let raw = if c == 'r' { Some(i + 1) } else if (c == 'b' || c == 'c') && at(i + 1) == 'r' { Some(i + 2) } else { None };
        if let Some(mut j) = raw {
            let hashes = bytes[j.min(bytes.len())..].iter().take_while(|&&c| c == '#').count();
            j += hashes;
            if at(j) == '"' {
                j += 1;
                while j < bytes.len() && !(bytes[j] == '"' && (1..=hashes).all(|k| at(j + k) == '#')) {
                    j += 1;
                }
                i = (j + 1 + hashes).min(bytes.len());
                out.push(bytes[start..i].iter().collect());
                continue;
            }
        }
        if c.is_alphanumeric() || c == '_' {
            while i < bytes.len() && (bytes[i].is_alphanumeric() || bytes[i] == '_') {
                i += 1;
            }
        } else if c == '"' {
            i += 1;
            while i < bytes.len() && bytes[i] != '"' {
                i += if bytes[i] == '\\' { 2 } else { 1 };
            }
            i = (i + 1).min(bytes.len());
        } else if c == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'') {
            i += if at(i + 1) == '\\' { 3 } else { 2 };
            while i < bytes.len() && bytes[i] != '\'' {
                i += 1;
            }
            i = (i + 1).min(bytes.len());
        } else {
            i += 1;
        }
        out.push(bytes[start..i.min(bytes.len())].iter().collect());
    }
    out
}

/// The types, constants and statics `source` defines.
pub fn definitions(source: &str, into: &mut Definitions) {
    let words = words(source);
    let is_name = |word: &str| word.starts_with(|c: char| c.is_alphabetic() || c == '_');
    for (i, word) in words.iter().enumerate() {
        if !matches!(word.as_str(), "struct" | "enum" | "union" | "type" | "const" | "static") {
            continue;
        }
        // `*const T` and `<const N: usize>` define nothing.
        if word == "const" && i > 0 && matches!(words[i - 1].as_str(), "*" | "<" | ",") {
            continue;
        }
        let mut name = i + 1;
        if words.get(name).is_some_and(|w| w == "mut") {
            name += 1;
        }
        let Some(called) = words.get(name).filter(|w| is_name(w) && !matches!(w.as_str(), "fn" | "unsafe" | "extern" | "async")) else { continue };
        // To the `;` or the end of the first `{..}` at its own depth. A
        // field may hold a block (`[u8; { N }]`), a tuple struct ends in
        // `;`, a constant's value may have braces before its `;`.
        let word_is_static = word == "static";
        let braced = matches!(word.as_str(), "struct" | "enum" | "union");
        let mut depth = 0usize;
        let mut end = name + 1;
        while let Some(word) = words.get(end) {
            end += 1;
            match word.as_str() {
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => {
                    let Some(up) = depth.checked_sub(1) else { break };
                    depth = up;
                    if depth == 0 && word == "}" && braced {
                        break;
                    }
                }
                ";" if depth == 0 => break,
                "=" if depth == 0 && word_is_static => break,
                _ => {}
            }
        }
        // What is on it counts too: `repr`, `cfg`. Derives do not.
        let mut before = i;
        while before > 0 && (is_name(&words[before - 1]) || matches!(words[before - 1].as_str(), "(" | ")")) && !matches!(words[before - 1].as_str(), "mod" | "fn") {
            before -= 1;
        }
        let mut text = Vec::new();
        while before > 0 && words[before - 1] == "]" {
            let Some(open) = words[..before].iter().rposition(|w| w == "#") else { break };
            if words[open..before].iter().any(|w| w == "repr" || w == "cfg") {
                text.extend_from_slice(&words[open..before]);
            }
            before = open;
        }
        text.extend_from_slice(&words[i..end]);
        into.entry(called.clone()).or_default().push(text.join(" "));
    }
}

/// The types and statics in `before` that mean something else in `after`,
/// directly or through a name their definition mentions.
pub fn changed(before: &Definitions, after: &Definitions) -> Changed {
    let names = changed_names(before, after);
    let defined = |name: &String, words: &[&str]| before[name].iter().any(|text| text.split(' ').any(|word| words.contains(&word)));
    Changed {
        types: names.iter().filter(|name| defined(name, &["struct", "enum", "union", "type"])).cloned().collect(),
        statics: names.iter().filter(|name| defined(name, &["static"])).cloned().collect(),
    }
}

fn changed_names(before: &Definitions, after: &Definitions) -> Vec<String> {
    let mut changed: BTreeSet<&str> =
        before.iter().filter(|(name, text)| after.get(*name) != Some(text)).map(|(name, _)| name.as_str()).collect();
    if changed.is_empty() {
        return Vec::new();
    }
    loop {
        let more: Vec<&str> = before
            .iter()
            .filter(|(name, _)| !changed.contains(name.as_str()))
            .filter(|(_, text)| text.iter().any(|text| text.split(' ').any(|word| changed.contains(word))))
            .map(|(name, _)| name.as_str())
            .collect();
        if more.is_empty() {
            return changed.into_iter().map(str::to_string).collect();
        }
        changed.extend(more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(before: &str, after: &str) -> Vec<String> {
        let (mut a, mut b) = (Definitions::new(), Definitions::new());
        definitions(before, &mut a);
        definitions(after, &mut b);
        changed(&a, &b).types
    }

    const APP: &str = r##"
        /// A tab.
        #[derive(Clone, Default)]
        pub struct Tab { title: String, id: u64 }
        struct Tabs { all: Vec<Tab>, active: usize }
        enum Side { Left, Right }
        const ROWS: usize = 3;
        struct Grid([u8; ROWS]);
        fn view(cx: &mut Cx) -> El { let c = 'a'; text("struct Fake { }").label(r#"a "quoted" enum X"#) }
    "##;

    #[test]
    fn a_body_or_a_comment_changes_no_type() {
        let after = APP.replace("'a'", "'}'").replace("/// A tab.", "// A tab, /* nested */").replace("Fake", "Other");
        assert!(diff(APP, &after).is_empty());
        assert!(diff(APP, &APP.replace("Clone, Default", "Clone, Default, Debug")).is_empty(), "nor does a derive");
    }

    #[test]
    fn a_field_changes_its_type_and_those_that_hold_it() {
        assert_eq!(diff(APP, &APP.replace("title: String", "title: Option<String>")), ["Tab", "Tabs"]);
        assert_eq!(diff(APP, &APP.replace("title: String, id: u64", "id: u64, title: String")), ["Tab", "Tabs"], "of the same size, too");
        assert_eq!(diff(APP, &APP.replace("Left, Right", "Right, Left")), ["Side"]);
    }

    #[test]
    fn a_constant_and_an_attribute_count() {
        assert_eq!(diff(APP, &APP.replace("= 3", "= 4")), ["Grid"]);
        assert_eq!(diff(APP, &APP.replace("enum Side", "#[repr(u8)] enum Side")), ["Side"]);
    }

    #[test]
    fn a_static_changes_with_its_type_and_not_with_its_first_value() {
        let statics = |after: &str| {
            let (mut a, mut b) = (Definitions::new(), Definitions::new());
            let before = "struct Tab(u8); static OPEN: Mutex<Vec<Tab>> = Mutex::new(vec![]); static N: AtomicU32 = AtomicU32::new(0); fn f<const K: usize>() { let p: *const u8; }";
            definitions(before, &mut a);
            definitions(&before.replace("AtomicU32::new(0)", "AtomicU32::new(7)").replace("let p", after), &mut b);
            changed(&a, &b)
        };
        assert_eq!(statics("let q"), Changed::default());
        let (mut a, mut b) = (Definitions::new(), Definitions::new());
        definitions("struct Tab(u8); static OPEN: Mutex<Vec<Tab>> = x;", &mut a);
        definitions("struct Tab(u16); static OPEN: Mutex<Vec<Tab>> = x;", &mut b);
        assert_eq!(changed(&a, &b), Changed { types: vec!["Tab".into()], statics: vec!["OPEN".into()] });
    }

    #[test]
    fn a_new_type_changes_nothing_and_a_removed_one_does() {
        assert!(diff(APP, &format!("{APP} struct New;")).is_empty());
        assert_eq!(diff(APP, &APP.replace("struct Grid([u8; ROWS]);", "")), ["Grid"]);
    }
}
