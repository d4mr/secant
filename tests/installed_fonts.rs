//! A new `Ui` has the fonts the app registered with the system just before,
//! and not the ones it took back. The main run loop never turns here, so the
//! system tells no one of the change.
#![cfg(target_os = "macos")]

use core_foundation::base::TCFType;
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

/// Two made at once, on two threads.
fn new_uis_have_it() -> [bool; 2] {
    std::thread::scope(|s| [(); 2].map(|_| s.spawn(new_ui_has_it)).map(|made| made.join().unwrap()))
}

#[test]
fn a_new_ui_has_the_fonts_the_app_registered_just_before() {
    // A system font under a name of the same length that nothing else has.
    let mut font = std::fs::read("/System/Library/Fonts/Supplemental/Luminari.ttf").expect("on every Mac");
    let wide = |name: &str| name.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    for (old, new) in [("Luminari".into(), NAME.into()), (wide("Luminari"), wide(NAME))] {
        for at in 0..font.len() - old.len() {
            if font[at..].starts_with(&old) {
                font[at..at + new.len()].copy_from_slice(&new);
            }
        }
    }
    let path = std::env::temp_dir().join(format!("secant-installed-fonts-{}.ttf", std::process::id()));
    std::fs::write(&path, font).unwrap();
    let url = CFURL::from_path(&path, false).unwrap();

    let before = new_uis_have_it();
    // SAFETY: the URL is alive, and no error is asked for.
    let added = unsafe { CTFontManagerRegisterFontsForURL(url.as_concrete_TypeRef(), PROCESS, std::ptr::null_mut()) };
    let with = new_uis_have_it();
    // SAFETY: as above.
    let removed = unsafe { CTFontManagerUnregisterFontsForURL(url.as_concrete_TypeRef(), PROCESS, std::ptr::null_mut()) };
    let without = new_uis_have_it();
    std::fs::remove_file(&path).unwrap();

    assert!(added && removed);
    assert_eq!([before, with, without], [[false; 2], [true; 2], [false; 2]]);
}
