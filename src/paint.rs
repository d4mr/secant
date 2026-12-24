//! How an element is painted beyond one flat color: gradients, shadows,
//! backdrop effects, grain, corners, borders and transforms.
//!
//! These are capabilities with plain numeric parameters. Colors in them are
//! [`Paint`] roles like everywhere else, resolved against the theme and the
//! surface they sit on when the frame is painted, so a gradient stop can be
//! `Tok::Accent` and a shadow can be a deeper tone of what it falls on
//! ([`Paint::Shade`]). What a "glass" or a "level 2 elevation" is belongs to
//! a design system built on top (see `secant-kit`), not here.
//!
//! Every number and color here is animated by `.animate(spring)`.

use crate::color::Oklch;
use crate::theme::{Ink, Paint, Tok};

/// A smooth alpha ramp measured inward from one edge of a group. The
/// first `inset` points are transparent, the next `feather` points fade to
/// opaque. The group's contents are composited once, including overlaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpacityMask {
    pub(crate) edge: MaskEdge,
    pub(crate) inset: f32,
    pub(crate) feather: f32,
    pub(crate) strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MaskEdge { Top, Right, Bottom, Left }

impl OpacityMask {
    fn new(edge: MaskEdge, inset: f32, feather: f32) -> Self {
        Self { edge, inset: inset.max(0.0), feather: feather.max(0.0), strength: 1.0 }
    }

    /// Fade out at the bottom edge.
    pub fn bottom(inset: f32, feather: f32) -> Self { Self::new(MaskEdge::Bottom, inset, feather) }
    /// Fade out at the top edge.
    pub fn top(inset: f32, feather: f32) -> Self { Self::new(MaskEdge::Top, inset, feather) }
    /// Fade out at the left edge.
    pub fn left(inset: f32, feather: f32) -> Self { Self::new(MaskEdge::Left, inset, feather) }
    /// Fade out at the right edge.
    pub fn right(inset: f32, feather: f32) -> Self { Self::new(MaskEdge::Right, inset, feather) }

    /// Zero leaves the group intact. One (the default) hides the edge fully.
    pub fn strength(mut self, value: f32) -> Self {
        self.strength = value.clamp(0.0, 1.0);
        self
    }
}

/// Where a gradient's colors run, in the element's own box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientKind {
    /// Along a line through the box's center at a CSS angle: 0 runs toward
    /// the top, 90 toward the right, 180 toward the bottom. The line is as
    /// long as CSS makes it, so the first and last stops land on the corners.
    Linear { angle_deg: f32 },
    /// From one point to another, each a fraction of the box (`[0, 0]` is
    /// the top-left corner, `[1, 1]` the bottom-right).
    Between { from: [f32; 2], to: [f32; 2] },
    /// An ellipse around `center` with radii `radius`, both fractions of the
    /// box's width and height.
    Radial { center: [f32; 2], radius: [f32; 2] },
    /// Around `center` (fractions of the box), starting at a CSS angle and
    /// going clockwise.
    Conic { center: [f32; 2], angle_deg: f32 },
}

/// A gradient with any number of stops, interpolated in Oklab (with
/// premultiplied alpha, so a stop fading to clear does not go grey) and
/// dithered, so it does not band on an 8-bit target. Both can be changed:
/// [`Gradient::interpolation`], [`Gradient::undithered`].
///
/// ```
/// # use secant::prelude::*;
/// let sheen = Gradient::linear(180.0).stop(0.0, Tok::Raised).stop(1.0, Tok::Surface);
/// el().size(120.0, 40.0).fill(sheen);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    /// How the stops are mixed (and, for [`Interpolation::Gpui`], how a
    /// linear gradient's line is laid).
    pub interpolation: Interpolation,
    /// Dithered on an 8- or 10-bit target (the default), so a long ramp
    /// shows no bands. Off for a host that must reproduce another
    /// renderer's undithered pixels exactly.
    pub dither: bool,
    /// `(position, paint)`, in order. 0 is the start of the gradient line
    /// and 1 its end; a position may lie past either end (CSS allows it),
    /// so a slice of a longer gradient can be described exactly. More than
    /// 16 are ignored.
    pub stops: Vec<(f32, Paint)>,
}

