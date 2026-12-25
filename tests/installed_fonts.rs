//! A new `Ui` has the fonts that were added since the last one was made, and
//! not the ones removed.
//!
//! `harness = false`: CoreText tells of changes from the main run loop.

#[cfg(target_os = "macos")]
fn main() {
    use std::time::{Duration, Instant};

    use core_foundation::base::TCFType;
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
    use core_foundation::url::{CFURL, CFURLRef};
    use secant::prelude::*;

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerRegisterFontsForURL(url: CFURLRef, scope: u32, error: *mut std::ffi::c_void) -> bool;
        fn CTFontManagerUnregisterFontsForURL(url: CFURLRef, scope: u32, error: *mut std::ffi::c_void) -> bool;
    }
    /// For this process only: nothing is installed.
    const PROCESS: u32 = 1;
    const NAME: &str = "Tryouts1";

    fn new_ui_has_it() -> bool {
        let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
        Ui::new(theme, |_| el()).set_system_font(&[NAME]).is_ok()
    }
    /// Turn the run loop, as an app does, until a new `Ui` has the font or not.
    fn wait_for(has: bool) -> bool {
        let start = Instant::now();
        while new_ui_has_it() != has {
            if start.elapsed() > Duration::from_secs(20) {
                return false;
            }
            // SAFETY: a constant of CoreFoundation's.
            CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, Duration::from_millis(20), true);
        }
        true
    }

    // A system font under a name of the same length that nothing else has.
    let mut font = std::fs::read("/System/Library/Fonts/Supplemental/Luminari.ttf").expect("on every Mac");
    for wide in [false, true] {
        let spell = |name: &str| if wide { name.encode_utf16().flat_map(u16::to_be_bytes).collect() } else { name.as_bytes().to_vec() };
        let (old, new) = (spell("Luminari"), spell(NAME));
        for at in 0..font.len() - old.len() {
            if font[at..].starts_with(&old) {
                font[at..at + new.len()].copy_from_slice(&new);
            }
        }
    }
    let path = std::env::temp_dir().join(format!("secant-installed-fonts-{}.ttf", std::process::id()));
    std::fs::write(&path, font).unwrap();
    let url = CFURL::from_path(&path, false).unwrap();

    let before = new_ui_has_it();
    // SAFETY: the URL is alive, and no error is asked for.
    let added = unsafe { CTFontManagerRegisterFontsForURL(url.as_concrete_TypeRef(), PROCESS, std::ptr::null_mut()) };
    let seen = wait_for(true);
    // SAFETY: as above.
    let removed = unsafe { CTFontManagerUnregisterFontsForURL(url.as_concrete_TypeRef(), PROCESS, std::ptr::null_mut()) };
    let gone = wait_for(false);
    std::fs::remove_file(&path).unwrap();

    assert!(!before && added, "a font that was not there is added");
    assert!(seen, "a new Ui has the added font");
    assert!(removed && gone, "a new Ui no longer has it once removed");
    println!("installed_fonts: ok");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
