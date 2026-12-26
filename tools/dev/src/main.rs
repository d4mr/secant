//! `tools/dev.sh <example>`: build a Secant program, run it, and load each
//! edit to its views into it while it runs. See `docs/guide/hot-reload.md`.
//!
//! The same program is three things: this command, the wrapper cargo runs
//! `rustc` through ([`units::wrap`]) and what stands in for the linker when
//! a program is compiled again ([`units::keep_objects`]).

mod macho;
mod patch;
mod program;
mod simulator;
mod types;
mod units;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use patch::Image;
use program::{Event, Program};
use units::{Diagnostics, Unit};

/// How often the sources are looked at.
const LOOK: Duration = Duration::from_millis(20);
/// How long they must be left alone before compiling them.
const SETTLE: Duration = Duration::from_millis(10);

const USAGE: &str = "usage: tools/dev.sh <example or binary> [-p <package>] [--features <features>] [-j <jobs>] [--simulator <name or UDID>] [-- <arguments for the program>]

Builds the program with hot reload, runs it, and puts every saved edit to its views into it, with its state kept. An iPhone app's example runs in the simulator.";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(objects) = std::env::var_os(units::OBJECTS) {
        return units::keep_objects(Path::new(&objects), args);
    }
    if let Some(notes) = std::env::var_os(units::NOTES)
        && !args.is_empty()
    {
        let rustc = args.remove(0);
        return units::wrap(Path::new(&notes), &rustc, args);
    }
    match Options::read(args).and_then(run) {
        Ok(code) => code,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

struct Options {
    name: String,
    package: Option<String>,
    /// Passed to cargo as they are.
    cargo: Vec<String>,
    jobs: Option<String>,
    /// Which one, for an iPhone app.
    simulator: Option<String>,
    program: Vec<String>,
}

impl Options {
    fn read(args: Vec<String>) -> Result<Options, String> {
        let (mut name, mut package, mut cargo, mut program) = (None, None, Vec::new(), Vec::new());
        let (mut jobs, mut simulator) = (None, None);
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--" => program.extend(args.by_ref()),
                "-h" | "--help" => return Err(USAGE.into()),
                "-p" | "--package" => package = args.next(),
                "--release" => return Err("hot reload is for development builds: without --release".into()),
                "-j" | "--jobs" => jobs = args.next(),
                "--simulator" => simulator = args.next(),
                "--features" | "--target" => cargo.extend([Some(arg), args.next()].into_iter().flatten()),
                flag if flag.starts_with('-') => cargo.push(arg),
                _ if name.is_none() => name = Some(arg),
                _ => return Err(USAGE.into()),
            }
        }
        Ok(Options { name: name.ok_or(USAGE)?, package, cargo, jobs, simulator, program })
    }
}

/// What to build, as cargo names it.
struct Target {
    package: String,
    /// `--example` or `--bin`.
    kind: &'static str,
    name: String,
    /// Where cargo builds.
    dir: PathBuf,
    /// What makes an iPhone app of it.
    app: Option<App>,
}

struct App {
    script: PathBuf,
    /// The example's directory: the app's other half is there too.
    dir: PathBuf,
}

