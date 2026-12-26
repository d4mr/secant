//! A look, resolved against the theme into plain numbers so springs can
//! move every part of it, and turned back into scene primitives.
//!
//! [`encode`] and the `emit_*` functions walk a [`Look`] in the same order:
//! fill, radii, border, shadows, backdrop, text fade, mask, grain, opacity, transform. Colors
//! are Oklab plus straight alpha, so a spring between two colors travels
//! perceptually. The structure (how many stops, which parts exist) comes
//! from the target look and is never animated: when it changes, the value
//! jumps instead of springing. Nothing here allocates per element once the
//! scratch vectors have grown.

use std::hash::{Hash, Hasher};

use crate::color::{self, Oklch};
use crate::el::Look;
use crate::paint::{CornerShape, Fill, Gradient, GradientKind, Interpolation, MAX_STOPS};
use crate::scene::{Affine, BackdropFx, GradientGeometry, GradientRef, Quad, Scene, ShadowFx, Span, Stop};
use crate::theme::{Paint, Resolved, Theme, Under};

/// The shape of a look's number vector. Two looks with the same signature
/// can spring into each other.
pub(crate) fn signature(look: &Look) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let fill_shape = |fill: &Fill, hasher: &mut std::collections::hash_map::DefaultHasher| match fill {
        Fill::Paint(_) => 0usize.hash(hasher),
        Fill::Gradient(gradient) => {
            (1 + gradient_kind(&gradient.kind)).hash(hasher);
            gradient.interpolation.hash(hasher);
            gradient.dither.hash(hasher);
            gradient.stops.len().min(MAX_STOPS).hash(hasher);
        }
    };
    fill_shape(&look.fill, &mut hasher);
    match &look.border {
        Some(border) => {
            1u8.hash(&mut hasher);
            fill_shape(&border.fill, &mut hasher);
        }
        None => 0u8.hash(&mut hasher),
    }
    look.shadows.len().hash(&mut hasher);
    for shadow in &look.shadows {
        shadow.inset.hash(&mut hasher);
        shadow.falloff.hash(&mut hasher);
    }
    look.backdrop.is_some().hash(&mut hasher);
    look.fade.is_some().hash(&mut hasher);
    look.mask.map(|mask| mask.edge).hash(&mut hasher);
    hasher.finish()
}

fn gradient_kind(kind: &GradientKind) -> usize {
    match kind {
        GradientKind::Linear { .. } => 0,
        GradientKind::Between { .. } => 1,
        GradientKind::Radial { .. } => 2,
        GradientKind::Conic { .. } => 3,
    }
}

fn push_color(out: &mut Vec<f32>, colors: &mut Vec<u32>, resolved: Resolved) {
    colors.push(out.len() as u32);
    if let Some(rgb) = resolved.srgb {
        // The high bit marks a color with an exact sRGB, carried beside it.
        colors.push(EXACT | out.len() as u32);
        colors.push(rgb[0].to_bits());
        colors.push(rgb[1].to_bits());
        colors.push(rgb[2].to_bits());
    }
    let (l, a, b) = resolved.color.to_oklab();
    out.extend_from_slice(&[l, a, b, resolved.alpha]);
}

fn encode_fill(fill: &Fill, theme: &Theme, under: Under, out: &mut Vec<f32>, colors: &mut Vec<u32>) {
    match fill {
        Fill::Paint(paint) => push_color(out, colors, theme.paint_over(*paint, under)),
        Fill::Gradient(gradient) => {
            let geometry = match gradient.kind {
                GradientKind::Linear { angle_deg } => [angle_deg, 0.0, 0.0, 0.0],
                GradientKind::Between { from, to } => [from[0], from[1], to[0], to[1]],
                GradientKind::Radial { center, radius } => [center[0], center[1], radius[0], radius[1]],
                GradientKind::Conic { center, angle_deg } => [center[0], center[1], angle_deg, 0.0],
            };
            out.extend_from_slice(&geometry);
            for &(at, paint) in gradient.stops.iter().take(MAX_STOPS) {
                out.push(at);
                push_color(out, colors, theme.paint_over(paint, under));
            }
        }
    }
}