/// Most stops a gradient carries to the GPU.
pub const MAX_STOPS: usize = 16;

impl Gradient {
    /// A linear gradient at a CSS angle (180 = top to bottom).
    pub fn linear(angle_deg: f32) -> Self {
        Gradient { kind: GradientKind::Linear { angle_deg }, interpolation: Interpolation::Oklab, dither: true, stops: Vec::new() }
    }

    /// Top to bottom.
    pub fn vertical() -> Self {
        Self::linear(180.0)
    }

    /// Left to right.
    pub fn horizontal() -> Self {
        Self::linear(90.0)
    }

    /// From one point to another, as fractions of the box.
    pub fn between(from: [f32; 2], to: [f32; 2]) -> Self {
        Gradient { kind: GradientKind::Between { from, to }, interpolation: Interpolation::Oklab, dither: true, stops: Vec::new() }
    }

    /// An ellipse around `center` with `radius`, fractions of the box.
    pub fn radial(center: [f32; 2], radius: [f32; 2]) -> Self {
        Gradient { kind: GradientKind::Radial { center, radius }, interpolation: Interpolation::Oklab, dither: true, stops: Vec::new() }
    }

    /// A sweep around `center` starting at a CSS angle.
    pub fn conic(center: [f32; 2], angle_deg: f32) -> Self {
        Gradient { kind: GradientKind::Conic { center, angle_deg }, interpolation: Interpolation::Oklab, dither: true, stops: Vec::new() }
    }

    /// Mix the stops another way (see [`Interpolation`]).
    pub fn interpolation(mut self, interpolation: Interpolation) -> Self {
        self.interpolation = interpolation;
        self
    }

    /// Do not dither this gradient: each pixel is the ramp's value rounded
    /// to the target's nearest level, as an undithered renderer draws it.
    /// A long, dark ramp may then band.
    pub fn undithered(mut self) -> Self {
        self.dither = false;
        self
    }

    /// Add a stop at `at`: 0 is the start of the line, 1 its end, and a
    /// position past either end is kept (the visible part of the line then
    /// shows only the colors between). A non-finite position is 0.
    pub fn stop(mut self, at: f32, paint: impl Into<Paint>) -> Self {
        self.stops.push((if at.is_finite() { at } else { 0.0 }, paint.into()));
        self
    }
}

/// How a gradient mixes its stops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Interpolation {
    /// Perceptual: Oklab from linear light, with premultiplied alpha, so a
    /// stop fading to clear does not go grey (CSS Color 4).
    #[default]
    Oklab,
    /// The pixels GPUI draws for an Oklab `linear_gradient`, for a surface
    /// shown beside GPUI's or moved from it: Oklab's matrices applied to the
    /// stops' *encoded* sRGB values with no transfer function, the four
    /// components (alpha included, not premultiplied) mixed linearly, and
    /// the result written without re-encoding. A linear gradient's line is
    /// the CSS angle's direction scaled to the box's aspect, with `t`
    /// measured along the box's longer axis. Not a perceptual mix.
    Gpui,
}

/// What fills a box or its border: one paint or a gradient.
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Paint(Paint),
    Gradient(Gradient),
}

impl Fill {
    pub const CLEAR: Fill = Fill::Paint(Paint::Clear);

    pub(crate) fn is_clear(&self) -> bool {
        matches!(self, Fill::Paint(Paint::Clear))
    }
}

