//! What a frame paints: a flat, ordered list of primitives.
//!
//! The scene is plain data with no GPU types, so the core can be tested and
//! inspected without a device, and any renderer can consume it. Everything
//! here is already resolved: colors are non-linear sRGB with premultiplied
//! alpha (gradient stops are Oklab), sizes are logical pixels, and every
//! primitive carries the transform from its own layout space to the target.

use std::rc::Rc;

use crate::image::Bitmap;
pub use crate::paint::BorderPlace;
use crate::text::ShapedText;

/// A 2D affine map, `[a, b, c, d, tx, ty]`: `x' = a·x + c·y + tx`,
/// `y' = b·x + d·y + ty`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Default for Affine {
    fn default() -> Self {
        Affine::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn translate(x: f32, y: f32) -> Affine {
        Affine([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// Scale by `sx, sy` and rotate by `radians` about `origin`, then move
    /// by `translate`.
    pub fn about(origin: [f32; 2], translate: [f32; 2], scale: [f32; 2], radians: f32) -> Affine {
        let (sin, cos) = radians.sin_cos();
        let [a, b, c, d] = [cos * scale[0], sin * scale[0], -sin * scale[1], cos * scale[1]];
        let [ox, oy] = origin;
        Affine([a, b, c, d, ox - (a * ox + c * oy) + translate[0], oy - (b * ox + d * oy) + translate[1]])
    }

    pub fn apply(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d, tx, ty] = self.0;
        [a * x + c * y + tx, b * x + d * y + ty]
    }

    /// `self` after `inner`: maps a point through `inner` first.
    pub fn then(&self, inner: &Affine) -> Affine {
        let [a, b, c, d, tx, ty] = self.0;
        let [e, f, g, h, ux, uy] = inner.0;
        Affine([a * e + c * f, b * e + d * f, a * g + c * h, b * g + d * h, a * ux + c * uy + tx, b * ux + d * uy + ty])
    }

    pub fn inverse(&self) -> Affine {
        let [a, b, c, d, tx, ty] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-12 {
            // A collapsed transform shows nothing; map everything far away.
            return Affine([0.0, 0.0, 0.0, 0.0, f32::MAX, f32::MAX]);
        }
        let inv = 1.0 / det;
        let [ia, ib, ic, id] = [d * inv, -b * inv, -c * inv, a * inv];
        Affine([ia, ib, ic, id, -(ia * tx + ic * ty), -(ib * tx + id * ty)])
    }

    pub fn is_identity(&self) -> bool {
        *self == Affine::IDENTITY
    }

    /// Only a move: no scale, rotation or shear.
    pub fn is_translation(&self) -> bool {
        let [a, b, c, d, _, _] = self.0;
        a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0
    }

    /// How much the map stretches lengths, on average.
    pub fn scale_factor(&self) -> f32 {
        let [a, b, c, d, _, _] = self.0;
        (a * d - b * c).abs().sqrt()
    }

    /// The bounding box of a rect after the map.
    pub fn bounds(&self, rect: [f32; 4]) -> [f32; 4] {
        if self.is_translation() {
            return [rect[0] + self.0[4], rect[1] + self.0[5], rect[2], rect[3]];
        }
        let corners = [
            self.apply([rect[0], rect[1]]),
            self.apply([rect[0] + rect[2], rect[1]]),
            self.apply([rect[0], rect[1] + rect[3]]),
            self.apply([rect[0] + rect[2], rect[1] + rect[3]]),
        ];
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for [x, y] in corners {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        [x0, y0, x1 - x0, y1 - y0]
    }
}

/// Signed distance from a point (relative to a box's center) to a box with
/// half-size `half`, corner radii `[top-left, top-right, bottom-right,
/// bottom-left]` and round or squircle corners. Negative inside. Matches the
/// renderer's shader.
pub fn shape_distance(p: [f32; 2], half: [f32; 2], radii: [f32; 4], squircle: bool) -> f32 {
    let r = match (p[0] >= 0.0, p[1] >= 0.0) {
        (false, false) => radii[0],
        (true, false) => radii[1],
        (true, true) => radii[2],
        (false, true) => radii[3],
    };
    let reach = corner_reach(r, half, squircle);
    let q = [p[0].abs() - half[0] + reach, p[1].abs() - half[1] + reach];
    let inside = q[0].max(q[1]).min(0.0);
    let (qx, qy) = (q[0].max(0.0), q[1].max(0.0));
    let outside = if squircle && qx > 0.0 && qy > 0.0 {
        let n4 = (qx.powi(4) + qy.powi(4)).powf(0.25);
        let n6 = (qx.powi(6) + qy.powi(6)).powf(1.0 / 6.0);
        // Divide by the gradient's length so the distance is metric.
        return (n4 - reach) / (n6 / n4).powi(3) + inside;
    } else {
        (qx * qx + qy * qy).sqrt()
    };
    outside + inside - reach
}

/// How far along each edge a corner of radius `r` reaches: `r` for a round
/// corner, further for a squircle, never past half the box.
pub fn corner_reach(r: f32, half: [f32; 2], squircle: bool) -> f32 {
    let r = r.max(0.0) * if squircle { SQUIRCLE_REACH } else { 1.0 };
    r.min(half[0]).min(half[1])
}

/// A squircle corner of radius `r` is a superellipse (exponent 4) reaching
/// `1.6 r` along each edge: about as round as a circular `r` at a glance,
/// with no curvature jump where it meets the edge.
pub const SQUIRCLE_REACH: f32 = 1.6;

/// A shape that a primitive is clipped to: nothing of it shows outside.
///
/// A clip inside another is cut to both. Where one shape can say it (the
/// inner one well inside the outer, a list filling a rounded sheet, a card
/// cut straight by a list's edge) that one is all there is; where two sets
/// of corners meet, `outer` names the clip around this one, which cuts it
/// too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    /// `[x, y, width, height]` in the clip's layout space: what can show
    /// through it and every clip around it, corners aside.
    pub rect: [f32; 4],
    /// The box its corners are the corners of: `rect`, or larger where a
    /// clip in `outer` cuts it.
    pub shape: [f32; 4],
    /// Top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    pub squircle: bool,
    /// From the clip's layout space to the target.
    pub xf: Affine,
    /// The clip around this one that also cuts what it clips:
    /// [`Scene::clips`], counted from 1; 0 for none.
    pub outer: u32,
}

/// How near two corners are the same corner, logical pixels.
const SAME: f32 = 1e-3;

impl Clip {
    pub fn new(rect: [f32; 4], radii: [f32; 4], squircle: bool, xf: Affine) -> Clip {
        Clip { rect, shape: rect, radii, squircle, xf, outer: 0 }
    }

    pub fn rounded(rect: [f32; 4], radius: f32) -> Clip {
        Clip::new(rect, [radius; 4], false, Affine::IDENTITY)
    }

    /// `outer`'s box in this clip's space: exact when the two differ by a
    /// move or a scale, its bounding box when one is turned against the
    /// other (never cutting what `outer` shows).
    fn from_outside(&self, outer: &Clip, rect: [f32; 4]) -> [f32; 4] {
        if outer.xf == self.xf { rect } else { self.xf.inverse().then(&outer.xf).bounds(rect) }
    }

    /// The part of this clip's box inside `outer`'s, corners aside.
    pub(crate) fn seen_in(&self, outer: Option<Clip>) -> [f32; 4] {
        outer.map_or(self.rect, |outer| intersect(self.rect, self.from_outside(&outer, outer.rect)))
    }

    /// `self` inside `outer`. A clip that one shape cannot say goes to
    /// `clips` (the scene's), named by the result's `outer`.
    pub fn within(self, outer: Option<Clip>, clips: &mut Vec<Clip>) -> Clip {
        let Some(outer) = outer else { return self };
        if let Some(clip) = self.plainly_in(&outer) {
            return clip;
        }
        let rect = self.seen_in(Some(outer));
        let mut clip = self;
        let mut around = outer;
        loop {
            match clip.fold(&around) {
                Some(folded) => clip = folded,
                None => {
                    // Siblings cut by one clip share its entry.
                    let recent = clips.len().saturating_sub(8);
                    let at = clips[recent..].iter().rposition(|c| *c == around).map(|at| at + recent).unwrap_or_else(|| {
                        clips.push(around);
                        clips.len() - 1
                    });
                    clip.outer = at as u32 + 1;
                    break;
                }
            }
            match around.outer.checked_sub(1).and_then(|at| clips.get(at as usize)) {
                Some(next) => around = *next,
                None => break,
            }
        }
        clip.rect = if clip.outer == 0 { clip.shape } else { rect };
        clip
    }

    /// The answer for most clips in a frame, at the cost of comparing boxes:
    /// one clear of `outer`'s corners is itself, one outside it is nothing.
    /// `None` when it takes more than that to say.
    fn plainly_in(&self, outer: &Clip) -> Option<Clip> {
        if outer.outer != 0 || outer.xf != self.xf {
            return None;
        }
        let ([x, y, w, h], [ox, oy, ow, oh]) = (self.shape, outer.shape);
        let (left, top, right, bottom) = (x - ox, y - oy, ox + ow - x - w, oy + oh - y - h);
        if left >= 0.0 && top >= 0.0 && right >= 0.0 && bottom >= 0.0 {
            let [a, b, c, d] = outer.radii;
            let reach = a.max(b).max(c).max(d) * if outer.squircle { SQUIRCLE_REACH } else { 1.0 };
            return (left.min(right) >= reach || top.min(bottom) >= reach).then_some(*self);
        }
        let nothing = left.min(right) <= -w || top.min(bottom) <= -h;
        nothing.then(|| Clip::new([x.max(ox), y.max(oy), 0.0, 0.0], [0.0; 4], false, self.xf))
    }

    /// The one shape that is inside both this one and `outer`'s own, if
    /// there is one.
    fn fold(self, outer: &Clip) -> Option<Clip> {
        // Convex shapes: inside when every corner is.
        let to_outer = if outer.xf == self.xf { Affine::IDENTITY } else { outer.xf.inverse().then(&self.xf) };
        let corners = |[x, y, w, h]: [f32; 4]| [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        if corners(self.shape).iter().all(|&p| outer.in_shape(to_outer.apply(p), SAME)) {
            return Some(self);
        }
        let [a, b, c, d, ..] = if outer.xf == self.xf { Affine::IDENTITY.0 } else { self.xf.inverse().then(&outer.xf).0 };
        let round = outer.radii.iter().any(|&r| r > 0.0);
        if !(b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0 && (!round || (a - d).abs() <= 1e-5 * a)) {
            return None;
        }
        let theirs = Clip { shape: self.from_outside(outer, outer.shape), radii: outer.radii.map(|r| r * a), xf: self.xf, ..*outer };
        let shape = intersect(self.shape, theirs.shape);
        if shape[2] <= 0.0 || shape[3] <= 0.0 {
            return Some(Clip { shape, radii: [0.0; 4], ..self });
        }
        // What is left of a clip's corner at the corner `at` of `shape`:
        // nothing, all of it (its reach), or too little to say.
        let left = |clip: &Clip, at: usize, p: [f32; 2]| -> Option<f32> {
            let reach = corner_reach(clip.radii[at], [clip.shape[2] * 0.5, clip.shape[3] * 0.5], clip.squircle);
            let own = corners(clip.shape)[at];
            let [dx, dy] = [(p[0] - own[0]).abs(), (p[1] - own[1]).abs()];
            if reach <= 0.0 || dx >= reach || dy >= reach || (dx > SAME || dy > SAME) && clip.in_shape(p, SAME) {
                Some(0.0)
            } else {
                (dx <= SAME && dy <= SAME).then_some(reach)
            }
        };
        let mut reaches = [0.0f32; 4];
        let mut squircle = None;
        for (at, &p) in corners(shape).iter().enumerate() {
            for clip in [&self, &theirs] {
                let reach = match left(clip, at, p) {
                    Some(reach) => reach,
                    // Inside the other's corner: the arc of a round corner
                    // that a rounder one around it does not touch.
                    None if std::ptr::eq(clip, &theirs) && !self.squircle && !theirs.squircle && reaches[at] > 0.0 => {
                        let (r, big) = (reaches[at], corner_reach(theirs.radii[at], [theirs.shape[2] * 0.5, theirs.shape[3] * 0.5], false));
                        let own = corners(theirs.shape)[at];
                        let off = ((p[0] - own[0]).abs() + r - big).hypot((p[1] - own[1]).abs() + r - big);
                        if off + r > big + SAME {
                            return None;
                        }
                        0.0
                    }
                    None => return None,
                };
                if reach > 0.0 {
                    if squircle.is_some_and(|s| s != clip.squircle) {
                        return None;
                    }
                    squircle = Some(clip.squircle);
                    reaches[at] = reaches[at].max(reach);
                }
            }
        }
        // A corner that reached this far in its own box reaches as far in
        // this one only if there is room.
        if reaches.iter().any(|&r| r > shape[2].min(shape[3]) * 0.5 + SAME) {
            return None;
        }
        let squircle = squircle.unwrap_or(false);
        let radii = reaches.map(|r| if squircle { r / SQUIRCLE_REACH } else { r });
        Some(Clip { shape, radii, squircle, ..self })
    }

    /// Whether a point in the clip's layout space is in its shape, or not
    /// further than `slack` out of it.
    fn in_shape(&self, [x, y]: [f32; 2], slack: f32) -> bool {
        let half = [self.shape[2] * 0.5, self.shape[3] * 0.5];
        shape_distance([x - self.shape[0] - half[0], y - self.shape[1] - half[1]], half, self.radii, self.squircle) <= slack
    }

    /// The clip's bounding box on the target.
    pub fn bounds(&self) -> [f32; 4] {
        self.xf.bounds(self.rect)
    }

    /// Whether any of `rect` (target space) is inside the clip's bounding box.
    pub fn overlaps(&self, rect: [f32; 4]) -> bool {
        let b = self.bounds();
        rect[0] < b[0] + b[2] && rect[0] + rect[2] > b[0] && rect[1] < b[1] + b[3] && rect[1] + rect[3] > b[1]
    }

    /// Whether a target-space point is inside the clip's own shape and its
    /// box. The corners of the clips around it are [`Clip::contains_in`]'s
    /// to ask.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let p = self.xf.inverse().apply([x, y]);
        let [left, top, w, h] = self.rect;
        p[0] >= left && p[0] <= left + w && p[1] >= top && p[1] <= top + h && self.in_shape(p, 0.0)
    }

    /// Whether all of `rect` (target space) is inside the clip and nothing
    /// around it cuts more: drawn with it or without, it looks the same.
    pub fn leaves_whole(&self, [x, y, w, h]: [f32; 4]) -> bool {
        let back = self.xf.inverse();
        let [left, top, width, height] = self.rect;
        self.outer == 0
            && [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].iter().all(|&corner| {
                let p = back.apply(corner);
                let within = |at: f32, from: f32, size: f32| at >= from - SAME && at <= from + size + SAME;
                within(p[0], left, width) && within(p[1], top, height) && self.in_shape(p, SAME)
            })
    }

    /// Whether a target-space point is inside the clip and every clip
    /// around it (`clips` is the scene's).
    pub fn contains_in(&self, clips: &[Clip], x: f32, y: f32) -> bool {
        let mut clip = *self;
        loop {
            if !clip.contains(x, y) {
                return false;
            }
            match clip.outer.checked_sub(1).and_then(|at| clips.get(at as usize)) {
                Some(outer) => clip = *outer,
                None => return true,
            }
        }
    }
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [x0, y0] = [a[0].max(b[0]), a[1].max(b[1])];
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}

/// Where a gradient runs, in the primitive's layout space, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientGeometry {
    /// From `[x0, y0]` to `[x1, y1]`.
    Linear([f32; 4]),
    /// Center `[x, y]` and radii `[rx, ry]`.
    Radial([f32; 4]),
    /// Center `[x, y]` and the start angle in radians, clockwise from up.
    Conic([f32; 4]),
    /// The line of [`crate::paint::Interpolation::Gpui`]:
    /// `[angle_deg, 0, 0, 0]`, laid over the primitive's own device-pixel
    /// bounds in the shader.
    GpuiLinear([f32; 4]),
}

/// A resolved gradient: its geometry and a run of [`Scene::stops`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientRef {
    pub geometry: GradientGeometry,
    pub stops: Span,
    /// How the stops mix. Under [`crate::paint::Interpolation::Gpui`] each
    /// stop's `oklab` holds its *encoded sRGB* `[r, g, b]` instead: the
    /// shader converts it.
    pub interpolation: crate::paint::Interpolation,
    /// Dithered before an 8- or 10-bit target quantizes.
    pub dither: bool,
}

