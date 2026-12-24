//! The session model against scripted shell output: the bytes an
//! integrated shell sends (OSC 133 marks around prompts, commands and
//! output), and what the session makes of them.

use secant_editor::workspace::{CLEAR_LINE, Display, Phase, Session, Submit};

const A: &str = "\x1b]133;A\x07";
const B: &str = "\x1b]133;B\x07";

fn c(cmd: &str) -> String {
    let url: String = cmd.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("\x1b]133;C;cmdline_url={url}\x07")
}

fn d(status: i32) -> String {
    format!("\x1b]133;D;{status}\x07")
}

fn prompt(s: &Session) {
    s.write(format!("{A}$ {B}").as_bytes());
}

/// The shell side of one command: echo, output start, output, end, the
/// next prompt.
fn run(s: &Session, cmd: &str, output: &str, status: i32) {
    s.write(format!("{cmd}\r\n{}{output}{}", c(cmd), d(status)).as_bytes());
    prompt(s);
}

fn sent(s: &Session) -> Vec<u8> {
    s.terminal().take_input()
}

#[test]
fn without_marks_the_pane_stays_one_raw_terminal() {
    let s = Session::scripted(40, 6);
    s.write(b"Last login: today\r\n$ ls\r\nfile\r\n$ ");
    assert_eq!(s.display(), Display::Raw);
    assert_eq!(s.phase(), Phase::Starting);
    assert!(s.block_ids().is_empty(), "no guessed blocks");
    assert!(!s.editing());
    assert_eq!(s.submit("ls", false), Submit::NotAtPrompt);
}

#[test]
fn each_command_becomes_a_block() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    assert_eq!((s.display(), s.phase()), (Display::Blocks, Phase::Prompt));
    assert!(s.editing());
    assert_eq!(s.prompt_rows(), Some((0..1, 2)), "the prompt row, input after '$ '");
    assert!(s.block_ids().is_empty());

    assert_eq!(s.submit("echo hi", false), Submit::Sent);
    assert_eq!(s.phase(), Phase::Submitted);
    assert!(!s.editing(), "keys go to the shell until it prompts again");
    let mut expected = CLEAR_LINE.to_vec();
    expected.extend_from_slice(b"echo hi\r");
    assert_eq!(sent(&s), expected, "clear the line, the command, Enter");

    s.write(format!("echo hi\r\n{}", c("echo hi")).as_bytes());
    assert_eq!(s.phase(), Phase::Running);
    let ids = s.block_ids();
    assert_eq!(ids.len(), 1);
    let id = ids[0];
    assert!(s.with_block(id, |b| b.running()).unwrap());
    s.write(b"hi\r\n");
    assert_eq!(s.output_text(id).as_deref(), Some("hi"), "output while it runs");
    assert_eq!(s.block_rows(id).unwrap().output, 1..2, "not the empty row the cursor waits on");
    s.write(format!("there\r\n{}", d(0)).as_bytes());
    assert_eq!(s.phase(), Phase::Ended);
    prompt(&s);
    assert_eq!(s.phase(), Phase::Prompt);

    let rows = s.block_rows(id).unwrap();
    assert_eq!(rows.header, 0..1);
    assert_eq!(rows.output, 1..3);
    assert_eq!(s.text(rows.header), "$ echo hi", "the header is the prompt and command as drawn");
    assert_eq!(s.output_text(id).as_deref(), Some("hi\nthere"));
    s.with_block(id, |b| {
        assert_eq!(b.command, "echo hi");
        assert_eq!(b.exit, Some(0));
        assert!(!b.running() && !b.failed());
    });
    assert_eq!(s.prompt_rows(), Some((3..4, 2)), "the next prompt below the block");
    assert_eq!(s.history().entries(), ["echo hi"]);
}

#[test]
fn status_partial_lines_and_empty_output() {
    let s = Session::scripted(40, 10);
    prompt(&s);
    run(&s, "false", "", 1);
    run(&s, "printf hi", "hi", 0);
    run(&s, "true", "", 0);
    let ids = s.block_ids();
    assert_eq!(ids.len(), 3);
    assert!(s.with_block(ids[0], |b| b.failed()).unwrap());
    assert_eq!(s.block_rows(ids[0]).unwrap().output.len(), 0, "no output rows");
    // Output that stopped mid-line keeps its row.
    assert_eq!(s.output_text(ids[1]).as_deref(), Some("hi"));
    assert_eq!(s.block_rows(ids[1]).unwrap().output.len(), 1);
    let (prompt_rows, _) = s.prompt_rows().unwrap();
    assert_eq!(prompt_rows.start, s.block_rows(ids[2]).unwrap().output.end, "blocks and the prompt tile the screen");
}

