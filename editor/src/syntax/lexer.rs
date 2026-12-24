//! A line-at-a-time lexer for the bundled languages.
//!
//! Each line is lexed from the state the previous line ended in (inside a
//! block comment, inside a multi-line string, inside a fenced code block)
//! and reports the state it ends in. That is what makes highlighting
//! incremental: an edit re-lexes from its line until the end state matches
//! what the old text had there, and every line after keeps its spans.

use super::language::{Language, Spec};

/// What a span of text is, by the role it plays. Mapped to inks by
/// [`crate::theme::SyntaxInk::for_highlight`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Highlight {
    Plain,
    Keyword,
    Type,
    Function,
    Macro,
    String,
    Escape,
    Number,
    Constant,
    Comment,
    Operator,
    Punctuation,
    Property,
    Attribute,
    Variable,
    Lifetime,
    Heading,
    Emphasis,
    Strong,
    Link,
    Code,
    ListMarker,
    Quote,
}

/// A styled byte range within one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub highlight: Highlight,
}

/// Where a line ends: what the next line starts inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Inside a block comment, nested this deep.
    Comment(u8),
    /// Inside a string opened by this quote; `triple` for `"""`, `hashes`
    /// for Rust raw strings `r#"..."#`.
    Str { quote: u8, triple: bool, hashes: u8 },
}

/// The full state between lines: the mode, and for Markdown the fenced code
/// block being inside (its language and fence length) with that language's
/// own mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LexState {
    pub mode: Mode,
    pub fence: Option<(Language, u8)>,
}

struct Out<'a> {
    spans: &'a mut Vec<Span>,
    base: u32,
}

impl Out<'_> {
    fn push(&mut self, start: usize, end: usize, highlight: Highlight) {
        if end <= start || highlight == Highlight::Plain {
            return;
        }
        let (start, end) = (self.base + start as u32, self.base + end as u32);
        if let Some(last) = self.spans.last_mut()
            && last.highlight == highlight
            && last.end == start
        {
            last.end = end;
            return;
        }
        self.spans.push(Span { start, end, highlight });
    }
}

