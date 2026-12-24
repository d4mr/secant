//! A pseudo-terminal running a program, with a reader thread that hands
//! output to whichever thread owns the [`Terminal`](crate::Terminal), and a
//! writer thread so a large paste never blocks that thread.
//!
//! ```no_run
//! use secant_term::pty::{Pty, PtyEvent, Size};
//! let pty = Pty::spawn(Pty::shell(), Size::cells(80, 24), None).unwrap();
//! pty.write(b"echo hi\n".to_vec());
//! for event in pty.events() {
//!     if let PtyEvent::Output(bytes) = event { /* terminal.write(&bytes) */ let _ = bytes; }
//! }
//! ```

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Called from the reader thread after output arrives or the program
/// exits, so the host can schedule a frame. Must be cheap and must not
/// block; it never touches the terminal.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// What the reader thread sends.
#[derive(Debug, PartialEq, Eq)]
pub enum PtyEvent {
    Output(Vec<u8>),
    /// The program exited: its status code, or `None` if a signal ended it.
    Exited(Option<i32>),
}

/// A terminal size, in cells and (for programs that ask) pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub width_px: u16,
    pub height_px: u16,
}

impl Size {
    pub fn cells(cols: u16, rows: u16) -> Size {
        Size { cols, rows, width_px: 0, height_px: 0 }
    }

    fn winsize(self) -> libc::winsize {
        libc::winsize { ws_row: self.rows.max(1), ws_col: self.cols.max(1), ws_xpixel: self.width_px, ws_ypixel: self.height_px }
    }
}

/// A program on a pseudo-terminal.
pub struct Pty {
    master: OwnedFd,
    pid: libc::pid_t,
    exited: Arc<AtomicBool>,
    writer: Option<Sender<Vec<u8>>>,
    events: Mutex<Receiver<PtyEvent>>,
}

fn cloexec(fd: libc::c_int) -> io::Result<()> {
    // SAFETY: fcntl on an fd we own.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Pty {
    /// The person's login shell (`$SHELL`, else `/bin/zsh`) as a login
    /// shell, with `TERM=xterm-256color` and `COLORTERM=truecolor`.
    pub fn shell() -> Command {
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
        let mut command = Command::new(shell);
        command.arg("-l");
        command.env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
        command
    }

    /// Start `command` on a new pseudo-terminal of `size`. Output and the
    /// exit arrive through [`Pty::events`]; `wake` runs after each.
    pub fn spawn(mut command: Command, size: Size, wake: Option<Waker>) -> io::Result<Pty> {
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        let mut winsize = size.winsize();
        // SAFETY: out-pointers to locals; no name buffer; default termios.
        if unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut winsize) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: openpty returned two fresh fds that we now own.
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        cloexec(master.as_raw_fd())?;
        cloexec(slave.as_raw_fd())?;
        command.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave.try_clone()?));
        // SAFETY: runs in the child between fork and exec; setsid and ioctl
        // are async-signal-safe and allocate nothing.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        // Programs read UTF-8 only in a UTF-8 locale; a GUI app launched
        // from the Dock has none. Set one unless the caller or the
        // environment chose.
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"];
        let chosen = locale.iter().any(|l| match command.get_envs().find(|(k, _)| k == l) {
            Some((_, value)) => value.is_some_and(|v| !v.is_empty()),
            None => std::env::var_os(l).is_some_and(|v| !v.is_empty()),
        });
        if !chosen {
            command.env("LANG", "en_US.UTF-8");
        }
        let mut child = command.spawn()?;
        drop(command);
        drop(slave);
        let pid = child.id() as libc::pid_t;
        let exited = Arc::new(AtomicBool::new(false));

        let (event_tx, event_rx) = mpsc::channel();
        let mut reader = std::fs::File::from(master.try_clone()?);
        let reader_exited = exited.clone();
        thread::Builder::new().name("pty-reader".into()).spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if event_tx.send(PtyEvent::Output(buf[..n].to_vec())).is_err() {
                            break;
                        }
                        if let Some(wake) = &wake {
                            wake();
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    // EIO: every slave fd closed, the program is gone.
                    Err(_) => break,
                }
            }
            let status = child.wait().ok().and_then(|s| s.code());
            reader_exited.store(true, Ordering::SeqCst);
            let _ = event_tx.send(PtyEvent::Exited(status));
            if let Some(wake) = &wake {
                wake();
            }
        })?;

        let (write_tx, write_rx) = mpsc::channel::<Vec<u8>>();
        let mut writer = std::fs::File::from(master.try_clone()?);
        thread::Builder::new().name("pty-writer".into()).spawn(move || {
            while let Ok(bytes) = write_rx.recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        })?;

        Ok(Pty { master, pid, exited, writer: Some(write_tx), events: Mutex::new(event_rx) })
    }

    /// Send bytes to the program (typed keys, pastes, query replies).
    /// Never blocks: the writer thread waits for the program to read.
    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty()
            && let Some(writer) = &self.writer
        {
            let _ = writer.send(bytes);
        }
    }

    /// Tell the program its new size (`SIGWINCH`).
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let winsize = size.winsize();
        // SAFETY: TIOCSWINSZ with a winsize on our master fd.
        if unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &winsize) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Everything the reader thread sent since the last call, in order.
    pub fn events(&self) -> Vec<PtyEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.events.lock() {
            while let Ok(event) = rx.try_recv() {
                out.push(event);
            }
        }
        out
    }

    /// Wait up to `timeout` for the next event.
    pub fn wait_event(&self, timeout: Duration) -> Option<PtyEvent> {
        self.events.lock().ok()?.recv_timeout(timeout).ok()
    }

    pub fn pid(&self) -> u32 {
        self.pid as u32
    }

    /// Whether the program has exited (and been reaped).
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }
}

impl Drop for Pty {
    /// Hang up: `SIGHUP` to the program's process group, as closing a
    /// terminal window does, and `SIGKILL` a second later if it is still
    /// there.
    fn drop(&mut self) {
        self.writer = None;
        if self.has_exited() {
            return;
        }
        let (pid, exited) = (self.pid, self.exited.clone());
        // SAFETY: signals the session leader's process group we started;
        // it has not been reaped (exited is false), so the pid is ours.
        unsafe { libc::kill(-pid, libc::SIGHUP) };
        let _ = thread::Builder::new().name("pty-reaper".into()).spawn(move || {
            thread::sleep(Duration::from_secs(1));
            if !exited.load(Ordering::SeqCst) {
                // SAFETY: as above.
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        });
    }
}