fn find_target(options: &Options) -> Result<Target, String> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let metadata: Value = serde_json::from_slice(&output.stdout).map_err(|_| "no Cargo.toml here")?;
    let mut found = Vec::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        if options.package.as_ref().is_some_and(|wanted| wanted != name) {
            continue;
        }
        for target in package["targets"].as_array().into_iter().flatten().filter(|t| t["name"] == options.name.as_str()) {
            let has = |key: &str, value: &str| target[key].as_array().is_some_and(|kinds| kinds.iter().any(|kind| kind == value));
            let beside = |path: &Value, file: &str| Path::new(path.as_str().unwrap_or_default()).with_file_name(file);
            let script = Some(beside(&package["manifest_path"], "run.sh")).filter(|script| has("crate_types", "staticlib") && script.exists());
            if (has("crate_types", "bin") || script.is_some()) && (has("kind", "example") || has("kind", "bin")) {
                let kind = if has("kind", "example") { "--example" } else { "--bin" };
                found.push(Target {
                    package: name.to_string(),
                    kind,
                    name: options.name.clone(),
                    dir: PathBuf::from(metadata["target_directory"].as_str().unwrap_or("target")),
                    app: script.map(|script| App { script, dir: beside(&target["src_path"], "") }),
                });
            }
        }
    }
    match found.len() {
        0 => Err(format!("no example or binary called `{}` here", options.name)),
        1 => Ok(found.remove(0)),
        _ => {
            let packages: Vec<String> = found.iter().map(|t| format!("-p {}", t.package)).collect();
            Err(format!("`{}` is in several packages; say which: {}", options.name, packages.join(", ")))
        }
    }
}

struct Session {
    options: Options,
    target: Target,
    /// Everything this command makes.
    dir: PathBuf,
    /// Where cargo notes how it compiles.
    notes: PathBuf,
}

/// The build that is running, and what has been edited since.
struct Built {
    /// The program, or the iPhone app around it.
    executable: PathBuf,
    /// Files outside the crates that are in the program: an edit to one
    /// builds it again.
    others: Vec<PathBuf>,
    units: Vec<Unit>,
    /// Every file it was made of, as the program has it.
    applied: HashMap<PathBuf, String>,
    seen: HashMap<PathBuf, Option<SystemTime>>,
    /// Crates compiled again since, by id: their newest libraries.
    newer: HashMap<String, PathBuf>,
    patches: usize,
}

fn run(options: Options) -> Result<ExitCode, String> {
    let target = find_target(&options)?;
    let dir = target.dir.join("hot");
    let notes = dir.join("units");
    let session = Session { options, target, dir, notes };
    let mut built = loop {
        match session.build()? {
            Ok(built) => break built,
            Err(problem) => {
                eprintln!("{}\nWaiting for an edit.", problem.for_terminal());
                session.wait_for_any_edit()?;
            }
        }
    };
    let mut program = session.start(&built)?;
    let mut image = session.image(&program, &built);
    if let Err(problem) = &image {
        eprintln!("{problem}. Edits restart the program.");
    }
    let mut pending: Option<Pending> = None;
    let mut edited: BTreeSet<PathBuf> = BTreeSet::new();
    loop {
        match program.next(LOOK) {
            Event::Said(message) => {
                if message.get("shown").is_some()
                    && let Some(pending) = pending.take()
                {
                    pending.report(&message);
                } else if let Some(why) = message["refused"].as_u64().and(message["why"].as_str()) {
                    eprintln!("Starting again: {why}.");
                    pending = None;
                    session.restart(&mut built, &mut program, &mut image)?;
                }
                continue;
            }
            Event::Exited(status) => {
                if status.success() || pending.is_none() && built.patches == 0 {
                    return Ok(ExitCode::from(status.code().unwrap_or(1) as u8));
                }
                eprintln!("The program {}. Waiting for an edit.", program::ending(status));
                while built.edits().is_empty() {
                    std::thread::sleep(LOOK);
                }
                pending = None;
                session.restart(&mut built, &mut program, &mut image)?;
                continue;
            }
            Event::Nothing => {}
        }
        let mut edits = built.edits();
        if edits.is_empty() {
            continue;
        }
        // An editor may empty the file before it writes it, and save several
        // at once: start when they are all there.
        loop {
            std::thread::sleep(SETTLE);
            match built.edits() {
                more if more.is_empty() => break,
                more => edits.extend(more),
            }
        }
        let saved = newest(&edits).unwrap_or_else(SystemTime::now);
        edited.extend(edits);
        let result = match (&mut image, built.patchable(&edited)) {
            (Ok(image), Ok(units)) => session.patch(&mut built, image, &mut program, &units, saved),
            (Err(_), _) => Err(Stop::Restart(String::new())),
            (_, Err(why)) => Err(Stop::Restart(why)),
        };
        match result {
            Ok(sent) => {
                pending = Some(sent);
                edited.clear();
            }
            Err(Stop::Compiler(said)) => {
                eprintln!("{}\n", said.for_terminal());
                program.tell(json!({ "error": format!("Does not compile\n{}", said.for_overlay()) }));
            }
            Err(Stop::Restart(why)) => {
                if !why.is_empty() {
                    eprintln!("Starting again: {why}.");
                }
                if session.restart(&mut built, &mut program, &mut image)? {
                    edited.clear();
                }
            }
        }
    }
}