/// A run of entries in one of the scene's arenas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

impl Span {
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

/// One gradient stop: Oklab color and straight alpha at a position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub at: f32,
    pub oklab: [f32; 3],
    pub alpha: f32,
}

/// A resolved shadow of a quad's shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowFx {
    pub offset: [f32; 2],
    /// Gaussian standard deviation, logical pixels.
    pub sigma: f32,
    pub spread: f32,
    /// Non-linear sRGB, premultiplied.
    pub color: [f32; 4],
    pub inset: bool,
    pub knockout: bool,
    /// The coarser falloff ([`crate::paint::Falloff::Gpui`]).
    pub gpui: bool,
}

/// A resolved backdrop effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropFx {
    /// Gaussian standard deviation, logical pixels.
    pub sigma: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub lightness: [f32; 2],
    /// Laid over the processed backdrop; premultiplied.
    pub tint: [f32; 4],
    /// Rim refraction, logical pixels.
    pub refraction: f32,
    /// Optional opaque host base color `[r, g, b, a]` (non-linear sRGB) used
    /// to fill transparent (`alpha < 1`) backdrop pixels before tone-mapping
    /// and tinting, sealing glass panels on transparent overlay layers against
    /// hard boundary seams and unblurred host bleed-through.
    pub under: [f32; 4],
}

