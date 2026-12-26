//! A handle on a window from outside its views: a global hotkey, a menu bar
//! item, another thread.
//!
//! [`Host`](crate::Host) reaches a window only from inside its own hooks. A
//! panel is summoned when nothing of the app is running at all, so it needs
//! a handle that is held elsewhere and works from any thread.

use std::sync::{Arc, Mutex, PoisonError};

/// What was asked of a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ask {
    /// Show it. When it was asked for, if known: seconds on the system's
    /// uptime clock, for the frame log.
    Show(Option<f64>),
    Hide,
    /// Hide it if it is up, else show it.
    Toggle(Option<f64>),
    GoHome,
    Close,
}

type Arrived = Box<dyn Fn() + Send>;

#[derive(Default)]
struct Shared {
    asks: Mutex<Vec<Ask>>,
    /// The backend's: have the window's thread take the asks.
    arrived: Mutex<Option<Arrived>>,
}

/// Shows, hides and closes one window, from any thread. Cheap to clone;
/// every clone is of the same window. Give it to the window with
/// [`Window::remote`](crate::Window::remote).
///
/// What is asked before the window opens is done when it opens; what is
/// asked after it closed is dropped.
///
/// ```
/// use secant_shell::{Remote, Window};
/// let remote = Remote::new();
/// let window = Window::new("Palette").panel().remote(&remote);
/// let on_hotkey = move || remote.toggle();
/// # let _ = (window, on_hotkey);
/// ```
#[derive(Clone, Default)]
pub struct Remote(Arc<Shared>);

impl Remote {
    pub fn new() -> Remote {
        Remote::default()
    }

    /// Show the window and give it the keyboard.
    pub fn show(&self) {
        self.ask(Ask::Show(None));
    }

    pub fn hide(&self) {
        self.ask(Ask::Hide);
    }

    /// Hide the window if it is up, else show it.
    pub fn toggle(&self) {
        self.ask(Ask::Toggle(None));
    }

    /// [`Remote::toggle`], for a key pressed at `at` (seconds on the
    /// system's uptime clock, as `NSEvent.timestamp` has it): the frame log
    /// then counts from the press, not from this call.
    pub fn toggle_at(&self, at: f64) {
        self.ask(Ask::Toggle(Some(at)));
    }

    /// Put a [`homing`](crate::Window::homing) window back where it came
    /// from, up or not.
    pub fn go_home(&self) {
        self.ask(Ask::GoHome);
    }

    /// Close the window for good. The shell's run ends with its last one.
    pub fn close(&self) {
        self.ask(Ask::Close);
    }

    fn ask(&self, ask: Ask) {
        self.0.asks.lock().unwrap_or_else(PoisonError::into_inner).push(ask);
        self.arrived();
    }

    fn arrived(&self) {
        if let Some(arrived) = &*self.0.arrived.lock().unwrap_or_else(PoisonError::into_inner) {
            arrived();
        }
    }

    /// The asks so far, taken.
    pub(crate) fn take(&self) -> Vec<Ask> {
        std::mem::take(&mut self.0.asks.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Call `arrived` when something is asked, and now if something was.
    pub(crate) fn connect(&self, arrived: impl Fn() + Send + 'static) {
        *self.0.arrived.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(arrived));
        if !self.0.asks.lock().unwrap_or_else(PoisonError::into_inner).is_empty() {
            self.arrived();
        }
    }

    /// The window closed: nobody is listening any more.
    pub(crate) fn disconnect(&self) {
        *self.0.arrived.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.take();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn what_is_asked_before_the_window_opens_waits_for_it() {
        let (remote, rang) = (Remote::new(), Arc::new(AtomicUsize::new(0)));
        remote.show();
        let bell = rang.clone();
        remote.connect(move || {
            bell.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(rang.load(Ordering::Relaxed), 1);
        assert_eq!(remote.take(), [Ask::Show(None)]);
    }

    #[test]
    fn it_works_from_another_thread_and_keeps_the_order() {
        let remote = Remote::new();
        let other = remote.clone();
        std::thread::spawn(move || {
            other.toggle_at(2.0);
            other.hide();
        })
        .join()
        .unwrap();
        assert_eq!(remote.take(), [Ask::Toggle(Some(2.0)), Ask::Hide]);
        assert!(remote.take().is_empty());
    }

    #[test]
    fn a_closed_window_hears_nothing() {
        let remote = Remote::new();
        remote.connect(|| {});
        remote.show();
        remote.disconnect();
        assert!(remote.take().is_empty());
    }
}
