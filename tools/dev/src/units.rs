//! What cargo compiles, so that one crate can be compiled again without it.
//!
//! The first build runs with this program as cargo's
//! `RUSTC_WRAPPER`: it notes the `rustc` command of each crate that is built
//! from a path ([`wrap`]) and runs it. After an edit the command of the crate
//! that changed runs again, by itself ([`Unit::compile`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Value, json};

/// Where commands are noted, for the wrapper.
pub const NOTES: &str = "SECANT_DEV_NOTES";
/// The wrapper cargo was set up with. What this one does not need goes
/// through it.
pub const WRAPPED: &str = "SECANT_DEV_WRAPPED";
/// Where the crate's own objects go, for the linker's stand-in.
pub const OBJECTS: &str = "SECANT_DEV_OBJECTS";

/// Crates that run the frame loop and keep what their own code made: an
/// edit to one restarts the program.
const HOSTS: [&str; 3] = ["secant", "secant_shell", "secant_ios"];

fn value_of<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let with = format!("{flag}=");
    args.iter().enumerate().find_map(|(i, arg)| match arg.strip_prefix(&with) {
        Some(value) => Some(value),
        None if arg == flag => args.get(i + 1).map(String::as_str),
        None => None,
    })
}

/// The value of `-C name=..`.
fn codegen<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2).filter(|pair| pair[0] == "-C").find_map(|pair| pair[1].strip_prefix(name)?.strip_prefix('='))
}

/// `rustc` as cargo asked for it, with what hot reload needs added.
pub fn wrap(notes: &Path, rustc: &str, mut args: Vec<String>) -> ExitCode {
    let name = value_of(&args, "--crate-name").unwrap_or_default().to_string();
    let kinds: Vec<&str> = args.iter().enumerate().filter(|(i, _)| *i > 0 && args[i - 1] == "--crate-type").map(|(_, kind)| kind.as_str()).collect();
    let asked = name.is_empty() || name == "___" || args.iter().any(|a| a.starts_with("--print"));
    let tool = name.starts_with("build_script_") || kinds.contains(&"proc-macro");
    let host = HOSTS.contains(&name.as_str());
    // Cargo silences the warnings of what it downloaded, and only those.
    let downloaded = args.iter().any(|a| a.starts_with("--cap-lints"));
    if asked || downloaded {
        let mut command = match std::env::var(WRAPPED) {
            Ok(wrapper) if !wrapper.is_empty() => {
                let mut command = Command::new(wrapper);
                command.arg(rustc);
                command
            }
            _ => Command::new(rustc),
        };
        return ended(rustc, command.args(&args).status());
    }
    if !tool && !host {
        let program = !kinds.contains(&"lib") && !kinds.contains(&"rlib");
        // `cargo` turns these off here and there; both are what makes the
        // second compile fast.
        while let Some(at) = args.windows(2).position(|p| p[0] == "-C" && (p[1].starts_with("incremental=") || p[1].starts_with("strip="))) {
            args.drain(at..at + 2);
        }
        let add = |args: &mut Vec<String>, flag: String| args.extend(["-C".to_string(), flag]);
        add(&mut args, format!("incremental={}", notes.join("incremental").display()));
        if program {
            // An edit may call what nothing called before: keep it all.
            add(&mut args, "link-dead-code=yes".into());
            add(&mut args, "link-arg=-Wl,-all_load".into());
        }
    }
    if !tool {
        let env: HashMap<String, String> = std::env::vars().filter(|(name, _)| name != NOTES && name != WRAPPED).collect();
        let note = json!({
            "name": name,
            "rustc": rustc,
            "args": args,
            "env": env,
            "cwd": std::env::current_dir().unwrap_or_default(),
            "host": host,
        });
        let file = notes.join(format!("{name}{}.json", codegen(&args, "extra-filename").unwrap_or_default()));
        let _ = std::fs::create_dir_all(notes);
        if let Err(problem) = std::fs::write(&file, note.to_string()) {
            eprintln!("secant-dev: {}: {problem}", file.display());
            return ExitCode::FAILURE;
        }
    }
    ended(rustc, Command::new(rustc).args(&args).status())
}