/// Lex one line (without its `\n`) starting in `state`; append spans and
/// return the state the line ends in.
pub fn lex_line(language: Language, state: LexState, line: &str, spans: &mut Vec<Span>) -> LexState {
    let mut out = Out { spans, base: 0 };
    match language {
        Language::Markdown => markdown_line(state, line, &mut out),
        Language::Plain => LexState::default(),
        _ => LexState { mode: code(language, state.mode, line, &mut out), fence: None },
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Lex code from `mode`.
fn code(language: Language, mut mode: Mode, line: &str, out: &mut Out) -> Mode {
    let spec: &Spec = language.spec();
    let bytes = line.as_bytes();
    let mut i = 0;
    let n = line.len();
    // Shell `#` comments only start a word; TOML keys come before `=`.
    let toml_key_end = if language == Language::Toml { toml_key(line) } else { None };
    while i < n {
        match mode {
            Mode::Comment(depth) => {
                let (open, close) = spec.block_comment.unwrap_or(("/*", "*/"));
                let start = i;
                let mut d = depth;
                while i < n {
                    if line[i..].starts_with(close) {
                        i += close.len();
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    } else if spec.nested_comments && line[i..].starts_with(open) {
                        i += open.len();
                        d = d.saturating_add(1);
                    } else {
                        i += utf8_len(bytes[i]);
                    }
                }
                out.push(start, i, Highlight::Comment);
                mode = if d == 0 { Mode::Normal } else { Mode::Comment(d) };
            }
            Mode::Str { quote, triple, hashes } => {
                // `hashes` is 0 for an ordinary string and n + 1 for a Rust
                // raw string closed by a quote and n `#`s.
                let raw = hashes > 0;
                let no_escape = raw || (quote == b'\'' && matches!(language, Language::Shell | Language::Toml));
                let mut run = i;
                let mut closed = false;
                while i < n {
                    let c = bytes[i];
                    if c == b'\\' && !no_escape {
                        out.push(run, i, Highlight::String);
                        let end = (i + 1 + line[i + 1..].chars().next().map(char::len_utf8).unwrap_or(0)).min(n);
                        out.push(i, end, Highlight::Escape);
                        i = end;
                        run = i;
                        continue;
                    }
                    if c == quote {
                        if triple {
                            if bytes[i..].starts_with(&[quote; 3]) {
                                i += 3;
                                closed = true;
                                break;
                            }
                        } else if raw {
                            let need = hashes as usize - 1;
                            if bytes[i + 1..].iter().take(need).filter(|&&b| b == b'#').count() == need {
                                i += 1 + need;
                                closed = true;
                                break;
                            }
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    }
                    i += utf8_len(c);
                }
                out.push(run, i, Highlight::String);
                let continues = triple || raw || quote == b'`' || matches!(language, Language::Rust | Language::Shell);
                if closed || !continues {
                    mode = Mode::Normal;
                }
            }
            Mode::Normal => {
                let c = line[i..].chars().next().unwrap_or(' ');
                if c.is_whitespace() {
                    i += c.len_utf8();
                    continue;
                }
                if let Some(lc) = spec.line_comment
                    && line[i..].starts_with(lc)
                    && (language != Language::Shell || i == 0 || bytes[i - 1].is_ascii_whitespace())
                {
                    out.push(i, n, Highlight::Comment);
                    return Mode::Normal;
                }
                if let Some((open, _)) = spec.block_comment
                    && line[i..].starts_with(open)
                {
                    mode = Mode::Comment(1);
                    // Count the opener as part of the comment.
                    out.push(i, i + open.len(), Highlight::Comment);
                    i += open.len();
                    continue;
                }
                // Rust raw strings and byte strings: r"..", r#".."#, b"..", br"..".
                if language == Language::Rust && (c == 'r' || c == 'b') {
                    let mut j = i + 1;
                    let mut raw = c == 'r';
                    if c == 'b' && bytes.get(j) == Some(&b'r') {
                        j += 1;
                        raw = true;
                    }
                    let hashes = if raw { bytes[j..].iter().take_while(|&&b| b == b'#').count().min(200) } else { 0 };
                    if bytes.get(j + hashes) == Some(&b'"') {
                        out.push(i, j + hashes + 1, Highlight::String);
                        i = j + hashes + 1;
                        mode = Mode::Str { quote: b'"', triple: false, hashes: if raw { hashes as u8 + 1 } else { 0 } };
                        continue;
                    }
                }
                if spec.quotes.contains(&c) {
                    let triple = spec.triple_quotes && bytes[i..].starts_with(&[c as u8; 3]);
                    let open = if triple { 3 } else { 1 };
                    out.push(i, i + open, Highlight::String);
                    i += open;
                    mode = Mode::Str { quote: c as u8, triple, hashes: 0 };
                    continue;
                }
                if language == Language::Rust && c == '\'' {
                    // 'a is a lifetime; 'x', '\n', '\u{1F600}' are chars.
                    let rest = &line[i + 1..];
                    let first = rest.chars().next();
                    if let Some(f) = first
                        && is_ident_start(f)
                        && !rest[f.len_utf8()..].starts_with('\'')
                    {
                        let len = 1 + rest.find(|ch: char| !is_ident(ch)).unwrap_or(rest.len());
                        out.push(i, i + len, Highlight::Lifetime);
                        i += len;
                        continue;
                    }
                    let skip = match first {
                        Some('\\') => 1 + rest[1..].chars().next().map(char::len_utf8).unwrap_or(0),
                        Some(f) => f.len_utf8(),
                        None => 0,
                    };
                    let len = match rest[skip..].find('\'') {
                        Some(p) if skip + p <= 12 => 1 + skip + p + 1,
                        _ => 1,
                    };
                    out.push(i, i + len, Highlight::String);
                    i += len;
                    continue;
                }
                if c.is_ascii_digit() || (c == '.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
                    let len = number_len(&line[i..]);
                    out.push(i, i + len, Highlight::Number);
                    i += len;
                    continue;
                }
                if language == Language::Rust && c == '#' && matches!(bytes.get(i + 1), Some(b'[') | Some(b'!')) {
                    let end = line[i..].find(']').map(|k| i + k + 1).unwrap_or(n);
                    out.push(i, end, Highlight::Attribute);
                    i = end;
                    continue;
                }
                if language == Language::Python && c == '@' {
                    let rest = &line[i + 1..];
                    let len = 1 + rest.find(|ch: char| !(is_ident(ch) || ch == '.')).unwrap_or(rest.len());
                    out.push(i, i + len, Highlight::Attribute);
                    i += len;
                    continue;
                }
                if language == Language::Shell && c == '$' {
                    let rest = &line[i + 1..];
                    let len = if rest.starts_with('{') {
                        rest.find('}').map(|k| k + 2).unwrap_or(rest.len() + 1)
                    } else {
                        1 + rest.find(|ch: char| !(is_ident(ch) || ch == '@' || ch == '#' || ch == '?')).unwrap_or(rest.len())
                    };
                    out.push(i, (i + len).min(n), Highlight::Variable);
                    i = (i + len).min(n);
                    continue;
                }
                if language == Language::Toml && c == '[' && line[..i].trim().is_empty() {
                    let end = line[i..].rfind(']').map(|k| i + k + 1).unwrap_or(n);
                    out.push(i, end, Highlight::Type);
                    i = end;
                    continue;
                }
                if let Some(key_end) = toml_key_end
                    && i < key_end
                {
                    out.push(i, key_end, Highlight::Property);
                    i = key_end;
                    continue;
                }
                if is_ident_start(c) || (language == Language::Shell && c == '-') {
                    let rest = &line[i..];
                    let len = rest
                        .find(|ch: char| !(is_ident(ch) || (language == Language::Shell && ch == '-')))
                        .unwrap_or(rest.len());
                    let word = &rest[..len];
                    let after = rest[len..].trim_start();
                    let h = classify(language, spec, word, after, &line[..i]);
                    out.push(i, i + len, h);
                    i += len;
                    continue;
                }
                let h = if "+-*/%=<>!&|^~?:".contains(c) {
                    Highlight::Operator
                } else if "()[]{},;.".contains(c) {
                    Highlight::Punctuation
                } else {
                    Highlight::Plain
                };
                out.push(i, i + c.len_utf8(), h);
                i += c.len_utf8();
            }
        }
    }
    // JSON keys: a string followed by `:`.
    if language == Language::Json {
        mark_json_keys(line, out);
    }
    mode
}

fn classify(language: Language, spec: &Spec, word: &str, after: &str, before: &str) -> Highlight {
    if spec.keywords.contains(&word) {
        return Highlight::Keyword;
    }
    if spec.constants.contains(&word) {
        return Highlight::Constant;
    }
    if spec.types.contains(&word) {
        return Highlight::Type;
    }
    if language == Language::Rust && after.starts_with('!') && !after.starts_with("!=") {
        return Highlight::Macro;
    }
    if after.starts_with('(') || (language == Language::Rust && after.starts_with("::<")) {
        return Highlight::Function;
    }
    if spec.caps_are_types && word.chars().next().is_some_and(char::is_uppercase) {
        if word.len() > 1 && word.chars().all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_') {
            return Highlight::Constant;
        }
        return Highlight::Type;
    }
    if before.trim_end().ends_with('.') && language != Language::Shell {
        return Highlight::Property;
    }
    if language == Language::Shell && before.trim().is_empty() {
        return Highlight::Function;
    }
    if language == Language::Toml {
        return Highlight::Plain;
    }
    Highlight::Plain
}

fn mark_json_keys(line: &str, out: &mut Out) {
    let spans = &mut *out.spans;
    for span in spans.iter_mut() {
        if span.highlight != Highlight::String {
            continue;
        }
        let end = (span.end - out.base) as usize;
        if line[end.min(line.len())..].trim_start().starts_with(':') {
            span.highlight = Highlight::Property;
        }
    }
}

/// `key =` or `"quoted.key" =` at the start of a TOML line: the key's end.
fn toml_key(line: &str) -> Option<usize> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('[') || trimmed.starts_with('#') {
        return None;
    }
    let eq = line.find('=')?;
    let key = line[..eq].trim_end();
    if key.trim().is_empty() || key.contains('"') && !key.trim_start().starts_with('"') {
        return None;
    }
    Some(key.len())
}

fn number_len(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut i = 0;
    if s.starts_with("0x") || s.starts_with("0b") || s.starts_with("0o") {
        i = 2;
    }
    while i < bytes.len() {
        let b = bytes[i];
        let exp_sign = (b == b'+' || b == b'-') && i > 0 && matches!(bytes[i - 1], b'e' | b'E') && !s.starts_with("0x");
        if b.is_ascii_alphanumeric() || b == b'_' || (b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) || exp_sign {
            i += 1;
        } else {
            break;
        }
    }
    i.max(1)
}

fn utf8_len(first: u8) -> usize {
    match first {
        0..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xff => 4,
        _ => 1,
    }
}

// ----- Markdown

fn markdown_line(state: LexState, line: &str, out: &mut Out) -> LexState {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    // Inside a fence: the fence closes it, anything else is the fenced
    // language's code.
    if let Some((lang, len)) = state.fence {
        let ticks = trimmed.bytes().take_while(|&b| b == b'`' || b == b'~').count();
        if ticks >= len as usize && trimmed[ticks..].trim().is_empty() {
            out.push(indent, line.len(), Highlight::Punctuation);
            return LexState::default();
        }
        let mode = match lang {
            Language::Plain | Language::Markdown => Mode::Normal,
            lang => code(lang, state.mode, line, out),
        };
        if matches!(lang, Language::Plain | Language::Markdown) {
            out.push(0, line.len(), Highlight::Code);
        }
        return LexState { mode, fence: Some((lang, len)) };
    }
    let ticks = trimmed.bytes().take_while(|&b| b == b'`').count();
    let tildes = trimmed.bytes().take_while(|&b| b == b'~').count();
    if ticks >= 3 || tildes >= 3 {
        let len = ticks.max(tildes);
        let info = &trimmed[len..];
        out.push(indent, indent + len, Highlight::Punctuation);
        out.push(indent + len, line.len(), Highlight::Attribute);
        return LexState { mode: Mode::Normal, fence: Some((Language::from_name(info), len as u8)) };
    }
    if trimmed.starts_with('#') {
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if hashes <= 6 && trimmed[hashes..].starts_with([' ', '\t']) || trimmed.len() == hashes {
            out.push(indent, line.len(), Highlight::Heading);
            return LexState::default();
        }
    }
    let mut i = indent;
    if trimmed.starts_with('>') {
        out.push(indent, line.len(), Highlight::Quote);
        return LexState::default();
    }
    // List markers: -, *, +, 1.
    let marker = if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        1
    } else {
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && (trimmed[digits..].starts_with(". ") || trimmed[digits..].starts_with(") ")) { digits + 1 } else { 0 }
    };
    if trimmed.chars().all(|c| c == '-' || c == '*' || c == '_' || c == ' ') && trimmed.replace(' ', "").len() >= 3 {
        out.push(indent, line.len(), Highlight::Punctuation);
        return LexState::default();
    }
    if marker > 0 {
        out.push(i, i + marker, Highlight::ListMarker);
        i += marker;
    }
    inline_markdown(line, i, out);
    LexState::default()
}

