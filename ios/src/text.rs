//! Text input through UIKit: the focused field as a `UITextInput`.
//!
//! One transparent view stands over whichever field has focus and is first
//! responder while one has. `UITextInteraction` gives it the system's caret,
//! selection, handles, loupe and edit menu; the keyboard, dictation and
//! autocorrection talk to its protocol methods. Secant keeps the text and
//! draws it: every method here is a question to the `Ui` or an edit of it.
//!
//! Changes that come from UIKit are not told back to it: a keyboard that is
//! told of the very letter it typed drops its autocorrection. Anything else
//! that changes the text or the selection (a handler, a model, Paste) is
//! told in [`TextView::follow`], after the frame that shows it.
//!
//! The other fields the system could fill in (the password under the name)
//! have a view of the same class over them, which only says what the field
//! holds and takes what the system puts there: AutoFill looks through the
//! views of a screen for them.

mod drag;
mod positions;
mod tokens;
mod undo;

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::{Allocated, Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSAttributedString, NSAttributedStringKey, NSComparisonResult, NSDictionary, NSInteger, NSNumber, NSObject, NSRange, NSSet, NSString, NSUndoManager};
use objc2_ui_kit::{
    NSBackgroundColorAttributeName, NSFontAttributeName, NSForegroundColorAttributeName, NSObjectUIAccessibility, NSUnderlineStyleAttributeName, NSWritingDirection, UIAction,
    UIActionPasteAndGo, UIActionPasteAndSearch, UIColor, UIDictationPhrase, UIEvent, UIFont, UIKeyInput, UIKeyboardAppearance, UIKeyboardType, UIMenu,
    UIMenuElement, UIPress, UIPressesEvent, UIResponder, UIReturnKeyType, UITextAutocapitalizationType, UITextAutocorrectionType, UITextContentType,
    UITextInlinePredictionType, UITextInput, UITextInputDelegate, UITextInputPasswordRules, UITextInputTokenizer, UITextInputTraits, UITextInteraction,
    UITextInteractionMode, UITextLayoutDirection, UITextPlaceholder, UITextPosition, UITextRange, UITextSelectionDisplayInteraction, UITextSelectionRect,
    UITextSmartDashesType, UITextSmartQuotesType, UITextSpellCheckingType, UITextStorageDirection, UITouch, UIView, UIWritingToolsBehavior,
    UIWritingToolsResultOptions,
};
use drag::Drag;
use positions::{Place, Position, Range, SelectionRect, ends, offset, place, whole};
use tokens::Tokenizer;
use undo::Undo;
use secant::theme::Appearance;
use secant::{Capitals, ComposeStyle, FieldContent, Fillable, Input, Key, Keyboard, Modifiers, ReturnKey, TextTraits, TouchPhase, Ui};

use crate::pasteboard;
use crate::places::rect;
use crate::view::SecantView;

/// How far outside the field a finger still takes hold of a selection's
/// handle.
const HANDLE_REACH: f32 = 22.0;

/// How far a finger moves before it is a drag, which is Secant's (it
/// scrolls), rather than a tap, which places UIKit's caret.
const TAP_SLOP: f64 = 10.0;

/// Better words the edit menu offers for a misspelled one.
const SUGGESTIONS: usize = 3;

/// A command an app adds to the edit menu of its fields.
#[derive(Clone)]
pub struct EditAction {
    pub kind: EditKind,
    /// What it does. Pasting kinds get the pasteboard's text.
    pub run: Rc<dyn Fn(&mut Ui, Option<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// The system's "Paste and Go": it names it, and lets the app read the
    /// pasteboard without asking the person again.
    PasteAndGo,
    /// The same for "Paste and Search".
    PasteAndSearch,
    Custom(String),
}

/// The focused field as a frame left it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FieldNow {
    path: String,
    pub rect: [f32; 4],
    revision: u64,
    selection: (usize, usize),
    /// Where the selection starts, from the field's corner: it moves when
    /// the field scrolls its text.
    caret: [f32; 4],
    traits: TextTraits,
    accent: (f32, f32, f32),
    dark: bool,
    /// The others the system may fill in along with it.
    fills: Vec<Fillable>,
}

impl FieldNow {
    pub fn read(ui: &Ui) -> Option<FieldNow> {
        let rect = ui.focused_field_rect()?;
        let selection = ui.focused_field_selection_utf16()?;
        let traits = ui.focused_field_traits()?;
        let mut caret = ui.focused_field_caret_beside_utf16(selection.0, selection.1 == 0 && ui.focused_field_upstream()?)?;
        caret[0] -= rect[0];
        caret[1] -= rect[1];
        let theme = ui.focused_field_theme();
        Some(FieldNow {
            path: ui.focused_path()?.to_string(),
            rect,
            revision: ui.focused_field_revision()?,
            selection,
            caret,
            traits,
            accent: theme.accent.to_srgb(),
            dark: theme.spec.appearance == Appearance::Dark,
            fills: if traits.content.is_some() { ui.fillable_fields() } else { Vec::new() },
        })
    }
}

// -- the view ---------------------------------------------------------------

pub(crate) struct Ivars {
    owner: Weak<SecantView>,
    /// The field as UIKit last heard of it, and its text.
    seen: RefCell<Option<FieldNow>>,
    text: RefCell<String>,
    traits: Cell<TextTraits>,
    delegate: RefCell<Option<Weak<ProtocolObject<dyn UITextInputDelegate>>>>,
    tokenizer: OnceCell<Retained<Tokenizer>>,
    undo: OnceCell<Retained<Undo>>,
    drag: OnceCell<Retained<Drag>>,
    /// Set on a view that stands over a field nobody is typing in, for
    /// AutoFill.
    stands_for: RefCell<Option<Fillable>>,
    /// The focused field's view keeps those.
    fills: RefCell<Vec<Retained<TextView>>>,
    dark: Cell<bool>,
    /// The system's gestures and caret, and whether they are for editing.
    interaction: RefCell<Option<(Retained<UITextInteraction>, bool)>>,
    /// First responder is being given up because the field lost focus,
    /// rather than the other way round.
    leaving: Cell<bool>,
    began: Cell<CGPoint>,
    actions: RefCell<Vec<EditAction>>,
}

