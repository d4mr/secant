//! Glass.
//!
//! Every material is one recipe over core capabilities: what is behind is
//! blurred and saturated, its lightness squeezed into a band the theme's
//! inks can rely on, then a tint of the theme's own surface is laid over it,
//! a specular rim (a one-device-pixel gradient hairline, lit from above)
//! traces the edge, and a little grain keeps large panes from looking like
//! plastic. `System` leaves the blur to the host: it cuts a hole through
//! Secant to the host's NSVisualEffectView and adds only tint and rim.

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

/// Provided by a host when live page capture behind glass is unavailable
/// (content the system will not let it read back, say).
/// Glass panels switch to a high-opacity frosted acrylic backing so sharp
/// unblurred page content does not bleed through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrostFallback(pub bool);

/// A sheet of glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// The host's own blur (NSVisualEffectView behind a transparent layer),
    /// with Secant's tint and rim on top. The host should declare the band
    /// of lightness its blur shows with `Ui::set_host_backdrop`; see
    /// [`host_band`].
    System,
    /// Barely there: a light blur, the backdrop's color mostly kept.
    Thin,
    /// The default pane.
    Regular,
    /// Heavy frosting: backdrop shapes are gone, only their color stays.
    Thick,
    /// Thick glass tinted deep with the theme's hue: for frames and
    /// sidebars that should read as the app's own color.
    Deep,
}

impl Material {
    pub const ALL: [Material; 5] = [Material::System, Material::Thin, Material::Regular, Material::Thick, Material::Deep];

