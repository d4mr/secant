//! UIKit's opaque positions, ranges and selection boxes, as offsets in
//! UTF-16 units.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::NSObject;
use objc2_ui_kit::{NSWritingDirection, UITextPosition, UITextRange, UITextSelectionRect};

/// An offset, and whether a caret there belongs to the character before it:
/// where a line wraps, one offset has two places.
pub(super) type Place = (usize, bool);

define_class!(
    // SAFETY: UITextPosition is made to be subclassed; no Drop.
    #[unsafe(super(UITextPosition, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Place>]
    #[name = "SecantTextPosition"]
    pub(super) struct Position;
);

impl Position {
    pub fn new(at: usize, mtm: MainThreadMarker) -> Retained<UITextPosition> {
        Position::at((at, false), mtm)
    }

    pub fn at(place: Place, mtm: MainThreadMarker) -> Retained<UITextPosition> {
        let this = Position::alloc(mtm).set_ivars(Cell::new(place));
        // SAFETY: NSObject's initializer.
        let position: Retained<Position> = unsafe { msg_send![super(this), init] };
        position.into_super()
    }
}

/// The place in one of our positions, the start in anybody else's. UIKit
/// passes nil where its headers promise a position (closing a field, it
/// compares one with the end of a selection that is gone).
pub(super) fn place(position: Option<&UITextPosition>) -> Place {
    position.and_then(|position| position.downcast_ref::<Position>()).map_or((0, false), |position| position.ivars().get())
}

pub(super) fn offset(position: Option<&UITextPosition>) -> usize {
    place(position).0
}

define_class!(
    // SAFETY: UITextRange is made to be subclassed; no Drop.
    #[unsafe(super(UITextRange, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<(usize, usize, bool)>]
    #[name = "SecantTextRange"]
    pub(super) struct Range;

    impl Range {
        #[unsafe(method_id(start))]
        fn start(&self) -> Retained<UITextPosition> {
            let (start, end, upstream) = self.ivars().get();
            Position::at((start, upstream && start == end), self.mtm())
        }

        #[unsafe(method_id(end))]
        fn end(&self) -> Retained<UITextPosition> {
            let (start, end, upstream) = self.ivars().get();
            Position::at((end, upstream || start != end), self.mtm())
        }

        #[unsafe(method(isEmpty))]
        fn is_empty(&self) -> bool {
            let (start, end, _) = self.ivars().get();
            start == end
        }
    }
);

impl Range {
    pub fn new(a: usize, b: usize, mtm: MainThreadMarker) -> Retained<UITextRange> {
        Range::between((a, false), (b, false), mtm)
    }

    pub fn between(a: Place, b: Place, mtm: MainThreadMarker) -> Retained<UITextRange> {
        let this = Range::alloc(mtm).set_ivars(Cell::new((a.0.min(b.0), a.0.max(b.0), a.0 == b.0 && a.1)));
        // SAFETY: NSObject's initializer.
        let range: Retained<Range> = unsafe { msg_send![super(this), init] };
        range.into_super()
    }
}

/// Start and end of one of our ranges, or of nothing.
pub(super) fn ends(range: Option<&UITextRange>) -> (usize, usize) {
    let (start, end, _) = whole(range);
    (start, end)
}

/// The same, and which character a caret belongs to.
pub(super) fn whole(range: Option<&UITextRange>) -> (usize, usize, bool) {
    range.and_then(|range| range.downcast_ref::<Range>()).map_or((0, 0, false), |range| range.ivars().get())
}

#[derive(Default)]
pub(super) struct Covered {
    rect: Cell<CGRect>,
    rtl: Cell<bool>,
    first: Cell<bool>,
    last: Cell<bool>,
}

define_class!(
    // SAFETY: UITextSelectionRect is made to be subclassed; no Drop.
    #[unsafe(super(UITextSelectionRect, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Covered]
    #[name = "SecantSelectionRect"]
    pub(super) struct SelectionRect;

    impl SelectionRect {
        #[unsafe(method(rect))]
        fn rect(&self) -> CGRect {
            self.ivars().rect.get()
        }

        #[unsafe(method(writingDirection))]
        fn writing_direction(&self) -> NSWritingDirection {
            if self.ivars().rtl.get() { NSWritingDirection::RightToLeft } else { NSWritingDirection::LeftToRight }
        }

        #[unsafe(method(containsStart))]
        fn contains_start(&self) -> bool {
            self.ivars().first.get()
        }

        #[unsafe(method(containsEnd))]
        fn contains_end(&self) -> bool {
            self.ivars().last.get()
        }

        #[unsafe(method(isVertical))]
        fn is_vertical(&self) -> bool {
            false
        }
    }
);

impl SelectionRect {
    pub fn new(rect: CGRect, rtl: bool, first: bool, last: bool, mtm: MainThreadMarker) -> Retained<UITextSelectionRect> {
        let covered = Covered { rect: Cell::new(rect), rtl: Cell::new(rtl), first: Cell::new(first), last: Cell::new(last) };
        let this = SelectionRect::alloc(mtm).set_ivars(covered);
        // SAFETY: NSObject's initializer.
        let rect: Retained<SelectionRect> = unsafe { msg_send![super(this), init] };
        rect.into_super()
    }
}
