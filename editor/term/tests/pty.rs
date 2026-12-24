//! A real program on a real pseudo-terminal, through libghostty.

use std::process::Command;
use std::time::{Duration, Instant};

use secant_term::pty::{Pty, PtyEvent, Size};
use secant_term::*;

/// Run until the program exits, feeding the terminal; returns the status.
fn run(pty: &Pty, t: &mut Terminal) -> Option<i32> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match pty.wait_event(Duration::from_millis(200)) {
            Some(PtyEvent::Output(bytes)) => {
                t.write(&bytes);
                pty.write(t.take_output());
            }
            Some(PtyEvent::Exited(status)) => return status,
            None => {}
        }
    }
    panic!("the program did not exit in 10 s");
}

fn sh(script: &str) -> Command {
    let mut c = Command::new("/bin/sh");
    c.arg("-c").arg(script).env("TERM", "xterm-256color");
    c
}

#[test]
fn a_short_command_draws_colored_output_and_exits_with_its_status() {
    let mut t = Terminal::new(40, 5).unwrap();
    let pty = Pty::spawn(sh("printf 'hello \\033[31mred\\033[0m\\n'; tty -s && echo tty; exit 3"), Size::cells(40, 5), None).unwrap();
    assert_eq!(run(&pty, &mut t), Some(3));
    let (mut r, mut g) = (RenderState::new().unwrap(), Grid::default());
    r.update(&t, &mut g).unwrap();
    assert_eq!(g.rows[0].text(), "hello red");
    assert_eq!(g.rows[1].text(), "tty", "stdin is a terminal");
    assert_eq!(g.rows[0].cells[6].fg, Some(t.palette()[1]));
    assert!(pty.has_exited());
}

#[test]
fn the_program_sees_the_size_and_its_changes() {
    let mut t = Terminal::new(33, 7).unwrap();
    // Wait for the resize signal, then report the size again.
    let pty = Pty::spawn(
        sh("stty size; trap 'stty size; exit 0' WINCH; echo ready; while :; do sleep 0.05; done"),
        Size::cells(33, 7),
        None,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = String::new();
    while !seen.contains("ready") && Instant::now() < deadline {
        if let Some(PtyEvent::Output(b)) = pty.wait_event(Duration::from_millis(200)) {
            seen.push_str(&String::from_utf8_lossy(&b));
            t.write(&b);
        }
    }
    assert!(seen.contains("7 33"), "{seen:?}");
    t.resize(50, 12, 8, 16).unwrap();
    pty.resize(Size::cells(50, 12)).unwrap();
    assert_eq!(run(&pty, &mut t), Some(0));
    assert!(t.text(None).contains("12 50"), "{:?}", t.text(None));
}

#[test]
fn typed_keys_reach_the_program_and_its_queries_are_answered() {
    let mut t = Terminal::new(40, 5).unwrap();
    let mut keys = KeyEncoder::new().unwrap();
    // `read` echoes nothing until a line arrives; the terminal answers the
    // cursor position query the program sends first.
    let pty = Pty::spawn(
        sh("printf '\\033[6n'; IFS= read -r reply; IFS= read -r line; printf 'got:%s\\n' \"$line\""),
        Size::cells(40, 5),
        None,
    )
    .unwrap();
    // The reply to `ESC [ 6 n` ends in R, not a newline: send one so the
    // first read returns.
    let start = Instant::now();
    while t.cursor() == (0, 0) && start.elapsed() < Duration::from_secs(5) {
        if let Some(PtyEvent::Output(b)) = pty.wait_event(Duration::from_millis(100)) {
            t.write(&b);
            let reply = t.take_output();
            assert!(reply.starts_with(b"\x1b[") && reply.ends_with(b"R"), "{reply:?}");
            pty.write(reply);
            pty.write(b"\n".to_vec());
            break;
        }
    }
    for c in "hi there".chars() {
        keys.sync(&t);
        pty.write(keys.encode(Key::Char(c), Mods::NONE, Action::Press, None).unwrap());
    }
    pty.write(keys.encode(Key::Enter, Mods::NONE, Action::Press, None).unwrap());
    assert_eq!(run(&pty, &mut t), Some(0));
    assert!(t.text(None).contains("got:hi there"), "{:?}", t.text(None));
}

#[test]
fn dropping_the_pty_hangs_up_the_program() {
    let wait_gone = |pid: Pid| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(pid), "the program outlived its terminal");
    };
    // The program hears the hangup (it leaves a mark on SIGHUP).
    let mark = std::env::temp_dir().join(format!("secant-term-hup-{}", std::process::id()));
    let _ = std::fs::remove_file(&mark);
    let script = format!("trap 'touch {}; exit 0' HUP; echo ready; while :; do sleep 0.05; done", mark.display());
    let pty = Pty::spawn(sh(&script), Size::cells(10, 3), None).unwrap();
    assert!(matches!(pty.wait_event(Duration::from_secs(5)), Some(PtyEvent::Output(_))), "the program started");
    let pid = pty.pid() as Pid;
    drop(pty);
    wait_gone(pid);
    assert!(mark.exists(), "the program got SIGHUP, not only the SIGKILL fallback");
    let _ = std::fs::remove_file(&mark);
    // One that ignores the hangup is killed a second later.
    let pty = Pty::spawn(sh("trap '' HUP; echo ready; while :; do sleep 0.05; done"), Size::cells(10, 3), None).unwrap();
    assert!(matches!(pty.wait_event(Duration::from_secs(5)), Some(PtyEvent::Output(_))));
    let pid = pty.pid() as Pid;
    drop(pty);
    wait_gone(pid);
}

type Pid = i32;

fn alive(pid: Pid) -> bool {
    // `kill -0`: does the process exist (a zombie counts until reaped; the
    // reader thread reaps it).
    Command::new("/bin/kill").arg("-0").arg(pid.to_string()).stderr(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

#[test]
fn programs_get_a_utf8_locale_unless_one_was_chosen() {
    let locale = |set: Option<&str>| {
        let mut command = sh("printf '%s|%s|%s' \"$LANG\" \"$LC_ALL\" \"$LC_CTYPE\"");
        command.env_remove("LANG").env_remove("LC_ALL").env_remove("LC_CTYPE");
        if let Some(lang) = set {
            command.env("LC_CTYPE", lang);
        }
        let mut t = Terminal::new(60, 3).unwrap();
        let pty = Pty::spawn(command, Size::cells(60, 3), None).unwrap();
        assert_eq!(run(&pty, &mut t), Some(0));
        let (mut r, mut g) = (RenderState::new().unwrap(), Grid::default());
        r.update(&t, &mut g).unwrap();
        g.rows[0].text()
    };
    assert_eq!(locale(None), "en_US.UTF-8||");
    assert_eq!(locale(Some("C")), "||C", "a chosen locale is kept");
}
