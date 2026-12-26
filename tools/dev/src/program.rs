//! The running program: starting it, and the socket it talks over.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// How the program finds the socket.
const SOCKET: &str = "SECANT_HOT";

pub struct Program {
    child: Child,
    stream: UnixStream,
    said: Receiver<Value>,
    /// Said while something else was waited for.
    waiting: Vec<Value>,
    pub image: PathBuf,
    pub base: u64,
    pub room: std::ops::Range<u64>,
}

pub enum Event {
    Said(Value),
    Exited(ExitStatus),
    Nothing,
}

impl Program {
    /// Start `command` and wait until it has said hello.
    pub fn start(mut command: Command, socket: &Path) -> Result<Program, String> {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        // `simctl launch` passes on what begins so, without the beginning.
        let mut child = command.env(SOCKET, socket).env(format!("SIMCTL_CHILD_{SOCKET}"), socket).spawn().map_err(|e| format!("could not start the program: {e}"))?;
        let started = Instant::now();
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(_) if started.elapsed() > Duration::from_secs(60) => {
                    let _ = child.kill();
                    return Err("the program did not connect in a minute: does it make a `Ui`, and is it built with `hot-reload`?".into());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("the program ended before it showed anything ({status})"));
            }
        };
        stream.set_nonblocking(false).map_err(|e| e.to_string())?;
        let reading = stream.try_clone().map_err(|e| e.to_string())?;
        let (say, said) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(reading).lines() {
                let Ok(line) = line else { return };
                if let Ok(message) = serde_json::from_str(&line)
                    && say.send(message).is_err()
                {
                    return;
                }
            }
        });
        let mut program = Program { child, stream, said, waiting: Vec::new(), image: PathBuf::new(), base: 0, room: 0..0 };
        let hello = program.wait_for("hello")?;
        program.image = hello["image"].as_str().unwrap_or_default().into();
        program.base = hello["base"].as_u64().unwrap_or(0);
        program.room = hello["room"][0].as_u64().unwrap_or(0)..hello["room"][1].as_u64().unwrap_or(0);
        Ok(program)
    }

    pub fn tell(&mut self, message: Value) {
        // A program that is gone is noticed by `next`.
        let _ = writeln!(self.stream, "{message}");
    }

    fn wait_for(&mut self, key: &str) -> Result<Value, String> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            match self.said.recv_timeout(Duration::from_millis(100)) {
                Ok(message) if message.get(key).is_some() => return Ok(message),
                Ok(message) => self.waiting.push(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Err("the program does not answer".into())
    }

    /// Where these are in the libraries the program uses; 0 for none.
    pub fn find(&mut self, names: &[String]) -> Result<Vec<u64>, String> {
        self.tell(json!({ "find": names }));
        let found = self.wait_for("found")?;
        Ok(found["found"].as_array().into_iter().flatten().map(|at| at.as_u64().unwrap_or(0)).collect())
    }

    /// What happened, waiting up to `wait` for something to.
    pub fn next(&mut self, wait: Duration) -> Event {
        if !self.waiting.is_empty() {
            return Event::Said(self.waiting.remove(0));
        }
        match self.said.recv_timeout(wait) {
            Ok(message) => return Event::Said(message),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
        }
        match self.child.try_wait() {
            Ok(Some(status)) => Event::Exited(status),
            _ => Event::Nothing,
        }
    }

    pub fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// "ended with exit status 1", "crashed (signal 11)".
pub fn ending(status: ExitStatus) -> String {
    match status.signal() {
        Some(signal) => format!("crashed (signal {signal})"),
        None => format!("ended with status {}", status.code().unwrap_or(0)),
    }
}
