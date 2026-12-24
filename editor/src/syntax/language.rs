//! The bundled languages and what the editor needs to know about each:
//! comment syntax, brackets, keywords, and how its lexer behaves.

/// A language the editor can highlight and edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Language {
    #[default]
    Plain,
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Json,
    Markdown,
    Shell,
    Toml,
}

pub(crate) struct Spec {
    pub keywords: &'static [&'static str],
    pub types: &'static [&'static str],
    pub constants: &'static [&'static str],
    pub line_comment: Option<&'static str>,
    pub block_comment: Option<(&'static str, &'static str)>,
    pub nested_comments: bool,
    pub quotes: &'static [char],
    pub triple_quotes: bool,
    /// Capitalized identifiers are types.
    pub caps_are_types: bool,
}

const RUST: Spec = Spec {
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for",
        "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static", "struct",
        "super", "trait", "type", "unsafe", "use", "where", "while", "yield", "macro_rules",
    ],
    types: &[
        "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
        "f32", "f64", "Self",
    ],
    constants: &["true", "false", "self", "None", "Some", "Ok", "Err"],
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    nested_comments: true,
    quotes: &['"'],
    triple_quotes: false,
    caps_are_types: true,
};

const TS: Spec = Spec {
    keywords: &[
        "abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger",
        "declare", "default", "delete", "do", "else", "enum", "export", "extends", "finally", "for", "from",
        "function", "get", "if", "implements", "import", "in", "instanceof", "interface", "keyof", "let", "namespace",
        "new", "of", "private", "protected", "public", "readonly", "return", "set", "static", "switch", "throw", "try",
        "type", "typeof", "var", "void", "while", "with", "yield",
    ],
    types: &["string", "number", "boolean", "any", "unknown", "never", "object", "symbol", "bigint"],
    constants: &["true", "false", "null", "undefined", "this", "super", "NaN", "Infinity"],
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    nested_comments: false,
    quotes: &['"', '\'', '`'],
    triple_quotes: false,
    caps_are_types: true,
};

const PYTHON: Spec = Spec {
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
        "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "match", "case", "nonlocal", "not",
        "or", "pass", "raise", "return", "try", "while", "with", "yield",
    ],
    types: &["int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object", "type"],
    constants: &["True", "False", "None", "self", "cls"],
    line_comment: Some("#"),
    block_comment: None,
    nested_comments: false,
    quotes: &['"', '\''],
    triple_quotes: true,
    caps_are_types: true,
};

const JSON: Spec = Spec {
    keywords: &[],
    types: &[],
    constants: &["true", "false", "null"],
    line_comment: None,
    block_comment: None,
    nested_comments: false,
    quotes: &['"'],
    triple_quotes: false,
    caps_are_types: false,
};

const SHELL: Spec = Spec {
    keywords: &[
        "if", "then", "else", "elif", "fi", "case", "esac", "for", "while", "until", "do", "done", "in", "function",
        "select", "return", "local", "export", "readonly", "declare", "set", "unset", "source", "exit",
    ],
    types: &[],
    constants: &["true", "false"],
    line_comment: Some("#"),
    block_comment: None,
    nested_comments: false,
    quotes: &['"', '\''],
    triple_quotes: false,
    caps_are_types: false,
};

const TOML: Spec = Spec {
    keywords: &[],
    types: &[],
    constants: &["true", "false", "inf", "nan"],
    line_comment: Some("#"),
    block_comment: None,
    nested_comments: false,
    quotes: &['"', '\''],
    triple_quotes: true,
    caps_are_types: false,
};

const PLAIN: Spec = Spec {
    keywords: &[],
    types: &[],
    constants: &[],
    line_comment: None,
    block_comment: None,
    nested_comments: false,
    quotes: &[],
    triple_quotes: false,
    caps_are_types: false,
};

impl Language {
    pub const ALL: [Language; 9] = [
        Language::Plain,
        Language::Rust,
        Language::TypeScript,
        Language::JavaScript,
        Language::Python,
        Language::Json,
        Language::Markdown,
        Language::Shell,
        Language::Toml,
    ];

    pub(crate) fn spec(self) -> &'static Spec {
        match self {
            Language::Rust => &RUST,
            Language::TypeScript | Language::JavaScript => &TS,
            Language::Python => &PYTHON,
            Language::Json => &JSON,
            Language::Shell => &SHELL,
            Language::Toml => &TOML,
            Language::Plain | Language::Markdown => &PLAIN,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Language::Plain => "plain",
            Language::Rust => "rust",
            Language::TypeScript => "typescript",
            Language::JavaScript => "javascript",
            Language::Python => "python",
            Language::Json => "json",
            Language::Markdown => "markdown",
            Language::Shell => "shell",
            Language::Toml => "toml",
        }
    }

    /// From a fence info string or a name: `rust`, `rs`, `ts`, `tsx`, `js`,
    /// `py`, `json`, `md`, `sh`, `bash`, `zsh`, `toml`. Unknown is plain.
    pub fn from_name(name: &str) -> Language {
        let name = name.trim().split(|c: char| c.is_whitespace() || c == ',' || c == '{').next().unwrap_or("");
        match name.to_ascii_lowercase().as_str() {
            "rust" | "rs" => Language::Rust,
            "typescript" | "ts" | "tsx" | "mts" | "cts" => Language::TypeScript,
            "javascript" | "js" | "jsx" | "mjs" | "cjs" | "node" => Language::JavaScript,
            "python" | "py" | "python3" => Language::Python,
            "json" | "jsonc" | "json5" => Language::Json,
            "markdown" | "md" => Language::Markdown,
            "shell" | "sh" | "bash" | "zsh" | "console" | "shellsession" => Language::Shell,
            "toml" => Language::Toml,
            _ => Language::Plain,
        }
    }

    /// From a file path's extension (or name, for `Cargo.lock`, `.zshrc`).
    pub fn from_path(path: &str) -> Language {
        let file = path.rsplit('/').next().unwrap_or(path);
        if matches!(file, "Cargo.lock" | ".zshrc" | ".bashrc" | ".profile") {
            return if file == "Cargo.lock" { Language::Toml } else { Language::Shell };
        }
        match file.rsplit_once('.') {
            Some((_, ext)) => Language::from_name(ext),
            None => Language::Plain,
        }
    }

    /// The line comment prefix, if the language has one.
    pub fn line_comment(self) -> Option<&'static str> {
        match self {
            Language::Markdown => None,
            other => other.spec().line_comment,
        }
    }

    /// Block comment delimiters, if any. Markdown uses HTML comments.
    pub fn block_comment(self) -> Option<(&'static str, &'static str)> {
        match self {
            Language::Markdown => Some(("<!--", "-->")),
            other => other.spec().block_comment,
        }
    }

    /// Bracket pairs that auto-close and match.
    pub fn brackets(self) -> &'static [(char, char)] {
        match self {
            Language::Plain | Language::Markdown => &[('(', ')'), ('[', ']'), ('{', '}')],
            _ => &[('(', ')'), ('[', ']'), ('{', '}')],
        }
    }

    /// Quote characters that auto-pair.
    pub fn quotes(self) -> &'static [char] {
        match self {
            Language::Rust => &['"'],
            Language::Markdown => &['`'],
            Language::Plain => &[],
            other => other.spec().quotes,
        }
    }

    /// Whether a line ending in `:` opens a block (Python).
    pub fn colon_indents(self) -> bool {
        self == Language::Python
    }
}
