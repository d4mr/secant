//! A pane's shell: one terminal (libghostty, the single source of truth
//! for every cell), the commands it ran as blocks, and where input goes.
//!
//! Blocks are row ranges on the terminal's screen, found through the marks
//! the shell sends (OSC 133) and kept as tracked positions, so they follow
//! their rows into history. A block's header is the prompt and the command
//! as the shell drew them; its output is the rows the command wrote.
//! Nothing is guessed: until the shell sends a mark, the pane is one raw
//! terminal.

use std::cell::RefCell;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use secant_term::pty::Waker;
use secant_term::{Mark, Mode, PromptEvent, PromptKind, Row, Screen, Terminal};

use super::history::History;
use super::integration::{CLEAR_LINE, ShellIntegration, shell_command};
use crate::terminal::TerminalHandle;

/// Names a block for as long as its session lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u64);

/// One command and what it wrote.
#[derive(Debug)]
pub struct Block {
    pub id: BlockId,
    /// The command line: as the shell reported it, else as the editor sent
    /// it, else as typed on the prompt row.
    pub command: String,
    /// The exit status, once it ended (and the shell said).
    pub exit: Option<i32>,
    pub started: Instant,
    pub finished: Option<Instant>,
    /// Only the header shows.
    pub collapsed: bool,
    /// Where the prompt started (the block's first row).
    prompt: Option<Mark>,
    /// Where the output started.
    output: Mark,
    /// Where the command ended.
    end: Option<Mark>,
}

impl Block {
    pub fn running(&self) -> bool {
        self.finished.is_none()
    }

    /// Ended with a status other than 0.
    pub fn failed(&self) -> bool {
        matches!(self.exit, Some(code) if code != 0)
    }

    /// How long it ran (so far, while it runs).
    pub fn duration(&self, now: Instant) -> Duration {
        self.finished.unwrap_or(now).saturating_duration_since(self.started)
    }
}

/// Where a block's rows are on the terminal's screen (history included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockRows {
    /// The prompt and the command as drawn.
    pub header: Range<usize>,
    pub output: Range<usize>,
}

/// Where the shell is in running commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No mark yet: no shell integration (so far).
    Starting,
    /// The shell is drawing a prompt.
    Prompting,
    /// The shell waits for a command: the prompt editor has the keys.
    Prompt,
    /// The editor sent a command; the shell has not said it runs yet.
    Submitted,
    /// A command runs: keys go to it.
    Running,
    /// The command ended; the next prompt is coming.
    Ended,
}

/// What the pane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// One raw terminal: no shell integration.
    Raw,
    /// A program took the whole screen (alternate screen): the raw grid,
    /// until it leaves.
    FullScreen,
    /// Commands as blocks, the prompt editor below them.
    Blocks,
}

/// What submitting the prompt did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submit {
    Sent,
    /// The shell is not at its prompt.
    NotAtPrompt,
    /// Several lines, and the shell does not take pastes as one: each line
    /// would run as it arrives. Submit again with `confirmed` to send.
    NeedsConfirm { lines: usize },
}

struct Inner {
    term: TerminalHandle,
    _integration: Option<ShellIntegration>,
    blocks: Vec<Block>,
    next_id: u64,
    phase: Phase,
    integrated: bool,
    /// The prompt being drawn or shown: where it started, where input starts.
    prompt: Option<Mark>,
    input: Option<Mark>,
    /// What the editor sent, until the shell says it runs.
    submitted: Option<String>,
    history: History,
    /// Rows above this are not shown (after a clear).
    floor: Option<Mark>,
    /// Bumped whenever blocks or the phase change.
    generation: u64,
}

/// A shell session. Cheap to clone; clones are the same session.
#[derive(Clone)]
pub struct Session(Rc<RefCell<Inner>>);

impl Session {
    /// Start `program` (a shell gets the integration) on a pseudo-terminal.
    pub fn spawn(program: &Path, login: bool, waker: Option<Waker>) -> io::Result<Session> {
        let (command, integration) = shell_command(program, login)?;
        Session::spawn_command(command, integration, waker)
    }

    /// Run a prepared command (from [`ShellIntegration::command`], with the
    /// environment the host wants). Keep `integration` with the session.
    pub fn spawn_command(command: std::process::Command, integration: Option<ShellIntegration>, waker: Option<Waker>) -> io::Result<Session> {
        let term = TerminalHandle::spawn_with(command, waker)?;
        Ok(Session::with_terminal(term, integration))
    }