define_class!(
    // SAFETY: the overrides call super where UIKit asks for it; no Drop.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "SecantTextView"]
    pub(crate) struct TextView;

    impl TextView {
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            self.ivars().seen.borrow().is_some() || self.ivars().stands_for.borrow().is_some()
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            if self.ivars().stands_for.borrow().is_some() {
                self.pass_focus()
            } else {
                // SAFETY: forwarding to UIResponder's implementation.
                unsafe { msg_send![super(self), becomeFirstResponder] }
            }
        }

        #[unsafe(method_id(undoManager))]
        fn undo_manager(&self) -> Option<Retained<NSUndoManager>> {
            Some(self.ivars().undo.get_or_init(|| Undo::new(self)).clone().into_super())
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            // SAFETY: forwarding to UIResponder's implementation.
            let resigned: bool = unsafe { msg_send![super(self), resignFirstResponder] };
            // The keyboard was put away, or something else took the keys.
            if resigned && !self.ivars().leaving.get() {
                self.edit(|ui| ui.blur());
            }
            resigned
        }

        /// The owner already decided the touch is for the text: a handle
        /// reaches past the field's edge. One that stands over another field
        /// is there for AutoFill alone, and a tap there is for that field.
        #[unsafe(method(pointInside:withEvent:))]
        fn point_inside(&self, _: CGPoint, _: Option<&UIEvent>) -> bool {
            self.ivars().stands_for.borrow().is_none()
        }

        // The gestures of UITextInteraction see the touches first and take
        // the taps. Secant gets the sequence too, for a drag that begins in
        // the field and scrolls; one that ends as a tap is cancelled there.
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            if let Some(touch) = touches.anyObject() {
                self.ivars().began.set(touch.locationInView(None));
            }
            self.pass(touches, event, TouchPhase::Began);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.pass(touches, event, TouchPhase::Moved);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            let from = self.ivars().began.get();
            let tapped = touches.iter().all(|touch| {
                let at = touch.locationInView(None);
                (at.x - from.x).hypot(at.y - from.y) < TAP_SLOP
            });
            self.pass(touches, event, if tapped { TouchPhase::Cancelled } else { TouchPhase::Ended });
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.pass(touches, event, TouchPhase::Cancelled);
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            // The app's own handlers and shortcuts first, then UIKit, whose
            // Paste asks nobody and whose arrows repeat.
            let taken = self.ivars().owner.load().is_some_and(|owner| owner.keys(presses, true));
            if !taken {
                // Past the owner, which already declined, to UIKit's text
                // system.
                // SAFETY: forwarding to UIResponder's implementation.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }

        #[unsafe(method(canPerformAction:withSender:))]
        fn can_perform_action(&self, action: Sel, sender: Option<&AnyObject>) -> bool {
            let traits = self.ivars().traits.get();
            let selected = self.ask(Ui::focused_field_selection_utf16).map_or(0, |(_, len)| len);
            if action == sel!(copy:) {
                selected > 0 && !traits.secure
            } else if action == sel!(cut:) {
                selected > 0 && !traits.secure && !traits.read_only
            } else if action == sel!(paste:) {
                !traits.read_only && pasteboard::has_text()
            } else if action == sel!(select:) {
                selected == 0 && self.len() > 0
            } else if action == sel!(selectAll:) {
                selected < self.len()
            } else {
                // SAFETY: forwarding to UIResponder's implementation.
                unsafe { msg_send![super(self), canPerformAction: action, withSender: sender] }
            }
        }

        #[unsafe(method(copy:))]
        fn copy(&self, _: Option<&AnyObject>) {
            self.command('c');
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _: Option<&AnyObject>) {
            self.command('x');
        }

        #[unsafe(method(paste:))]
        fn paste(&self, _: Option<&AnyObject>) {
            // Read inside `paste:`, which the system knows is the person's
            // doing.
            self.command('v');
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, _: Option<&AnyObject>) {
            self.command('a');
        }

        #[unsafe(method(select:))]
        fn select(&self, _: Option<&AnyObject>) {
            let Some((caret, _)) = self.ask(Ui::focused_field_selection_utf16) else { return };
            let (at, len) = self.word_at(caret);
            self.edit(|ui| {
                ui.focused_field_move_utf16(at, len, false);
            });
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for TextView {}

    // SAFETY: the types are the protocol's.
    unsafe impl UITextInputTraits for TextView {
        #[unsafe(method(autocapitalizationType))]
        fn capitals(&self) -> UITextAutocapitalizationType {
            match self.ivars().traits.get().resolved_capitals() {
                Capitals::None => UITextAutocapitalizationType::None,
                Capitals::Words => UITextAutocapitalizationType::Words,
                Capitals::Sentences => UITextAutocapitalizationType::Sentences,
                Capitals::All => UITextAutocapitalizationType::AllCharacters,
            }
        }

        #[unsafe(method(autocorrectionType))]
        fn autocorrection(&self) -> UITextAutocorrectionType {
            if self.corrects() { UITextAutocorrectionType::Yes } else { UITextAutocorrectionType::No }
        }

        #[unsafe(method(spellCheckingType))]
        fn spelling(&self) -> UITextSpellCheckingType {
            // Its red underlines are drawn by the system's own text views.
            UITextSpellCheckingType::No
        }

        #[unsafe(method(smartQuotesType))]
        fn smart_quotes(&self) -> UITextSmartQuotesType {
            if self.corrects() { UITextSmartQuotesType::Default } else { UITextSmartQuotesType::No }
        }

        #[unsafe(method(smartDashesType))]
        fn smart_dashes(&self) -> UITextSmartDashesType {
            if self.corrects() { UITextSmartDashesType::Default } else { UITextSmartDashesType::No }
        }

        #[unsafe(method(inlinePredictionType))]
        fn inline_prediction(&self) -> UITextInlinePredictionType {
            // The system decides, by the person's setting and the field.
            if self.corrects() { UITextInlinePredictionType::Default } else { UITextInlinePredictionType::No }
        }

        #[unsafe(method(keyboardAppearance))]
        fn keyboard_appearance(&self) -> UIKeyboardAppearance {
            // The app's theme, which need not be the system's.
            if self.ivars().dark.get() { UIKeyboardAppearance::Dark } else { UIKeyboardAppearance::Light }
        }

        #[unsafe(method(writingToolsBehavior))]
        fn writing_tools(&self) -> UIWritingToolsBehavior {
            // For words of the person's own, not addresses and codes.
            if self.corrects() { UIWritingToolsBehavior::Default } else { UIWritingToolsBehavior::None }
        }

        #[unsafe(method(allowedWritingToolsResultOptions))]
        fn writing_results(&self) -> UIWritingToolsResultOptions {
            UIWritingToolsResultOptions::PlainText
        }

        #[unsafe(method_id(passwordRules))]
        fn password_rules(&self) -> Option<Retained<UITextInputPasswordRules>> {
            let rules = self.ivars().traits.get().password_rules;
            rules.map(|rules| UITextInputPasswordRules::passwordRulesWithDescriptor(&NSString::from_str(rules), self.mtm()))
        }

        #[unsafe(method(keyboardType))]
        fn keyboard(&self) -> UIKeyboardType {
            match self.ivars().traits.get().keyboard {
                Keyboard::Text => UIKeyboardType::Default,
                Keyboard::Url => UIKeyboardType::URL,
                Keyboard::Email => UIKeyboardType::EmailAddress,
                Keyboard::WebSearch => UIKeyboardType::WebSearch,
                Keyboard::Digits => UIKeyboardType::NumberPad,
                Keyboard::Decimal => UIKeyboardType::DecimalPad,
                Keyboard::Phone => UIKeyboardType::PhonePad,
                Keyboard::Numbers => UIKeyboardType::NumbersAndPunctuation,
                Keyboard::Ascii => UIKeyboardType::ASCIICapable,
            }
        }

        #[unsafe(method(returnKeyType))]
        fn return_key(&self) -> UIReturnKeyType {
            match self.ivars().traits.get().return_key {
                ReturnKey::Return => UIReturnKeyType::Default,
                ReturnKey::Go => UIReturnKeyType::Go,
                ReturnKey::Search => UIReturnKeyType::Search,
                ReturnKey::Next => UIReturnKeyType::Next,
                ReturnKey::Done => UIReturnKeyType::Done,
                ReturnKey::Send => UIReturnKeyType::Send,
                ReturnKey::Join => UIReturnKeyType::Join,
                ReturnKey::Continue => UIReturnKeyType::Continue,
            }
        }

        #[unsafe(method(enablesReturnKeyAutomatically))]
        fn return_needs_text(&self) -> bool {
            self.ivars().traits.get().return_needs_text
        }

        #[unsafe(method(isSecureTextEntry))]
        fn secure(&self) -> bool {
            self.ivars().traits.get().secure
        }

        #[unsafe(method_id(textContentType))]
        fn content(&self) -> Option<Retained<UITextContentType>> {
            self.ivars().traits.get().content.map(content_type)
        }
    }

    // SAFETY: the types are the protocol's.
    unsafe impl UIKeyInput for TextView {
        #[unsafe(method(hasText))]
        fn has_text(&self) -> bool {
            self.ask(Ui::focused_field_len_utf16).is_some_and(|len| len > 0)
        }

        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: Option<&NSString>) {
            let Some(text) = text.map(|text| text.to_string()) else { return };
            if self.fill(&text) {
                return;
            }
            self.typed(|ui| {
                if text == "\n" {
                    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
                    ui.input(Input::KeyUp { key: Key::Enter, modifiers: Modifiers::NONE });
                } else {
                    ui.input(Input::Commit { text });
                }
            });
        }

        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            self.typed(|ui| {
                ui.input(Input::KeyDown { key: Key::Backspace, modifiers: Modifiers::NONE, repeat: false });
            });
        }
    }

    // SAFETY: the types are the protocol's.
    unsafe impl UITextInput for TextView {
        #[unsafe(method_id(textInRange:))]
        fn text_in_range(&self, range: Option<&UITextRange>) -> Option<Retained<NSString>> {
            let (start, end) = ends(range);
            self.text_between(start, end).map(|text| NSString::from_str(&text))
        }

        #[unsafe(method(replaceRange:withText:))]
        fn replace_range(&self, range: Option<&UITextRange>, text: Option<&NSString>) {
            let ((start, end), text) = (ends(range), text.map(|text| text.to_string()).unwrap_or_default());
            if self.fill(&text) {
                return;
            }
            self.typed(|ui| {
                ui.focused_field_replace_utf16(start, end - start, &text);
            });
        }

        #[unsafe(method_id(selectedTextRange))]
        fn selected_text_range(&self) -> Option<Retained<UITextRange>> {
            self.selected()
        }

        #[unsafe(method(setSelectedTextRange:))]
        fn set_selected_text_range(&self, range: Option<&UITextRange>) {
            if range.is_some() {
                let (start, end, upstream) = whole(range);
                self.typed(|ui| {
                    ui.focused_field_move_utf16(start, end - start, upstream);
                });
            }
        }

        #[unsafe(method_id(markedTextRange))]
        fn marked_text_range(&self) -> Option<Retained<UITextRange>> {
            self.ask(Ui::focused_field_marked_utf16).map(|(at, len)| Range::new(at, at + len, self.mtm()))
        }

        #[unsafe(method_id(markedTextStyle))]
        fn marked_text_style(&self) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
            None
        }

        #[unsafe(method(setMarkedTextStyle:))]
        fn set_marked_text_style(&self, _: Option<&NSDictionary<NSAttributedStringKey, AnyObject>>) {}

        #[unsafe(method(setMarkedText:selectedRange:))]
        fn set_marked_text(&self, text: Option<&NSString>, selected: NSRange) {
            let text = text.map(|text| text.to_string()).unwrap_or_default();
            let start = byte_at(&text, selected.location);
            let end = byte_at(&text, selected.location.saturating_add(selected.length));
            self.typed(|ui| {
                ui.input(Input::Compose { text, selection: Some((start, end)) });
            });
        }

        /// The same with looks: the clause being converted, or what the
        /// keyboard thinks comes next.
        #[unsafe(method(setAttributedMarkedText:selectedRange:))]
        fn set_attributed_marked_text(&self, marked: Option<&NSAttributedString>, selected: NSRange) {
            let (text, parts) = marked.map(marked_parts).unwrap_or_default();
            let start = byte_at(&text, selected.location);
            let end = byte_at(&text, selected.location.saturating_add(selected.length));
            self.typed(|ui| {
                ui.compose_styled(&text, Some((start, end)), &parts);
            });
        }

        #[unsafe(method(insertDictationResult:))]
        fn insert_dictation(&self, phrases: &NSArray<UIDictationPhrase>) {
            let text: String = phrases.iter().map(|phrase| phrase.text().to_string()).collect();
            self.typed(|ui| {
                ui.input(Input::Commit { text });
            });
        }

        /// Room for text still on its way (dictation, handwriting). The text
        /// comes soon enough that nothing moves for it.
        #[unsafe(method_id(insertTextPlaceholderWithSize:))]
        fn insert_placeholder(&self, _: CGSize) -> Retained<UITextPlaceholder> {
            UITextPlaceholder::new(self.mtm())
        }

        #[unsafe(method(removeTextPlaceholder:))]
        fn remove_placeholder(&self, _: &UITextPlaceholder) {}

        #[unsafe(method(isEditable))]
        fn is_editable(&self) -> bool {
            self.editable()
        }

        #[unsafe(method(selectionAffinity))]
        fn selection_affinity(&self) -> UITextStorageDirection {
            if self.ask(Ui::focused_field_upstream).unwrap_or(false) { UITextStorageDirection::Backward } else { UITextStorageDirection::Forward }
        }

        #[unsafe(method(setSelectionAffinity:))]
        fn set_selection_affinity(&self, affinity: UITextStorageDirection) {
            self.typed(|ui| {
                if let Some((at, 0)) = ui.focused_field_selection_utf16() {
                    ui.focused_field_move_utf16(at, 0, affinity == UITextStorageDirection::Backward);
                }
            });
        }

        /// What the text looks like, for what the system draws in its place
        /// (a correction, a drag).
        #[unsafe(method_id(textStylingAtPosition:inDirection:))]
        fn styling(&self, _: Option<&UITextPosition>, _: UITextStorageDirection) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
            self.ask(Ui::focused_field_font).map(|(size, weight)| {
                let font = UIFont::systemFontOfSize_weight(size as f64, font_weight(weight));
                // SAFETY: a constant key whose value is a font.
                NSDictionary::from_slices(&[unsafe { NSFontAttributeName }], &[font.as_ref() as &AnyObject])
            })
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.typed(|ui| {
                ui.finish_focused_composition();
            });
        }

        #[unsafe(method_id(beginningOfDocument))]
        fn beginning(&self) -> Retained<UITextPosition> {
            Position::new(0, self.mtm())
        }

        #[unsafe(method_id(endOfDocument))]
        fn end(&self) -> Retained<UITextPosition> {
            Position::new(self.len(), self.mtm())
        }

        #[unsafe(method_id(textRangeFromPosition:toPosition:))]
        fn range_between(&self, from: Option<&UITextPosition>, to: Option<&UITextPosition>) -> Option<Retained<UITextRange>> {
            Some(Range::between(place(from), place(to), self.mtm()))
        }

        #[unsafe(method_id(positionFromPosition:offset:))]
        fn position_by(&self, from: Option<&UITextPosition>, by: NSInteger) -> Option<Retained<UITextPosition>> {
            let at = offset(from).checked_add_signed(by).filter(|at| *at <= self.len());
            at.map(|at| Position::new(at, self.mtm()))
        }

        #[unsafe(method_id(positionFromPosition:inDirection:offset:))]
        fn position_toward(&self, from: Option<&UITextPosition>, direction: UITextLayoutDirection, by: NSInteger) -> Option<Retained<UITextPosition>> {
            self.toward(place(from), direction, by).map(|at| Position::at(at, self.mtm()))
        }

        #[unsafe(method(comparePosition:toPosition:))]
        fn compare(&self, a: Option<&UITextPosition>, b: Option<&UITextPosition>) -> NSComparisonResult {
            offset(a).cmp(&offset(b)).into()
        }

        #[unsafe(method(offsetFromPosition:toPosition:))]
        fn distance(&self, from: Option<&UITextPosition>, to: Option<&UITextPosition>) -> NSInteger {
            offset(to) as NSInteger - offset(from) as NSInteger
        }

        #[unsafe(method_id(inputDelegate))]
        fn input_delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
            self.ivars().delegate.borrow().as_ref().and_then(Weak::load)
        }

        #[unsafe(method(setInputDelegate:))]
        fn set_input_delegate(&self, delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>) {
            *self.ivars().delegate.borrow_mut() = delegate.map(Weak::new);
        }

        #[unsafe(method_id(tokenizer))]
        fn tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
            let tokenizer = self.ivars().tokenizer.get_or_init(|| Tokenizer::new(self));
            ProtocolObject::from_retained(tokenizer.clone())
        }

        #[unsafe(method_id(positionWithinRange:farthestInDirection:))]
        fn farthest(&self, range: Option<&UITextRange>, direction: UITextLayoutDirection) -> Option<Retained<UITextPosition>> {
            let (start, end) = ends(range);
            Some(Position::at(if self.forward(direction) { (end, true) } else { (start, false) }, self.mtm()))
        }

        #[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
        fn extending(&self, from: Option<&UITextPosition>, direction: UITextLayoutDirection) -> Option<Retained<UITextRange>> {
            let at = place(from);
            let sideways = direction == UITextLayoutDirection::Left || direction == UITextLayoutDirection::Right;
            let line = self.ask(|ui| ui.focused_field_line_utf16(at.0, at.1)).filter(|_| sideways);
            let (start, end) = line.map_or((0, self.len()), |(start, len)| (start, start + len));
            Some(Range::new(at.0, if self.forward(direction) { end } else { start }, self.mtm()))
        }

        #[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
        fn base_direction(&self, _: Option<&UITextPosition>, _: UITextStorageDirection) -> NSWritingDirection {
            if self.rtl() { NSWritingDirection::RightToLeft } else { NSWritingDirection::LeftToRight }
        }

        #[unsafe(method(setBaseWritingDirection:forRange:))]
        fn set_base_direction(&self, _: NSWritingDirection, _: Option<&UITextRange>) {}

        #[unsafe(method(firstRectForRange:))]
        fn first_rect(&self, range: Option<&UITextRange>) -> CGRect {
            let (start, end) = ends(range);
            let first = self.ask(|ui| ui.focused_field_rects_utf16(start, end - start).into_iter().next());
            first.map_or_else(|| self.caret_at((start, false)), |r| self.local(r))
        }

        #[unsafe(method(caretRectForPosition:))]
        fn caret_rect(&self, position: Option<&UITextPosition>) -> CGRect {
            self.caret_at(place(position))
        }

        #[unsafe(method_id(selectionRectsForRange:))]
        fn selection_rects(&self, range: Option<&UITextRange>) -> Retained<NSArray<UITextSelectionRect>> {
            let (start, end) = ends(range);
            let (boxes, area) = self
                .ask(|ui| Some((ui.focused_field_boxes_utf16(start, end - start), ui.focused_field_text_rect()?)))
                .unwrap_or_default();
            // Text scrolled out of the field has no highlight.
            let rects: Vec<Retained<UITextSelectionRect>> =
                boxes.iter().map(|b| SelectionRect::new(self.local(within(b.rect, area)), b.rtl, b.starts, b.ends, self.mtm())).collect();
            NSArray::from_retained_slice(&rects)
        }

        #[unsafe(method_id(closestPositionToPoint:))]
        fn closest(&self, point: CGPoint) -> Option<Retained<UITextPosition>> {
            self.offset_of(point).map(|at| Position::at(at, self.mtm()))
        }

        #[unsafe(method_id(closestPositionToPoint:withinRange:))]
        fn closest_within(&self, point: CGPoint, range: Option<&UITextRange>) -> Option<Retained<UITextPosition>> {
            let (start, end) = ends(range);
            self.offset_of(point).map(|(at, upstream)| Position::at((at.clamp(start, end), upstream && start <= at && at <= end), self.mtm()))
        }

        #[unsafe(method_id(characterRangeAtPoint:))]
        fn character_at(&self, point: CGPoint) -> Option<Retained<UITextRange>> {
            let corner = self.frame().origin;
            let (x, y) = ((point.x + corner.x) as f32, (point.y + corner.y) as f32);
            self.ask(|ui| ui.focused_field_character_at(x, y)).map(|(at, len)| Range::new(at, at + len, self.mtm()))
        }

        #[unsafe(method_id(editMenuForTextRange:suggestedActions:))]
        fn edit_menu(&self, range: Option<&UITextRange>, suggested: &NSArray<UIMenuElement>) -> Option<Retained<UIMenu>> {
            self.menu(ends(range).0, suggested)
        }
    }
);

