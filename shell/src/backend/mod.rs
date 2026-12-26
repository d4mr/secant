//! Backends. Each platform module implements [`crate::Backend`]; add a
//! module and an arm in [`platform`] for a new one.

pub(crate) mod headless;
#[cfg(target_os = "macos")]
mod guides;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod spelling;
#[cfg(target_os = "macos")]
pub(crate) use macos::screen_locked;

use crate::Backend;

/// The windowing backend for this platform.
pub(crate) fn platform() -> Result<Box<dyn Backend>, String> {
    #[cfg(target_os = "macos")]
    {
        Ok(Box::new(macos::MacBackend))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("secant-shell has no window backend for this platform yet. Run with `.headless()` \
             (or SECANT_SHELL=headless), or add a backend in shell/src/backend/."
            .into())
    }
}