    /// A session over a terminal without a program, fed with
    /// [`write`](Self::write) (for scripted streams).
    pub fn scripted(cols: u16, rows: u16) -> Session {
        let term = TerminalHandle::new(cols, rows).expect("a terminal");
        Session::with_terminal(term, None)
    }

    fn with_terminal(term: TerminalHandle, integration: Option<ShellIntegration>) -> Session {
        Session(Rc::new(RefCell::new(Inner {
            term,
            _integration: integration,
            blocks: Vec::new(),
            next_id: 1,
            phase: Phase::Starting,
            integrated: false,
            prompt: None,
            input: None,
            submitted: None,
            history: History::default(),
            floor: None,
            generation: 0,
        })))
    }

    /// The terminal (for the raw view, keys to the program, its size).
    pub fn terminal(&self) -> TerminalHandle {
        self.0.borrow().term.clone()
    }

    /// Program output (scripted sessions): written, then its marks read.
    pub fn write(&self, bytes: &[u8]) {
        let term = self.terminal();
        term.write(bytes);
        self.process();
    }

    /// Move the program's output into the terminal and read its marks.
    /// Returns whether anything arrived.
    pub fn pump(&self) -> bool {
        let term = self.terminal();
        let any = term.pump();
        self.process();
        if any {
            self.prune();
        }
        any
    }

    /// Read the marks the terminal collected since the last call.
    pub fn process(&self) {
        let term = self.terminal();
        let events = term.with_mut(|t, _| t.take_prompt_events());
        if events.is_empty() {
            self.prune();
            return;
        }
        let mut inner = self.0.borrow_mut();
        for event in events {
            term.with_mut(|t, _| inner.apply(t, event));
        }
        inner.generation += 1;
        drop(inner);
        self.prune();
    }

    /// Drop blocks whose rows all left history.
    fn prune(&self) {
        let term = self.terminal();
        let mut inner = self.0.borrow_mut();
        let before = inner.blocks.len();
        term.with(|t, _| inner.blocks.retain(|b| rows_of(b, t).is_some()));
        if inner.blocks.len() != before {
            inner.generation += 1;
        }
    }

    pub fn phase(&self) -> Phase {
        self.0.borrow().phase
    }

    /// Whether the shell ever sent a mark.
    pub fn integrated(&self) -> bool {
        self.0.borrow().integrated
    }

    pub fn display(&self) -> Display {
        let inner = self.0.borrow();
        if inner.term.with(|t, _| t.screen()) == Screen::Alternate {
            Display::FullScreen
        } else if inner.integrated {
            Display::Blocks
        } else {
            Display::Raw
        }
    }

    /// Whether keys go to the prompt editor (else to the program).
    pub fn editing(&self) -> bool {
        self.phase() == Phase::Prompt && self.display() == Display::Blocks
    }

    /// Changes whenever a block or the phase does.
    pub fn generation(&self) -> u64 {
        self.0.borrow().generation
    }

    pub fn block_ids(&self) -> Vec<BlockId> {
        self.0.borrow().blocks.iter().map(|b| b.id).collect()
    }

    /// Read a block.
    pub fn with_block<R>(&self, id: BlockId, f: impl FnOnce(&Block) -> R) -> Option<R> {
        self.0.borrow().blocks.iter().find(|b| b.id == id).map(f)
    }

    pub fn set_collapsed(&self, id: BlockId, collapsed: bool) {
        let mut inner = self.0.borrow_mut();
        if let Some(b) = inner.blocks.iter_mut().find(|b| b.id == id) {
            b.collapsed = collapsed;
            inner.generation += 1;
        }
    }

    /// The block's rows on the screen; `None` once they are gone.
    pub fn block_rows(&self, id: BlockId) -> Option<BlockRows> {
        let inner = self.0.borrow();
        let block = inner.blocks.iter().find(|b| b.id == id)?;
        inner.term.with(|t, _| rows_of(block, t))
    }

    /// Rows above the first block (what startup files printed), when not
    /// blank.
    pub fn preamble_rows(&self) -> Option<Range<usize>> {
        let inner = self.0.borrow();
        inner.term.with(|t, _| {
            let floor = inner.floor.as_ref().and_then(Mark::screen_point).map_or(0, |p| p.1);
            let first = match inner.blocks.first() {
                Some(b) => rows_of(b, t)?.header.start,
                None => inner.prompt.as_ref().or(inner.input.as_ref()).and_then(Mark::screen_point)?.1,
            };
            let rows = floor..first;
            let mut row = Row::default();
            rows.clone().any(|y| t.read_screen_row(y, &mut row) && !row.text().trim().is_empty()).then_some(rows)
        })
    }

