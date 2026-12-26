//! Dragging text: out of a field from its selection, and into it from
//! anywhere, as in the system's own text views. The person lifts selected
//! text with a long press; a caret follows the finger over the field.

use std::cell::{Cell, OnceCell};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSItemProvider, NSItemProviderReading, NSObject, NSString};
use objc2_ui_kit::{UIDragDropSession, UIDragInteraction, UIDragInteractionDelegate, UIDragItem, UIDragSession, UIDropInteraction, UIDropInteractionDelegate, UIDropOperation, UIDropProposal, UIDropSession};
use secant::Ui;

use super::TextView;

#[derive(Default)]
pub(super) struct Ivars {
    view: OnceCell<Weak<TextView>>,
    /// What was lifted here, `(location, length)`, while it is dragged.
    lifted: Cell<Option<(usize, usize)>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "SecantTextDrag"]
    pub(super) struct Drag;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Drag {}

    // SAFETY: the types are the protocol's.
    unsafe impl UIDragInteractionDelegate for Drag {
        #[unsafe(method_id(dragInteraction:itemsForBeginningSession:))]
        fn items(&self, _: &UIDragInteraction, session: &ProtocolObject<dyn UIDragSession>) -> Retained<NSArray<UIDragItem>> {
            self.lift(session).map_or_else(NSArray::new, |item| NSArray::from_retained_slice(&[item]))
        }

        #[unsafe(method(dragInteraction:session:didEndWithOperation:))]
        fn ended(&self, _: &UIDragInteraction, _: &ProtocolObject<dyn UIDragSession>, _: UIDropOperation) {
            self.ivars().lifted.set(None);
        }
    }

    // SAFETY: the types are the protocol's.
    unsafe impl UIDropInteractionDelegate for Drag {
        #[unsafe(method(dropInteraction:canHandleSession:))]
        fn can_handle(&self, _: &UIDropInteraction, session: &ProtocolObject<dyn UIDropSession>) -> bool {
            // SAFETY: NSString is an item provider's reader.
            self.view().is_some_and(|view| view.editable()) && unsafe { session.canLoadObjectsOfClass(NSString::class()) }
        }

        #[unsafe(method_id(dropInteraction:sessionDidUpdate:))]
        fn updated(&self, _: &UIDropInteraction, session: &ProtocolObject<dyn UIDropSession>) -> Retained<UIDropProposal> {
            if let Some(view) = self.view()
                && let Some((at, upstream)) = view.offset_of(session.locationInView(&view))
            {
                view.edit(|ui| {
                    ui.focused_field_move_utf16(at, 0, upstream);
                });
            }
            let operation = if self.ivars().lifted.get().is_some() { UIDropOperation::Move } else { UIDropOperation::Copy };
            UIDropProposal::initWithDropOperation(UIDropProposal::alloc(self.mtm()), operation)
        }

        #[unsafe(method(dropInteraction:performDrop:))]
        fn dropped(&self, _: &UIDropInteraction, session: &ProtocolObject<dyn UIDropSession>) {
            let Some(view) = self.view() else { return };
            let Some((at, _)) = view.offset_of(session.locationInView(&view)) else { return };
            let (view, lifted) = (Weak::from_retained(&view), self.ivars().lifted.get());
            let done = RcBlock::new(move |read: NonNull<NSArray<ProtocolObject<dyn NSItemProviderReading>>>| {
                // SAFETY: an array of strings, the class asked for, alive for
                // the call, which UIKit makes on the main thread.
                let texts: &NSArray<NSString> = unsafe { read.cast().as_ref() };
                let text: String = texts.iter().map(|text| text.to_string()).collect();
                if let Some(view) = view.load().filter(|_| !text.is_empty()) {
                    view.edit(|ui| drop_text(ui, &text, at, lifted));
                }
            });
            // SAFETY: NSString is an item provider's reader.
            unsafe { session.loadObjectsOfClass_completion(NSString::class(), &done) };
        }
    }
);

/// Put `text` at `at`, and take it from where it was lifted.
fn drop_text(ui: &mut Ui, text: &str, at: usize, lifted: Option<(usize, usize)>) {
    match lifted {
        // Back where it was.
        Some((start, len)) if start <= at && at <= start + len => {
            ui.focused_field_move_utf16(start, len, false);
        }
        Some((start, len)) => {
            // One step to undo: the text between the two places is written
            // again with the piece on its other side.
            let (from, to) = (at.min(start), at.max(start + len));
            let between = if at < start { (at, start - at) } else { (start + len, at - start - len) };
            let Some(between) = ui.focused_field_substring_utf16(between.0, between.1) else { return };
            let (whole, first) = if at < start { (format!("{text}{between}"), 0) } else { (format!("{between}{text}"), between.encode_utf16().count()) };
            ui.focused_field_replace_utf16(from, to - from, &whole);
            ui.focused_field_move_utf16(from + first, len, false);
        }
        None => {
            ui.focused_field_replace_utf16(at, 0, text);
            ui.focused_field_move_utf16(at, text.encode_utf16().count(), false);
        }
    }
}

impl Drag {
    /// The interactions for `view`, which keeps the result: they hold their
    /// delegate weakly.
    pub fn add_to(view: &TextView, mtm: MainThreadMarker) -> Retained<Drag> {
        let ivars = Ivars::default();
        let _ = ivars.view.set(Weak::new(view));
        let this = Drag::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSObject's initializer.
        let drag: Retained<Drag> = unsafe { msg_send![super(this), init] };
        let out = UIDragInteraction::initWithDelegate(UIDragInteraction::alloc(mtm), ProtocolObject::from_ref(&*drag));
        // Off by default on some phones; the system's text views have it.
        out.setEnabled(true);
        view.addInteraction(ProtocolObject::from_ref(&*out));
        let into = UIDropInteraction::initWithDelegate(UIDropInteraction::alloc(mtm), ProtocolObject::from_ref(&*drag));
        view.addInteraction(ProtocolObject::from_ref(&*into));
        drag
    }

    /// The selected text, if the finger is on it.
    fn lift(&self, session: &ProtocolObject<dyn UIDragSession>) -> Option<Retained<UIDragItem>> {
        let view = self.view()?;
        let (at, _) = view.offset_of(session.locationInView(&view))?;
        let (start, len) = view.ask(Ui::focused_field_selection_utf16)?;
        if len == 0 || at < start || at > start + len {
            return None;
        }
        // `None` for a password field: nothing leaves it.
        let text = NSString::from_str(&view.ask(Ui::focused_field_selected_text)?);
        self.ivars().lifted.set(Some((start, len)));
        // SAFETY: NSString is an item provider's writer.
        let provider: Retained<NSItemProvider> = unsafe { msg_send![<NSItemProvider as AnyThread>::alloc(), initWithObject: &*text] };
        Some(UIDragItem::initWithItemProvider(UIDragItem::alloc(self.mtm()), &provider))
    }

    fn view(&self) -> Option<Retained<TextView>> {
        self.ivars().view.get().and_then(Weak::load)
    }
}
