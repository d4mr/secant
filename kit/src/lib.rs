//! Secant Kit: the opinionated half of Secant.
//!
//! Core Secant (the crate one directory up) is mechanism: a tree, named
//! state, layout, input, text, color math, ink solving, and a renderer whose
//! capabilities take plain numbers (a blur radius, a gradient's stops, a
//! shadow's offset). It has no taste of its own beyond the theme's roles.
//!
//! The kit is taste: which blur, which tint, which rim, which shadows, at
//! which lightness, for which theme. Everything here is built from core's
//! public API only, so anything the kit does an app could do itself; when
//! the kit needed something core did not offer, core's API was fixed rather
//! than reached around.
//!
//! * [`Material`]: glass. `System` cuts through to the host's own blur
//!   (NSVisualEffectView on macOS) and adds a tint and a rim; `Thin`,
//!   `Regular`, `Thick` and `Deep` are Secant's own backdrop glass.
//! * [`Kit::elevation`]: layered shadows under one light, tinted by the
//!   surface they fall on, with lift and rim doing more of the work in dark
//!   themes.
//! * [`Finish`]: sheen (flat, a glow of light; the default for primary
//!   buttons), matte, and candy (glossy at a [`Gloss`] of subtle, regular or
//!   lush; opt-in) bodies for controls, derived from the theme seed.
//! * Components: [`button`], [`text_field`], [`list_row`], [`segmented`],
//!   [`toggle`], [`checkbox`], [`card`], [`panel`], [`divider`], the
//!   expanding [`notice`], and small parts: [`icon_button`], [`tab_item`],
//!   [`menu`], [`tooltip`], [`toast`], [`badge`], [`keycaps`], [`progress`],
//!   [`spinner`], [`scroll_thumb`].
//! * Resting controls live in their surface ([`in_surface`]: a wash and a
//!   hairline); depth and gloss are for what floats above it.
//!
//! Legibility is never hoped for: each material declares the band of
//! lightness it can show over any backdrop, and core solves inks against
//! that whole band. `tests/legibility.rs` sweeps every material in light and
//! dark across 14,400 themes.
//!
//! A glass panel holding an elevated candy button:
//!
//! ```
//! use secant::prelude::*;
//! use secant_kit::prelude::*;
//!
//! fn sheet(cx: &mut Cx) -> El {
//!     panel(cx, Material::Regular).padding(20.0).gap(12.0).children([
//!         text("Glass").font_size(17.0).weight(700.0),
//!         button(cx, "Continue").primary().finish(Finish::CANDY).elevation(2).on_press(|_| {}).into(),
//!     ])
//! }
//!
//! let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.26, 0.7, 275.0), appearance: Appearance::Dark }, sheet);
//! ui.frame(320.0, 160.0, 0.0);
//! assert!(ui.find_label("Continue").is_some());
//! assert!(ui.diagnostics().is_empty());
//! ```

/// The README's examples, compiled with the crate's.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

pub mod behave;
pub mod chrome;
mod components;
mod elevation;
mod finish;
mod keys;
mod material;
mod notice;
mod parts;

pub use components::{
    Button, ListRow, Size, TextField, Variant, button, card, checkbox, divider, list_row, panel, segmented, text_field, toggle,
};
pub use keys::{keycaps, shortcut};
pub use notice::{GRACE as NOTICE_GRACE, NOTICE_GROUP, Notice, OPEN_HEIGHT as NOTICE_OPEN_HEIGHT, PILL_HEIGHT as NOTICE_PILL_HEIGHT, notice};
pub use parts::{Menu, SPINNER_PERIOD, TabItem, badge, icon_button, menu, progress, scroll_thumb, spinner, tab_item, toast, tooltip, tooltip_with_keys};
pub use elevation::{elevation_shadows, floating_shadows, lifted};
pub use finish::{DRIFT_PERIOD, Finish, Gloss, Wash, drift, drift_hue, in_surface, wash};
pub use material::{FrostFallback, Material, host_band};

