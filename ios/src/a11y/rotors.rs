//! A rotor for each name the app's elements are in ([`El::rotor`]).
//!
//! [`El::rotor`]: secant::El::rotor

use std::cell::RefCell;
use std::ptr::{NonNull, null_mut};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibilityCustomRotor, UIAccessibilityCustomRotor, UIAccessibilityCustomRotorDirection, UIAccessibilityCustomRotorItemResult,
    UIAccessibilityCustomRotorSearchPredicate, UIView,
};

use super::SecantElement;

type Members = Rc<RefCell<Vec<Weak<SecantElement>>>>;

/// The view's rotors, and what each goes through, in reading order.
#[derive(Default)]
pub(super) struct Rotors(Vec<(String, Members)>);

impl Rotors {
    /// `all`: every element with the rotors it is in, in reading order.
    pub fn follow<'a>(&mut self, all: impl Iterator<Item = (&'a [String], &'a Retained<SecantElement>)>, view: &UIView, mtm: MainThreadMarker) {
        let mut now: Vec<(String, Vec<Weak<SecantElement>>)> = Vec::new();
        for (names, object) in all {
            for name in names {
                let at = now.iter().position(|(known, _)| known == name).unwrap_or_else(|| {
                    now.push((name.clone(), Vec::new()));
                    now.len() - 1
                });
                now[at].1.push(Weak::from_retained(object));
            }
        }
        let same = now.iter().map(|(name, _)| name).eq(self.0.iter().map(|(name, _)| name));
        if same {
            now.into_iter().zip(&self.0).for_each(|((_, members), (_, kept))| *kept.borrow_mut() = members);
            return;
        }
        self.0 = now.into_iter().map(|(name, members)| (name, Rc::new(RefCell::new(members)))).collect();
        let rotors: Vec<_> = self.0.iter().map(|(name, members)| rotor(name, members.clone(), mtm)).collect();
        view.setAccessibilityCustomRotors(Some(&NSArray::from_retained_slice(&rotors)), mtm);
    }
}

fn rotor(name: &str, members: Members, mtm: MainThreadMarker) -> Retained<UIAccessibilityCustomRotor> {
    let search = RcBlock::new(move |predicate: NonNull<UIAccessibilityCustomRotorSearchPredicate>| -> *mut UIAccessibilityCustomRotorItemResult {
        // SAFETY: UIKit's own, alive through the call.
        let predicate = unsafe { predicate.as_ref() };
        let found = next(&members.borrow(), predicate);
        found.map_or(null_mut(), |object| {
            let result = UIAccessibilityCustomRotorItemResult::alloc(mtm);
            let target = ProtocolObject::from_ref(&*object);
            // SAFETY: a new result on an element, with no range of text.
            let result = unsafe { UIAccessibilityCustomRotorItemResult::initWithTargetElement_targetRange(result, target, None) };
            Retained::autorelease_ptr(result)
        })
    });
    // SAFETY: UIKit copies the block, which only touches the main thread.
    unsafe { UIAccessibilityCustomRotor::initWithName_itemSearchBlock(UIAccessibilityCustomRotor::alloc(mtm), &NSString::from_str(name), RcBlock::as_ptr(&search)) }
}

/// The member after or before the one the reader is on; from outside them,
/// the first or the last.
fn next(members: &[Weak<SecantElement>], predicate: &UIAccessibilityCustomRotorSearchPredicate) -> Option<Retained<SecantElement>> {
    let members: Vec<_> = members.iter().filter_map(Weak::load).collect();
    let on = predicate.currentItem().targetElement();
    let on = on.and_then(|on| members.iter().position(|member| std::ptr::addr_eq(Retained::as_ptr(member), Retained::as_ptr(&on))));
    let back = predicate.searchDirection() == UIAccessibilityCustomRotorDirection::Previous;
    let to = match (on, back) {
        (Some(at), true) => at.checked_sub(1)?,
        (Some(at), false) => at + 1,
        (None, true) => members.len().checked_sub(1)?,
        (None, false) => 0,
    };
    members.get(to).cloned()
}