fn content_type(content: FieldContent) -> Retained<UITextContentType> {
    use objc2_ui_kit::*;
    // SAFETY: constant strings.
    let name = unsafe {
        match content {
            FieldContent::Url => UITextContentTypeURL,
            FieldContent::Email => UITextContentTypeEmailAddress,
            FieldContent::Username => UITextContentTypeUsername,
            FieldContent::Password => UITextContentTypePassword,
            FieldContent::NewPassword => UITextContentTypeNewPassword,
            FieldContent::OneTimeCode => UITextContentTypeOneTimeCode,
            FieldContent::Name => UITextContentTypeName,
            FieldContent::GivenName => UITextContentTypeGivenName,
            FieldContent::FamilyName => UITextContentTypeFamilyName,
            FieldContent::Organization => UITextContentTypeOrganizationName,
            FieldContent::Phone => UITextContentTypeTelephoneNumber,
            FieldContent::Address => UITextContentTypeFullStreetAddress,
            FieldContent::AddressLine1 => UITextContentTypeStreetAddressLine1,
            FieldContent::AddressLine2 => UITextContentTypeStreetAddressLine2,
            FieldContent::City => UITextContentTypeAddressCity,
            FieldContent::Region => UITextContentTypeAddressState,
            FieldContent::PostalCode => UITextContentTypePostalCode,
            FieldContent::Country => UITextContentTypeCountryName,
            FieldContent::CardNumber => UITextContentTypeCreditCardNumber,
            FieldContent::CardName => UITextContentTypeCreditCardName,
            FieldContent::CardExpiration => UITextContentTypeCreditCardExpiration,
            FieldContent::CardCode => UITextContentTypeCreditCardSecurityCode,
            FieldContent::Birthday => UITextContentTypeBirthdate,
        }
    };
    name.retain()
}

