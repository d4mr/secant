//! How to use Secant, one subject at a time. Every example here is compiled
//! and run by `cargo test --doc`. The ones marked `live` also run on the
//! page at <https://tangent.place/secant/framework/>, which is made from
//! these files and the comments on the code.

#[doc = include_str!("../docs/guide/first-view.md")]
pub mod first_view {}
#[doc = include_str!("../docs/guide/views.md")]
pub mod views {}
#[doc = include_str!("../docs/guide/state.md")]
pub mod state {}
#[doc = include_str!("../docs/guide/layout.md")]
pub mod layout {}
#[doc = include_str!("../docs/guide/text.md")]
pub mod text {}
#[doc = include_str!("../docs/guide/color.md")]
pub mod color {}
#[doc = include_str!("../docs/guide/paint.md")]
pub mod paint {}
#[doc = include_str!("../docs/guide/motion.md")]
pub mod motion {}
#[doc = include_str!("../docs/guide/input.md")]
pub mod input {}
#[doc = include_str!("../docs/guide/touch.md")]
pub mod touch {}
#[doc = include_str!("../docs/guide/lists.md")]
pub mod lists {}
#[doc = include_str!("../docs/guide/drag.md")]
pub mod drag {}
#[doc = include_str!("../docs/guide/layers.md")]
pub mod layers {}
#[doc = include_str!("../docs/guide/tasks.md")]
pub mod tasks {}
#[doc = include_str!("../docs/guide/hosting.md")]
pub mod hosting {}
#[doc = include_str!("../docs/guide/rebuilds.md")]
pub mod rebuilds {}
#[doc = include_str!("../docs/guide/hot-reload.md")]
pub mod hot_reload {}
#[doc = include_str!("../docs/guide/testing.md")]
pub mod testing {}
#[doc = include_str!("../docs/guide/accessibility.md")]
pub mod accessibility {}

/// The README's examples, compiled with the guide's.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub mod readme {}