/// The band of lightness a fill shows over `under`, at `opacity`.
fn lit_over(fill: &Fill, theme: &Theme, under: Under, opacity: f32) -> Under {
    match fill {
        Fill::Paint(Paint::Clear) => under,
        Fill::Paint(paint) => {
            let resolved = theme.paint_over(*paint, under);
            under.under(resolved.color, resolved.alpha * opacity)
        }
        Fill::Gradient(Gradient { stops, .. }) => {
            let mut band: Option<Under> = None;
            for &(_, paint) in stops.iter().take(MAX_STOPS) {
                let resolved = theme.paint_over(paint, under);
                let one = under.under(resolved.color, resolved.alpha * opacity);
                band = Some(match band {
                    None => one,
                    Some(band) => Under {
                        lo: band.lo.min(one.lo),
                        hi: band.hi.max(one.hi),
                        color: if one.color.l > band.color.l { band.color } else { one.color },
                    },
                });
            }
            band.unwrap_or(under)
        }
    }
}

/// What a backdrop element's own surface shows over `under`: the processed
/// backdrop, the tint over it, then the fill.
pub(crate) fn lit(look: &Look, theme: &Theme, under: Under) -> Under {
    let mut base = under;
    if let Some(backdrop) = &look.backdrop {
        let (lo, hi) = color::backdrop_range(
            (under.lo, under.hi),
            backdrop.brightness,
            (backdrop.lightness[0], backdrop.lightness[1]),
        );
        base = Under { lo, hi, color: Oklch { l: (lo + hi) * 0.5, ..under.color } };
        let tint = theme.paint_over(backdrop.tint, base);
        if tint.alpha > 0.0 {
            base = base.under(tint.color, tint.alpha);
        }
    }
    lit_over(&look.fill, theme, base, look.opacity)
}

/// Marks an entry of `colors` that is followed by three `f32` bit patterns:
/// the exact sRGB of the color at that index.
pub(crate) const EXACT: u32 = 1 << 31;

/// Iterate the color indices in `colors` (skipping exact-sRGB payloads).
pub(crate) fn color_indices(colors: &[u32]) -> impl Iterator<Item = usize> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < colors.len() {
            let at = colors[i];
            if at & EXACT != 0 {
                i += 4;
                continue;
            }
            i += 1;
            return Some(at as usize);
        }
        None
    })
}

