//! A crate between the program and Secant.
use std::sync::atomic::{AtomicU32, Ordering};

use secant::prelude::*;

static BUILT: AtomicU32 = AtomicU32::new(100);

pub fn banner() -> El {
    text(format!("banner one, built more than {}", BUILT.fetch_add(1, Ordering::Relaxed).min(100)))
}