use secant::prelude::*;
use secant::theme::Theme;

/// Anything that knows the theme: a view's [`Cx`], or a [`Theme`] itself
/// (for tests and audits that never build a tree).
pub trait Themed {
    fn kit_theme(&self) -> &Theme;

    /// Whether a drag is on. A view building with this builds again when
    /// one starts or ends; a bare theme cannot tell and says no.
    fn drag_live(&self) -> bool {
        false
    }

    /// Whether glass surfaces should use a high-opacity frost fallback
    /// because live page capture behind glass is unavailable.
    fn frost_fallback(&self) -> bool {
        false
    }

    /// Scroll state of a named scroll container from the previous layout, if any.
    fn scroll_state(&self, _target: &str) -> Option<secant::ScrollState> {
        None
    }
}

impl Themed for Cx<'_> {
    fn kit_theme(&self) -> &Theme {
        self.theme()
    }

    fn drag_live(&self) -> bool {
        self.drag_source().is_some()
    }

    fn frost_fallback(&self) -> bool {
        self.read::<FrostFallback>().0
    }

    fn scroll_state(&self, target: &str) -> Option<secant::ScrollState> {
        Cx::scroll_state(self, target)
    }
}

impl Themed for Theme {
    fn kit_theme(&self) -> &Theme {
        self
    }
}

/// The kit's looks, as builder methods on any element.
pub trait Kit: Sized {
    /// Make this element a sheet of `material`.
    fn material(self, cx: &impl Themed, material: Material) -> El;
    /// Lift this element `level` steps (0 to 5) toward the light. This sets
    /// the element's shadows and edge; a finished control takes its height
    /// through [`Kit::finish_elevated`] instead, so its gloss survives.
    fn elevation(self, cx: &impl Themed, level: u8) -> El;
    /// Float this panel `level` steps (0 to 5) over arbitrary host or web
    /// content (pure black to pure white). Uses true black shadows with a
    /// crisp outer contour and an all-around light inner rim in dark mode so
    /// panel edges never disappear into dark pages.
    fn floating(self, cx: &impl Themed, level: u8) -> El;
    /// Give this element a candy or matte body of `base` color. The finish
    /// owns the element's shadows and edge in every state.
    fn finish(self, cx: &impl Themed, finish: Finish, base: Oklch) -> El;
    /// A finish raised `level` steps (0 to 4): the elevation shadows sit
    /// under the finish's own, rise a step on hover and settle a step when
    /// pressed.
    fn finish_elevated(self, cx: &impl Themed, finish: Finish, base: Oklch, level: u8) -> El;
}

impl Kit for El {
    fn material(self, cx: &impl Themed, material: Material) -> El {
        material::apply(self, cx.kit_theme(), material, cx.frost_fallback())
    }

    fn elevation(self, cx: &impl Themed, level: u8) -> El {
        elevation::apply(self, cx.kit_theme(), level)
    }

    fn floating(self, cx: &impl Themed, level: u8) -> El {
        elevation::apply_floating(self, cx.kit_theme(), level)
    }

    fn finish(self, cx: &impl Themed, finish: Finish, base: Oklch) -> El {
        finish::apply(self, cx.kit_theme(), finish, base, 0)
    }

    fn finish_elevated(self, cx: &impl Themed, finish: Finish, base: Oklch, level: u8) -> El {
        finish::apply(self, cx.kit_theme(), finish, base, level)
    }
}

pub mod prelude {
    pub use crate::{
        Button, Finish, Gloss, Kit, ListRow, Material, Menu, NOTICE_GROUP, Notice, Size, TabItem, TextField, Themed, Variant, badge, button,
        card, checkbox, divider, icon_button, keycaps, list_row, menu, notice, panel, progress, scroll_thumb, segmented, spinner,
        tab_item, text_field, toast, toggle, tooltip,
    };
}