/// The exact sRGB recorded for the color at `index`, if any.
fn exact_at(colors: &[u32], index: usize) -> Option<[f32; 3]> {
    let mut i = 0;
    while i < colors.len() {
        let at = colors[i];
        if at & EXACT != 0 {
            if (at & !EXACT) as usize == index && i + 3 < colors.len() {
                return Some([f32::from_bits(colors[i + 1]), f32::from_bits(colors[i + 2]), f32::from_bits(colors[i + 3])]);
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    None
}

/// Drop the exact sRGB of every color whose shown value is not its target
/// (a spring mid-flight shows the Oklab value it is passing through).
pub(crate) fn keep_exact_at_rest(colors: &mut Vec<u32>, shown: &[f32], target: &[f32]) {
    let mut i = 0;
    while i < colors.len() {
        let at = colors[i];
        if at & EXACT != 0 {
            let index = (at & !EXACT) as usize;
            let rest = index + 4 <= shown.len() && index + 4 <= target.len() && shown[index..index + 4] == target[index..index + 4];
            if !rest {
                colors.drain(i..(i + 4).min(colors.len()));
                continue;
            }
            i += 4;
        } else {
            i += 1;
        }
    }
}

/// Resolve `look` into numbers. `colors` collects the index of every
/// color's L in `out` (its alpha is 3 further on), and the exact sRGB of the
/// colors that have one (see [`EXACT`]).
pub(crate) fn encode(look: &Look, theme: &Theme, under: Under, out: &mut Vec<f32>, colors: &mut Vec<u32>) {
    out.clear();
    colors.clear();
    encode_fill(&look.fill, theme, under, out, colors);
    out.extend_from_slice(&look.radii);
    if let Some(border) = &look.border {
        out.extend_from_slice(&border.widths);
        let own = lit(look, theme, under);
        encode_fill(&border.fill, theme, own, out, colors);
    }
    for shadow in &look.shadows {
        out.extend_from_slice(&[shadow.x, shadow.y, shadow.blur.max(0.0), shadow.spread]);
        push_color(out, colors, theme.paint_over(shadow.paint, under));
    }
    if let Some(backdrop) = &look.backdrop {
        out.extend_from_slice(&[
            backdrop.blur,
            backdrop.saturation,
            backdrop.brightness,
            backdrop.lightness[0],
            backdrop.lightness[1],
            backdrop.refraction,
        ]);
        push_color(out, colors, theme.paint_over(backdrop.tint, under));
    }
    if let Some(fade) = look.fade {
        out.extend_from_slice(&fade);
    }
    if let Some(mask) = look.mask {
        out.extend_from_slice(&[mask.inset, mask.feather, mask.strength]);
    }
    let t = &look.transform;
    out.extend_from_slice(&[
        look.grain,
        look.opacity,
        t.translate[0],
        t.translate[1],
        t.scale[0],
        t.scale[1],
        t.rotate_deg,
        t.origin[0],
        t.origin[1],
    ]);
}

/// The color `t` of the way from `a` to `b`, in Oklab. One that is clear
/// has no color of its own to mix in.
pub(crate) fn mix(a: Resolved, b: Resolved, t: f32) -> Resolved {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let from = if a.alpha <= 0.0 { b.color } else { a.color }.to_oklab();
    let to = if b.alpha <= 0.0 { a.color } else { b.color }.to_oklab();
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Resolved { color: Oklch::from_oklab(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2)), alpha: mix(a.alpha, b.alpha), srgb: None }
}

fn fill_len(fill: &Fill) -> usize {
    match fill {
        Fill::Paint(_) => 4,
        Fill::Gradient(gradient) => 4 + 5 * gradient.stops.len().min(MAX_STOPS),
    }
}

/// Put what live values say into a look's numbers, over what its spring has
/// them at.
pub(crate) fn drive(look: &Look, moved: &crate::live::Moved, fill: Option<Resolved>, values: &mut [f32], colors: &mut Vec<u32>) {
    let radii = fill_len(&look.fill);
    if let (Some(fill), Fill::Paint(_)) = (fill, &look.fill) {
        let (l, a, b) = fill.color.to_oklab();
        values[..4].copy_from_slice(&[l, a, b, fill.alpha]);
        // The exact sRGB beside it was the other color's.
        if colors.get(1) == Some(&EXACT) {
            colors.drain(1..5);
        }
        if let Some(rgb) = fill.srgb {
            colors.splice(1..1, [EXACT, rgb[0].to_bits(), rgb[1].to_bits(), rgb[2].to_bits()]);
        }
    }
    if let Some(radius) = moved.radius {
        values[radii..radii + 4].fill(radius);
    }
    if let (Some(blur), Some(_)) = (moved.blur, &look.backdrop) {
        let border = look.border.as_ref().map_or(0, |border| 4 + fill_len(&border.fill));
        values[radii + 4 + border + 8 * look.shadows.len()] = blur;
    }
    let tail = values.len() - 8;
    let [opacity, x, y, sx, sy, turn, ..] = &mut values[tail..] else { return };
    *opacity *= moved.opacity;
    *x += moved.translate[0];
    *y += moved.translate[1];
    *sx *= moved.scale[0];
    *sy *= moved.scale[1];
    *turn += moved.rotate;
}

/// Reads the numbers back in [`encode`]'s order.
pub(crate) struct Reader<'a> {
    values: &'a [f32],
    at: usize,
    colors: &'a [u32],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(values: &'a [f32], colors: &'a [u32]) -> Self {
        Reader { values, at: 0, colors }
    }

    fn take<const N: usize>(&mut self) -> [f32; N] {
        let mut out = [0.0; N];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.values.get(self.at + i).copied().unwrap_or(0.0);
        }
        self.at += N;
        out
    }

    fn color(&mut self) -> Resolved {
        let index = self.at;
        let [l, a, b, alpha] = self.take::<4>();
        // Out-of-gamut colors (a spring overshooting) are channel-clamped
        // when they are converted to sRGB.
        let color = Oklch::from_oklab(l.clamp(0.0, 1.0), a, b);
        Resolved { color, alpha: alpha.clamp(0.0, 1.0), srgb: exact_at(self.colors, index) }
    }

    fn oklab(&mut self) -> ([f32; 3], f32) {
        let [l, a, b, alpha] = self.take::<4>();
        ([l.clamp(0.0, 1.0), a, b], alpha.clamp(0.0, 1.0))
    }
}