    /// Its name in lower case.
    pub fn name(self) -> &'static str {
        match self {
            Material::System => "system",
            Material::Thin => "thin",
            Material::Regular => "regular",
            Material::Thick => "thick",
            Material::Deep => "deep",
        }
    }

    /// The one with this name.
    pub fn from_name(name: &str) -> Option<Material> {
        Material::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// The band of lightness a host's behind-window blur shows, for
/// `Ui::set_host_backdrop`: NSVisualEffectView's dark materials stay in
/// roughly L 0.08–0.50 over any desktop, the light ones in 0.62–1.0.
pub fn host_band(dark: bool) -> (f32, f32) {
    if dark { (0.08, 0.50) } else { (0.62, 1.0) }
}

struct Recipe {
    blur: f32,
    saturation: f32,
    /// The backdrop's lightness is squeezed into this band.
    band: (f32, f32),
    refraction: f32,
    tint: Oklch,
    tint_alpha: f32,
    /// `.grain()` darkens in proportion to the surface, so dark glass needs
    /// ~5x light glass's amount to keep the same tooth above the 8-bit floor.
    grain: f32,
}

fn recipe(theme: &Theme, material: Material) -> Recipe {
    let seed = theme.seed();
    let h = seed.h_deg;
    let surface = theme.surface;
    // The tint is the theme's surface, a touch more colorful than the
    // opaque one so the glass reads as the app's color, not grey.
    let c = |l: f32, more: f32| (surface.c * more).min(0.85 * secant::color::gamut_max_chroma(l, h));
    if theme.dark {
        let tint = |l: f32, more: f32| Oklch::new(l, c(l, more), h);
        match material {
            Material::System => Recipe {
                blur: 0.0,
                saturation: 1.0,
                band: (0.0, 1.0),
                refraction: 0.0,
                tint: tint(0.15, 1.2),
                tint_alpha: 0.40,
                grain: 0.0,
            },
            Material::Thin => Recipe {
                blur: 8.0,
                saturation: 1.6,
                band: (0.10, 0.70),
                refraction: 0.0,
                tint: tint(0.16, 1.0),
                tint_alpha: 0.18,
                grain: 0.10,
            },
            Material::Regular => Recipe {
                blur: 22.0,
                saturation: 1.2,
                band: (0.10, 0.76),
                refraction: 2.0,
                tint: tint(0.17, 1.1),
                tint_alpha: 0.50,
                grain: 0.10,
            },
            Material::Thick => {
                // Follow the Space's dark depth, so a near-black Space keeps
                // dark popovers, within a floor that stands out from a #000 web
                // page together with `floating_rim`.
                let floor_l = (surface.l + 0.01).clamp(0.14, 0.18);
                let thick_l = (surface.l + 0.03).clamp(0.18, 0.24);
                Recipe {
                    blur: 46.0,
                    saturation: 1.1,
                    band: (floor_l, 0.72),
                    refraction: 3.0,
                    tint: tint(thick_l, 1.2),
                    tint_alpha: 0.76,
                    grain: 0.11,
                }
            }
            Material::Deep => Recipe {
                blur: 48.0,
                saturation: 2.0,
                band: (0.06, 0.50),
                refraction: 4.0,
                tint: tint(0.13, 2.2),
                tint_alpha: 0.55,
                grain: 0.12,
            },
        }
    } else {
        let tint = |l: f32, more: f32| Oklch::new(l, c(l, more).min(0.03), h);
        match material {
            Material::System => Recipe {
                blur: 0.0,
                saturation: 1.0,
                band: (0.0, 1.0),
                refraction: 0.0,
                tint: tint(0.97, 0.6),
                tint_alpha: 0.35,
                grain: 0.0,
            },
            Material::Thin => Recipe {
                blur: 10.0,
                saturation: 1.7,
                band: (0.71, 1.0),
                refraction: 0.0,
                tint: tint(0.98, 0.5),
                tint_alpha: 0.12,
                grain: 0.015,
            },
            Material::Regular => Recipe {
                blur: 22.0,
                saturation: 1.6,
                band: (0.66, 1.0),
                refraction: 2.0,
                tint: tint(0.975, 0.6),
                tint_alpha: 0.52,
                grain: 0.02,
            },
            Material::Thick => Recipe {
                blur: 36.0,
                saturation: 1.7,
                band: (0.72, 1.0),
                refraction: 3.0,
                tint: tint(0.97, 0.7),
                tint_alpha: 0.80,
                grain: 0.02,
            },
            Material::Deep => Recipe {
                blur: 48.0,
                saturation: 1.9,
                band: (0.66, 0.98),
                refraction: 4.0,
                tint: Oklch::new(0.90, c(0.90, 1.6).min(0.06), h),
                tint_alpha: 0.62,
                grain: 0.02,
            },
        }
    }
}

/// The specular rim: brightest along the top edge where the light hits,
/// fading down the sides. In dark themes the far (bottom) edge goes dark,
/// the thickness of the pane seen from above; in light ones it is a faint
/// shade.
pub(crate) fn rim(dark: bool, strength: f32) -> Gradient {
    if dark {
        Gradient::vertical()
            .stop(0.0, Paint::white(0.30 * strength))
            .stop(0.35, Paint::white(0.07 * strength))
            .stop(0.75, Paint::white(0.03 * strength))
            .stop(1.0, Paint::black(0.32 * strength.min(1.0)))
    } else {
        Gradient::vertical()
            .stop(0.0, Paint::white(0.95 * strength))
            .stop(0.4, Paint::white(0.45 * strength))
            .stop(1.0, Paint::black(0.07 * strength))
    }
}

pub(crate) fn apply(el: El, theme: &Theme, material: Material, frost_fallback: bool) -> El {
    let r = recipe(theme, material);
    let tint_alpha = if frost_fallback && material != Material::System {
        match material {
            Material::Thick => r.tint_alpha.max(0.96),
            _ => r.tint_alpha.max(0.94),
        }
    } else {
        r.tint_alpha
    };
    let tint = Paint::Raw(r.tint, tint_alpha);
    let el = match material {
        // The cut erases Secant down to the host's blur; the fill is the
        // tint laid over it.
        Material::System => el.cut().fill(tint),
        _ => el.backdrop(
            Backdrop::blur(r.blur)
                .saturate(r.saturation)
                .lightness(r.band.0, r.band.1)
                .refract(r.refraction)
                .tint(tint),
        ),
    };
    el.hairline(rim(theme.dark, 1.0)).border_place(BorderPlace::Inside).grain(r.grain)
}
