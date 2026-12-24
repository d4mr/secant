//! Real shells started with the integration, read through libghostty: the
//! marks arrive for each command, the user's startup files still run, and
//! the clear-line key works. Each shell runs with a scratch HOME so the
//! machine's own startup files do not decide the outcome.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use secant_editor::workspace::{CLEAR_LINE, Shell, ShellIntegration};
use secant_term::pty::{Pty, PtyEvent, Size};
use secant_term::{PromptKind, Terminal};

struct Run {
    term: Terminal,
    pty: Pty,
    events: Vec<(PromptKind, String, Option<i32>)>,
    /// Columns the input marks landed on.
    input_columns: Vec<u16>,
    _integration: ShellIntegration,
    _home: Home,
}

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(files: &[(&str, &str)]) -> Home {
    let dir = std::env::temp_dir().join(format!("secant-home-{}-{:?}", std::process::id(), Instant::now()).replace([' ', '{', '}', ':', ','], ""));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    Home(dir)
}

fn start(shell: Shell, program: &str, files: &[(&str, &str)], login: bool) -> Option<Run> {
    if !Path::new(program).exists() {
        eprintln!("skipped: {program} is not installed");
        return None;
    }
    let home = home(files);
    let integration = ShellIntegration::new(shell).unwrap();
    let mut command = integration.command(Path::new(program), login);
    command.env("HOME", &home.0).env("TERM", "xterm-256color").env_remove("SECANT_USER_ZDOTDIR").env_remove("PROMPT_COMMAND");
    command.env_remove("BASH_ENV").env_remove("ENV");
    let pty = Pty::spawn(command, Size::cells(60, 12), None).unwrap();
    let term = Terminal::new(60, 12).unwrap();
    Some(Run { term, pty, events: Vec::new(), input_columns: Vec::new(), _integration: integration, _home: home })
}

impl Run {
    fn pump(&mut self) {
        for event in self.pty.events() {
            if let PtyEvent::Output(bytes) = event {
                self.term.write(&bytes);
            }
        }
        let out = self.term.take_output();
        self.pty.write(out);
        for e in self.term.take_prompt_events() {
            if e.kind == PromptKind::InputStart {
                self.input_columns.push(e.mark.as_ref().and_then(|m| m.screen_point()).map_or(u16::MAX, |p| p.0));
            }
            self.events.push((e.kind, e.command, e.exit_code));
        }
    }