/// A look's numbers, decoded into what the scene needs.
pub(crate) struct Decoded {
    /// Representative solid fill (a gradient's first stop), for the tree and
    /// hit testing.
    pub fill: Resolved,
    pub radii: [f32; 4],
    pub translate: [f32; 2],
    pub scale: [f32; 2],
    pub rotate_deg: f32,
    pub origin: [f32; 2],
    /// The text's end fade as it stands this frame, `[width, inset]`.
    pub fade: Option<[f32; 2]>,
    pub mask: Option<crate::paint::OpacityMask>,
}

/// Where a line `text_width` wide, in a box at `x` that is `box_width` wide,
/// fades: `[start, end]` in the box's space, nothing past `end`. `None` when
/// the line fits the room the inset leaves.
pub(crate) fn fade_span(x: f32, box_width: f32, text_width: f32, [width, inset]: [f32; 2]) -> Option<[f32; 2]> {
    if width <= 0.0 {
        return None;
    }
    let room = (box_width - inset.max(0.0)).max(0.0);
    (text_width > room + 0.5).then(|| {
        let end = x + room;
        [end - width.min(room), end]
    })
}

/// Fill the parts of `quad` the look describes and push its shadows and
/// gradient stops into the scene. `alpha` multiplies every color (an
/// opacity not drawn as a layer). Returns the decoded scalars.
pub(crate) fn emit(
    look: &Look,
    values: &[f32],
    colors: &[u32],
    rect: [f32; 4],
    alpha: f32,
    scene: &mut Scene,
    quad: &mut Quad,
) -> Decoded {
    let mut reader = Reader::new(values, colors);
    let (fill, gradient) = read_fill(&look.fill, &mut reader, rect, alpha, scene);
    quad.color = fill.premultiplied_with(alpha);
    quad.gradient = gradient;
    let radii = reader.take::<4>().map(|r| r.max(0.0));
    quad.radii = radii;
    quad.squircle = look.corner == CornerShape::Squircle;
    if let Some(border) = &look.border {
        let widths = reader.take::<4>().map(|w| w.max(0.0));
        let (color, gradient) = read_fill(&border.fill, &mut reader, rect, alpha, scene);
        quad.border_widths = widths;
        quad.hairline = border.hairline;
        quad.border_place = border.place;
        quad.border_color = color.premultiplied_with(alpha);
        quad.border_gradient = gradient;
    }
    let start = scene.shadows.len() as u32;
    for shadow in &look.shadows {
        let [x, y, blur, spread] = reader.take::<4>();
        let color = reader.color();
        if color.alpha * alpha <= 0.0 {
            continue;
        }
        scene.shadows.push(ShadowFx {
            offset: [x, y],
            sigma: blur.max(0.0) * 0.5,
            spread,
            color: color.premultiplied_with(alpha),
            inset: shadow.inset,
            knockout: shadow.knockout,
            gpui: shadow.falloff == crate::paint::Falloff::Gpui && !shadow.inset,
        });
    }
    quad.shadows = Span { start, len: scene.shadows.len() as u32 - start };
    if look.backdrop.is_some() {
        let [blur, saturation, brightness, lo, hi, refraction] = reader.take::<6>();
        let tint = reader.color();
        quad.backdrop = Some(BackdropFx {
            sigma: blur.max(0.0),
            saturation: saturation.max(0.0),
            brightness: brightness.max(0.0),
            lightness: [lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0)],
            tint: tint.premultiplied(),
            refraction: refraction.max(0.0),
            under: [0.0; 4],
        });
    }
    let fade = look.fade.map(|_| reader.take::<2>());
    let mask = look.mask.map(|mask| {
        let [inset, feather, strength] = reader.take::<3>();
        crate::paint::OpacityMask { inset: inset.max(0.0), feather: feather.max(0.0), ..mask.strength(strength) }
    });
    // Opacity (the second) is read by the caller, which decides layers.
    let [grain, _opacity, tx, ty, sx, sy, rotate, ox, oy] = reader.take::<9>();
    quad.grain = grain.clamp(0.0, 1.0);
    Decoded {
        fill,
        radii,
        translate: [tx, ty],
        scale: [sx, sy],
        rotate_deg: rotate,
        origin: [ox, oy],
        fade,
        mask,
    }
}