impl BackdropFx {
    /// Whether the backdrop is shown as it is (only the tint, if any, is
    /// drawn, as a plain fill).
    pub fn is_identity(&self) -> bool {
        self.sigma <= 0.0
            && self.saturation == 1.0
            && self.brightness == 1.0
            && self.lightness == [0.0, 1.0]
            && self.refraction <= 0.0
    }
}

/// A box in paint order, with everything that belongs to it: drop shadows,
/// a backdrop effect, a fill (one color or a gradient), grain, inner shadows
/// and a border, drawn in that order. Or, with `cut`, a hole in the shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// `[x, y, width, height]` in layout space (see `xf`).
    pub rect: [f32; 4],
    /// Top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    pub squircle: bool,
    /// Non-linear sRGB, premultiplied alpha. For a cut, only alpha is used:
    /// how much of what is beneath gets erased. Ignored under a gradient.
    pub color: [f32; 4],
    pub gradient: Option<GradientRef>,
    pub border_color: [f32; 4],
    pub border_gradient: Option<GradientRef>,
    /// Top, right, bottom, left, in logical pixels; with `hairline`, any
    /// non-zero side is one device pixel.
    pub border_widths: [f32; 4],
    pub hairline: bool,
    pub border_place: BorderPlace,
    /// Element-space noise laid over the fill, 0 for none.
    pub grain: f32,
    /// Runs of [`Scene::shadows`]: drawn before the backdrop (drop shadows)
    /// and after the fill (inner shadows).
    pub shadows: Span,
    pub backdrop: Option<BackdropFx>,
    /// Erase instead of paint.
    pub cut: bool,
    pub clip: Option<Clip>,
    /// From layout space to the target.
    pub xf: Affine,
}