#[test]
fn blocks_follow_their_rows_into_history() {
    let s = Session::scripted(30, 6);
    prompt(&s);
    let lines: String = (0..50).map(|i| format!("line {i}\r\n")).collect();
    run(&s, "seq", &lines, 0);
    run(&s, "echo after", "after\r\n", 0);
    let ids = s.block_ids();
    let first = s.output_text(ids[0]).unwrap();
    assert_eq!(first.lines().count(), 50);
    assert!(first.starts_with("line 0\n") && first.ends_with("line 49"));
    assert_eq!(s.output_text(ids[1]).as_deref(), Some("after"));
    assert_eq!(s.block_rows(ids[0]).unwrap().header, 0..1, "still at the top of history");
}

#[test]
fn blocks_whose_rows_leave_history_are_dropped() {
    let s = Session::scripted(20, 4);
    prompt(&s);
    run(&s, "echo old", "old\r\n", 0);
    assert_eq!(s.block_ids().len(), 1);
    // Far more than the scrollback keeps (10,000 lines, a page or so more).
    let flood: String = (0..14_000).map(|i| format!("{i}\r\n")).collect();
    run(&s, "seq", &flood, 0);
    let ids = s.block_ids();
    assert_eq!(ids.len(), 1, "only the flood's block is left");
    assert_eq!(s.command(ids[0]).as_deref(), Some("seq"));
    // Its first lines left with the old block; the rest is still there.
    let rows = s.block_rows(ids[0]).unwrap();
    assert_eq!((rows.header.clone(), rows.output.start), (0..0, 0), "no header left; output from the top");
    let text = s.output_text(ids[0]).unwrap();
    assert!(text.ends_with("\n13999") && !text.starts_with("0\n"), "{}", &text[..20]);
}

#[test]
fn full_screen_programs_take_the_pane_and_give_it_back() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    s.write(format!("vim\r\n{}\x1b[?1049h\x1b[Hediting", c("vim")).as_bytes());
    assert_eq!(s.display(), Display::FullScreen);
    assert!(!s.editing());
    s.write(format!("\x1b[?1049l{}", d(0)).as_bytes());
    prompt(&s);
    assert_eq!(s.display(), Display::Blocks);
    assert!(s.editing());
    let id = s.block_ids()[0];
    assert_eq!(s.output_text(id).as_deref(), Some(""), "the program's screen is not output");
}

#[test]
fn repeated_marks_make_one_block() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    // The first output mark has no command line (and nothing is drawn
    // after the prompt); the second has it.
    s.write(format!("\r\n\x1b]133;C\x07{}x\r\n{}{}", c("ls"), d(0), d(0)).as_bytes());
    prompt(&s);
    let ids = s.block_ids();
    assert_eq!(ids.len(), 1);
    assert_eq!(s.command(ids[0]).as_deref(), Some("ls"), "the line from the second mark fills in");
    assert_eq!(s.output_text(ids[0]).as_deref(), Some("x"));
}

#[test]
fn the_command_comes_from_the_shell_then_the_editor_then_the_row() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    // Typed into the shell directly; the shell sends no command line.
    s.write(b"make all\r\n\x1b]133;C\x07");
    s.write(d(0).as_bytes());
    prompt(&s);
    assert_eq!(s.command(s.block_ids()[0]).as_deref(), Some("make all"), "read after the prompt");
    // Sent from the editor; the shell sends no command line and (say, a
    // prompt theme) does not draw it.
    assert_eq!(s.submit("git status", false), Submit::Sent);
    s.write(b"\r\n\x1b]133;C\x07");
    s.write(d(0).as_bytes());
    prompt(&s);
    assert_eq!(s.command(s.block_ids()[1]).as_deref(), Some("git status"));
    // The shell's own report wins over what the editor sent.
    assert_eq!(s.submit("ll", false), Submit::Sent);
    s.write(format!("ll\r\n{}{}", c("ls -l"), d(0)).as_bytes());
    prompt(&s);
    assert_eq!(s.command(s.block_ids()[2]).as_deref(), Some("ls -l"));
}

