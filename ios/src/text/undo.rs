//! Secant's undo as UIKit's: shaking the phone, the three-finger swipes and
//! their bar, and a hardware keyboard's menu all ask the first responder's
//! undo manager. The steps themselves stay with the field.

use std::cell::OnceCell;

use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSObject, NSUndoManager};
use secant::Ui;

use super::TextView;

define_class!(
    // SAFETY: NSUndoManager may be subclassed; nothing is ever registered
    // with this one, so its own state is that of an empty manager. No Drop.
    #[unsafe(super(NSUndoManager, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Weak<TextView>>]
    #[name = "SecantUndoManager"]
    pub(super) struct Undo;

    impl Undo {
        #[unsafe(method(canUndo))]
        fn can_undo(&self) -> bool {
            self.able().0
        }

        #[unsafe(method(canRedo))]
        fn can_redo(&self) -> bool {
            self.able().1
        }

        #[unsafe(method(undo))]
        fn undo(&self) {
            self.step(false);
        }

        #[unsafe(method(redo))]
        fn redo(&self) {
            self.step(true);
        }
    }
);

impl Undo {
    pub fn new(view: &TextView) -> Retained<Undo> {
        let ivars = OnceCell::new();
        let _ = ivars.set(Weak::new(view));
        let this = Undo::alloc(view.mtm()).set_ivars(ivars);
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn able(&self) -> (bool, bool) {
        let view = self.ivars().get().and_then(Weak::load);
        view.and_then(|view| view.ask(|ui| Some(Ui::focused_field_undoes(ui)))).unwrap_or_default()
    }

    /// The next frame tells the keyboard: it did not make this change.
    fn step(&self, redo: bool) {
        if let Some(view) = self.ivars().get().and_then(Weak::load) {
            view.edit(|ui| ui.focused_field_undo(redo));
        }
    }
}