impl Quad {
    /// A plain filled box.
    pub fn new(rect: [f32; 4], color: [f32; 4]) -> Quad {
        Quad {
            rect,
            radii: [0.0; 4],
            squircle: false,
            color,
            gradient: None,
            border_color: [0.0; 4],
            border_gradient: None,
            border_widths: [0.0; 4],
            hairline: false,
            border_place: BorderPlace::Inside,
            grain: 0.0,
            shadows: Span::default(),
            backdrop: None,
            cut: false,
            clip: None,
            xf: Affine::IDENTITY,
        }
    }

    pub fn has_border(&self) -> bool {
        self.border_widths.iter().any(|&w| w > 0.0)
            && (self.border_color[3] > 0.0 || self.border_gradient.is_some())
    }

    /// How far anything of this quad reaches outside its rect, logical px.
    pub fn outset(&self, scene: &Scene) -> f32 {
        let border = match self.border_place {
            BorderPlace::Inside => 0.0,
            BorderPlace::Center => 0.5,
            BorderPlace::Outside => 1.0,
        } * self.border_widths.iter().copied().fold(0.0, f32::max);
        let mut out = border.max(if self.hairline { 1.0 } else { 0.0 });
        for shadow in &scene.shadows[self.shadows.range()] {
            if !shadow.inset {
                out = out.max(shadow.offset[0].abs().max(shadow.offset[1].abs()) + shadow.spread + 3.0 * shadow.sigma);
            }
        }
        out
    }
}