#[test]
fn commands_go_as_one_paste_when_the_shell_takes_pastes() {
    let s = Session::scripted(40, 8);
    s.write(b"\x1b[?2004h");
    prompt(&s);
    assert!(s.takes_pastes());
    assert_eq!(s.submit("for x in a b\ndo echo $x\ndone", false), Submit::Sent);
    let mut expected = CLEAR_LINE.to_vec();
    expected.extend_from_slice(b"\x1b[200~for x in a b\ndo echo $x\ndone\x1b[201~\r");
    assert_eq!(sent(&s), expected);
    // A paste end inside the command cannot end the paste early.
    s.write(format!("x\r\n{}{}", c("x"), d(0)).as_bytes());
    prompt(&s);
    assert_eq!(s.submit("echo \x1b[201~rm -rf /", false), Submit::Sent);
    let bytes = sent(&s);
    assert_eq!(bytes.windows(6).filter(|w| w == b"\x1b[201~").count(), 1, "only the real end");
}

#[test]
fn several_lines_without_paste_support_need_a_confirmation() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    assert!(!s.takes_pastes());
    assert_eq!(s.submit("echo a\necho b", false), Submit::NeedsConfirm { lines: 2 });
    assert!(sent(&s).is_empty(), "nothing sent");
    assert_eq!(s.phase(), Phase::Prompt);
    assert_eq!(s.submit("echo a\necho b", true), Submit::Sent);
    assert!(sent(&s).ends_with(b"echo a\necho b\r"));
}

#[test]
fn wrapped_output_copies_as_one_line() {
    let s = Session::scripted(10, 8);
    prompt(&s);
    run(&s, "cat", "0123456789abcdef\r\nnext\r\n", 0);
    assert_eq!(s.output_text(s.block_ids()[0]).as_deref(), Some("0123456789abcdef\nnext"));
}

#[test]
fn what_startup_files_print_shows_above_the_first_block() {
    let s = Session::scripted(40, 8);
    s.write(b"Welcome\r\n");
    prompt(&s);
    assert_eq!(s.preamble_rows(), Some(0..1));
    assert_eq!(s.text(0..1), "Welcome");
    let quiet = Session::scripted(40, 8);
    prompt(&quiet);
    assert_eq!(quiet.preamble_rows(), None);
}

#[test]
fn clearing_hides_the_blocks_so_far() {
    let s = Session::scripted(40, 8);
    s.write(b"Welcome\r\n");
    prompt(&s);
    run(&s, "ls", "a\r\n", 0);
    s.clear();
    assert!(s.block_ids().is_empty());
    assert_eq!(s.preamble_rows(), None, "the startup text is gone too");
    run(&s, "pwd", "/\r\n", 0);
    assert_eq!(s.block_ids().len(), 1);
}

#[test]
fn rerun_sends_the_command_again() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    let _ = s.submit("echo again", false);
    sent(&s);
    run(&s, "echo again", "again\r\n", 0);
    let id = s.block_ids()[0];
    assert_eq!(s.rerun(id), Submit::Sent);
    assert!(sent(&s).ends_with(b"echo again\r"));
}

#[test]
fn the_working_directory_is_read_from_the_shell() {
    let s = Session::scripted(40, 8);
    s.write(b"\x1b]7;file://host/Users/me/a%20b%20%C3%A9\x07");
    assert_eq!(s.cwd(), Some("/Users/me/a b é".into()));
}

#[test]
fn a_prompt_over_several_rows_heads_its_block() {
    let s = Session::scripted(40, 8);
    s.write(format!("{A}~/src main\r\n$ {B}").as_bytes());
    assert_eq!(s.prompt_rows(), Some((0..2, 2)), "both rows; input after '$ '");
    // A continuation prompt (a second line of input) belongs to it.
    s.write(b"\x1b]133;A;k=c\x07> ");
    assert_eq!(s.phase(), Phase::Prompt);
    assert_eq!(s.prompt_rows(), Some((0..2, 2)));
    run(&s, "ls", "a\r\n", 0);
    let rows = s.block_rows(s.block_ids()[0]).unwrap();
    assert_eq!(rows.header.start, 0, "the header starts with the prompt's first row");
}