impl From<Paint> for Fill {
    fn from(paint: Paint) -> Self {
        Fill::Paint(paint)
    }
}
impl From<Tok> for Fill {
    fn from(tok: Tok) -> Self {
        Fill::Paint(Paint::Tok(tok))
    }
}
impl From<Ink> for Fill {
    fn from(ink: Ink) -> Self {
        Fill::Paint(Paint::Ink(ink))
    }
}
impl From<Oklch> for Fill {
    fn from(color: Oklch) -> Self {
        Fill::Paint(Paint::Raw(color, 1.0))
    }
}
impl From<Gradient> for Fill {
    fn from(gradient: Gradient) -> Self {
        Fill::Gradient(gradient)
    }
}

/// A drop shadow or an inner shadow, CSS `box-shadow` style: an offset, a
/// blur, a spread and a color. Drawn analytically (the exact Gaussian blur
/// of the element's rounded shape, per-corner radii and squircles included),
/// so it costs no blur pass and has no banding or blockiness.
///
/// A drop shadow is knocked out under its own element: it never shows
/// through a translucent fill unless `.show_under()` asks for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    /// CSS blur radius: the Gaussian's standard deviation is half of it.
    pub blur: f32,
    pub spread: f32,
    pub paint: Paint,
    /// Drawn inside the shape (CSS `inset`) instead of around it.
    pub inset: bool,
    /// Drop shadows only: hide the shadow under the element's own shape.
    pub knockout: bool,
    /// How the blur's edge is computed.
    pub falloff: Falloff,
}

/// How a shadow's blurred edge is computed. Both are a Gaussian of the
/// same standard deviation (half the CSS blur); they differ in precision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Falloff {
    /// The exact rounded-rect Gaussian: erf to 1.5e-7 across, sixteen rows
    /// integrated down.
    #[default]
    Exact,
    /// The pixels GPUI draws for a shadow, for a surface shown beside
    /// GPUI's or moved from it: four rows integrated down and an erf
    /// approximation good to 5e-4 across, in device pixels. Drop shadows
    /// only. (GPUI's `blur_radius` is the deviation itself: 3 there is a
    /// blur of 6 here.)
    Gpui,
}

impl Shadow {
    /// A drop shadow `y` below the element, blurred by `blur`. Black at 25%
    /// until `.paint(..)` says otherwise.
    pub fn drop(y: f32, blur: f32) -> Self {
        Shadow { x: 0.0, y, blur, spread: 0.0, paint: Paint::black(0.25), inset: false, knockout: true, falloff: Falloff::Exact }
    }

    /// An inner shadow: dark where the shape's edge is `y` above, blurred by
    /// `blur`. With a light paint it is an inner glow or a highlight.
    pub fn inner(y: f32, blur: f32) -> Self {
        Shadow { x: 0.0, y, blur, spread: 0.0, paint: Paint::black(0.25), inset: true, knockout: false, falloff: Falloff::Exact }
    }

    /// Move the shadow sideways.
    pub fn x(mut self, x: f32) -> Self {
        self.x = x;
        self
    }

    /// Grow (or with a negative value, shrink) the shadow's shape.
    pub fn spread(mut self, spread: f32) -> Self {
        self.spread = spread;
        self
    }

    /// What the shadow is made of. [`Paint::Shade`] is a deeper tone of whatever
    /// it falls on.
    pub fn paint(mut self, paint: impl Into<Paint>) -> Self {
        self.paint = paint.into();
        self
    }

    /// Compute the blur's edge another way (see [`Falloff`]).
    pub fn falloff(mut self, falloff: Falloff) -> Self {
        self.falloff = falloff;
        self
    }

    /// Let a drop shadow show through the element's own translucent fill.
    pub fn show_under(mut self) -> Self {
        self.knockout = false;
        self
    }
}