/// Shaped text at a position.
#[derive(Clone, Debug)]
pub struct Text {
    /// Top-left of the text box in logical pixels, layout space.
    pub origin: [f32; 2],
    pub shaped: Rc<ShapedText>,
    /// Non-linear sRGB, premultiplied alpha.
    pub color: [f32; 4],
    pub clip: Option<Clip>,
    pub xf: Affine,
    /// Rich text: the colors of its spans, in [`Scene::inks`] (span `i` is
    /// entry `i`); a glyph run with style `i + 1` is drawn in it.
    pub inks: Span,
    /// Fade the glyphs out from full at `[0]` to none at `[1]` (x, layout
    /// space, before `xf`): a line running past its box's end, which is the
    /// left one if it reads from right to left.
    pub fade: Option<[f32; 2]>,
}

impl Text {
    /// The color glyph runs with this style are drawn in.
    pub fn color_of(&self, style: u32, scene: &Scene) -> [f32; 4] {
        match style.checked_sub(1) {
            Some(i) if i < self.inks.len => scene.inks.get((self.inks.start + i) as usize).copied().unwrap_or(self.color),
            _ => self.color,
        }
    }
}

/// A bitmap drawn into a box, clipped to the box's own rounded shape.
#[derive(Clone, Debug)]
pub struct Picture {
    /// The element's box: the image is clipped to it.
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub squircle: bool,
    /// Where the whole image lands after fitting (may overflow `rect`).
    pub dest: [f32; 4],
    pub bitmap: Bitmap,
    pub opacity: f32,
    pub clip: Option<Clip>,
    pub xf: Affine,
}

