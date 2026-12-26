//! Names shown large under a resting finger, for a bar whose text does not
//! grow with the person's ([`El::large_content`]).
//!
//! [`El::large_content`]: secant::El::large_content

use std::cell::{OnceCell, RefCell};

use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSObject, NSString};
use objc2_ui_kit::{UIGestureRecognizer, UILargeContentViewerInteraction, UILargeContentViewerInteractionDelegate, UILargeContentViewerItem, UIView};
use secant::a11y::Large as Named;

use crate::view::SecantView;

pub(crate) struct Ivars {
    owner: Weak<SecantView>,
    /// What UIKit reads the name from: never in the window.
    item: OnceCell<Retained<UIView>>,
    now: RefCell<Option<Named>>,
    interaction: OnceCell<Retained<UILargeContentViewerInteraction>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "SecantLargeContent"]
    pub(crate) struct Large;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Large {}

    // SAFETY: the types are the protocol's.
    unsafe impl UILargeContentViewerInteractionDelegate for Large {
        #[unsafe(method_id(largeContentViewerInteraction:itemAtPoint:))]
        fn item(&self, _: &UILargeContentViewerInteraction, point: CGPoint) -> Option<Retained<ProtocolObject<dyn UILargeContentViewerItem>>> {
            self.item_at(point)
        }

        #[unsafe(method(largeContentViewerInteraction:didEndOnItem:atPoint:))]
        fn ended(&self, _: &UILargeContentViewerInteraction, item: Option<&ProtocolObject<dyn UILargeContentViewerItem>>, _: CGPoint) {
            self.press(item.is_some());
        }
    }
);

impl Large {
    /// The interaction holds its delegate weakly: keep what this returns.
    pub fn add_to(owner: &SecantView, mtm: MainThreadMarker) -> Retained<Large> {
        let this = Large::alloc(mtm).set_ivars(Ivars { owner: Weak::new(owner), item: OnceCell::new(), now: RefCell::default(), interaction: OnceCell::new() });
        // SAFETY: NSObject's initializer.
        let this: Retained<Large> = unsafe { msg_send![super(this), init] };
        let interaction = UILargeContentViewerInteraction::initWithDelegate(UILargeContentViewerInteraction::alloc(mtm), Some(ProtocolObject::from_ref(&*this)));
        owner.addInteraction(ProtocolObject::from_ref(&*interaction));
        let _ = this.ivars().interaction.set(interaction);
        this
    }

    /// UIKit waits for a resting finger anywhere in the view, and takes the
    /// touch away from everything else. Where no name is to be shown, it may
    /// not.
    pub fn may_begin(&self, gesture: &UIGestureRecognizer) -> bool {
        let Some(interaction) = self.ivars().interaction.get() else { return true };
        if !std::ptr::eq(&*interaction.gestureRecognizerForExclusionRelationship(), gesture) {
            return true;
        }
        let Some(owner) = self.ivars().owner.load() else { return false };
        let point = gesture.locationInView(Some(&owner));
        owner.peek(|ui| ui.large_content_at(point.x as f32, point.y as f32)).flatten().is_some()
    }

    fn item_at(&self, point: CGPoint) -> Option<Retained<ProtocolObject<dyn UILargeContentViewerItem>>> {
        let named = self.ivars().owner.load()?.peek(|ui| ui.large_content_at(point.x as f32, point.y as f32))?;
        let title = named.as_ref().map(|named| NSString::from_str(&named.title));
        *self.ivars().now.borrow_mut() = named;
        let item = self.ivars().item.get_or_init(|| UIView::new(self.mtm()));
        item.setShowsLargeContentViewer(true);
        item.setLargeContentTitle(Some(&*title?));
        Some(ProtocolObject::from_retained(item.retain()))
    }

    fn press(&self, on_item: bool) {
        let named = self.ivars().now.take().filter(|_| on_item);
        if let (Some(named), Some(owner)) = (named, self.ivars().owner.load()) {
            owner.with_ui(|ui| ui.press_large(&named));
        }
    }
}
