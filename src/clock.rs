//! The clock frames are timed with: the standard one, or the page's in a
//! browser (the `web` feature), where the standard one panics.

#[cfg(not(all(feature = "web", target_family = "wasm", target_os = "unknown")))]
pub(crate) use std::time::Instant;
#[cfg(all(feature = "web", target_family = "wasm", target_os = "unknown"))]
pub(crate) use web_time::Instant;