/// `UIFontWeight` for a CSS-style weight.
fn font_weight(weight: f32) -> f64 {
    let known = [(100.0, -0.8), (200.0, -0.6), (300.0, -0.4), (400.0, 0.0), (500.0, 0.23), (600.0, 0.3), (700.0, 0.4), (800.0, 0.56), (900.0, 0.62)];
    known.iter().min_by(|a, b| (a.0 - weight).abs().total_cmp(&(b.0 - weight).abs())).map_or(0.0, |(_, w)| *w)
}

/// An input method's text, and how its parts show, in bytes.
fn marked_parts(marked: &NSAttributedString) -> (String, Vec<(std::ops::Range<usize>, ComposeStyle)>) {
    let text = marked.string().to_string();
    let (mut parts, mut at) = (Vec::new(), 0);
    while at < marked.length() {
        let mut run = NSRange::new(0, 0);
        // SAFETY: an index inside the string, and somewhere to put the run;
        // the keys are constants.
        let style = unsafe {
            let looks = marked.attributesAtIndex_effectiveRange(at, &mut run);
            let line = looks.objectForKey(NSUnderlineStyleAttributeName).and_then(|style| style.downcast::<NSNumber>().ok()).map_or(0, |style| style.integerValue());
            if line & 0x0f >= 2 || looks.objectForKey(NSBackgroundColorAttributeName).is_some() {
                ComposeStyle::Chosen
            } else if line == 0 && looks.objectForKey(NSForegroundColorAttributeName).is_some() {
                ComposeStyle::Suggested
            } else {
                ComposeStyle::Marked
            }
        };
        let end = (run.location + run.length).max(at + 1);
        parts.push((byte_at(&text, at)..byte_at(&text, end), style));
        at = end;
    }
    (text, parts)
}

