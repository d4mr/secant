//! One policy for what floats: menus, the site menu, the command bar.
//!
//! What a floating layer does with presses and dismissal is named data
//! here, not hand-rolled in each part: whether a press on it goes on to the
//! layer around it, and whether Escape and a press outside close it.

use std::rc::Rc;

use secant::prelude::*;

/// A floating layer's policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Popup {
    /// A press on it goes no further: a backdrop around it that closes on
    /// a press does not hear the presses its items take, with either
    /// button.
    pub keeps_presses: bool,
    /// Escape, and a press outside it (and outside what it hangs from),
    /// call the host's dismiss handler (core's `on_dismiss`).
    pub dismissible: bool,
}

impl Popup {
    /// A menu, or a panel of controls hanging from a button (the site
    /// menu): keeps its presses; Escape and a press outside dismiss it.
    pub const MENU: Popup = Popup { keeps_presses: true, dismissible: true };
    /// The command bar: keeps its presses, but dismissal is its own (Escape
    /// in its field, the host's scrim), not core's.
    pub const PALETTE: Popup = Popup { keeps_presses: true, dismissible: false };

    /// Wire `el` to this policy; `dismiss` is the host's (none, nothing
    /// dismisses it).
    pub fn wrap(self, mut el: El, dismiss: Option<Rc<dyn Fn(&mut Act)>>) -> El {
        if self.keeps_presses {
            el = el.on_pointer_down(|act, _| act.stop());
        }
        if self.dismissible {
            if let Some(dismiss) = dismiss {
                el = el.on_dismiss(move |act| dismiss(act));
            }
        }
        el
    }
}