    /// The prompt the shell drew for the next command: its rows, and the
    /// column input starts at on the last one.
    pub fn prompt_rows(&self) -> Option<(Range<usize>, u16)> {
        let inner = self.0.borrow();
        let (x, y) = inner.input.as_ref()?.screen_point()?;
        let start = inner.prompt.as_ref().and_then(Mark::screen_point).map_or(y, |p| p.1.min(y));
        Some((start..y + 1, x))
    }

    /// The text of screen rows, wrapped rows joined, trailing blank lines
    /// dropped.
    pub fn text(&self, rows: Range<usize>) -> String {
        self.terminal().with(|t, _| rows_text(t, rows, 0))
    }

    /// A block's output as text.
    pub fn output_text(&self, id: BlockId) -> Option<String> {
        let rows = self.block_rows(id)?;
        Some(self.text(rows.output))
    }

    /// A block's command line.
    pub fn command(&self, id: BlockId) -> Option<String> {
        self.with_block(id, |b| b.command.clone())
    }

    pub fn history(&self) -> std::cell::Ref<'_, History> {
        std::cell::Ref::map(self.0.borrow(), |i| &i.history)
    }

    pub fn history_mut(&self) -> std::cell::RefMut<'_, History> {
        std::cell::RefMut::map(self.0.borrow_mut(), |i| &mut i.history)
    }

    /// The directory the shell reported (OSC 7), as a path.
    pub fn cwd(&self) -> Option<PathBuf> {
        let uri = self.terminal().with(|t, _| t.pwd());
        path_of_file_uri(&uri)
    }

    /// Whether the program takes pastes as one piece (bracketed paste).
    pub fn takes_pastes(&self) -> bool {
        self.terminal().with(|t, _| t.mode(Mode::BRACKETED_PASTE))
    }

    /// Run `command` at the shell's prompt: clear anything typed ahead into
    /// the shell, send the command (as one paste when the shell takes
    /// them), then Enter. Multi-line commands without bracketed paste need
    /// `confirmed`.
    pub fn submit(&self, command: &str, confirmed: bool) -> Submit {
        if self.phase() != Phase::Prompt {
            return Submit::NotAtPrompt;
        }
        let command = command.replace("\r\n", "\n").replace('\r', "\n");
        let bracketed = self.takes_pastes();
        let lines = command.lines().count();
        if lines > 1 && !bracketed && !confirmed {
            return Submit::NeedsConfirm { lines };
        }
        let mut bytes = CLEAR_LINE.to_vec();
        if bracketed {
            // The end-of-paste marker inside the text would end the paste early.
            let safe = command.replace("\x1b[201~", "");
            bytes.extend_from_slice(b"\x1b[200~");
            bytes.extend_from_slice(safe.as_bytes());
            bytes.extend_from_slice(b"\x1b[201~");
        } else {
            bytes.extend_from_slice(command.as_bytes());
        }
        bytes.push(b'\r');
        let term = self.terminal();
        {
            let mut inner = self.0.borrow_mut();
            inner.history.push(&command);
            inner.submitted = Some(command.trim_end().to_string());
            inner.phase = Phase::Submitted;
            inner.generation += 1;
        }
        term.send_raw(&bytes);
        Submit::Sent
    }

    /// Run a block's command again.
    pub fn rerun(&self, id: BlockId) -> Submit {
        match self.command(id) {
            Some(command) if !command.is_empty() => self.submit(&command, true),
            _ => Submit::NotAtPrompt,
        }
    }

    /// Bytes for the program as typed (ctrl-c, ctrl-d from the editor).
    pub fn send(&self, bytes: &[u8]) {
        self.terminal().send_raw(bytes);
    }

    /// Hide every block so far; new ones start below.
    pub fn clear(&self) {
        let floor = self.terminal().with_mut(|t, _| t.mark_at_cursor());
        let mut inner = self.0.borrow_mut();
        inner.blocks.clear();
        inner.floor = floor;
        inner.generation += 1;
    }
}