    /// Pump until `done` holds, or fail after a few seconds.
    fn until(&mut self, what: &str, done: impl Fn(&Run) -> bool) {
        let start = Instant::now();
        loop {
            self.pump();
            if done(self) {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                panic!("timed out waiting for {what}; events {:?}; screen:\n{}", self.events, self.screen());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn count(&self, kind: PromptKind) -> usize {
        self.events.iter().filter(|e| e.0 == kind).count()
    }

    fn screen(&self) -> String {
        let mut row = secant_term::Row::default();
        (0..self.term.total_rows())
            .map(|y| {
                self.term.read_screen_row(y, &mut row);
                row.text().trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn send(&self, bytes: &[u8]) {
        self.pty.write(bytes.to_vec());
    }
}

fn ends(run: &Run) -> Vec<Option<i32>> {
    run.events.iter().filter(|e| e.0 == PromptKind::CommandEnd).map(|e| e.2).collect()
}

fn commands(run: &Run) -> Vec<String> {
    run.events.iter().filter(|e| e.0 == PromptKind::OutputStart).map(|e| e.1.clone()).collect()
}

const PROMPT: PromptKind = PromptKind::PromptStart { continuation: false, right: false };

fn commands_report_their_steps(shell: Shell, program: &str, files: &[(&str, &str)], login: bool, url_command: bool) {
    let Some(mut run) = start(shell, program, files, login) else { return };
    run.until("the first prompt", |r| r.count(PromptKind::InputStart) >= 1);
    assert_eq!(run.events[0].0, PROMPT, "a prompt starts first: {:?}", run.events);
    // The user's startup file ran: its prompt is drawn and its alias works.
    assert!(run.screen().contains("mine>"), "the user's prompt:\n{}", run.screen());
    assert_eq!(run.input_columns, [6], "input starts after the drawn prompt");
    run.send(b"greet; (exit 3)\r");
    run.until("the second prompt", |r| r.count(PromptKind::InputStart) >= 2);
    run.send(b"echo 'a b' \xc3\xa9\r");
    run.until("the third prompt", |r| r.count(PromptKind::InputStart) >= 3);
    let kinds: Vec<PromptKind> = run.events.iter().map(|e| e.0).collect();
    use PromptKind::*;
    assert_eq!(kinds, [PROMPT, InputStart, OutputStart, CommandEnd, PROMPT, InputStart, OutputStart, CommandEnd, PROMPT, InputStart], "{:?}", run.events);
    assert_eq!(ends(&run), [Some(3), Some(0)], "exit statuses");
    if url_command {
        assert_eq!(commands(&run), ["greet; (exit 3)", "echo 'a b' é"], "command lines");
    }
    let screen = run.screen();
    assert!(screen.contains("hello from rc"), "{screen}");
    assert!(screen.contains("a b é"), "{screen}");

    // The working directory is reported, percent-encoded.
    run.send(b"mkdir -p 'a b \xc3\xa9' && cd 'a b \xc3\xa9'\r");
    run.until("the directory change", |r| r.count(PromptKind::InputStart) >= 4);
    assert!(run.term.pwd().starts_with("file://") && run.term.pwd().ends_with("/a%20b%20%C3%A9"), "{}", run.term.pwd());
    run.send(b"cd ..\r");
    run.until("the directory change back", |r| r.count(PromptKind::InputStart) >= 5);
    assert!(!run.term.pwd().ends_with("%A9"), "{}", run.term.pwd());
    let base = 5;

    // An empty line brings a prompt back without a command.
    run.send(b"\r");
    run.until("a prompt after an empty line", |r| r.count(PromptKind::InputStart) > base);
    assert_eq!(run.count(OutputStart), 4, "no command ran: {:?}", run.events);

    // Typed ahead, then cleared with the clear-line key: only what follows runs.
    run.send(b"junk junk");
    run.send(CLEAR_LINE);
    run.send(b"echo cleared\r");
    run.until("the cleared line's command", |r| r.count(PromptKind::InputStart) > base + 1);
    assert_eq!(ends(&run), [Some(3), Some(0), Some(0), Some(0), Some(0)]);
    assert!(!run.screen().contains("junk: command not found") && run.screen().contains("\ncleared"), "{}", run.screen());
}

#[test]
fn zsh_reports_commands_and_keeps_the_users_startup_files() {
    let files = [
        (".zshenv", "export FROM_ZSHENV=1\n"),
        (".zshrc", "PS1='mine> '\nalias greet='echo hello from rc'\n"),
    ];
    commands_report_their_steps(Shell::Zsh, "/bin/zsh", &files, false, true);
}

#[test]
fn zsh_as_a_login_shell_reads_the_login_files() {
    let files = [(".zshenv", "export FROM_ZSHENV=yes\n"), (".zprofile", "export FROM_PROFILE=yes\n"), (".zshrc", "PS1='mine> '\n")];
    let Some(mut run) = start(Shell::Zsh, "/bin/zsh", &files, true) else { return };
    run.until("the first prompt", |r| r.count(PromptKind::InputStart) >= 1);
    run.send(b"echo env=$FROM_ZSHENV profile=$FROM_PROFILE zdotdir=${ZDOTDIR-unset} hooks=${SECANT_INTEGRATION-unset}\r");
    run.until("the command", |r| r.count(PromptKind::CommandEnd) >= 1);
    run.until("its output", |r| r.screen().contains("profile=yes"));
    assert!(run.screen().contains("env=yes profile=yes zdotdir=unset hooks=unset"), "the user's ZDOTDIR is back and nothing leaks:\n{}", run.screen());
}

#[test]
fn bash_reports_commands_and_keeps_the_users_startup_files() {
    let files = [(".bashrc", "PS1='mine> '\nalias greet='echo hello from rc'\nshopt -s expand_aliases\n")];
    // bash sends no command line (the input editor knows what it sent).
    commands_report_their_steps(Shell::Bash, "/opt/homebrew/bin/bash", &files, false, false);
}

#[test]
fn bash_as_a_login_shell_reads_the_profile() {
    let files = [(".bash_profile", "PS1='mine> '\nalias greet='echo hello from rc'\nshopt -s expand_aliases\n")];
    commands_report_their_steps(Shell::Bash, "/opt/homebrew/bin/bash", &files, true, false);
}

#[test]
fn the_system_bash_works_too() {
    let files = [(".bashrc", "PS1='mine> '\nalias greet='echo hello from rc'\nshopt -s expand_aliases\n")];
    commands_report_their_steps(Shell::Bash, "/bin/bash", &files, false, false);
}