/// What an element does to the pixels painted before it inside its shape:
/// blur them, lift or lower their saturation and brightness, squeeze their
/// lightness into a band, and lay a tint over the result. The element's own
/// fill, border and children are drawn on top.
///
/// Where nothing was painted underneath (an embedded, transparent target)
/// the result stays transparent, so the host's content keeps showing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop {
    /// CSS `blur()` radius in logical pixels: the Gaussian's standard
    /// deviation. 0 samples without blurring.
    pub blur: f32,
    /// Chroma multiplier in Oklab. 1 leaves color alone.
    pub saturation: f32,
    /// Oklab lightness multiplier, applied before `lightness`.
    pub brightness: f32,
    /// Oklab lightness remapped into this band: `[0, 1]` leaves it alone,
    /// `[0.1, 0.5]` squeezes any backdrop into a dark band ink can rely on.
    pub lightness: [f32; 2],
    /// Laid over the processed backdrop, under the element's fill.
    pub tint: Paint,
    /// How far, in logical pixels, the backdrop is pulled inward at the
    /// rim, like light bending through the curved edge of a glass slab. 0
    /// is a flat pane.
    pub refraction: f32,
}

impl Backdrop {
    /// Blur what is behind by this radius.
    pub fn blur(radius: f32) -> Self {
        Backdrop {
            blur: radius.max(0.0),
            saturation: 1.0,
            brightness: 1.0,
            lightness: [0.0, 1.0],
            tint: Paint::Clear,
            refraction: 0.0,
        }
    }

    /// How colorful what shows through is: 1 leaves it alone, 0 is grey.
    pub fn saturate(mut self, saturation: f32) -> Self {
        self.saturation = saturation.max(0.0);
        self
    }

    /// Multiply how bright what shows through is: 1 leaves it alone.
    pub fn brightness(mut self, brightness: f32) -> Self {
        self.brightness = brightness.max(0.0);
        self
    }

    /// Remap the backdrop's lightness into `[lo, hi]`.
    pub fn lightness(mut self, lo: f32, hi: f32) -> Self {
        self.lightness = [lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0)];
        self
    }

    /// Lay a color over what shows through.
    pub fn tint(mut self, paint: impl Into<Paint>) -> Self {
        self.tint = paint.into();
        self
    }

    /// Bend the backdrop at the rim by up to `px` logical pixels.
    pub fn refract(mut self, px: f32) -> Self {
        self.refraction = px.max(0.0);
        self
    }
}

/// The shape of a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerShape {
    /// A circular arc.
    #[default]
    Round,
    /// Continuous curvature: the edge eases into the corner with no visible
    /// joint, the way Apple's icons and controls are cut. A squircle corner
    /// of radius `r` reaches further along the edges than a round one, so it
    /// looks about as round from a distance.
    Squircle,
}

/// Where a border sits relative to the element's edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderPlace {
    /// Inside the box, over the fill (CSS's default).
    #[default]
    Inside,
    /// Straddling the edge.
    Center,
    /// Outside the box, around the fill.
    Outside,
}

/// A border: per-side widths (logical pixels, or one device pixel for a
/// hairline), a placement and a fill, which can be a gradient (a rim lit
/// from one side).
#[derive(Clone, Debug, PartialEq)]
pub struct Border {
    /// Top, right, bottom, left.
    pub widths: [f32; 4],
    /// Each non-zero side is exactly one device pixel wide, at any scale.
    pub hairline: bool,
    pub place: BorderPlace,
    pub fill: Fill,
}

/// A 2D transform about an origin, applied to the element and everything
/// inside it after layout. Layout, and the space taken, are untouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translate: [f32; 2],
    pub scale: [f32; 2],
    pub rotate_deg: f32,
    /// Fractions of the box: `[0.5, 0.5]` is the center.
    pub origin: [f32; 2],
}

impl Transform {
    pub const IDENTITY: Transform =
        Transform { translate: [0.0, 0.0], scale: [1.0, 1.0], rotate_deg: 0.0, origin: [0.5, 0.5] };

    pub fn is_identity(&self) -> bool {
        self.translate == [0.0, 0.0] && self.scale == [1.0, 1.0] && self.rotate_deg == 0.0
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// How an image fills its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Cover the whole box, cropping what overflows (CSS `object-fit: cover`).
    #[default]
    Cover,
    /// Show the whole image inside the box, letterboxed.
    Contain,
    /// Stretch to the box.
    Stretch,
}