/// The transform a decoded look puts on its element, about `rect`.
pub(crate) fn transform(decoded: &Decoded, rect: [f32; 4]) -> Option<Affine> {
    let identity = decoded.translate == [0.0, 0.0] && decoded.scale == [1.0, 1.0] && decoded.rotate_deg == 0.0;
    if identity {
        return None;
    }
    let origin = [rect[0] + decoded.origin[0] * rect[2], rect[1] + decoded.origin[1] * rect[3]];
    Some(Affine::about(origin, decoded.translate, decoded.scale, decoded.rotate_deg.to_radians()))
}

fn read_fill(
    fill: &Fill,
    reader: &mut Reader,
    rect: [f32; 4],
    alpha: f32,
    scene: &mut Scene,
) -> (Resolved, Option<GradientRef>) {
    match fill {
        Fill::Paint(_) => (reader.color(), None),
        Fill::Gradient(gradient) => {
            let g = reader.take::<4>();
            let [x, y, w, h] = rect;
            let gpui = gradient.interpolation == Interpolation::Gpui;
            let geometry = match gradient.kind {
                GradientKind::Linear { .. } if gpui => GradientGeometry::GpuiLinear([g[0], 0.0, 0.0, 0.0]),
                GradientKind::Linear { .. } => {
                    // CSS: the line runs through the center at the angle, long
                    // enough that the corners land on the first and last stops.
                    let angle = g[0].to_radians();
                    let (dx, dy) = (angle.sin(), -angle.cos());
                    let half = (w * dx.abs() + h * dy.abs()) * 0.5;
                    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
                    GradientGeometry::Linear([cx - dx * half, cy - dy * half, cx + dx * half, cy + dy * half])
                }
                GradientKind::Between { .. } => {
                    GradientGeometry::Linear([x + g[0] * w, y + g[1] * h, x + g[2] * w, y + g[3] * h])
                }
                GradientKind::Radial { .. } => {
                    GradientGeometry::Radial([x + g[0] * w, y + g[1] * h, (g[2] * w).max(1e-3), (g[3] * h).max(1e-3)])
                }
                GradientKind::Conic { .. } => GradientGeometry::Conic([x + g[0] * w, y + g[1] * h, g[2].to_radians(), 0.0]),
            };
            let start = scene.stops.len() as u32;
            let mut first = Resolved::CLEAR;
            let mut last_at = f32::NEG_INFINITY;
            for i in 0..gradient.stops.len().min(MAX_STOPS) {
                // Positions stay in order; past either end of the line is
                // allowed (CSS), only a non-finite one is pinned.
                let raw = reader.take::<1>()[0];
                let at = if raw.is_finite() { raw } else { 0.0 }.max(last_at);
                last_at = at;
                let save = reader.at;
                let resolved = reader.color();
                reader.at = save;
                let (oklab, stop_alpha) = reader.oklab();
                if i == 0 {
                    first = resolved;
                }
                // Mixed from the encoded sRGB, converted on the GPU.
                let oklab = if gpui { resolved.rgb() } else { oklab };
                scene.stops.push(Stop { at, oklab, alpha: stop_alpha * alpha });
            }
            let stops = Span { start, len: scene.stops.len() as u32 - start };
            (first, (stops.len > 0).then_some(GradientRef { geometry, stops, interpolation: gradient.interpolation, dither: gradient.dither }))
        }
    }
}