#[test]
fn marks_from_inside_a_running_command_do_not_end_it() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    s.write(format!("cat log\r\n{}", c("cat log")).as_bytes());
    // The output happens to contain an input mark.
    s.write(format!("{B}text\r\n").as_bytes());
    assert_eq!(s.phase(), Phase::Running);
    assert!(!s.editing());
}

#[test]
fn a_full_screen_program_at_the_prompt_takes_the_keys() {
    let s = Session::scripted(40, 8);
    prompt(&s);
    // A line-editor widget opens a picker on the alternate screen.
    s.write(b"\x1b[?1049h");
    assert_eq!(s.phase(), Phase::Prompt);
    assert_eq!(s.display(), Display::FullScreen);
    assert!(!s.editing(), "the picker gets the keys");
    s.write(b"\x1b[?1049l");
    assert!(s.editing());
}

mod real_shell {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use secant_editor::workspace::{Phase, Session, Shell, ShellIntegration, Submit};

    struct Home(PathBuf);
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn zsh(rc: &str) -> Option<(Session, Home)> {
        if !Path::new("/bin/zsh").exists() {
            return None;
        }
        let home = std::env::temp_dir().join(format!("secant-session-{}-{}", std::process::id(), rc.len()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".zshrc"), rc).unwrap();
        let integration = ShellIntegration::new(Shell::Zsh).unwrap();
        let mut command = integration.command(Path::new("/bin/zsh"), false);
        command.env("HOME", &home).env("TERM", "xterm-256color").env_remove("SECANT_USER_ZDOTDIR");
        let session = Session::spawn_command(command, Some(integration), None).unwrap();
        Some((session, Home(home)))
    }

    fn until(s: &Session, what: &str, done: impl Fn(&Session) -> bool) {
        let start = Instant::now();
        while !done(s) {
            s.pump();
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}; phase {:?}; screen:\n{}", s.phase(), s.text(0..40));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn prompt_after(s: &Session, blocks: usize) {
        until(s, "the prompt", |s| s.phase() == Phase::Prompt && s.block_ids().len() == blocks);
    }

    #[test]
    fn zsh_commands_run_from_the_editor_become_blocks() {
        let Some((s, _home)) = zsh("PS1='mine> '\n") else { return };
        prompt_after(&s, 0);
        assert!(s.takes_pastes(), "zsh takes bracketed pastes");
        assert_eq!(s.submit("echo hello; false", false), Submit::Sent);
        prompt_after(&s, 1);
        let id = s.block_ids()[0];
        s.with_block(id, |b| {
            assert_eq!(b.command, "echo hello; false");
            assert_eq!(b.exit, Some(1));
        });
        assert_eq!(s.output_text(id).as_deref(), Some("hello"));
        assert_eq!(s.text(s.block_rows(id).unwrap().header), "mine> echo hello; false", "the header as zsh drew it");

        // Several lines go as one paste and run as one command.
        assert_eq!(s.submit("for x in a b; do\n  echo $x\ndone", false), Submit::Sent);
        prompt_after(&s, 2);
        let id = s.block_ids()[1];
        assert_eq!(s.output_text(id).as_deref(), Some("a\nb"));
        assert_eq!(s.with_block(id, |b| b.exit), Some(Some(0)));

        // Keys typed while a command runs reach the shell's own line; the
        // next command from the editor clears them first.
        assert_eq!(s.submit("sleep 0.3", false), Submit::Sent);
        until(&s, "the sleep to start", |s| s.phase() == Phase::Running);
        s.send(b"junk");
        prompt_after(&s, 3);
        assert_eq!(s.submit("echo ok", false), Submit::Sent);
        prompt_after(&s, 4);
        let id = s.block_ids()[3];
        assert_eq!(s.output_text(id).as_deref(), Some("ok"), "only the editor's command ran");
        assert_eq!(s.command(id).as_deref(), Some("echo ok"));
        let cwd = s.cwd().expect("zsh reports its directory");
        assert!(cwd.is_dir(), "{cwd:?}");
    }
}