/// Inline Markdown: code spans, strong, emphasis, links.
fn inline_markdown(line: &str, mut i: usize, out: &mut Out) {
    let b = line.as_bytes();
    let n = line.len();
    while i < n {
        match b[i] {
            b'`' => {
                let run = b[i..].iter().take_while(|&&c| c == b'`').count();
                let fence = &line[i..i + run];
                if let Some(k) = line[i + run..].find(fence) {
                    let end = i + run + k + run;
                    out.push(i, end, Highlight::Code);
                    i = end;
                } else {
                    i += run;
                }
            }
            b'*' | b'_' => {
                let run = b[i..].iter().take_while(|&&c| c == b[i]).count().min(3);
                let marks = &line[i..i + run];
                let open_ok = line[i + run..].chars().next().is_some_and(|c| !c.is_whitespace());
                if open_ok && let Some(k) = line[i + run..].find(marks) {
                    let end = i + run + k + run;
                    out.push(i, end, if run >= 2 { Highlight::Strong } else { Highlight::Emphasis });
                    i = end;
                } else {
                    i += run;
                }
            }
            b'[' => {
                if let Some(close) = line[i..].find("](")
                    && let Some(paren) = line[i + close..].find(')')
                {
                    let end = i + close + paren + 1;
                    out.push(i, end, Highlight::Link);
                    i = end;
                } else {
                    i += 1;
                }
            }
            c => i += utf8_len(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(lang: Language, line: &str) -> Vec<(String, Highlight)> {
        let mut out = Vec::new();
        lex_line(lang, LexState::default(), line, &mut out);
        out.iter().map(|s| (line[s.start as usize..s.end as usize].to_string(), s.highlight)).collect()
    }

    #[test]
    fn rust_basics() {
        let got = spans(Language::Rust, "pub fn main() -> u32 { let s = \"a\\n\"; 0x1F } // done");
        assert!(got.contains(&("pub".into(), Highlight::Keyword)), "{got:?}");
        assert!(got.contains(&("main".into(), Highlight::Function)), "{got:?}");
        assert!(got.contains(&("u32".into(), Highlight::Type)), "{got:?}");
        assert!(got.contains(&("\\n".into(), Highlight::Escape)), "{got:?}");
        assert!(got.contains(&("0x1F".into(), Highlight::Number)), "{got:?}");
        assert!(got.contains(&("// done".into(), Highlight::Comment)), "{got:?}");
        let got = spans(Language::Rust, "fn f<'a>(x: &'a str) { println!(\"{}\", 'c'); }");
        assert!(got.contains(&("'a".into(), Highlight::Lifetime)), "{got:?}");
        assert!(got.contains(&("println".into(), Highlight::Macro)), "{got:?}");
        assert!(got.contains(&("'c'".into(), Highlight::String)), "{got:?}");
    }

    #[test]
    fn block_comments_and_strings_carry_across_lines() {
        let mut out = Vec::new();
        let s = lex_line(Language::Rust, LexState::default(), "a /* one /* two */", &mut out);
        assert_eq!(s.mode, Mode::Comment(1));
        let s = lex_line(Language::Rust, s, "still */ b", &mut out);
        assert_eq!(s.mode, Mode::Normal);
        let s = lex_line(Language::Python, LexState::default(), "x = \"\"\"doc", &mut out);
        assert!(matches!(s.mode, Mode::Str { triple: true, .. }));
        let s = lex_line(Language::TypeScript, LexState::default(), "const t = `a ${b}", &mut out);
        assert!(matches!(s.mode, Mode::Str { quote: b'`', .. }));
    }

    #[test]
    fn markdown_fences_highlight_their_language() {
        let mut out = Vec::new();
        let s = lex_line(Language::Markdown, LexState::default(), "```rust", &mut out);
        assert_eq!(s.fence, Some((Language::Rust, 3)));
        out.clear();
        let s = lex_line(Language::Markdown, s, "let x = 1;", &mut out);
        assert!(out.iter().any(|sp| sp.highlight == Highlight::Keyword));
        let s = lex_line(Language::Markdown, s, "```", &mut out);
        assert_eq!(s, LexState::default());
        let got = spans(Language::Markdown, "- a **b** and `c` [d](e)");
        assert!(got.contains(&("-".into(), Highlight::ListMarker)), "{got:?}");
        assert!(got.contains(&("**b**".into(), Highlight::Strong)), "{got:?}");
        assert!(got.contains(&("`c`".into(), Highlight::Code)), "{got:?}");
        assert!(got.contains(&("[d](e)".into(), Highlight::Link)), "{got:?}");
    }

    #[test]
    fn other_languages() {
        let got = spans(Language::Json, r#"{"key": [1, true, "v"]}"#);
        assert!(got.contains(&("\"key\"".into(), Highlight::Property)), "{got:?}");
        assert!(got.contains(&("\"v\"".into(), Highlight::String)), "{got:?}");
        let got = spans(Language::Shell, "echo $HOME # note");
        assert!(got.contains(&("$HOME".into(), Highlight::Variable)), "{got:?}");
        assert!(got.contains(&("# note".into(), Highlight::Comment)), "{got:?}");
        let got = spans(Language::Toml, "[package]\n");
        assert!(got.contains(&("[package]".into(), Highlight::Type)), "{got:?}");
        let got = spans(Language::Toml, "name = \"x\"");
        assert!(got.contains(&("name".into(), Highlight::Property)), "{got:?}");
        let got = spans(Language::Python, "@dataclass");
        assert!(got.contains(&("@dataclass".into(), Highlight::Attribute)), "{got:?}");
    }

    #[test]
    fn hostile_lines_do_not_panic() {
        let mut out = Vec::new();
        for lang in Language::ALL {
            for line in ["\"\\", "'", "r#\"", "b'", "/*", "```", "$", "${", "#[", "0x", "1e+", "[x](", "**", "`", "é'😀", "'\\'"] {
                out.clear();
                let s = lex_line(lang, LexState::default(), line, &mut out);
                lex_line(lang, s, line, &mut out);
                for sp in &out {
                    assert!(sp.start <= sp.end && sp.end as usize <= line.len());
                    assert!(line.is_char_boundary(sp.start as usize) && line.is_char_boundary(sp.end as usize), "{lang:?} {line:?} {sp:?}");
                }
            }
        }
    }
}
