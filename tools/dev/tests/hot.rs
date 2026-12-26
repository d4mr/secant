//! Edits a program while it runs, as a person at an editor would, and
//! checks what it shows. The program and its sources are a copy in the
//! target directory (`tests/app`).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

struct Session {
    child: Child,
    input: ChildStdin,
    lines: Receiver<String>,
    log: Vec<String>,
    /// Where in `log` the last edit or press was: lines of the program and
    /// of the driver come in either order after it.
    mark: usize,
    dir: PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "quit");
        std::thread::sleep(Duration::from_millis(200));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn copy(from: &Path, to: &Path, secant: &str) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(name), secant);
        } else {
            let text = std::fs::read_to_string(entry.path()).unwrap().replace("@SECANT@", secant);
            std::fs::write(to.join(name.trim_end_matches(".in")), text).unwrap();
        }
    }
}

impl Session {
    fn start() -> Session {
        let own = Path::new(env!("CARGO_MANIFEST_DIR"));
        let secant = own.join("../..").canonicalize().unwrap();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hot-app");
        let _ = std::fs::remove_dir_all(dir.join("src"));
        copy(&own.join("tests/app"), &dir, secant.to_str().unwrap());
        // The same versions as Secant's own build.
        std::fs::copy(secant.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_secant-dev"))
            .args(["hot-app", "-j", "4"])
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", dir.join("target"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (say, lines) = channel();
        let input = child.stdin.take().unwrap();
        let outputs: [Box<dyn std::io::Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
        for output in outputs {
            let say = say.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    let _ = say.send(line);
                }
            });
        }
        Session { child, input, lines, log: Vec::new(), mark: 0, dir }
    }

    /// Wait for a line since the last edit or press that holds all of these.
    fn wait(&mut self, parts: &[&str]) -> String {
        let holds = |line: &String| parts.iter().all(|part| line.contains(part));
        if let Some(line) = self.log[self.mark..].iter().find(|line| holds(line)) {
            return line.clone();
        }
        let until = Instant::now() + Duration::from_secs(if self.log.is_empty() { 280 } else { 30 });
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(line) = self.lines.recv_timeout(left) else { break };
            println!("{line}");
            self.log.push(line.clone());
            if holds(&line) {
                return line;
            }
        }
        panic!("never said {parts:?}");
    }

    fn press(&mut self, label: &str) {
        self.mark = self.log.len();
        writeln!(self.input, "{label}").unwrap();
    }

    fn edit(&mut self, file: &str, changes: &[(&str, &str)]) {
        self.mark = self.log.len();
        let path = self.dir.join(file);
        let mut text = std::fs::read_to_string(&path).unwrap();
        for (from, to) in changes {
            assert!(text.contains(from), "{file} has no {from:?}");
            text = text.replace(from, to);
        }
        std::fs::write(path, text).unwrap();
    }
}

#[test]
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), ignore = "patches are for Apple silicon")]
fn a_running_program_takes_edits() {
    let mut app = Session::start();
    let main = "src/main.rs";
    app.wait(&["SHOWN", "one 0", "local 0", "statics 0 0", "memo one 7", "waiting", "banner one"]);
    app.press("add");
    app.press("add");
    app.wait(&["SHOWN", "one 2", "local 2", "statics 2 2"]);

    println!("-- text, a handler, a memoized view and a task's work change; every state stays");
    app.edit(main, &[("\"one {}\"", "\"two {}\""), ("n += 1", "n += 10"), ("memo one", "memo two"), ("task one", "task two")]);
    app.wait(&["task two"]);
    app.wait(&["SHOWN", "two 2", "local 2", "statics 2 2", "memo two 7", "waiting"]);
    app.wait(&["Patched in"]);
    app.press("add");
    app.wait(&["SHOWN", "two 12", "local 3", "statics 3 3"]);

    println!("-- a crate between the program and Secant");
    app.edit("views/src/lib.rs", &[("banner one", "banner two")]);
    app.wait(&["SHOWN", "two 12", "local 3", "banner two, built more than 100"]);
    app.wait(&["Patched in"]);

    println!("-- a type changes, its size does not: its value is dropped, not misread, and nothing else is");
    app.press("grow");
    app.wait(&["SHOWN", "width 50 height 60"]);
    app.edit(main, &[("    width: u32,\n    height: u32,", "    height: u32,\n    width: u32,")]);
    let shown = app.wait(&["SHOWN", "width"]);
    assert!(shown.contains("width 1 height 2") && shown.contains("two 12") && shown.contains("local 3"), "{shown}");
    app.wait(&["starts over", "Settings"]);
    app.press("grow");
    app.wait(&["SHOWN", "width 50 height 60", "two 12"]);

    println!("-- a state's type grows");
    app.edit(main, &[("|| 0u8", "|| 0u64")]);
    app.wait(&["SHOWN", "local 0", "two 12"]);

    println!("-- an edit that does not compile leaves the program running, with the message over it");
    app.edit(main, &[("\"two {}\"", "\"three {}\" oops")]);
    app.wait(&["error"]);
    app.wait(&["SHOWN", "two 12", "overlay"]);
    app.press("add");
    app.wait(&["SHOWN", "two 22", "overlay"]);
    app.edit(main, &[(" oops", "")]);
    let shown = app.wait(&["SHOWN", "three 22"]);
    assert!(!shown.contains("overlay"), "{shown}");

    println!("-- a view that panics, too");
    app.edit(main, &[("    let count = cx.read::<Count>();\n    let settings", "    let count = cx.read::<Count>();\n    assert!(count.n > 100, \"too few\");\n    let settings")]);
    app.wait(&["SHOWN", "three 22", "overlay"]);
    app.edit(main, &[("count.n > 100", "count.n < 100")]);
    let shown = app.wait(&["SHOWN", "three 22", "width 50", "statics 4 4"]);
    assert!(!shown.contains("overlay"), "{shown}");

    println!("-- statics an edit adds are kept by the next one");
    app.edit(
        main,
        &[
            ("static PRESSES", "thread_local! {\n    static NEW: Cell<u32> = const { Cell::new(40) };\n}\nstatic PRESSES"),
            ("BY_THREAD.set(", "NEW.set(NEW.get() + 1);\n            BY_THREAD.set("),
            ("\"local {}\", local.get(cx)", "\"new {}\", NEW.get()"),
        ],
    );
    app.wait(&["SHOWN", "new 40"]);
    app.press("add");
    app.wait(&["SHOWN", "new 41"]);
    app.edit(main, &[("\"new {}\"", "\"newer {}\"")]);
    app.wait(&["SHOWN", "newer 41", "three 32", "statics 5 5"]);

    println!("-- what cannot be patched starts the program again");
    app.edit("Cargo.toml", &[("debug = false", "debug = 0")]);
    app.wait(&["Starting again"]);
    app.wait(&["SHOWN", "three 0"]);

    println!("-- and patching goes on from there");
    app.edit(main, &[("\"three {}\"", "\"four {}\"")]);
    app.wait(&["SHOWN", "four 0"]);
    app.wait(&["Patched in"]);
}
