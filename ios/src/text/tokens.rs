//! Lines, for UIKit's tokenizer. Its own knows words, sentences and
//! paragraphs from the text alone, and cannot know where a view wraps it:
//! moving to a line's end, selecting to it and VoiceOver's lines ask here.

use std::cell::OnceCell;

use objc2::rc::{Retained, Weak};
use objc2::runtime::NSObjectProtocol;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSInteger, NSObject};
use objc2_ui_kit::{UITextGranularity, UITextInputStringTokenizer, UITextInputTokenizer, UITextLayoutDirection, UITextPosition, UITextRange, UITextStorageDirection};

use super::TextView;
use super::positions::{Place, Position, Range, place};

define_class!(
    // SAFETY: the overrides call super for what they do not know; no Drop.
    #[unsafe(super(UITextInputStringTokenizer, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Weak<TextView>>]
    #[name = "SecantTextTokenizer"]
    pub(super) struct Tokenizer;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Tokenizer {}

    // SAFETY: the types are the protocol's.
    unsafe impl UITextInputTokenizer for Tokenizer {
        #[unsafe(method_id(rangeEnclosingPosition:withGranularity:inDirection:))]
        fn enclosing(&self, at: Option<&UITextPosition>, unit: UITextGranularity, direction: NSInteger) -> Option<Retained<UITextRange>> {
            if unit != UITextGranularity::Line {
                // SAFETY: forwarding to the superclass's implementation.
                return unsafe { msg_send![super(self), rangeEnclosingPosition: at, withGranularity: unit, inDirection: direction] };
            }
            self.line_toward(place(at).0, self.forward(direction)).map(|(start, end)| Range::between((start, false), (end, true), self.mtm()))
        }

        #[unsafe(method(isPosition:atBoundary:inDirection:))]
        fn at_boundary(&self, at: Option<&UITextPosition>, unit: UITextGranularity, direction: NSInteger) -> bool {
            if unit != UITextGranularity::Line {
                // SAFETY: forwarding to the superclass's implementation.
                return unsafe { msg_send![super(self), isPosition: at, atBoundary: unit, inDirection: direction] };
            }
            let at = place(at);
            self.line(at).is_some_and(|(start, end)| at.0 == if self.forward(direction) { end } else { start })
        }

        #[unsafe(method_id(positionFromPosition:toBoundary:inDirection:))]
        fn to_boundary(&self, from: Option<&UITextPosition>, unit: UITextGranularity, direction: NSInteger) -> Option<Retained<UITextPosition>> {
            if unit != UITextGranularity::Line {
                // SAFETY: forwarding to the superclass's implementation.
                return unsafe { msg_send![super(self), positionFromPosition: from, toBoundary: unit, inDirection: direction] };
            }
            let line = self.line(place(from));
            line.map(|(start, end)| Position::at(if self.forward(direction) { (end, true) } else { (start, false) }, self.mtm()))
        }

        #[unsafe(method(isPosition:withinTextUnit:inDirection:))]
        fn within(&self, at: Option<&UITextPosition>, unit: UITextGranularity, direction: NSInteger) -> bool {
            if unit != UITextGranularity::Line {
                // SAFETY: forwarding to the superclass's implementation.
                return unsafe { msg_send![super(self), isPosition: at, withinTextUnit: unit, inDirection: direction] };
            }
            let at = place(at);
            self.line(at).is_some_and(|(start, end)| if self.forward(direction) { at.0 < end } else { at.0 > start })
        }
    }
);

impl Tokenizer {
    pub fn new(view: &TextView) -> Retained<Tokenizer> {
        let ivars = OnceCell::new();
        let _ = ivars.set(Weak::new(view));
        let this = Tokenizer::alloc(view.mtm()).set_ivars(ivars);
        // SAFETY: the view implements UITextInput; the tokenizer does not
        // retain it and goes away with it.
        unsafe { msg_send![super(this), initWithTextInput: view] }
    }

    fn line(&self, at: Place) -> Option<(usize, usize)> {
        let view = self.ivars().get()?.load()?;
        view.ask(|ui| ui.focused_field_line_utf16(at.0, at.1)).map(|(start, len)| (start, start + len))
    }

    /// The line that goes on from `at` that way, whichever line a caret there
    /// is drawn on; none past the text's ends. UIKit walks lines by asking
    /// for the one at the last one's end, until there is none.
    fn line_toward(&self, at: usize, forward: bool) -> Option<(usize, usize)> {
        let len = self.ivars().get()?.load()?.len();
        if if forward { at >= len } else { at == 0 } {
            return None;
        }
        self.line((at, !forward))
    }

    /// Whether a storage or layout direction is the one the text goes on in.
    fn forward(&self, direction: NSInteger) -> bool {
        let rtl = || self.ivars().get().and_then(Weak::load).is_some_and(|view| view.rtl());
        if direction == UITextLayoutDirection::Right.0 {
            !rtl()
        } else if direction == UITextLayoutDirection::Left.0 {
            rtl()
        } else {
            direction == UITextStorageDirection::Forward.0 || direction == UITextLayoutDirection::Down.0
        }
    }
}