impl PartialEq for Text {
    /// Same shaped text is the same `Rc` (shaping is cached), so this is
    /// cheap and errs toward "changed".
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin
            && Rc::ptr_eq(&self.shaped, &other.shaped)
            && self.color == other.color
            && self.clip == other.clip
            && self.xf == other.xf
            && self.inks == other.inks
            && self.fade == other.fade
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.rect == other.rect
            && self.radii == other.radii
            && self.squircle == other.squircle
            && self.dest == other.dest
            && self.bitmap.id() == other.bitmap.id()
            && self.opacity == other.opacity
            && self.clip == other.clip
            && self.xf == other.xf
    }
}

/// A host texture drawn into a box, clipped to the box's own rounded shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureDraw {
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub squircle: bool,
    /// Where the whole texture lands after fitting (may overflow `rect`).
    pub dest: [f32; 4],
    pub texture: crate::image::ExternalTexture,
    pub opacity: f32,
    pub clip: Option<Clip>,
    pub xf: Affine,
}

/// A vector icon filling `rect` (its view box mapped onto it), in one color.
#[derive(Clone, Debug)]
pub struct VectorDraw {
    pub rect: [f32; 4],
    pub icon: crate::vector::Icon,
    /// Premultiplied.
    pub color: [f32; 4],
    pub clip: Option<Clip>,
    pub xf: Affine,
}

impl PartialEq for VectorDraw {
    fn eq(&self, other: &Self) -> bool {
        self.rect == other.rect
            && self.icon.0.id == other.icon.0.id
            && self.color == other.color
            && self.clip == other.clip
            && self.xf == other.xf
    }
}

/// A group's alpha ramp in logical target coordinates. For a point (x, y)
/// the retained alpha is mix(1, smoothstep(0, 1, a*x + b*y + c), strength).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerMask {
    pub ramp: [f32; 3],
    pub strength: f32,
}