fn ended(rustc: &str, status: std::io::Result<std::process::ExitStatus>) -> ExitCode {
    match status {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(problem) => {
            eprintln!("secant-dev: {rustc}: {problem}");
            ExitCode::FAILURE
        }
    }
}

/// The wrapper cargo would use from `dir`, as its environment and
/// configuration files say.
pub fn configured_wrapper(dir: &Path) -> Option<String> {
    if let Some(wrapper) = ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"].iter().find_map(|name| std::env::var(name).ok()) {
        return Some(wrapper);
    }
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cargo")));
    let files = dir.ancestors().map(|dir| dir.join(".cargo")).chain(home).flat_map(|dir| [dir.join("config.toml"), dir.join("config")]);
    files.filter_map(|file| std::fs::read_to_string(file).ok()).find_map(|text| wrapper_in(&text))
}

fn wrapper_in(config: &str) -> Option<String> {
    let mut section = "";
    config.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            section = line;
        }
        let (key, value) = line.split_once('=')?;
        let named = matches!((section, key.trim()), ("[build]", "rustc-wrapper") | ("", "build.rustc-wrapper"));
        let quote = value.trim().chars().next().filter(|_| named)?;
        value.split(quote).nth(1).map(str::to_string)
    })
}

/// Stands in for the linker: keep the crate's own objects, link nothing.
pub fn keep_objects(to: &Path, args: Vec<String>) -> ExitCode {
    let mut all = Vec::new();
    for arg in args {
        // A long command comes in a file.
        match arg.strip_prefix('@').and_then(|file| std::fs::read_to_string(file).ok()) {
            Some(file) => all.extend(file.lines().map(|line| line.trim_matches('"').to_string())),
            None => all.push(arg),
        }
    }
    let _ = std::fs::remove_dir_all(to);
    if std::fs::create_dir_all(to).is_err() {
        return ExitCode::FAILURE;
    }
    for object in all.iter().map(Path::new).filter(|a| a.extension().is_some_and(|e| e == "o")) {
        let Some(name) = object.file_name().filter(|name| *name != "symbols.o") else { continue };
        if std::fs::hard_link(object, to.join(name)).is_err() && std::fs::copy(object, to.join(name)).is_err() {
            return ExitCode::FAILURE;
        }
    }
    // rustc goes on to look at what it asked for.
    if let Some(out) = all.iter().position(|a| a == "-o").and_then(|i| all.get(i + 1)) {
        let _ = std::fs::write(out, []);
    }
    ExitCode::SUCCESS
}

/// One crate of the workspace, as cargo compiled it.
#[derive(Clone, Debug)]
pub struct Unit {
    /// The crate's name and the hash cargo gave its files.
    pub id: String,
    pub name: String,
    pub host: bool,
    /// The files it was compiled from.
    pub sources: Vec<PathBuf>,
    rustc: String,
    args: Vec<String>,
    env: HashMap<String, String>,
    cwd: PathBuf,
}

