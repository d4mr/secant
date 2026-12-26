//! A Secant surface as a `UIView`.
//!
//! [`SecantView`] draws a [`secant::Ui`] with Metal at the display's rate
//! and stops completely when nothing moves. It is transparent where the
//! scene is, and lets touches through there, so an app keeps its own views
//! (web pages, a map) under it. Everything else the core wants from a host is
//! wired: every sample of every finger, the safe area, the keyboard's
//! height as it moves, light and dark, text size, the accessibility
//! settings, haptics, the pasteboard, and text input through the system's
//! own caret, loupe, handles, edit menu, autocorrection and dictation.
//!
//! ```ignore
//! #[unsafe(no_mangle)]
//! pub extern "C" fn my_app_view() -> *mut std::ffi::c_void {
//!     secant_ios::view(secant_ios::Options::new(theme, root).models(&models()))
//! }
//! ```
//!
//! ```swift
//! let view = Unmanaged<UIView>.fromOpaque(my_app_view()).takeRetainedValue()
//! ```
//!
//! See `ios/README.md` for the whole tour, `include/secant_ios.h` for what
//! Swift can call.

// The parts that need no UIKit, tested on any machine.
#[cfg(any(test, target_os = "ios"))]
mod casing;
#[cfg(any(test, target_os = "ios"))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod clock;
#[cfg(any(test, target_os = "ios"))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod fingers;
mod frames;
#[cfg(any(test, target_os = "ios"))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod geometry;
#[cfg(any(test, target_os = "ios"))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod glide;
#[cfg(any(test, target_os = "ios"))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod health;

pub use frames::{Percentiles, Report as FrameReport};

#[cfg(target_os = "ios")]
pub mod a11y;
#[cfg(target_os = "ios")]
mod facts;
#[cfg(target_os = "ios")]
mod ffi;
#[cfg(target_os = "ios")]
mod gestures;
#[cfg(target_os = "ios")]
mod haptics;
#[cfg(target_os = "ios")]
mod input;
#[cfg(target_os = "ios")]
mod keyboard;
#[cfg(target_os = "ios")]
mod keys;
#[cfg(target_os = "ios")]
mod log;
#[cfg(target_os = "ios")]
mod pasteboard;
#[cfg(target_os = "ios")]
mod places;
#[cfg(target_os = "ios")]
mod putting_away;
#[cfg(target_os = "ios")]
pub mod spelling;
#[cfg(target_os = "ios")]
mod text;
#[cfg(target_os = "ios")]
mod view;

#[cfg(target_os = "ios")]
pub use facts::Look;
#[cfg(target_os = "ios")]
pub use ffi::{prewarm, view, view_at};
#[cfg(target_os = "ios")]
pub use text::{EditAction, EditKind};
#[cfg(target_os = "ios")]
pub use view::{Access, Options, SecantView};