impl LayerMask {
    pub(crate) fn resolve(mask: crate::paint::OpacityMask, [x, y, w, h]: [f32; 4], xf: Affine) -> Self {
        use crate::paint::MaskEdge;
        let [a, b, c, d, tx, ty] = xf.inverse().0;
        let (dx, dy, distance) = match mask.edge {
            MaskEdge::Top => (b, d, ty - y),
            MaskEdge::Right => (-a, -c, x + w - tx),
            MaskEdge::Bottom => (-b, -d, y + h - ty),
            MaskEdge::Left => (a, c, tx - x),
        };
        let span = mask.feather.max(0.001);
        Self { ramp: [dx / span, dy / span, (distance - mask.inset) / span], strength: mask.strength }
    }
}

/// The start of a group drawn offscreen and composited at `opacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub opacity: f32,
    pub mask: Option<LayerMask>,
    /// What the group covers on the target, logical pixels.
    pub bounds: [f32; 4],
}

/// One thing to draw, in the order it is painted.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Quad(Quad),
    Text(Text),
    Picture(Picture),
    Texture(TextureDraw),
    Vector(VectorDraw),
    /// Everything until the matching `EndLayer` is one group.
    Layer(Layer),
    EndLayer,
}

impl Prim {
    pub(crate) fn clip_mut(&mut self) -> Option<&mut Option<Clip>> {
        match self {
            Prim::Quad(p) => Some(&mut p.clip),
            Prim::Text(p) => Some(&mut p.clip),
            Prim::Picture(p) => Some(&mut p.clip),
            Prim::Texture(p) => Some(&mut p.clip),
            Prim::Vector(p) => Some(&mut p.clip),
            Prim::Layer(_) | Prim::EndLayer => None,
        }
    }

    pub(crate) fn clip(&self) -> Option<Clip> {
        match self {
            Prim::Quad(p) => p.clip,
            Prim::Text(p) => p.clip,
            Prim::Picture(p) => p.clip,
            Prim::Texture(p) => p.clip,
            Prim::Vector(p) => p.clip,
            Prim::Layer(_) | Prim::EndLayer => None,
        }
    }
}

/// Primitives in paint order: later ones draw over earlier ones. Gradient
/// stops, shadows and outer clips live in arenas the primitives point into, so a frame
/// allocates nothing per element once the vectors have grown.
/// Two scenes are equal when they would draw the same pixels (given the
/// same host textures): what [`Ui::changed`](crate::Ui::changed) compares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub prims: Vec<Prim>,
    pub stops: Vec<Stop>,
    pub shadows: Vec<ShadowFx>,
    /// Span colors of rich text, non-linear sRGB, premultiplied.
    pub inks: Vec<[f32; 4]>,
    /// Clips around clips, named by [`Clip::outer`]. Each comes before what
    /// it is around.
    pub clips: Vec<Clip>,
}

impl Scene {
    pub fn clear(&mut self) {
        self.prims.clear();
        self.stops.clear();
        self.shadows.clear();
        self.inks.clear();
        self.clips.clear();
    }

    /// Draw `other` over this: its primitives after these, with what
    /// they take from its arenas moved into these.
    pub fn append(&mut self, other: &Scene) {
        let shift = |span: Span, by: usize| Span { start: span.start + by as u32, ..span };
        let (stops, shadows, inks, clips) = (self.stops.len(), self.shadows.len(), self.inks.len(), self.clips.len() as u32);
        let clipped = |clip: Clip| Clip { outer: if clip.outer == 0 { 0 } else { clip.outer + clips }, ..clip };
        self.stops.extend_from_slice(&other.stops);
        self.shadows.extend_from_slice(&other.shadows);
        self.inks.extend_from_slice(&other.inks);
        self.clips.extend(other.clips.iter().copied().map(clipped));
        self.prims.extend(other.prims.iter().map(|prim| {
            let mut prim = prim.clone();
            match &mut prim {
                Prim::Quad(quad) => {
                    quad.shadows = shift(quad.shadows, shadows);
                    for gradient in [&mut quad.gradient, &mut quad.border_gradient].into_iter().flatten() {
                        gradient.stops = shift(gradient.stops, stops);
                    }
                }
                Prim::Text(text) => text.inks = shift(text.inks, inks),
                _ => {}
            }
            if let Some(clip) = prim.clip_mut() {
                *clip = clip.map(clipped);
            }
            prim
        }));
    }

