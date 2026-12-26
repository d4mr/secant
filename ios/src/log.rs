//! What the host has to say: errors in the system's log, where Console and
//! `log stream --predicate 'subsystem == "dev.secant"'` show them on a phone
//! too, and signposts around frames and touches for Instruments.

use std::ffi::{CString, c_char};

unsafe extern "C" {
    fn secant_ios_say(message: *const c_char);
    safe fn secant_ios_frame_begin();
    safe fn secant_ios_frame_end(drawn: bool);
    safe fn secant_ios_frame_skipped();
    safe fn secant_ios_touch(late: f64);
}

/// Something failed, and the view goes on.
pub(crate) fn error(message: &str) {
    let line = CString::new(message.replace('\0', " ")).unwrap_or_default();
    // SAFETY: a terminated string, copied during the call.
    unsafe { secant_ios_say(line.as_ptr()) };
}

pub(crate) fn frame_begins() {
    secant_ios_frame_begin();
}

pub(crate) fn frame_ends(drawn: bool) {
    secant_ios_frame_end(drawn);
}

pub(crate) fn frame_skipped() {
    secant_ios_frame_skipped();
}

/// A touch reached its handler this many seconds after the hardware saw it.
pub(crate) fn touch(late: f64) {
    secant_ios_touch(late);
}