impl Inner {
    fn apply(&mut self, t: &Terminal, event: PromptEvent) {
        self.integrated = true;
        match event.kind {
            PromptKind::PromptStart { continuation: false, right: false } => {
                if self.phase == Phase::Running {
                    // A prompt without the command's end: it ended, status unknown.
                    self.finish(None, None);
                }
                self.prompt = event.mark;
                self.input = None;
                self.phase = Phase::Prompting;
            }
            // Continuation and right prompts belong to the prompt in progress.
            PromptKind::PromptStart { .. } => {}
            PromptKind::InputStart => {
                if self.phase == Phase::Running {
                    return;
                }
                self.input = event.mark;
                self.phase = Phase::Prompt;
            }
            PromptKind::OutputStart => {
                if self.phase == Phase::Running {
                    // Sent twice (a shell's own marks and ours): keep the first.
                    if let Some(b) = self.blocks.last_mut()
                        && b.command.is_empty()
                    {
                        b.command = event.command;
                    }
                    return;
                }
                let Some(output) = event.mark else { return };
                let typed = || {
                    let (x, y) = self.input.as_ref()?.screen_point()?;
                    let end = output.screen_point()?.1;
                    Some(rows_text(t, y..end.max(y + 1), x).trim().to_string())
                };
                let command = if !event.command.is_empty() {
                    event.command
                } else if let Some(sent) = self.submitted.clone() {
                    sent
                } else {
                    typed().unwrap_or_default()
                };
                self.submitted = None;
                let prompt = self.prompt.take().or_else(|| self.input.take());
                self.input = None;
                let id = BlockId(self.next_id);
                self.next_id += 1;
                self.blocks.push(Block { id, command, exit: None, started: Instant::now(), finished: None, collapsed: false, prompt, output, end: None });
                self.phase = Phase::Running;
            }
            PromptKind::CommandEnd => {
                // A repeated end finds the block finished and changes nothing.
                self.finish(event.exit_code, event.mark);
                if self.phase != Phase::Prompting && self.phase != Phase::Prompt {
                    self.phase = Phase::Ended;
                }
            }
        }
    }

    fn finish(&mut self, exit: Option<i32>, end: Option<Mark>) {
        if let Some(b) = self.blocks.last_mut()
            && b.finished.is_none()
        {
            b.exit = exit;
            b.end = end;
            b.finished = Some(Instant::now());
        }
    }
}

/// A block's rows, or `None` once they all left history. When only its
/// first rows left, the output starts at the oldest row kept.
fn rows_of(block: &Block, t: &Terminal) -> Option<BlockRows> {
    let out = match block.output.screen_point() {
        Some((_, y)) => y,
        // The output's start was pruned: what is left starts at the top,
        // if anything is (the end is still there, or it still runs).
        None if block.finished.is_none() || block.end.as_ref().and_then(Mark::screen_point).is_some_and(|(x, y)| y > 0 || x > 0) => 0,
        None => return None,
    };
    let start = block.prompt.as_ref().and_then(Mark::screen_point).map_or(out, |p| p.1.min(out));
    let end = match &block.end {
        // The end mark sits where the next line would start: its row is
        // the block's only when output stopped mid-line.
        Some(m) => m.screen_point().map_or(out, |(x, y)| y + usize::from(x > 0)),
        None if block.finished.is_some() => out,
        None => {
            // Running: through the cursor's row, trailing blank rows left out
            // (the cursor waits on an empty row for the next line).
            let (_, cy) = t.cursor_screen_point();
            let mut end = cy + 1;
            let mut row = Row::default();
            while end > out && t.read_screen_row(end - 1, &mut row) && row.text().trim().is_empty() {
                end -= 1;
            }
            end
        }
    };
    Some(BlockRows { header: start..out, output: out..end.max(out) })
}

/// Rows as text: wrapped rows joined, the first row from column `from`,
/// trailing blank lines dropped.
fn rows_text(t: &Terminal, rows: Range<usize>, from: u16) -> String {
    let mut out = String::new();
    let mut row = Row::default();
    for y in rows.clone() {
        if !t.read_screen_row(y, &mut row) {
            break;
        }
        if y == rows.start && from > 0 {
            let n = (from as usize).min(row.cells.len());
            row.cells.drain(..n);
        }
        let line = row.text();
        if row.wrapped {
            // The text goes on in the next row: no line break, and the
            // row's blanks are part of it.
            out.push_str(&line);
            let cells = row.cells.iter().filter(|c| !matches!(c.wide, secant_term::Wide::SpacerTail | secant_term::Wide::SpacerHead)).count();
            let pad = cells.saturating_sub(line.chars().count());
            out.extend(std::iter::repeat_n(' ', pad));
        } else {
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

/// The path in a `file://host/path` URI (percent-decoded), or a bare path.
pub fn path_of_file_uri(uri: &str) -> Option<PathBuf> {
    if uri.is_empty() {
        return None;
    }
    let path = match uri.strip_prefix("file://") {
        Some(rest) => &rest[rest.find('/')?..],
        None if uri.starts_with('/') => uri,
        None => return None,
    };
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}
