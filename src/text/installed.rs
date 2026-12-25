//! The system's fonts, read once for the whole process.
//!
//! Reading them opens every font file there is. Each `Ui` starts with a copy
//! of one reading, for as long as the fonts are what they were. That is asked
//! each time, in about a twentieth of the time of a reading ([`Signs`]).

use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, OnceLock, PoisonError};

use objc2_core_foundation::{
    CFArray, CFDictionary, CFNotificationCenter, CFNotificationName, CFNotificationSuspensionBehavior, CFRetained, CFString,
};
use objc2_core_text::kCTFontManagerRegisteredFontsChangedNotification;
use parley::FontContext;

struct Installed {
    kept: Mutex<Option<(Signs, FontContext)>>,
    /// Changes the system told of.
    changes: AtomicU64,
}

static INSTALLED: Installed = Installed::new();

/// The installed fonts, for one `Ui` to add its own to.
pub(super) fn fonts() -> FontContext {
    static WATCH: Once = Once::new();
    WATCH.call_once(watch);
    INSTALLED.get(folders(), super::read_fonts)
}

impl Installed {
    const fn new() -> Self {
        Installed { kept: Mutex::new(None), changes: AtomicU64::new(0) }
    }

    /// A copy of the reading kept, when all signs are what they were before
    /// it, else of a new one. With a sign that cannot be read nothing is
    /// kept, and everyone reads for themselves. The lock is held while
    /// reading, so whoever asks meanwhile waits for that reading.
    fn get(&self, folders: Option<&[PathBuf]>, read: impl FnOnce() -> FontContext) -> FontContext {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        // Before reading: a change meanwhile may or may not be in it.
        let signs = folders.and_then(|folders| Signs::now(self.changes.load(Ordering::Acquire), folders));
        if let (Some(signs), Some((before, fonts))) = (&signs, &*kept)
            && signs == before
        {
            return fonts.clone();
        }
        let fonts = read();
        *kept = signs.map(|signs| (signs, fonts.clone()));
        fonts
    }
}

/// What differs once the fonts do. CoreText's names have every font it knows
/// of, an app's own the moment it is registered, but not that a file was
/// written over. The files say that, and are there before CoreText looks.
#[derive(PartialEq)]
struct Signs {
    changes: u64,
    names: Names,
    files: Vec<(PathBuf, Option<Stamp>)>,
}

/// Device, file number, size and time of the last change to a file, which
/// unlike the time it was written cannot be set.
type Stamp = (u64, u64, u64, i64, i64);

#[derive(PartialEq)]
struct Names(CFRetained<CFArray>);
// SAFETY: an immutable array of immutable strings.
unsafe impl Send for Names {}

impl Signs {
    fn now(changes: u64, folders: &[PathBuf]) -> Option<Self> {
        let names = names()?;
        let mut files = Vec::new();
        for folder in folders {
            stamp(folder, 0, &mut files).ok()?;
        }
        Some(Signs { changes, names, files })
    }
}

/// The PostScript names of all fonts, of CoreText's lists the quickest to get.
fn names() -> Option<Names> {
    unsafe extern "C" {
        fn CTFontManagerCopyAvailablePostScriptNames() -> *mut CFArray;
    }
    // SAFETY: it takes nothing and returns an array to release, or null.
    let names = unsafe { CFRetained::from_raw(NonNull::new(CTFontManagerCopyAvailablePostScriptNames())?) };
    (!names.is_empty()).then_some(Names(names))
}

/// The folders whose files Fontique reads as well, asked for as it does. Not
/// the system's own, which are sealed while it runs.
fn folders() -> Option<&'static [PathBuf]> {
    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {
        /// An `NSArray` of `NSString`, which CoreFoundation reads as its own.
        fn NSSearchPathForDirectoriesInDomains(directory: usize, domains: usize, expand: bool) -> *const CFArray<CFString>;
    }
    const LIBRARY: usize = 5;
    const ALL_DOMAINS: usize = 0xffff;
    static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    let folders = FOLDERS.get_or_init(|| {
        // SAFETY: declared as in Foundation, and read before it is released.
        let libraries = unsafe { NSSearchPathForDirectoriesInDomains(LIBRARY, ALL_DOMAINS, true).as_ref() };
        let libraries = libraries.into_iter().flat_map(|all| all.iter()).map(|library| PathBuf::from(library.to_string()));
        libraries.filter(|library| !library.starts_with("/System")).map(|library| library.join("Fonts")).collect()
    });
    (!folders.is_empty()).then_some(folders)
}