    pub fn quads(&self) -> impl Iterator<Item = &Quad> {
        self.prims.iter().filter_map(|prim| match prim {
            Prim::Quad(quad) => Some(quad),
            _ => None,
        })
    }

    pub fn texts(&self) -> impl Iterator<Item = &Text> {
        self.prims.iter().filter_map(|prim| match prim {
            Prim::Text(text) => Some(text),
            _ => None,
        })
    }

    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.prims.iter().filter_map(|prim| match prim {
            Prim::Picture(picture) => Some(picture),
            _ => None,
        })
    }

    /// The shadows of a quad.
    pub fn shadows_of(&self, quad: &Quad) -> &[ShadowFx] {
        &self.shadows[quad.shadows.range()]
    }

    /// The stops of a gradient.
    pub fn stops_of(&self, gradient: &GradientRef) -> &[Stop] {
        &self.stops[gradient.stops.range()]
    }
}

thread_local! {
    /// One period of each curly line drawn, by thickness (in 1/64 px).
    static WAVES: std::cell::RefCell<std::collections::HashMap<u32, crate::vector::Icon>> = Default::default();
}

/// One period of a curly line `t` thick: `[6t wide, 3t high]`, its middle
/// on the view's middle.
fn wave(t: f32) -> crate::vector::Icon {
    let key = (t * 64.0).round() as u32;
    WAVES.with(|waves| {
        waves
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let t = key as f32 / 64.0;
                let (p, mid) = (6.0 * t, 1.5 * t);
                // A quadratic's middle reaches half way to its control. It
                // goes on past both ends of the view: a stroke's own ends
                // are cut across the slope, not straight down.
                let path = crate::vector::Path::new()
                    .move_to(-p / 2.0, mid)
                    .quad_to(-p / 4.0, mid + 2.0 * t, 0.0, mid)
                    .quad_to(p / 4.0, mid - 2.0 * t, p / 2.0, mid)
                    .quad_to(3.0 * p / 4.0, mid + 2.0 * t, p, mid)
                    .quad_to(5.0 * p / 4.0, mid - 2.0 * t, 3.0 * p / 2.0, mid);
                let shape = path.stroke(t).draw(crate::vector::Draw::Stroke {
                    width: t,
                    cap: crate::vector::Cap::Butt,
                    join: crate::vector::Join::Round,
                });
                crate::vector::Icon::new([0.0, 0.0, p, 3.0 * t], vec![shape])
            })
            .clone()
    })
}

/// Push a decoration line in `style` for `rect` (`[x, y, width, thickness]`,
/// where a single line would be): quads, or for `Curly` a tiled wave cut
/// to the line's width.
pub(crate) fn push_line(scene: &mut Scene, rect: [f32; 4], style: crate::text::LineStyle, color: [f32; 4], clip: Option<Clip>, xf: Affine) {
    use crate::text::LineStyle;
    let [x, y, w, t] = rect;
    if !(w > 0.0 && t > 0.0) {
        return;
    }
    let mut quad = |r: [f32; 4]| {
        let mut q = Quad::new(r, color);
        q.clip = clip;
        q.xf = xf;
        scene.prims.push(Prim::Quad(q));
    };
    let mut dashes = |on: f32, off: f32| {
        let mut at = 0.0;
        while at < w {
            quad([x + at, y, on.min(w - at), t]);
            at += on + off;
        }
    };
    match style {
        LineStyle::Single => quad(rect),
        LineStyle::Double => {
            quad(rect);
            quad([x, y + 2.0 * t, w, t]);
        }
        LineStyle::Dotted => dashes(t, t),
        LineStyle::Dashed => dashes(3.0 * t, 2.0 * t),
        LineStyle::Curly => {
            let icon = wave(t);
            let [_, _, p, h] = icon.view();
            let top = y + t / 2.0 - h / 2.0;
            let mut at = 0.0;
            while at < w {
                let tile = [x + at, top, p, h];
                // The last tile is cut to the line's end.
                let clip = if at + p > w { Some(Clip::new([x, top, w, h], [0.0; 4], false, xf).within(clip, &mut scene.clips)) } else { clip };
                scene.prims.push(Prim::Vector(VectorDraw { rect: tile, icon: icon.clone(), color, clip, xf }));
                at += p;
            }
        }
    }
}