impl Unit {
    fn read(file: &Path) -> Option<Unit> {
        let note: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let text = |v: &Value| v.as_str().map(str::to_string);
        let mut unit = Unit {
            id: file.file_stem()?.to_str()?.to_string(),
            name: text(&note["name"])?,
            host: note["host"] == true,
            sources: Vec::new(),
            rustc: text(&note["rustc"])?,
            args: note["args"].as_array()?.iter().filter_map(text).collect(),
            env: note["env"].as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), text(v)?))).collect(),
            cwd: PathBuf::from(note["cwd"].as_str()?),
        };
        unit.read_sources(&unit.out_dir());
        Some(unit)
    }

    pub fn out_dir(&self) -> PathBuf {
        self.cwd.join(value_of(&self.args, "--out-dir").unwrap_or("."))
    }

    /// The `Cargo.toml` of its package.
    pub fn manifest(&self) -> Option<PathBuf> {
        Some(Path::new(self.env.get("CARGO_MANIFEST_DIR")?).join("Cargo.toml"))
    }

    pub fn target(&self) -> Option<&str> {
        value_of(&self.args, "--target")
    }

    /// The workspace crates it uses, by id.
    pub fn uses(&self) -> Vec<String> {
        let externs = self.args.iter().enumerate().filter(|(i, _)| *i > 0 && self.args[i - 1] == "--extern");
        externs.filter_map(|(_, spec)| Some(crate_id(Path::new(spec.split_once('=')?.1)))).collect()
    }

    /// The source files rustc read, from the dep-info it wrote to `dir`.
    fn read_sources(&mut self, dir: &Path) {
        let Ok(info) = std::fs::read_to_string(dir.join(format!("{}.d", self.id))) else { return };
        let Some((_, files)) = info.lines().next().and_then(|line| line.split_once(": ")) else { return };
        let mut sources = vec![String::new()];
        let mut chars = files.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if chars.peek() == Some(&' ') => sources.last_mut().unwrap().extend(chars.next()),
                ' ' => sources.push(String::new()),
                c => sources.last_mut().unwrap().push(c),
            }
        }
        sources.retain(|s| !s.is_empty());
        self.sources = sources.iter().map(|s| self.cwd.join(s)).collect();
    }

    /// Compile it again into `out`, using the crates in `newer` (by id)
    /// where cargo used its own. A program's objects go to `objects`.
    ///
    /// A static library is a program too: an app in another language links
    /// it. No linker runs for one, so here it is a dynamic library, whose
    /// objects are the same.
    pub fn compile(&mut self, out: &Path, newer: &HashMap<String, PathBuf>, objects: Option<&Path>) -> Result<(), Diagnostics> {
        let mut args = Vec::with_capacity(self.args.len() + 8);
        let mut i = 0;
        while i < self.args.len() {
            match (self.args[i].as_str(), self.args.get(i + 1)) {
                ("--out-dir", Some(_)) => {
                    args.extend(["--out-dir".to_string(), out.display().to_string()]);
                    i += 1;
                }
                ("--extern", Some(spec)) => {
                    let newest = spec.split_once('=').and_then(|(name, path)| Some((name, newer.get(&crate_id(Path::new(path)))?)));
                    args.extend(["--extern".to_string(), newest.map_or(spec.clone(), |(name, path)| format!("{name}={}", path.display()))]);
                    i += 1;
                }
                ("--crate-type", Some(kind)) => {
                    args.extend(["--crate-type".to_string(), if kind == "staticlib" { "cdylib".to_string() } else { kind.clone() }]);
                    i += 1;
                }
                (arg, _) => args.push(arg.to_string()),
            }
            i += 1;
        }
        args.extend(["-L".to_string(), format!("dependency={}", out.display())]);
        let mut command = Command::new(&self.rustc);
        if let Some(objects) = objects {
            let own = std::env::current_exe().unwrap_or_default();
            args.extend(["-C".to_string(), format!("linker={}", own.display()), "-C".to_string(), "strip=none".to_string()]);
            command.env(OBJECTS, objects);
        }
        command.env_clear().envs(&self.env).current_dir(&self.cwd).args(&args).stdin(Stdio::null()).stdout(Stdio::null());
        if let Some(objects) = objects {
            command.env(OBJECTS, objects);
        }
        let output = command.output().map_err(|e| Diagnostics { errors: vec![format!("{}: {e}", self.rustc)], other: String::new() })?;
        let said = Diagnostics::read(&String::from_utf8_lossy(&output.stderr));
        if !output.status.success() {
            return Err(said);
        }
        self.read_sources(out);
        Ok(())
    }

    /// Whether an app in another language links it.
    pub fn is_static_library(&self) -> bool {
        self.args.windows(2).any(|pair| pair[0] == "--crate-type" && pair[1] == "staticlib")
    }

    /// What cargo has it make, when it is a program.
    fn made(&self) -> PathBuf {
        self.out_dir().join(if self.is_static_library() { format!("lib{}.a", self.id) } else { self.id.clone() })
    }

    /// The library `compile` made in `out`.
    pub fn library(&self, out: &Path) -> PathBuf {
        out.join(format!("lib{}.rlib", self.id))
    }
}

/// `libkit-0f3a.rmeta` is the crate `kit-0f3a`.
fn crate_id(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    stem.strip_prefix("lib").unwrap_or(stem).to_string()
}