/// Note every file in `folder`, as deep as fonts are looked for.
fn stamp(folder: &Path, depth: u32, files: &mut Vec<(PathBuf, Option<Stamp>)>) -> std::io::Result<()> {
    use std::io::ErrorKind::NotFound;
    use std::os::unix::fs::MetadataExt;
    let entries = match std::fs::read_dir(folder) {
        Err(gone) if gone.kind() == NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let path = entry?.path();
        match std::fs::metadata(&path) {
            Ok(file) => {
                files.push((path.clone(), Some((file.dev(), file.ino(), file.size(), file.ctime(), file.ctime_nsec()))));
                if file.is_dir() && depth < 8 {
                    stamp(&path, depth + 1, files)?;
                }
            }
            // A link to nothing.
            Err(gone) if gone.kind() == NotFound => files.push((path, None)),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Hear of fonts added and removed, should the other signs miss it. CoreText
/// posts this on the main run loop, in the local center for every scope, the
/// session's too, whatever its header says of the distributed one.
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
    use std::fs;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;

    /// Held by the tests of what the whole process shares.
    static SHARED: Mutex<()> = Mutex::new(());

    /// Which reading a copy came from: each one numbers its families anew.
    fn reading(fonts: &mut FontContext) -> u64 {
        fonts.collection.family_id("Helvetica").expect("on every Mac").to_u64()
    }

    /// A folder of fonts of the test's own. No one tells of its changes.
    struct Folder {
        installed: Installed,
        path: [PathBuf; 1],
        reads: AtomicUsize,
    }

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("secant-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Folder { installed: Installed::new(), path: [path], reads: AtomicUsize::new(0) }
        }

        fn at(&self, file: &str) -> PathBuf {
            self.path[0].join(file)
        }

        /// Fonts without the system's.
        fn read(&self) -> FontContext {
            use parley::fontique::{Collection, CollectionOptions, SourceCache};
            self.reads.fetch_add(1, Ordering::Relaxed);
            let mut collection = Collection::new(CollectionOptions { shared: false, system_fonts: false });
            collection.load_fonts_from_paths(&self.path);
            FontContext { collection, source_cache: SourceCache::default() }
        }

        fn fonts(&self) -> FontContext {
            self.installed.get(Some(&self.path), || self.read())
        }

        /// The families the next to ask has, and that it takes one reading
        /// for it, and the one after it none.
        #[track_caller]
        fn changed_to(&self, families: &[&str]) {
            let before = self.reads.load(Ordering::Relaxed);
            for _ in 0..2 {
                let mut names: Vec<String> = self.fonts().collection.family_names().map(str::to_string).collect();
                names.sort();
                assert_eq!(names, families);
            }
            assert_eq!(self.reads.load(Ordering::Relaxed), before + 1, "read once");
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path[0]);
        }
    }

    /// A system font under a name as long as its own.
    fn font(name: &str) -> Vec<u8> {
        let mut font = fs::read("/System/Library/Fonts/Supplemental/Luminari.ttf").expect("on every Mac");
        let wide = |name: &str| name.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
        for (old, new) in [("Luminari".into(), name.into()), (wide("Luminari"), wide(name))] {
            for at in 0..font.len() - old.len() {
                if font[at..].starts_with(&old) {
                    font[at..at + new.len()].copy_from_slice(&new);
                }
            }
        }
        font
    }

    #[test]
    fn a_font_added_replaced_and_removed_is_noticed_without_being_told() {
        let folder = Folder::new("changes");
        folder.changed_to(&[]);
        fs::write(folder.at("one.ttf"), font("Tryouts1")).unwrap();
        folder.changed_to(&["Tryouts1"]);
        fs::create_dir(folder.at("more")).unwrap();
        fs::write(folder.at("more/two.ttf"), font("Tryouts2")).unwrap();
        folder.changed_to(&["Tryouts1", "Tryouts2"]);

        // Written over in place, as long as before and dated as before.
        let written = fs::metadata(folder.at("one.ttf")).unwrap();
        fs::write(folder.at("one.ttf"), font("Tryouts3")).unwrap();
        fs::File::options().write(true).open(folder.at("one.ttf")).unwrap().set_modified(written.modified().unwrap()).unwrap();
        let now = fs::metadata(folder.at("one.ttf")).unwrap();
        assert_eq!((now.len(), now.modified().unwrap()), (written.len(), written.modified().unwrap()));
        folder.changed_to(&["Tryouts2", "Tryouts3"]);

        // Another file put in its place.
        fs::write(folder.at("new"), font("Tryouts4")).unwrap();
        fs::rename(folder.at("new"), folder.at("more/two.ttf")).unwrap();
        folder.changed_to(&["Tryouts3", "Tryouts4"]);

        fs::remove_file(folder.at("one.ttf")).unwrap();
        folder.changed_to(&["Tryouts4"]);
        fs::remove_dir_all(&folder.path[0]).unwrap();
        folder.changed_to(&[]);
    }

    #[test]
    fn without_every_sign_each_ui_reads_for_itself() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("unread");
        folder.changed_to(&[]);
        let closed = folder.at("closed");
        fs::create_dir(&closed).unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0)).unwrap();
        for _ in 0..3 {
            folder.fonts();
        }
        assert_eq!(folder.reads.load(Ordering::Relaxed), 4, "a folder that cannot be looked into");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        folder.changed_to(&[]);
        for _ in 0..3 {
            folder.installed.get(None, || folder.read());
        }
        assert_eq!(folder.reads.load(Ordering::Relaxed), 8, "folders that are not known");
    }

    #[test]
    fn two_that_ask_at_once_after_a_change_read_once() {
        let folder = Folder::new("at-once");
        folder.changed_to(&[]);
        for n in 1..=5 {
            let name = format!("Tryouts{n}");
            fs::write(folder.at("one.ttf"), font(&name)).unwrap();
            let start = Barrier::new(2);
            let ask = || {
                start.wait();
                assert!(folder.fonts().collection.family_id(&name).is_some());
            };
            std::thread::scope(|s| [(); 2].map(|_| s.spawn(ask)).map(|asking| asking.join().unwrap()));
            assert_eq!(folder.reads.load(Ordering::Relaxed), 1 + n);
        }
    }

    #[test]
    fn whoever_asks_during_a_reading_waits_for_it() {
        let (folder, reading) = (Folder::new("waits"), Barrier::new(2));
        std::thread::scope(|s| {
            s.spawn(|| {
                folder.installed.get(Some(&folder.path), || {
                    reading.wait();
                    // Long enough for the other to ask.
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    folder.read()
                })
            });
            reading.wait();
            folder.fonts();
        });
        assert_eq!(folder.reads.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_change_while_reading_is_read_by_the_next_to_ask() {
        let folder = Folder::new("meanwhile");
        let mut missed = folder.installed.get(Some(&folder.path), || {
            let fonts = folder.read();
            fs::write(folder.at("one.ttf"), font("Tryouts1")).unwrap();
            fonts
        });
        assert_eq!(missed.collection.family_id("Tryouts1"), None);
        folder.changed_to(&["Tryouts1"]);
    }

    #[test]
    fn a_reading_that_panics_is_tried_again() {
        let folder = Folder::new("panics");
        let bad = std::panic::AssertUnwindSafe(|| folder.installed.get(Some(&folder.path), || panic!("a bad font")));
        assert!(std::panic::catch_unwind(bad).is_err());
        folder.changed_to(&[]);
    }

    #[test]
    fn a_persons_own_fonts_and_the_macs_are_looked_at() {
        let folders = folders().unwrap();
        for folder in [std::env::home_dir().unwrap().join("Library/Fonts"), "/Library/Fonts".into()] {
            assert!(folders.contains(&folder), "{folder:?} in {folders:?}");
        }
        assert!(!folders.iter().any(|folder| folder.starts_with("/System")));
    }

    #[test]
    fn every_ui_starts_from_one_reading() {
        let _shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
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
    fn being_told_of_a_change_is_enough() {
        let _shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let before = reading(&mut TextSystem::default().fonts);
        let center = CFNotificationCenter::local_center().unwrap();
        // SAFETY: CoreText's own notification, with nothing attached.
        unsafe { center.post_notification(Some(kCTFontManagerRegisteredFontsChangedNotification), std::ptr::null(), None, true) };
        let after = reading(&mut TextSystem::default().fonts);
        assert_ne!(before, after);
        assert_eq!(after, reading(&mut TextSystem::default().fonts));
    }

    #[test]
    fn what_one_ui_registers_is_its_own() {
        use parley::fontique::{Blob, FontInfoOverride, GenericFamily};
        let _shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let font = fs::read("/System/Library/Fonts/SFNSMono.ttf").expect("on every Mac");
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