enum Stop {
    Compiler(Diagnostics),
    Restart(String),
}

/// A patch the program was given.
struct Pending {
    saved: SystemTime,
    compile: Duration,
    link: Duration,
    sent: Instant,
}

impl Pending {
    fn report(&self, message: &Value) {
        let total = self.saved.elapsed().unwrap_or_default().as_millis();
        println!(
            "Patched in {total} ms (compile {}, link {}, load and frame {}).",
            self.compile.as_millis(),
            self.link.as_millis(),
            self.sent.elapsed().as_millis()
        );
        for dropped in message["dropped"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            println!("  Its type changed, so it starts over: {dropped}");
        }
        if let Some(panic) = message["panicked"].as_str() {
            println!("  {panic}");
        }
    }
}

impl Session {
    /// Build with cargo. `Err` inside is what the compiler said.
    fn build(&self) -> Result<Result<Built, Diagnostics>, String> {
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        let here = std::env::current_dir().map_err(|e| e.to_string())?;
        let mut flags = ["--features", if self.target.package == "secant" { "hot-reload" } else { "secant/hot-reload" }].map(String::from).to_vec();
        flags.extend(self.options.cargo.iter().cloned());
        flags.extend(["--message-format", "json-diagnostic-rendered-ansi"].map(String::from));
        let jobs = self.options.jobs.as_deref();
        let mut command = if let Some(app) = &self.target.app {
            simulator::build(&app.script, &self.dir, &flags, jobs)
        } else {
            let mut cargo = Command::new("cargo");
            cargo.args(["build", "-p", &self.target.package, self.target.kind, &self.target.name]).args(&flags).arg("--target-dir").arg(&self.dir);
            cargo.args(jobs.map(|jobs| format!("-j{jobs}")));
            cargo
        };
        command
            // Cargo does not run the wrapper for what it has built, so the
            // notes stay beside it. They go when the target directory does.
            .env("RUSTC_WRAPPER", &own)
            .env(units::WRAPPED, units::configured_wrapper(&here).unwrap_or_default())
            .env(units::NOTES, &self.notes)
            .stdout(Stdio::piped());
        let output = command.spawn().and_then(|child| child.wait_with_output()).map_err(|e| format!("{}: {e}", command.get_program().display()))?;
        let lines = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() {
            return Ok(Err(Diagnostics::read(&lines)));
        }
        let made = lines
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == self.target.name.as_str())
            .find_map(|m| m["executable"].as_str().or(m["filenames"][0].as_str()).map(PathBuf::from))
            .ok_or("cargo built no program")?;
        let units = units::of_program(&self.notes, &made)?;
        let (executable, others) = match &self.target.app {
            Some(app) => (simulator::built(&lines).ok_or("the script built no app")?, files_beside(&app.dir)),
            None => (made, Vec::new()),
        };
        let mut built = Built { executable, others, units, applied: HashMap::new(), seen: HashMap::new(), newer: HashMap::new(), patches: 0 };
        built.take_sources();
        // What earlier programs were given.
        let _ = std::fs::remove_dir_all(self.dir.join("patches"));
        let _ = std::fs::remove_dir_all(self.dir.join("again"));
        for dir in ["patches", "again"] {
            std::fs::create_dir_all(self.dir.join(dir)).map_err(|e| e.to_string())?;
        }
        if self.target.app.is_some() {
            // It is compiled in another way from here on, whose first time
            // is not a quick one: not while an edit waits for it.
            let objects = self.dir.join("again").join("objects");
            if let Some(Err(problem)) = built.units.last_mut().map(|unit| unit.compile(&self.dir.join("again"), &HashMap::new(), Some(&objects))) {
                return Ok(Err(problem));
            }
        }
        Ok(Ok(built))
    }

    fn start(&self, built: &Built) -> Result<Program, String> {
        let mut command = match &self.target.app {
            Some(_) => simulator::launch(&built.executable, &simulator::pick(self.options.simulator.as_deref())?)?,
            None => Command::new(&built.executable),
        };
        command.args(&self.options.program);
        // A socket's path must be short, and only this user's.
        let dir = std::env::temp_dir().join(format!("secant-hot-{}", std::process::id()));
        {
            use std::os::unix::fs::DirBuilderExt;
            let _ = std::fs::DirBuilder::new().mode(0o700).recursive(true).create(&dir);
        }
        let program = Program::start(command, &dir.join("s"));
        let _ = std::fs::remove_dir_all(&dir);
        program
    }

    fn image(&self, program: &Program, built: &Built) -> Result<Image, String> {
        let target = built.units.last().and_then(Unit::target);
        Image::read(&program.image, program.base, program.room.clone(), target)
    }

    /// Build again and start over. False when it does not compile: the
    /// program goes on as it is, and says so.
    fn restart(&self, built: &mut Built, program: &mut Program, image: &mut Result<Image, String>) -> Result<bool, String> {
        match self.build()? {
            Ok(new) => {
                *built = new;
                let new = self.start(built);
                let old = std::mem::replace(program, new?);
                old.stop();
                *image = self.image(program, built);
                Ok(true)
            }
            Err(said) => {
                eprintln!("{}\n", said.for_terminal());
                program.tell(json!({ "error": format!("Does not compile\n{}", said.for_overlay()) }));
                Ok(false)
            }
        }
    }

    /// Before there is anything to watch: any file under this directory.
    fn wait_for_any_edit(&self) -> Result<(), String> {
        fn newest(dir: &Path, skip: &Path) -> Option<SystemTime> {
            let entries = std::fs::read_dir(dir).ok()?;
            let times = entries.filter_map(|entry| {
                let entry = entry.ok()?;
                let path = entry.path();
                let hidden = entry.file_name().to_string_lossy().starts_with('.');
                if hidden || path == skip || entry.file_name() == "target" {
                    return None;
                }
                let kind = entry.file_type().ok()?;
                if kind.is_dir() { newest(&path, skip) } else { entry.metadata().ok()?.modified().ok() }
            });
            times.max()
        }
        let here = std::env::current_dir().map_err(|e| e.to_string())?;
        let before = newest(&here, &self.target.dir);
        while newest(&here, &self.target.dir) == before {
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    /// Compile `edited` and what is between them and the program, and give
    /// the program the result.
    fn patch(&self, built: &mut Built, image: &mut Image, program: &mut Program, edited: &[usize], saved: SystemTime) -> Result<Pending, Stop> {
        let (again, objects) = (self.dir.join("again"), self.dir.join("again").join("objects"));
        let restart = |problem: String| Stop::Restart(problem);
        let started = Instant::now();
        let last = built.units.len() - 1;
        // The files as they are before compiling. One saved meanwhile is
        // another edit, noticed after.
        let sources = built.read_sources();
        for &i in edited {
            let (newer, unit) = (&built.newer, &mut built.units[i]);
            unit.compile(&again, newer, (i == last).then_some(objects.as_path())).map_err(Stop::Compiler)?;
            if i != last {
                let (id, library) = (unit.id.clone(), unit.library(&again));
                built.newer.insert(id, library);
            }
        }
        let compile = started.elapsed();
        if built.read_sources() != sources {
            // Compiled from a mix of two saves: take the later one whole.
            return self.patch(built, image, program, edited, newest(sources.keys()).unwrap_or(saved));
        }
        let started = Instant::now();
        let definitions = |files: &HashMap<PathBuf, String>| {
            let mut out = types::Definitions::new();
            for file in files.iter().collect::<std::collections::BTreeMap<_, _>>() {
                types::definitions(file.1, &mut out);
            }
            out
        };
        let changed = types::changed(&definitions(&built.applied), &definitions(&sources));
        let mut code = patch::objects_in(&objects).map_err(restart)?;
        for library in built.newer.values() {
            code.extend(patch::library_objects(library).map_err(restart)?);
        }
        built.patches += 1;
        let out = self.dir.join("patches").join(format!("{}.bundle", built.patches));
        let patch = image.link(code, &changed, &out, |names| program.find(names)).map_err(restart)?;
        let link = started.elapsed();
        let sent = Instant::now();
        program.tell(json!({ "patch": built.patches, "file": patch.file, "enters": patch.enters, "types": changed.types }));
        image.applied(patch);
        built.applied = sources;
        Ok(Pending { saved, compile, link, sent })
    }
}

impl Built {
    /// The crates an edit to these files can be put into the running
    /// program for, in the order to compile them: each one edited, and
    /// those between it and the program. Or why it cannot.
    fn patchable(&self, files: &BTreeSet<PathBuf>) -> Result<Vec<usize>, String> {
        let mut again = BTreeSet::from([self.units.len() - 1]);
        for file in files {
            let of: Vec<usize> = (0..self.units.len()).filter(|&i| self.units[i].sources.contains(file)).collect();
            if of.is_empty() {
                return Err(format!("{} was edited, which is not the source of a view", file.display()));
            }
            again.extend(of);
        }
        // Units are in the order of their use, so one pass finds all.
        for i in 0..self.units.len() {
            let uses = self.units[i].uses();
            if again.iter().any(|&used| used < i && uses.contains(&self.units[used].id)) {
                again.insert(i);
            }
        }
        match again.iter().find(|&&i| self.units[i].host) {
            Some(&i) => Err(format!("`{}` runs the program and is compiled into it", self.units[i].name)),
            None => Ok(again.into_iter().collect()),
        }
    }

    fn files(&self) -> BTreeSet<PathBuf> {
        let manifests = self.units.iter().filter_map(|unit| unit.manifest());
        self.units.iter().flat_map(|unit| unit.sources.iter().cloned()).chain(manifests).chain(self.others.iter().cloned()).collect()
    }

    fn read_sources(&self) -> HashMap<PathBuf, String> {
        let patched = self.units.iter().filter(|unit| !unit.host).flat_map(|unit| &unit.sources);
        patched.map(|file| (file.clone(), std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default())).collect()
    }

    fn take_sources(&mut self) {
        self.applied = self.read_sources();
        self.seen = self.files().into_iter().map(|file| (modified(&file), file)).map(|(at, file)| (file, at)).collect();
    }

    /// The files saved since the last call.
    fn edits(&mut self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for file in self.files() {
            let now = modified(&file);
            // A file being replaced is gone for a moment.
            if now.is_none() {
                continue;
            }
            if self.seen.insert(file.clone(), now) != Some(now) {
                out.push(file);
            }
        }
        out
    }
}

/// The files in `dir` that rustc does not read.
fn files_beside(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten();
    entries.filter_map(|entry| Some(entry.ok()?.path())).filter(|path| path.is_file() && path.extension().is_some_and(|e| e != "rs")).collect()
}

fn newest<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> Option<SystemTime> {
    files.into_iter().filter_map(|file| modified(file)).max()
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}