/// The program (or static library) at `executable` and the workspace crates it is made of, each
/// after those it uses. The program is last.
pub fn of_program(notes: &Path, executable: &Path) -> Result<Vec<Unit>, String> {
    // Cargo copies the program to where it is easy to find; the notes know
    // the original.
    let length = |file: &Path| std::fs::metadata(file).map(|m| m.len()).ok();
    let same = |a: &Path, b: &Path| length(a).is_some() && length(a) == length(b) && std::fs::read(a).ok() == std::fs::read(b).ok();
    let entries = std::fs::read_dir(notes).map_err(|e| format!("{}: {e}", notes.display()))?;
    let units: HashMap<String, Unit> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| Unit::read(&path))
        .map(|unit| (unit.id.clone(), unit))
        .collect();
    let program = units.values().find(|unit| same(&unit.made(), executable));
    let program = program.ok_or("cargo did not say how it compiled the program")?.id.clone();
    fn visit(id: &str, units: &HashMap<String, Unit>, out: &mut Vec<Unit>) {
        let Some(unit) = units.get(id).filter(|_| !out.iter().any(|u| u.id == id)) else { return };
        for used in unit.uses() {
            visit(&used, units, out);
        }
        out.push(unit.clone());
    }
    let mut out = Vec::new();
    visit(&program, &units, &mut out);
    Ok(out)
}

/// What the compiler said.
#[derive(Default, Debug)]
pub struct Diagnostics {
    /// Each error as rustc prints it, in color.
    pub errors: Vec<String>,
    /// Anything else on its standard error.
    pub other: String,
}

impl Diagnostics {
    /// From rustc's JSON, or cargo's around it.
    pub fn read(lines: &str) -> Diagnostics {
        let mut out = Diagnostics::default();
        for line in lines.lines() {
            let Ok(message) = serde_json::from_str::<Value>(line) else {
                out.other.push_str(line);
                out.other.push('\n');
                continue;
            };
            let message = if message["reason"] == "compiler-message" { &message["message"] } else { &message };
            if message["level"] == "error"
                && let Some(text) = message["rendered"].as_str()
                && !text.contains("aborting due to")
            {
                out.errors.push(text.trim_end().to_string());
            }
        }
        out
    }

    pub fn for_terminal(&self) -> String {
        if self.errors.is_empty() { self.other.clone() } else { self.errors.join("\n\n") }
    }

    /// For the overlay: the first error, without colors.
    pub fn for_overlay(&self) -> String {
        let first = plain(self.errors.first().unwrap_or(&self.other));
        match self.errors.len() {
            0 | 1 => first,
            count => format!("{first}\n\nand {} more", count - 1),
        }
    }
}

/// Without terminal colors.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_taken_out_of_the_compilers_json_and_lose_their_color() {
        let said = Diagnostics::read(concat!(
            r#"{"level":"warning","rendered":"warning: unused"}"#, "\n",
            r#"{"level":"error","rendered":"\u001b[1m\u001b[91merror\u001b[0m: expected `;`\n --> a.rs:1:2\n"}"#, "\n",
            r#"{"reason":"compiler-message","message":{"level":"error","rendered":"error: two"}}"#, "\n",
            r#"{"level":"error","rendered":"error: aborting due to 2 previous errors"}"#, "\n",
            "ld: not found",
        ));
        assert_eq!(said.errors.len(), 2);
        assert_eq!(said.for_overlay(), "error: expected `;`\n --> a.rs:1:2\n\nand 1 more");
        assert_eq!(said.other, "ld: not found\n");
    }

    #[test]
    fn the_wrapper_is_read_from_cargos_configuration() {
        assert_eq!(wrapper_in("[env]\nrustc-wrapper = \"no\"\n[build]\njobs = 6\nrustc-wrapper = \"sccache\" # fast").as_deref(), Some("sccache"));
        assert_eq!(wrapper_in("build.rustc-wrapper = 'a b'").as_deref(), Some("a b"));
        assert_eq!(wrapper_in("[build]\njobs = 6"), None);
    }

    #[test]
    fn flags_are_found_in_both_forms() {
        let args: Vec<String> = ["--out-dir", "/a", "--target=x", "-C", "extra-filename=-1f"].map(String::from).into();
        assert_eq!((value_of(&args, "--out-dir"), value_of(&args, "--target"), codegen(&args, "extra-filename")), (Some("/a"), Some("x"), Some("-1f")));
        assert_eq!(crate_id(Path::new("/t/libsecant_kit-0a.rmeta")), "secant_kit-0a");
    }
}
