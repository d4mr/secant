//! The system pasteboard as Secant's clipboard.
//!
//! Reading it outside the system's own Paste command makes iOS ask the
//! person first, every time the text came from another app. The edit menu's
//! Paste goes through `paste:` on the text view, which iOS knows is the
//! person's doing.

use objc2_foundation::NSString;
use objc2_ui_kit::UIPasteboard;
use secant::Clipboard;

pub(crate) struct Pasteboard;

impl Clipboard for Pasteboard {
    fn read(&mut self) -> Option<String> {
        // SAFETY: UIKit's pasteboard, on the main thread (the `Ui`'s).
        unsafe { UIPasteboard::generalPasteboard().string() }.map(|s| s.to_string())
    }

    fn write(&mut self, text: String) {
        // SAFETY: as above.
        unsafe { UIPasteboard::generalPasteboard().setString(Some(&NSString::from_str(&text))) };
    }
}

/// Whether there is text to paste. Asks nobody.
pub(crate) fn has_text() -> bool {
    // SAFETY: as above.
    unsafe { UIPasteboard::generalPasteboard().hasStrings() }
}
