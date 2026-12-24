//! Command-line flags for demos and apps run through the shell.
//!
//! ```
//! use secant_shell::args::{Args, Flag};
//!
//! const FLAGS: &[Flag] = &[
//!     Flag::value("--cover", "0..1", "how much of the tint covers the desktop"),
//!     Flag::switch("--light", "start in the light appearance"),
//! ];
//! let args = Args::parse("depth", FLAGS, ["--cover", "0.5"]).unwrap();
//! assert_eq!(args.number::<f32>("--cover").unwrap(), Some(0.5));
//! assert!(!args.has("--light"));
//! ```

use std::str::FromStr;

/// One flag a program accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flag {
    pub name: &'static str,
    /// What the value looks like, for the usage line; `None` for a switch.
    pub value: Option<&'static str>,
    pub help: &'static str,
}

impl Flag {
    /// A flag that takes a value: `--cover 0.5` or `--cover=0.5`.
    pub const fn value(name: &'static str, shape: &'static str, help: &'static str) -> Flag {
        Flag { name, value: Some(shape), help }
    }

    /// A flag that is on or off: `--light`.
    pub const fn switch(name: &'static str, help: &'static str) -> Flag {
        Flag { name, value: None, help }
    }
}

/// Parsed flags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    program: String,
    usage: String,
    given: Vec<(&'static str, Option<String>)>,
}

impl Args {
    /// Parse `argv` (without the program name) against `flags`. The error
    /// names the problem and carries the usage text.
    pub fn parse<I, S>(program: &str, flags: &[Flag], argv: I) -> Result<Args, String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let usage = usage(program, flags);
        let mut args = Args { program: program.to_string(), usage: usage.clone(), given: Vec::new() };
        let mut argv = argv.into_iter().map(Into::into);
        while let Some(arg) = argv.next() {
            if arg == "--help" || arg == "-h" {
                return Err(usage);
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(value.to_string())),
                _ => (arg.clone(), None),
            };
            let Some(flag) = flags.iter().find(|f| f.name == name) else {
                let stem = name.trim_start_matches('-');
                let prefix: String = stem.chars().take(2).collect();
                let near = (prefix.chars().count() == 2)
                    .then(|| flags.iter().find(|f| f.name.trim_start_matches('-').starts_with(&prefix)))
                    .flatten();
                let hint = near.map(|f| format!(" Did you mean `{}`?", f.name)).unwrap_or_default();
                return Err(format!("{program}: `{arg}` is not a flag this program takes.{hint}\n\n{usage}"));
            };
            let value = match (flag.value, inline) {
                (None, None) => None,
                (None, Some(_)) => {
                    return Err(format!("{program}: `{}` is a switch and takes no value.\n\n{usage}", flag.name));
                }
                (Some(_), Some(value)) => Some(value),
                (Some(shape), None) => match argv.next() {
                    Some(value) => Some(value),
                    None => {
                        return Err(format!("{program}: `{}` needs a value ({shape}).\n\n{usage}", flag.name));
                    }
                },
            };
            args.given.retain(|(n, _)| *n != flag.name);
            args.given.push((flag.name, value));
        }
        Ok(args)
    }

    /// Parse the process's own arguments; on a mistake (or `--help`) print
    /// the message and exit with status 64 (`EX_USAGE`).
    pub fn from_env_or_exit(program: &str, flags: &[Flag]) -> Args {
        match Args::parse(program, flags, std::env::args().skip(1)) {
            Ok(args) => args,
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(64);
            }
        }
    }

    /// Whether the flag was given.
    pub fn has(&self, name: &str) -> bool {
        self.given.iter().any(|(n, _)| *n == name)
    }

    /// The flag's value as given.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.given.iter().find(|(n, _)| *n == name).and_then(|(_, v)| v.as_deref())
    }

    /// The flag's value parsed as a number (or anything `FromStr`).
    pub fn number<T: FromStr>(&self, name: &str) -> Result<Option<T>, String> {
        match self.get(name) {
            None => Ok(None),
            Some(raw) => raw.trim().parse::<T>().map(Some).map_err(|_| {
                format!("{}: `{name} {raw}` is not a valid {}.\n\n{}", self.program, std::any::type_name::<T>(), self.usage)
            }),
        }
    }

    /// The flag's value as numbers separated by commas, exactly `N` of them:
    /// `--seed 0.2,0.8,283`.
    pub fn numbers<const N: usize>(&self, name: &str) -> Result<Option<[f32; N]>, String> {
        let Some(raw) = self.get(name) else { return Ok(None) };
        let parts: Vec<f32> = raw.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        match <[f32; N]>::try_from(parts) {
            Ok(values) if raw.split(',').count() == N => Ok(Some(values)),
            _ => Err(format!("{}: `{name}` wants {N} numbers joined by commas, like {}; got `{raw}`.\n\n{}", self.program, example(N), self.usage)),
        }
    }

    /// The usage text.
    pub fn usage(&self) -> &str {
        &self.usage
    }
}

fn example(n: usize) -> String {
    ["0.2", "0.8", "283", "1"].iter().cycle().take(n).copied().collect::<Vec<_>>().join(",")
}

fn usage(program: &str, flags: &[Flag]) -> String {
    let mut out = format!("usage: {program}");
    for flag in flags {
        match flag.value {
            Some(shape) => out.push_str(&format!(" [{} {shape}]", flag.name)),
            None => out.push_str(&format!(" [{}]", flag.name)),
        }
    }
    out.push('\n');
    let width = flags.iter().map(|f| f.name.len() + f.value.map_or(0, |v| v.len() + 1)).max().unwrap_or(0);
    for flag in flags {
        let left = match flag.value {
            Some(shape) => format!("{} {shape}", flag.name),
            None => flag.name.to_string(),
        };
        out.push_str(&format!("  {left:width$}  {}\n", flag.help));
    }
    out
}