impl Resolved {
    pub(crate) fn premultiplied_with(self, alpha: f32) -> [f32; 4] {
        Resolved { alpha: self.alpha * alpha, ..self }.premultiplied()
    }
}

/// Whether a look paints a box at all (fill, border, shadows, backdrop or
/// grain), not counting text or images.
pub(crate) fn paints_box(look: &Look) -> bool {
    !look.fill.is_clear() || look.border.is_some() || !look.shadows.is_empty() || look.backdrop.is_some() || look.grain > 0.0
}

/// How many separately painted parts an element has, to decide whether its
/// opacity needs an offscreen group.
pub(crate) fn parts(look: &Look, text: bool, picture: bool, field: bool) -> usize {
    (!look.fill.is_clear()) as usize
        + look.border.is_some() as usize
        + (!look.shadows.is_empty()) as usize
        + look.backdrop.is_some() as usize
        + text as usize
        + picture as usize
        + field as usize
}

#[cfg(test)]
mod tests {
    use super::fade_span;

    #[test]
    fn a_line_that_fits_its_room_does_not_fade() {
        assert_eq!(fade_span(10.0, 100.0, 100.0, [20.0, 0.0]), None, "exactly the box");
        assert_eq!(fade_span(10.0, 100.0, 100.5, [20.0, 0.0]), None, "within the half point");
        assert_eq!(fade_span(10.0, 100.0, 70.0, [16.0, 24.0]), None, "short of the inset");
    }

    #[test]
    fn an_overflowing_line_fades_over_the_end_of_the_box() {
        assert_eq!(fade_span(10.0, 100.0, 140.0, [20.0, 0.0]), Some([90.0, 110.0]));
    }

    /// The case the inset exists for: a title that fits the box but reaches
    /// under the floating button is gone before the button.
    #[test]
    fn a_line_reaching_into_the_inset_is_gone_before_it() {
        assert_eq!(fade_span(10.0, 100.0, 90.0, [16.0, 24.0]), Some([70.0, 86.0]));
        assert_eq!(fade_span(10.0, 100.0, 76.6, [16.0, 24.0]), Some([70.0, 86.0]), "just past the room");
    }

    #[test]
    fn the_fade_never_starts_before_the_box() {
        assert_eq!(fade_span(10.0, 30.0, 90.0, [16.0, 24.0]), Some([10.0, 16.0]), "narrower than the fade");
        assert_eq!(fade_span(10.0, 20.0, 90.0, [16.0, 24.0]), Some([10.0, 10.0]), "no room at all: all of it gone");
        assert_eq!(fade_span(10.0, 100.0, 140.0, [0.0, 0.0]), None, "no fade");
    }
}
