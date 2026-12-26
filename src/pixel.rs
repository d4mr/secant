//! Device-pixel rules: where edges, strokes and text land on the pixel grid.
//!
//! Everything in Secant is laid out in logical points; the target has
//! `scale` device pixels per point (1, 1.25, 1.5, 2, 3...). The renderer
//! applies these rules to every primitive whose transform is a pure move
//! (translation only). Under rotation or scale nothing snaps: a turning
//! card would otherwise shimmer as its edges jump between pixels.
//!
//! - **Rect edges** ([`snap_rect`]): each edge rounds to the nearest device
//!   pixel boundary independently (not origin + rounded size), so two rects
//!   that share an edge in points share it in pixels: no seam, no overlap,
//!   at any scale. Clip rects snap the same way. A side shorter than a
//!   device pixel is one pixel or none by its length alone (half a pixel is
//!   none), never by where it is: of a list's thin lines, all show.
//! - **Stroke widths** ([`snap_stroke`]): a border's width rounds to whole
//!   device pixels, never below one, so a 1 pt border is 1 px at 1x, 1 px
//!   at 1.25x, 1 px at 1.5x, 2 px at 2x and 3 px at 3x.
//!   `hairline()` borders are always exactly one device pixel.
//! - **Midpoints** ([`round_half_toward_zero`]): a value exactly halfway
//!   between two device pixels rounds toward zero, for edges and strokes
//!   alike: a 1 pt line at 1.5x is one pixel, not two.
//! - **Icons**: edge by edge like rects, so an icon drawn to meet a box
//!   does, at any scale.
//! - **Text** ([`glyph_origin`]): the baseline rounds to a whole device
//!   pixel; the horizontal origin keeps a quarter-pixel phase (glyphs are
//!   rasterized at four horizontal subpixel positions) so spacing stays
//!   even while stems stay sharp.
//!
//! ## Coverage (the quad SDF)
//!
//! Every quad kind evaluates one signed distance `d` (negative inside) to
//! a rounded rect: per-corner radii, round or squircle corners (the
//! squircle uses a superellipse corner whose curve starts 1.6x the radius
//! from the corner, like Apple's continuous corners). Coverage is
//! `clamp(0.5 - d * aa, 0, 1)` with `aa = scale * sqrt(|det(xf)|)`: a
//! one-device-pixel linear ramp centred on the true edge, so a snapped
//! edge is fully on one side and fully off the other, and an unsnapped
//! (moving or transformed) edge gets its exact fractional coverage. The
//! instance is expanded by one device pixel on every side so the ramp is
//! never cut off. Borders are the outer shape minus the inner shape, each
//! with the same ramp, so a snapped 1 px border is one solid pixel row.

/// Snap `rect` (x, y, w, h in points) whose final position is offset by
/// `offset` (the translation it is drawn under) to device pixels at
/// `scale`. Returns the snapped rect in the same space as `rect`.
///
/// ```
/// use secant::pixel::snap_rect;
/// // At 1.5x, x = 10.2 pt is 15.3 px: the edge goes to 15 px = 10 pt.
/// let r = snap_rect([10.2, 0.0, 20.0, 10.0], [0.0, 0.0], 1.5);
/// assert_eq!(r[0] * 1.5, 15.0);
/// assert_eq!((r[0] + r[2]) * 1.5, 45.0); // 30.2 pt * 1.5 = 45.3 px
/// ```
pub fn snap_rect(rect: [f32; 4], offset: [f32; 2], scale: f32) -> [f32; 4] {
    if !(scale.is_finite() && scale > 0.0 && rect.iter().all(|v| v.is_finite())) {
        return rect;
    }
    let [tx, ty] = offset;
    let round = |v: f32, t: f32| round_half_toward_zero((v + t) * scale) / scale - t;
    let side = |from: f32, length: f32, t: f32| {
        if length * scale < 1.0 { round(length, 0.0).max(0.0) } else { round(from + length, t) - round(from, t) }
    };
    [round(rect[0], tx), round(rect[1], ty), side(rect[0], rect[2], tx), side(rect[1], rect[3], ty)]
}

/// A stroke `width` in points snapped to whole device pixels (at least one
/// when the width is positive), returned in points.
///
/// ```
/// use secant::pixel::snap_stroke;
/// assert_eq!(snap_stroke(1.0, 1.25) * 1.25, 1.0);
/// assert_eq!(snap_stroke(1.0, 1.5) * 1.5, 1.0);
/// assert_eq!(snap_stroke(1.5, 1.5) * 1.5, 2.0);
/// assert_eq!(snap_stroke(0.2, 2.0) * 2.0, 1.0);
/// assert_eq!(snap_stroke(0.0, 2.0), 0.0);
/// ```
pub fn snap_stroke(width: f32, scale: f32) -> f32 {
    if !(width.is_finite() && width > 0.0 && scale.is_finite() && scale > 0.0) {
        return 0.0f32.max(if width.is_finite() { width } else { 0.0 });
    }
    round_half_toward_zero(width * scale).max(1.0) / scale
}

/// Round to the nearest whole number, with an exact half going toward zero
/// (2.5 to 2, -2.5 to -2). Every other value rounds as `f32::round` does.
///
/// ```
/// use secant::pixel::round_half_toward_zero;
/// assert_eq!(round_half_toward_zero(2.5), 2.0);
/// assert_eq!(round_half_toward_zero(-2.5), -2.0);
/// assert_eq!(round_half_toward_zero(2.51), 3.0);
/// assert_eq!(round_half_toward_zero(0.3), 0.0);
/// ```
pub fn round_half_toward_zero(value: f32) -> f32 {
    (value.abs() - 0.5).ceil().copysign(value)
}

/// Where a glyph whose origin is at (`x`, `y`) points lands at `scale`:
/// `(whole_x, phase, baseline)` with `whole_x` and `baseline` in whole
/// device pixels and `phase` the quarter-pixel bin (0..=3) it is
/// rasterized at.
///
/// ```
/// use secant::pixel::glyph_origin;
/// assert_eq!(glyph_origin(10.3, 20.4, 2.0), (20.0, 2, 41.0));
/// ```
pub fn glyph_origin(x: f32, y: f32, scale: f32) -> (f32, u8, f32) {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let device_x = finite(x * scale);
    let baseline = finite(y * scale).round();
    let whole = device_x.floor();
    let bin = ((device_x - whole) * SUBPIXEL_BINS).floor().clamp(0.0, SUBPIXEL_BINS - 1.0);
    (whole, bin as u8, baseline)
}

/// Horizontal subpixel positions a glyph is rasterized at.
pub(crate) const SUBPIXEL_BINS: f32 = 4.0;
