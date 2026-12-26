//! What a patch does to the store: a child of `store`, whose fields it
//! needs.

use std::any::{Any, type_name};
use std::collections::HashMap;

use super::{ModelKey, ModelMap, Models, Store};

/// Whether the code asking and a stored value mean the same type by `T`.
pub(super) fn agrees<T: 'static>(value: &dyn Any) -> bool {
    crate::hot::fits::<T>(value) && !crate::hot::stale::<T>()
}

/// Whether the code asking is older than the present definition of `T`.
pub(super) fn old_code<T: 'static>() -> bool {
    crate::hot::stale::<T>()
}

/// The type of each model, and how many patches these models have taken:
/// several `Ui`s can share them, and each takes the patch in its own frame.
#[derive(Default)]
pub(super) struct Names {
    of: HashMap<ModelKey, &'static str>,
    patches: u64,
}

impl ModelMap {
    /// Called by every access to the model at `key`: remember its type's
    /// name, and drop a value that is not the size of a `T`.
    pub(super) fn check<T: 'static>(&mut self, key: ModelKey) {
        self.patched.of.insert(key, type_name::<T>());
        if self.values.get(&key).is_some_and(|value| !crate::hot::fits::<T>(&**value)) {
            self.values.remove(&key);
        }
    }
}

impl Models {
    fn forget(&self, patches: u64, changed: &dyn Fn(&str) -> bool, dropped: &mut Vec<String>) {
        let map = &mut *self.0.borrow_mut();
        if map.patched.patches >= patches {
            return;
        }
        map.patched.patches = patches;
        for (key, name) in &map.patched.of {
            if changed(name) && map.values.remove(key).is_some() {
                map.clock += 1;
                map.versions.insert(*key, map.clock);
                dropped.push(format!("model {name}"));
            }
        }
    }
}

impl Store {
    /// Throw away what code that was replaced made: memoized views and
    /// running tasks, which start again. Values of a type that changed go
    /// too, and are named in what is returned.
    pub(crate) fn forget_old_code(&mut self, patches: u64, changed: impl Fn(&str) -> bool) -> Vec<String> {
        self.everything = true;
        self.memos.clear();
        for slot in self.tasks.stop_all() {
            self.slots.remove(&slot);
        }
        let mut dropped = Vec::new();
        self.slots.retain(|_, slot| {
            let old = changed(slot.type_name);
            if old {
                dropped.push(format!("state {} ({})", slot.path, slot.type_name));
            }
            !old
        });
        self.models.forget(patches, &changed, &mut dropped);
        dropped.sort();
        dropped
    }

    /// A build that was given up: everything the tree remembers stays as if
    /// it had been declared, and the next build runs every view.
    pub(crate) fn keep_everything(&mut self) {
        let build = self.build;
        for slot in self.slots.values_mut() {
            slot.seen = build;
        }
        for read in self.scroll_reads.get_mut().values_mut() {
            read.build = build;
        }
        self.dirty = false;
        self.everything = true;
    }
}
