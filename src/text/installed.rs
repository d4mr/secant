//! The system's fonts, read once for the whole process.
//!
//! Reading them opens every font file there is. Each `Ui` starts with a copy
//! of one reading, which serves until the system says that its fonts changed.
//!
//! It says so on the main run loop. A `Ui` made before that loop turns, or in a
//! process that never turns it, has the fonts of the reading before.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use objc2_core_foundation::{CFDictionary, CFNotificationCenter, CFNotificationName, CFNotificationSuspensionBehavior};
use objc2_core_text::kCTFontManagerRegisteredFontsChangedNotification;
use parley::FontContext;

struct Installed {
    /// A reading, and how many changes had been heard of when it began.
    kept: Mutex<Option<(u64, FontContext)>>,
    changes: AtomicU64,
}

static INSTALLED: Installed = Installed::new();

/// The installed fonts, for one `Ui` to add its own to.
pub(super) fn fonts() -> FontContext {
    static WATCH: Once = Once::new();
    WATCH.call_once(watch);
    INSTALLED.get(super::read_fonts)
}

impl Installed {
    const fn new() -> Self {
        Installed { kept: Mutex::new(None), changes: AtomicU64::new(0) }
    }

    /// A copy of the reading kept, or of a new one when there is none or the
    /// fonts have changed since. The lock is held while reading, so whoever
    /// asks meanwhile waits for that reading. One that panics keeps nothing.
    fn get(&self, read: impl FnOnce() -> FontContext) -> FontContext {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        // Counted first: a change while reading may or may not be in it.
        let changes = self.changes.load(Ordering::Acquire);
        if let Some((at, fonts)) = &*kept
            && *at == changes
        {
            return fonts.clone();
        }
        let fonts = read();
        *kept = Some((changes, fonts.clone()));
        fonts
    }
}

/// Hear of fonts added and removed. CoreText posts this in the local center for
/// every scope, the session's too, whatever its header says of the distributed
/// one.
fn watch() {
    // Only counts: this can arrive while the lock is held.
    unsafe extern "C-unwind" fn changed(
        _: *mut CFNotificationCenter,
        _: *mut std::ffi::c_void,
        _: *const CFNotificationName,
        _: *const std::ffi::c_void,
        _: *const CFDictionary,
    ) {
        INSTALLED.changes.fetch_add(1, Ordering::Release);
    }
    let Some(center) = CFNotificationCenter::local_center() else { return };
    // SAFETY: the callback matches the type asked for and lives as long as
    // the process, as does the observer, which is only an address.
    unsafe {
        center.add_observer(
            (&raw const INSTALLED).cast(),
            Some(changed),
            Some(kCTFontManagerRegisteredFontsChangedNotification),
            std::ptr::null(),
            CFNotificationSuspensionBehavior::DeliverImmediately,
        );
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::super::TextSystem;
    use super::*;
    use std::collections::HashSet;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;

    /// Which reading a copy came from: each one numbers its families anew.
    fn reading(fonts: &mut FontContext) -> u64 {
        fonts.collection.family_id("Helvetica").expect("on every Mac").to_u64()
    }

    /// Fonts without the system's, counted.
    fn read(reads: &AtomicUsize) -> FontContext {
        use parley::fontique::{Collection, CollectionOptions, SourceCache};
        reads.fetch_add(1, Ordering::Relaxed);
        let options = CollectionOptions { shared: false, system_fonts: false };
        FontContext { collection: Collection::new(options), source_cache: SourceCache::default() }
    }

    #[test]
    fn every_ui_starts_from_one_reading() {
        let start = Barrier::new(4);
        let ask = || {
            start.wait();
            [(); 2].map(|_| reading(&mut TextSystem::default().fonts))
        };
        let readings: HashSet<u64> = std::thread::scope(|s| {
            let asking = [(); 4].map(|_| s.spawn(ask));
            asking.into_iter().flat_map(|a| a.join().unwrap()).collect()
        });
        assert_eq!(readings.len(), 1, "8 text systems on 4 threads read the fonts once");
    }

    #[test]
    fn whoever_asks_during_a_reading_waits_for_it() {
        let (installed, reads, reading) = (Installed::new(), AtomicUsize::new(0), Barrier::new(2));
        std::thread::scope(|s| {
            s.spawn(|| {
                installed.get(|| {
                    reading.wait();
                    // Long enough for the other to ask.
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    read(&reads)
                })
            });
            reading.wait();
            installed.get(|| read(&reads));
        });
        assert_eq!(reads.into_inner(), 1);
    }

    #[test]
    fn a_reading_that_panics_is_tried_again() {
        let (installed, reads) = (Installed::new(), AtomicUsize::new(0));
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| installed.get(|| panic!("a bad font"))));
        assert!(failed.is_err());
        installed.get(|| read(&reads));
        installed.get(|| read(&reads));
        assert_eq!(reads.into_inner(), 1);
    }

    #[test]
    fn a_change_is_read_once_by_the_next_to_ask() {
        let (installed, reads) = (Installed::new(), AtomicUsize::new(0));
        let changed = || installed.changes.fetch_add(1, Ordering::Release);
        installed.get(|| read(&reads));
        changed();
        changed();
        installed.get(|| read(&reads));
        installed.get(|| read(&reads));
        assert_eq!(reads.load(Ordering::Relaxed), 2);
        // One that comes while reading may have been missed.
        changed();
        installed.get(|| {
            changed();
            read(&reads)
        });
        installed.get(|| read(&reads));
        assert_eq!(reads.into_inner(), 4);
    }

    #[test]
    fn what_one_ui_registers_is_its_own() {
        use parley::fontique::{Blob, FontInfoOverride, GenericFamily};
        let font = std::fs::read("/System/Library/Fonts/SFNSMono.ttf").expect("on every Mac");
        let (mut one, mut other) = (TextSystem::default().fonts, TextSystem::default().fonts);
        let before: Vec<_> = other.collection.generic_families(GenericFamily::SystemUi).collect();
        let info = FontInfoOverride { family_name: Some("Only Here"), ..Default::default() };
        one.collection.register_fonts(Blob::new(std::sync::Arc::new(font)), Some(info));
        let id = one.collection.family_id("Only Here").expect("registered");
        one.collection.set_generic_families(GenericFamily::SystemUi, [id].into_iter());
        for fonts in [&mut other, &mut TextSystem::default().fonts] {
            assert_eq!(fonts.collection.family_id("Only Here"), None);
            assert!(fonts.collection.family(id).is_none());
            assert_eq!(fonts.collection.generic_families(GenericFamily::SystemUi).collect::<Vec<_>>(), before);
        }
    }
}
