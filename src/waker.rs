//! Waking the UI from another thread.
//!
//! A reader thread (a pty, a socket, a file watcher) cannot touch the `Ui`,
//! but it can hold a [`Waker`] and call [`Waker::wake`]: the host runs a
//! frame soon after, and every view that asked with [`Cx::rebuild_on_wake`]
//! builds again in it. Wakes between two frames are one frame.
//!
//! [`Cx::rebuild_on_wake`]: crate::Cx::rebuild_on_wake

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What the host does when woken: schedule a frame on its own thread.
pub type WakeHost = Arc<dyn Fn() + Send + Sync>;

/// Asks the host for a frame from any thread. Cheap to clone; every clone
/// wakes the same `Ui`. See [`Ui::waker`](crate::Ui::waker).
#[derive(Clone)]
pub struct Waker(Arc<Shared>);

struct Shared {
    /// Woken since the last frame took it.
    pending: AtomicBool,
    host: Mutex<Option<WakeHost>>,
}

impl Default for Waker {
    fn default() -> Self {
        Waker(Arc::new(Shared { pending: AtomicBool::new(false), host: Mutex::new(None) }))
    }
}

/// The same waker: clones of one `Ui`'s.
impl PartialEq for Waker {
    fn eq(&self, other: &Waker) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Waker {}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waker").field("pending", &self.pending()).finish()
    }
}

impl Waker {
    /// Ask for a frame. The host is called once per frame at most: a wake
    /// while one is pending only joins it.
    pub fn wake(&self) {
        if !self.0.pending.swap(true, Ordering::AcqRel) {
            self.call_host();
        }
    }

    fn call_host(&self) {
        // The host function runs outside the lock: it may wake again.
        let host = self.0.host.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(host) = host {
            host();
        }
    }

    /// Ask the host for a frame without waking the views that asked with
    /// `rebuild_on_wake`: for the runtime's own work (a task to poll).
    pub(crate) fn nudge(&self) {
        self.call_host();
    }

    pub(crate) fn pending(&self) -> bool {
        self.0.pending.load(Ordering::Acquire)
    }

    /// Take the pending wake, at the start of a frame.
    pub(crate) fn take(&self) -> bool {
        self.0.pending.swap(false, Ordering::AcqRel)
    }

    /// Install the host's function. A wake that came before it is passed on.
    pub(crate) fn set_host(&self, host: Option<WakeHost>) {
        *self.0.host.lock().unwrap_or_else(|e| e.into_inner()) = host;
        if self.pending() {
            self.call_host();
        }
    }
}