/// The byte offset of a UTF-16 offset in `text`, the end if past it.
fn byte_at(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        if units >= utf16 {
            return at;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The part of `r` inside `area`.
fn within(r: [f32; 4], area: [f32; 4]) -> [f32; 4] {
    let (x0, y0) = (r[0].max(area[0]), r[1].max(area[1]));
    let (x1, y1) = ((r[0] + r[2]).min(area[0] + area[2]), (r[1] + r[3]).min(area[1] + area[3]));
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}

impl TextView {
    pub(crate) fn is_secure(&self) -> bool {
        self.ivars().traits.get().secure
    }

    pub fn new(owner: &SecantView, mtm: MainThreadMarker) -> Retained<TextView> {
        let this: Allocated<TextView> = TextView::alloc(mtm);
        let this = this.set_ivars(Ivars {
            owner: Weak::new(owner),
            seen: RefCell::default(),
            text: RefCell::default(),
            traits: Cell::default(),
            delegate: RefCell::default(),
            tokenizer: OnceCell::new(),
            undo: OnceCell::new(),
            drag: OnceCell::new(),
            stands_for: RefCell::default(),
            fills: RefCell::default(),
            dark: Cell::new(false),
            interaction: RefCell::default(),
            leaving: Cell::new(false),
            began: Cell::new(CGPoint { x: 0.0, y: 0.0 }),
            actions: RefCell::default(),
        });
        // SAFETY: UIView's designated initializer through init.
        let view: Retained<TextView> = unsafe { msg_send![super(this), init] };
        view.setOpaque(false);
        view.setHidden(true);
        view
    }

    /// Whether it already is where `now` has the focus.
    pub fn is_over(&self, now: &FieldNow) -> bool {
        self.ivars().seen.borrow().as_ref().is_some_and(|seen| seen.path == now.path)
    }

    pub fn set_actions(&self, actions: Vec<EditAction>) {
        *self.ivars().actions.borrow_mut() = actions;
    }

    /// Whether a touch at this point of the owner is for the text: on the
    /// focused field with nothing over it, or on a handle of its selection.
    pub fn takes(&self, owner: &SecantView, x: f32, y: f32) -> bool {
        if self.isHidden() {
            return false;
        }
        owner
            .peek(|ui| {
                if ui.focused_field_at(x, y) {
                    return true;
                }
                let Some((at, len)) = ui.focused_field_selection_utf16().filter(|(_, len)| *len > 0) else { return false };
                [at, at + len].iter().filter_map(|end| ui.focused_field_caret_utf16(*end)).any(|c| {
                    (x - c[0]).abs() < HANDLE_REACH && y > c[1] - HANDLE_REACH && y < c[1] + c[3] + HANDLE_REACH
                })
            })
            .unwrap_or(false)
    }

    /// Stand over the focused field as the frame left it, and tell UIKit
    /// what changed that it did not do itself.
    pub fn follow(&self, now: Option<FieldNow>) {
        let ivars = self.ivars();
        let Some(now) = now else {
            if ivars.seen.take().is_some() {
                ivars.leaving.set(true);
                if self.isFirstResponder() {
                    self.resignFirstResponder();
                }
                ivars.leaving.set(false);
                self.interact(None);
                self.follow_fills(&[]);
                self.setHidden(true);
            }
            return;
        };
        let before = ivars.seen.replace(Some(now.clone()));
        if before.as_ref() == Some(&now) && self.isFirstResponder() {
            return;
        }
        let frame = rect(now.rect);
        if self.frame() != frame {
            self.setFrame(frame);
        }
        if before.as_ref().map(|b| b.accent) != Some(now.accent) {
            let (r, g, b) = now.accent;
            // SAFETY: a colour, on the main thread.
            unsafe { self.setTintColor(Some(&UIColor::colorWithRed_green_blue_alpha(r as f64, g as f64, b as f64, 1.0))) };
        }
        ivars.traits.set(now.traits);
        let redressed = ivars.dark.replace(now.dark) != now.dark;
        if before.as_ref().is_none_or(|b| b.fills != now.fills) {
            self.follow_fills(&now.fills);
        }

        let same_field = before.as_ref().is_some_and(|b| b.path == now.path);
        let text = (!same_field || before.as_ref().is_some_and(|b| b.revision != now.revision)).then(|| self.whole_text());
        let text_changed = text.is_some_and(|text| {
            let changed = *ivars.text.borrow() != text;
            *ivars.text.borrow_mut() = text;
            changed
        });
        let selection_changed = before.as_ref().is_none_or(|b| b.selection != now.selection);
        if !same_field || text_changed || selection_changed {
            // UIKit reads the text and the selection from inside these.
            let delegate = ivars.delegate.borrow().as_ref().and_then(Weak::load);
            if let Some(delegate) = delegate {
                let this = ProtocolObject::from_ref(self);
                if !same_field || text_changed {
                    delegate.textWillChange(Some(this));
                    delegate.textDidChange(Some(this));
                }
                delegate.selectionWillChange(Some(this));
                delegate.selectionDidChange(Some(this));
            }
        }
        if !self.isFirstResponder() {
            self.setHidden(false);
            self.becomeFirstResponder();
        } else if !same_field || redressed || before.as_ref().is_some_and(|b| b.traits != now.traits) {
            self.reloadInputViews();
        }
        self.interact(Some(!now.traits.read_only));
        ivars.drag.get_or_init(|| Drag::add_to(self, self.mtm()));
        if before.as_ref().is_none_or(|b| b.caret != now.caret || b.selection != now.selection || b.revision != now.revision) {
            self.redraw_selection();
        }
    }

    /// The system's text gestures, for editing, only for selecting, or none.
    fn interact(&self, editable: Option<bool>) {
        let mut interaction = self.ivars().interaction.borrow_mut();
        if interaction.as_ref().map(|(_, was)| *was) == editable {
            return;
        }
        if let Some((old, _)) = interaction.take() {
            self.removeInteraction(ProtocolObject::from_ref(&*old));
        }
        let Some(editable) = editable else { return };
        let mode = if editable { UITextInteractionMode::Editable } else { UITextInteractionMode::NonEditable };
        let new = UITextInteraction::textInteractionForMode(mode, self.mtm());
        // SAFETY: this view implements UITextInput; the interaction holds
        // it weakly.
        unsafe { new.setTextInput(Some(self)) };
        self.addInteraction(ProtocolObject::from_ref(&*new));
        *interaction = Some((new, editable));
    }

    /// The caret or the selection moved without an edit of UIKit's: it asks
    /// for them again. It also shows neither until told to, in a text view
    /// that is not its own.
    fn redraw_selection(&self) {
        for interaction in self.interactions().iter() {
            let object: &AnyObject = (*interaction).as_ref();
            if let Some(display) = object.downcast_ref::<UITextSelectionDisplayInteraction>() {
                if !display.isActivated() {
                    display.setActivated(true);
                }
                display.setNeedsSelectionUpdate();
            }
        }
    }

    /// The system moves on to a field it filled: Secant focuses it, and the
    /// focused field's view takes the keyboard there.
    fn pass_focus(&self) -> bool {
        let path = self.ivars().stands_for.borrow().as_ref().map(|field| field.path.clone());
        let owner = self.ivars().owner.load();
        path.zip(owner).is_some_and(|(path, owner)| owner.with_ui(|ui| ui.focus_path(&path)).unwrap_or(false))
    }

    fn selected(&self) -> Option<Retained<UITextRange>> {
        if self.ivars().stands_for.borrow().is_some() {
            return Some(Range::new(self.len(), self.len(), self.mtm()));
        }
        let (at, len) = self.ask(Ui::focused_field_selection_utf16)?;
        let upstream = len == 0 && self.ask(Ui::focused_field_upstream).unwrap_or(false);
        Some(Range::between((at, upstream), (at + len, true), self.mtm()))
    }

    /// The place `by` characters or lines from `at`, as the text is seen.
    fn toward(&self, at: Place, direction: UITextLayoutDirection, by: NSInteger) -> Option<Place> {
        let (steps, back) = (by.unsigned_abs(), by < 0);
        if direction == UITextLayoutDirection::Left || direction == UITextLayoutDirection::Right {
            let right = (direction == UITextLayoutDirection::Right) != back;
            return self.ask(|ui| (0..steps).try_fold(at, |at, _| ui.focused_field_step_utf16(at.0, at.1, right)));
        }
        let down = (direction == UITextLayoutDirection::Down) != back;
        self.ask(|ui| {
            (0..steps).try_fold(at, |at, _| {
                let caret = ui.focused_field_caret_beside_utf16(at.0, at.1)?;
                let y = caret[1] + caret[3] / 2.0 + if down { caret[3] } else { -caret[3] };
                let to = ui.focused_field_place_at(caret[0], y)?;
                let (was, now) = (ui.focused_field_line_utf16(at.0, at.1)?, ui.focused_field_line_utf16(to.0, to.1)?);
                // Past the first line or the last: to the text's own end.
                Some(if was != now {
                    to
                } else if down {
                    (ui.focused_field_len_utf16()?, false)
                } else {
                    (0, false)
                })
            })
        })
    }

    /// Whether a direction on the glass is the one the text goes on in.
    fn forward(&self, direction: UITextLayoutDirection) -> bool {
        if direction == UITextLayoutDirection::Right || direction == UITextLayoutDirection::Left {
            (direction == UITextLayoutDirection::Right) != self.rtl()
        } else {
            direction == UITextLayoutDirection::Down
        }
    }

    fn rtl(&self) -> bool {
        self.ask(Ui::focused_field_reads_rtl).unwrap_or(false)
    }

    fn editable(&self) -> bool {
        !self.ivars().traits.get().read_only
    }

    /// The word around `at` as the system's tokenizer has it, which knows
    /// words in Chinese and Japanese.
    fn word_at(&self, at: usize) -> (usize, usize) {
        let tokens = UITextInput::tokenizer(self);
        let place = Position::new(at, self.mtm());
        let directions = [UITextStorageDirection::Backward.0, UITextStorageDirection::Forward.0];
        let word = directions.iter().find_map(|&way| {
            let range = tokens.rangeEnclosingPosition_withGranularity_inDirection(&place, objc2_ui_kit::UITextGranularity::Word, way)?;
            let (start, end) = ends(Some(&range));
            (start < end).then_some((start, end - start))
        });
        word.or_else(|| self.ask(|ui| ui.focused_field_word_utf16(at))).unwrap_or((at, 0))
    }

    /// The text of a range. A password's is its real one: this is how the
    /// system's password manager reads what to save, and it reads a
    /// `UITextField` the same way.
    fn text_between(&self, start: usize, end: usize) -> Option<String> {
        let path = self.ivars().stands_for.borrow().as_ref().map(|field| field.path.clone());
        let secure = self.ivars().traits.get().secure;
        if path.is_none() && !secure {
            return self.ask(|ui| ui.focused_field_substring_utf16(start, end.checked_sub(start)?));
        }
        let owner = self.ivars().owner.load()?;
        let value = owner.peek(|ui| ui.field_value(path.as_deref().or(ui.focused_path())?))??;
        Some(value.chars().skip(start).take(end.saturating_sub(start)).collect())
    }

    /// What the system puts in a field nobody is typing in. False on the
    /// focused field's own view.
    fn fill(&self, text: &str) -> bool {
        let Some(path) = self.ivars().stands_for.borrow().as_ref().map(|field| field.path.clone()) else { return false };
        if let Some(owner) = self.ivars().owner.load() {
            owner.with_ui(|ui| ui.fill_field(&path, text));
        }
        true
    }

    /// Have a view over each field the system may fill in along with the
    /// focused one.
    fn follow_fills(&self, fields: &[Fillable]) {
        let Some(owner) = self.ivars().owner.load() else { return };
        let mut fills = self.ivars().fills.borrow_mut();
        let kept = |view: &TextView| view.ivars().stands_for.borrow().as_ref().is_some_and(|old| fields.iter().any(|new| new.path == old.path));
        let (stay, gone): (Vec<_>, Vec<_>) = fills.drain(..).partition(|view| kept(view));
        gone.iter().for_each(|view| view.removeFromSuperview());
        *fills = stay;
        for field in fields {
            let there = fills.iter().find(|view| view.ivars().stands_for.borrow().as_ref().is_some_and(|old| old.path == field.path)).cloned();
            let view = there.unwrap_or_else(|| {
                let view = TextView::new(&owner, self.mtm());
                view.setAccessibilityElementsHidden(true, self.mtm());
                view.setHidden(false);
                owner.insertSubview_belowSubview(&view, self);
                fills.push(view.clone());
                view
            });
            let frame = rect(field.rect);
            if view.frame() != frame {
                view.setFrame(frame);
            }
            view.ivars().traits.set(field.traits);
            *view.ivars().stands_for.borrow_mut() = Some(field.clone());
        }
    }

    fn corrects(&self) -> bool {
        self.ivars().traits.get().resolved_autocorrect()
    }

    /// A question about the focused field: nothing to one that stands over
    /// another.
    fn ask<R>(&self, f: impl FnOnce(&Ui) -> Option<R>) -> Option<R> {
        if self.ivars().stands_for.borrow().is_some() {
            return None;
        }
        self.ivars().owner.load()?.peek(f)?
    }

    fn edit(&self, f: impl FnOnce(&mut Ui)) {
        if let Some(owner) = self.ivars().owner.load() {
            owner.with_ui(f);
        }
    }

    /// An edit UIKit made: it knows what became of the text.
    fn typed(&self, f: impl FnOnce(&mut Ui)) {
        self.edit(f);
        let now = self.ask(FieldNow::read);
        let mut seen = self.ivars().seen.borrow_mut();
        if let (Some(seen), Some(now)) = (seen.as_mut(), now)
            && seen.path == now.path
        {
            seen.selection = now.selection;
            seen.revision = now.revision;
            drop(self.ivars().text.replace(self.whole_text()));
        }
    }

    fn command(&self, letter: char) {
        self.edit(|ui| {
            let modifiers = Modifiers { cmd: true, ..Modifiers::NONE };
            ui.input(Input::KeyDown { key: Key::Char(letter), modifiers, repeat: false });
        });
    }

    fn pass(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: TouchPhase) {
        if let Some(owner) = self.ivars().owner.load() {
            owner.touches(touches, event, phase);
        }
    }

    fn whole_text(&self) -> String {
        self.ask(|ui| ui.focused_field_substring_utf16(0, usize::MAX)).unwrap_or_default()
    }

    fn len(&self) -> usize {
        if let Some(field) = &*self.ivars().stands_for.borrow() {
            let owner = self.ivars().owner.load();
            return owner.and_then(|owner| owner.peek(|ui| ui.field_value(&field.path))?).map_or(0, |value| value.chars().count());
        }
        self.ask(Ui::focused_field_len_utf16).unwrap_or(0)
    }

    /// A box on the owner, here.
    fn local(&self, r: [f32; 4]) -> CGRect {
        let corner = self.frame().origin;
        CGRect {
            origin: CGPoint { x: r[0] as f64 - corner.x, y: r[1] as f64 - corner.y },
            size: CGSize { width: r[2] as f64, height: r[3] as f64 },
        }
    }

    fn caret_at(&self, (offset, upstream): Place) -> CGRect {
        self.ask(|ui| ui.focused_field_caret_beside_utf16(offset, upstream)).map(|r| self.local(r)).unwrap_or_default()
    }

    /// The caret's place nearest a point of this view.
    fn offset_of(&self, point: CGPoint) -> Option<Place> {
        let corner = self.frame().origin;
        self.ask(|ui| ui.focused_field_place_at((point.x + corner.x) as f32, (point.y + corner.y) as f32))
    }

    /// Better words for a misspelled one at `at` or right before it.
    fn corrections(&self, at: usize) -> Vec<Retained<UIMenuElement>> {
        let Some(owner) = self.ivars().owner.load().filter(|_| !self.ivars().traits.get().read_only) else { return Vec::new() };
        let wrong = owner.with_ui(|ui| {
            [Some(at), at.checked_sub(1)].into_iter().flatten().find_map(|at| {
                let [x, y, w, h] = ui.focused_field_rects_utf16(at, 1).into_iter().next()?;
                ui.misspelling_at(x + w / 2.0, y + h / 2.0)
            })
        });
        let Some(wrong) = wrong.flatten() else { return Vec::new() };
        let better = wrong.suggestions.iter().take(SUGGESTIONS).cloned();
        better
            .map(|better| {
                let (owner, wrong, title) = (self.ivars().owner.clone(), wrong.clone(), NSString::from_str(&better));
                let handler = RcBlock::new(move |_: NonNull<UIAction>| {
                    if let Some(owner) = owner.load() {
                        owner.with_ui(|ui| ui.correct(&wrong, &better));
                    }
                });
                // SAFETY: the block is copied by the action.
                unsafe { UIAction::actionWithTitle_image_identifier_handler(&title, None, None, RcBlock::as_ptr(&handler), self.mtm()) }.into_super()
            })
            .collect()
    }

    /// The system's edit menu, after the better words for a misspelled one
    /// and before the app's commands.
    fn menu(&self, at: usize, suggested: &NSArray<UIMenuElement>) -> Option<Retained<UIMenu>> {
        let better = self.corrections(at);
        let actions = self.ivars().actions.borrow().clone();
        let traits = self.ivars().traits.get();
        let mtm = self.mtm();
        let mut items: Vec<Retained<UIMenuElement>> = Vec::new();
        for action in actions {
            let pastes = !matches!(action.kind, EditKind::Custom(_));
            if pastes && (traits.read_only || !pasteboard::has_text()) {
                continue;
            }
            let (title, identifier) = match &action.kind {
                // SAFETY: constant strings.
                EditKind::PasteAndGo => ("", Some(unsafe { UIActionPasteAndGo })),
                // SAFETY: as above.
                EditKind::PasteAndSearch => ("", Some(unsafe { UIActionPasteAndSearch })),
                EditKind::Custom(title) => (title.as_str(), None),
            };
            let owner = self.ivars().owner.clone();
            let handler = RcBlock::new(move |_: NonNull<UIAction>| {
                let text = identifier.and_then(|_| secant::Clipboard::read(&mut pasteboard::Pasteboard));
                if let Some(owner) = owner.load() {
                    owner.with_ui(|ui| (action.run)(ui, text));
                }
            });
            // SAFETY: the block is copied by the action.
            let item = unsafe {
                UIAction::actionWithTitle_image_identifier_handler(&NSString::from_str(title), None, identifier, RcBlock::as_ptr(&handler), mtm)
            };
            items.push(item.into_super());
        }
        if items.is_empty() && better.is_empty() {
            return None;
        }
        let all: Vec<_> = better.into_iter().chain(suggested.iter()).chain(items).collect();
        Some(UIMenu::menuWithChildren(&NSArray::from_retained_slice(&all), mtm))
    }
}
