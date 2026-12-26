//! WGSL for the renderer. One shader draws every primitive kind; a second
//! one runs the backdrop blur chain.

/// Instance kinds, shared with the Rust side.
pub(crate) const K_FILL: u32 = 0;
pub(crate) const K_BORDER: u32 = 1;
pub(crate) const K_SHADOW: u32 = 2;
pub(crate) const K_INNER: u32 = 3;
pub(crate) const K_GRAIN: u32 = 4;
pub(crate) const K_GLYPH: u32 = 5;
pub(crate) const K_PICTURE: u32 = 6;
pub(crate) const K_BACKDROP: u32 = 7;
pub(crate) const K_ERASE: u32 = 8;
pub(crate) const K_COMPOSITE: u32 = 9;
pub(crate) const K_TEXTURE: u32 = 10;

/// Instance flags.
pub(crate) const F_SQUIRCLE: u32 = 1;
pub(crate) const F_SNAPPED: u32 = 2;
pub(crate) const F_KNOCKOUT: u32 = 4;
pub(crate) const F_GPUI_SHADOW: u32 = 8;
/// The inside left undrawn is `p2` (a box's own coordinates): the part an
/// opaque box painted later covers.
pub(crate) const F_HOLE: u32 = 16;

/// Gradient flags (`paint.w`).
pub(crate) const G_GPUI: u32 = 1;
pub(crate) const G_UNDITHERED: u32 = 2;

pub(crate) const MAIN: &str = r#"
struct View {
    size: vec2<f32>,
    scale: f32,
    // Amplitude of the dither added before an 8- or 10-bit target quantizes;
    // 0 for float targets.
    dither: f32,
    // Where the attachment's first texel sits on the target, in device
    // pixels: 0 except on the layer sheet, which covers only its layers.
    origin: vec2<f32>,
    // x: 1 to draw every primitive's whole box, as before the rings (for
    // the tests that the rings leave nothing out).
    whole: f32,
    // How many times smaller than the frame's device pixels the
    // attachment's are (a backdrop canvas drawn at a blur level).
    reduce: f32,
};

struct Inst {
    rect: vec4<f32>,
    radii: vec4<f32>,
    xf0: vec4<f32>,
    xf1: vec4<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip0: vec4<f32>,
    clip1: vec4<f32>,
    color: vec4<f32>,
    paint: vec4<f32>,
    geo: vec4<f32>,
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
};

struct GStop {
    lab: vec4<f32>,
    at: vec4<f32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> insts: array<Inst>;
@group(0) @binding(2) var<storage, read> stops: array<GStop>;
@group(0) @binding(3) var smooth_sampler: sampler;
@group(1) @binding(0) var glyph_atlas: texture_2d<f32>;
@group(2) @binding(0) var image_atlas: texture_2d<f32>;
@group(3) @binding(0) var effect: texture_2d<f32>;

const K_FILL: u32 = 0u;
const K_BORDER: u32 = 1u;
const K_SHADOW: u32 = 2u;
const K_INNER: u32 = 3u;
const K_GRAIN: u32 = 4u;
const K_GLYPH: u32 = 5u;
const K_PICTURE: u32 = 6u;
const K_BACKDROP: u32 = 7u;
const K_ERASE: u32 = 8u;
const K_COMPOSITE: u32 = 9u;
const SQUIRCLE_REACH: f32 = 1.6;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) screen: vec2<f32>,
    @location(2) @interpolate(flat) id: u32,
    @location(3) @interpolate(flat) aa: f32,
};

fn apply_xf(a: vec4<f32>, t: vec2<f32>, p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * p.x + a.z * p.y + t.x, a.y * p.x + a.w * p.y + t.y);
}

// The outer and inner boxes' corners, around.
const RING = array<vec2<f32>, 4>(vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0));
const F_KNOCKOUT: u32 = 4u;
const F_HOLE: u32 = 16u;

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VsOut {
    let inst = insts[ii];
    let kind = u32(inst.xf1.z);
    let aa = view.scale * sqrt(abs(inst.xf0.x * inst.xf0.w - inst.xf0.y * inst.xf0.z));
    // Room for the antialiased edge, and for whatever reaches past the rect.
    var m = 1.0 / max(aa, 1e-4);
    if (kind == K_SHADOW) {
        m += max(abs(inst.p0.x), abs(inst.p0.y)) + max(inst.p0.w, 0.0) + 3.0 * inst.p0.z;
    } else if (kind == K_BORDER) {
        m += max(max(inst.p0.x, inst.p0.y), max(inst.p0.z, inst.p0.w)) * inst.p1.x;
    } else if ((kind == K_GLYPH || kind == K_COMPOSITE) && view.reduce == 1.0) {
        // Texel for pixel: nothing past the rect. (On a reduced attachment
        // a fragment whose center is outside still covers some of it.)
        m = 0.0;
    }
    // A ring of four quads as one strip: even vertices on the outer box,
    // odd ones on an inner box that is not drawn, `near` in from the
    // rect's top left and `far` from its bottom right. The inner box is
    // the center point (the strip then covers the whole outer box) except
    // where a primitive draws nothing inside: under a knockout shadow the
    // part of its shape that covers every fragment, and a border's inside.
    let corner = RING[(vi >> 1u) & 3u];
    var local = inst.rect.xy - m + corner * (inst.rect.zw + 2.0 * m);
    if ((vi & 1u) == 1u) {
        let half = inst.rect.zw * 0.5;
        let flags = u32(inst.xf1.w);
        // How far in from the rect the inside's corners keep fragments
        // partly covered: the roundest corner, and the antialiased edge.
        let r = inst.radii;
        let round = max(max(r.x, r.y), max(r.z, r.w)) * select(1.0, SQUIRCLE_REACH, (flags & 1u) != 0u);
        let pad = round + 1.0 / max(aa, 1e-4);
        var near = half;
        var far = half;
        if (kind == K_SHADOW && (flags & F_KNOCKOUT) != 0u) {
            near = vec2<f32>(pad);
            far = near;
        } else if ((flags & F_HOLE) != 0u) {
            near = inst.p2.xy - inst.rect.xy;
            far = inst.rect.xy + inst.rect.zw - inst.p2.xy - inst.p2.zw;
        } else if (kind == K_BORDER) {
            // The inner edge is the widths in from the outer edge, which
            // sits `k` widths out; its corners are never rounder than
            // the shape's own.
            let w = inst.p0;
            let k = inst.p1.x;
            near = vec2<f32>(w.w, w.x) * (1.0 - k) + pad;
            far = vec2<f32>(w.y, w.z) * (1.0 - k) + pad;
        }
        // An inside with nothing left is the center point.
        let open = (near + far < inst.rect.zw) & vec2<bool>(view.whole == 0.0);
        near = select(half, near, open);
        far = select(half, far, open);
        local = inst.rect.xy + near + corner * (inst.rect.zw - near - far);
    }
    let screen = apply_xf(inst.xf0, inst.xf1.xy, local);
    let at = screen - view.origin / view.scale;
    var out: VsOut;
    out.pos = vec4<f32>(at.x / view.size.x * 2.0 - 1.0, 1.0 - at.y / view.size.y * 2.0, 0.0, 1.0);
    out.local = local;
    out.screen = screen;
    out.id = ii;
    out.aa = aa;
    return out;
}

// --- Shapes ----------------------------------------------------------------

fn corner_radius(p: vec2<f32>, r: vec4<f32>) -> f32 {
    if (p.x < 0.0) {
        return select(r.w, r.x, p.y < 0.0);
    }
    return select(r.z, r.y, p.y < 0.0);
}

fn reach(r: f32, half: vec2<f32>, squircle: bool) -> f32 {
    var e = max(r, 0.0);
    if (squircle) {
        e = e * SQUIRCLE_REACH;
    }
    return min(e, min(half.x, half.y));
}

// Signed distance to a box with per-corner radii, round or squircle
// (a superellipse of exponent 4, its distance divided by the gradient's
// length so the antialiased edge is one pixel wide everywhere).
fn sd_shape(p: vec2<f32>, half: vec2<f32>, radii: vec4<f32>, squircle: bool) -> f32 {
    let e = reach(corner_radius(p, radii), half, squircle);
    let q = abs(p) - half + e;
    let inside = min(max(q.x, q.y), 0.0);
    let qp = max(q, vec2<f32>(0.0));
    if (squircle && qp.x > 0.0 && qp.y > 0.0) {
        let q2 = qp * qp;
        let q4 = q2 * q2;
        let n4 = sqrt(sqrt(q4.x + q4.y));
        let n6 = pow(q4.x * q2.x + q4.y * q2.y, 1.0 / 6.0);
        let g = pow(n6 / n4, 3.0);
        return (n4 - e) / g + inside;
    }
    return length(qp) + inside - e;
}

fn coverage(d: f32, aa: f32) -> f32 {
    return clamp(0.5 - d * aa, 0.0, 1.0);
}

fn clip_shape(rect: vec4<f32>, radii: vec4<f32>, xf0: vec4<f32>, xf1: vec4<f32>, screen: vec2<f32>) -> f32 {
    let cp = apply_xf(xf0, xf1.xy, screen);
    let half = rect.zw * 0.5;
    let d = sd_shape(cp - rect.xy - half, half, radii, (u32(xf1.z) & 2u) != 0u);
    return clamp(0.5 - d * xf1.w, 0.0, 1.0);
}

fn clip_coverage(inst: Inst, screen: vec2<f32>) -> f32 {
    let flags = u32(inst.clip1.z);
    if ((flags & 1u) == 0u) {
        return 1.0;
    }
    var cov = clip_shape(inst.clip_rect, inst.clip_radii, inst.clip0, inst.clip1, screen);
    // The clips around it, each before the one it is around.
    var outer = flags >> 2u;
    while (outer != 0u && cov > 0.0) {
        let at = outer - 1u;
        cov = min(cov, clip_shape(insts[at].clip_rect, insts[at].clip_radii, insts[at].clip0, insts[at].clip1, screen));
        outer = u32(insts[at].clip1.z) >> 2u;
    }
    return cov;
}

// --- Color -----------------------------------------------------------------

fn encode_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = 12.92 * c;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn decode_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn oklab_to_srgb(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    let lin = vec3<f32>(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    );
    return encode_srgb(clamp(lin, vec3<f32>(0.0), vec3<f32>(1.0)));
}

fn cbrt(x: f32) -> f32 {
    return sign(x) * pow(abs(x), 1.0 / 3.0);
}

fn srgb_to_oklab(c: vec3<f32>) -> vec3<f32> {
    let lin = decode_srgb(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
    let l = cbrt(0.4122214708 * lin.r + 0.5363325363 * lin.g + 0.0514459929 * lin.b);
    let m = cbrt(0.2119034982 * lin.r + 0.6806995451 * lin.g + 0.1073969566 * lin.b);
    let s = cbrt(0.0883024619 * lin.r + 0.2817188376 * lin.g + 0.6299787005 * lin.b);
    return vec3<f32>(
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    );
}

fn premul_lab(lab: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(oklab_to_srgb(lab.xyz) * lab.w, lab.w);
}

// Interpolate two Oklab stops with premultiplied alpha, so a stop fading to
// clear keeps the other stop's color instead of passing through grey.
fn mix_stops(a: vec4<f32>, b: vec4<f32>, f: f32) -> vec4<f32> {
    let m = mix(vec4<f32>(a.xyz * a.w, a.w), vec4<f32>(b.xyz * b.w, b.w), f);
    if (m.w <= 1e-6) {
        return vec4<f32>(0.0);
    }
    return premul_lab(vec4<f32>(m.xyz / m.w, m.w));
}

// --- GPUI-compatible gradients (Interpolation::Gpui) ----------------------
// Adapted from gpui_wgpu's shaders.wgsl (Apache-2.0, see THIRD_PARTY.md):
// its Oklab conversions applied to *encoded* sRGB, a straight mix of all
// four components, and the result written unencoded. A unorm target clamps
// the color before blending. The order of operations decides the last bit.

fn gpui_to_oklab(c: vec4<f32>) -> vec4<f32> {
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let l_ = pow(l, 1.0 / 3.0);
    let m_ = pow(m, 1.0 / 3.0);
    let s_ = pow(s, 1.0 / 3.0);
    return vec4<f32>(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
        c.a,
    );
}

fn gpui_from_oklab(c: vec4<f32>) -> vec4<f32> {
    let l_ = c.r + 0.3963377774 * c.g + 0.2158037573 * c.b;
    let m_ = c.r - 0.1055613458 * c.g - 0.0638541728 * c.b;
    let s_ = c.r - 0.0894841775 * c.g - 1.2914855480 * c.b;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    let rgb = vec3<f32>(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    );
    let a = clamp(c.a, 0.0, 1.0);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
}

// The `t` of a linear gradient at a CSS angle over device-pixel bounds
// `origin`, `size`, at the fragment position `pos` (a pixel center).
fn gpui_linear_t(angle: f32, origin: vec2<f32>, size: vec2<f32>, pos: vec2<f32>) -> f32 {
    let radians = (angle % 360.0 - 90.0) * 3.1415926 / 180.0;
    var direction = vec2<f32>(cos(radians), sin(radians));
    if (size.x > size.y) {
        direction.y *= size.y / size.x;
    } else {
        direction.x *= size.x / size.y;
    }
    let half_size = size / 2.0;
    let center = origin + half_size;
    let center_to_point = pos - center;
    var t = dot(center_to_point, direction) / length(direction);
    if (abs(direction.x) > abs(direction.y)) {
        t = (t + half_size.x) / size.x;
    } else {
        t = (t + half_size.y) / size.y;
    }
    return t;
}

fn stop_color(lab: vec4<f32>, gpui: bool) -> vec4<f32> {
    if (gpui) {
        return gpui_from_oklab(gpui_to_oklab(lab));
    }
    return premul_lab(lab);
}

fn paint_at(inst: Inst, local: vec2<f32>, pos: vec2<f32>) -> vec4<f32> {
    let kind = u32(inst.paint.x);
    if (kind == 0u) {
        return inst.color;
    }
    let gpui = (u32(inst.paint.w) & 1u) != 0u;
    let g = inst.geo;
    var t = 0.0;
    if (kind == 1u) {
        let d = g.zw - g.xy;
        t = dot(local - g.xy, d) / max(dot(d, d), 1e-6);
    } else if (kind == 2u) {
        t = length((local - g.xy) / max(g.zw, vec2<f32>(1e-3)));
    } else if (kind == 3u) {
        let q = local - g.xy;
        t = fract((atan2(q.x, -q.y) - g.z) / 6.2831853);
    } else {
        // The line over the primitive's bounds in device pixels, edges
        // snapped (midpoints toward zero). A pure move: this geometry is
        // only produced for untransformed boxes.
        let s = view.scale * view.reduce;
        let near = gpui_round(apply_xf(inst.xf0, inst.xf1.xy, inst.rect.xy) * s) / view.reduce;
        let far = gpui_round(apply_xf(inst.xf0, inst.xf1.xy, inst.rect.xy + inst.rect.zw) * s) / view.reduce;
        t = gpui_linear_t(g.x, near, far - near, pos);
    }
    let start = u32(inst.paint.y);
    let count = u32(inst.paint.z);
    var lo = stops[start];
    if (t <= lo.at.x || count == 1u) {
        return stop_color(lo.lab, gpui);
    }
    for (var i = 1u; i < count; i = i + 1u) {
        let hi = stops[start + i];
        if (t <= hi.at.x) {
            let f = clamp((t - lo.at.x) / max(hi.at.x - lo.at.x, 1e-6), 0.0, 1.0);
            if (gpui) {
                return gpui_from_oklab(mix(gpui_to_oklab(lo.lab), gpui_to_oklab(hi.lab), f));
            }
            return mix_stops(lo.lab, hi.lab, f);
        }
        lo = hi;
    }
    return stop_color(lo.lab, gpui);
}

// --- Noise -----------------------------------------------------------------

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn rand2(p: vec2<i32>, salt: u32) -> f32 {
    return f32(pcg(bitcast<u32>(p.x) ^ pcg(bitcast<u32>(p.y) ^ salt))) / 4294967295.0;
}

// Dither before an 8- or 10-bit target quantizes, faded with alpha so a
// premultiplied color stays valid.
fn dithered(c: vec4<f32>, pos: vec2<f32>) -> vec4<f32> {
    if (view.dither <= 0.0 || c.a <= 0.0) {
        return c;
    }
    // Uniform noise just under half a step: a value between two levels
    // rounds to either in proportion, so a ramp's average is exact and
    // shows no bands, while a value already on a level (a flat fill, even
    // after a trip through the float canvas) always lands on that level.
    let n = rand2(vec2<i32>(floor(pos)), 0x9e3779b9u) - 0.5;
    let amp = 0.86 * view.dither * min(1.0, c.a * 4.0);
    return vec4<f32>(clamp(c.rgb + n * amp, vec3<f32>(0.0), vec3<f32>(c.a)), c.a);
}

// Film grain: `base * (1 - a + tex * a)`, which is `base * (1 - a * (1 -
// tex))`, so it is drawn as black at alpha `a * (1 - tex)`. The grain only
// darkens, and in proportion to what is under it, so a dark surface takes a
// few levels of tooth and a light one a deeper texture; white specks would
// lift a dark surface.
//
// `tex` is tuned to a mean of 0.735 and a deviation of 0.210, and adjacent pixels correlate at
// 0.39: that slight smoothing is what reads as film, not as digital noise.
// Each device pixel of the element's own lattice gets a near-Gaussian
// sample: two uniforms from one hash make a triangular value, and the pixel
// plus 0.24 of each of its four neighbours (2w / (1 + 4w^2) =
// 0.39) sums ten uniforms. The lattice is fixed to the element, so the grain
// moves with it and does not swim. Returns the darkening `1 - tex`, 0..1.
fn grain_tap(p: vec2<i32>) -> f32 {
    let h = pcg(bitcast<u32>(p.x) ^ pcg(bitcast<u32>(p.y) ^ 0x6a09e667u));
    let u = vec2<f32>(f32(h & 0xffffu), f32(h >> 16u)) / 65535.0;
    // Triangular on [-1, 1], scaled to unit variance.
    return (u.x + u.y - 1.0) * 2.4494897;
}

fn grain_noise(q: vec2<f32>) -> f32 {
    let c = vec2<i32>(floor(q));
    let ring = grain_tap(c + vec2<i32>(1, 0)) + grain_tap(c - vec2<i32>(1, 0))
        + grain_tap(c + vec2<i32>(0, 1)) + grain_tap(c - vec2<i32>(0, 1));
    // Unit variance: 1 / sqrt(1 + 4 * 0.24^2).
    let z = (grain_tap(c) + 0.24 * ring) * 0.9015;
    // 1 - tex, with tex = 0.735 + 0.210 z clipped to 0..1.
    return clamp(0.2651 - 0.2104 * z, 0.0, 1.0);
}

// --- Shadows ---------------------------------------------------------------

fn erf_approx(x: f32) -> f32 {
    // Abramowitz and Stegun 7.1.26: |error| < 1.5e-7.
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return sign(x) * y;
}

fn phi(x: f32) -> f32 {
    return 0.5 + 0.5 * erf_approx(x * 0.70710678);
}

// Half the shape's width at height y (from the center), for a corner that
// reaches `e` along the edges; negative when the row is outside the shape.
fn half_width(y: f32, half: vec2<f32>, e: f32, squircle: bool) -> f32 {
    let qy = abs(y) - (half.y - e);
    if (qy <= 0.0) {
        return half.x;
    }
    if (qy >= e) {
        return -1.0;
    }
    if (squircle) {
        let e2 = e * e;
        let q2 = qy * qy;
        return half.x - e + sqrt(sqrt(e2 * e2 - q2 * q2));
    }
    return half.x - e + sqrt(e * e - qy * qy);
}

// The shape convolved with a Gaussian of standard deviation `sigma`, at p
// (relative to the shape's center): exact along x with erf, and integrated
// along y over the rows within three sigma. Per-corner radii and squircles
// enter through each row's extent.
fn blurred_shape(p: vec2<f32>, half: vec2<f32>, radii: vec4<f32>, squircle: bool, sigma: f32) -> f32 {
    if (half.x <= 0.0 || half.y <= 0.0) {
        return 0.0;
    }
    if (max(max(radii.x, radii.y), max(radii.z, radii.w)) <= 0.0) {
        let x = phi((half.x - p.x) / sigma) - phi((-half.x - p.x) / sigma);
        let y = phi((half.y - p.y) / sigma) - phi((-half.y - p.y) / sigma);
        return x * y;
    }
    let lo = max(-half.y, p.y - 3.0 * sigma);
    let hi = min(half.y, p.y + 3.0 * sigma);
    if (hi <= lo) {
        return 0.0;
    }
    // Rows clear of every corner span the full width: there the shape is a
    // box and the integral along y has a closed form. So it has too where
    // the corners are more than four sigma away across: what they take
    // from a row changes the result by under 1e-4. Most of a large shadow
    // is one or the other; only the squares around the corners integrate.
    let top = max(reach(radii.x, half, squircle), reach(radii.y, half, squircle));
    let bottom = max(reach(radii.w, half, squircle), reach(radii.z, half, squircle));
    let rows_clear = lo >= top - half.y && hi <= half.y - bottom;
    let columns_clear = abs(p.x) <= half.x - max(top, bottom) - 4.0 * sigma;
    if (rows_clear || columns_clear) {
        let x = phi((half.x - p.x) / sigma) - phi((-half.x - p.x) / sigma);
        return x * (phi((hi - p.y) / sigma) - phi((lo - p.y) / sigma));
    }
    let n = 16;
    let step = (hi - lo) / f32(n);
    var sum = 0.0;
    for (var i = 0; i < n; i = i + 1) {
        let y = lo + (f32(i) + 0.5) * step;
        let top = y < 0.0;
        let wl = half_width(y, half, reach(select(radii.w, radii.x, top), half, squircle), squircle);
        let wr = half_width(y, half, reach(select(radii.z, radii.y, top), half, squircle), squircle);
        if (wl >= 0.0 && wr >= 0.0) {
            let dy = (y - p.y) / sigma;
            sum += exp(-0.5 * dy * dy) * (phi((wr - p.x) / sigma) - phi((-wl - p.x) / sigma));
        }
    }
    return sum * step / (sigma * 2.5066283);
}

fn shadow_shape(inst: Inst, p: vec2<f32>, half: vec2<f32>, squircle: bool, spread: f32, sigma: f32, aa: f32) -> f32 {
    let h = max(half + spread, vec2<f32>(0.0));
    let radii = max(inst.radii + spread * step(vec4<f32>(1e-4), inst.radii), vec4<f32>(0.0));
    if (sigma * aa < 0.2) {
        return coverage(sd_shape(p, h, radii, squircle), aa);
    }
    return blurred_shape(p, h, radii, squircle, sigma);
}

// The GPUI-compatible drop shadow (Falloff::Gpui), adapted from gpui_wgpu's
// `fs_shadow` (Apache-2.0, see THIRD_PARTY.md), in device pixels: `p` from
// the shadow rect's center, `half` its half size, `sigma` the deviation.
fn gpui_gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (sqrt(2.0 * 3.1415926) * sigma);
}

fn gpui_erf(v: vec2<f32>) -> vec2<f32> {
    let s = sign(v);
    let a = abs(v);
    let r1 = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let r2 = r1 * r1;
    return s - s / (r2 * r2);
}

fn gpui_blur_along_x(x: f32, y: f32, sigma: f32, corner: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - corner - abs(y), 0.0);
    let curved = half_size.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * gpui_erf((x + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

// `pixel::round_half_toward_zero`, per component.
fn gpui_round(v: vec2<f32>) -> vec2<f32> {
    return sign(v) * ceil(abs(v) - 0.5);
}

fn gpui_shadow(p: vec2<f32>, half: vec2<f32>, radii: vec4<f32>, sigma: f32) -> f32 {
    let corner = corner_radius(p, radii);
    if (sigma == 0.0) {
        let q = abs(p) - half + corner;
        let d = length(max(q, vec2<f32>(0.0))) + min(0.0, max(q.x, q.y)) - corner;
        return clamp(0.5 - d, 0.0, 1.0);
    }
    let low = p.y - half.y;
    let high = p.y + half.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var alpha = 0.0;
    for (var i = 0; i < 4; i += 1) {
        alpha += gpui_blur_along_x(p.x, p.y - y, sigma, corner, half) * gpui_gaussian(y, sigma) * step;
        y += step;
    }
    return alpha;
}

// --- Sampling --------------------------------------------------------------

// The average of `t` over the box of `r` texels around `c` (texels from
// `origin`), counting nothing outside `size` texels from it: what a
// fragment of a reduced attachment covers of a texel-for-pixel source,
// exactly, without reading past the source's own texels.
fn box_load(t: texture_2d<f32>, origin: vec2<i32>, size: vec2<f32>, c: vec2<f32>, r: vec2<f32>) -> vec4<f32> {
    let lo = max(c - 0.5 * r, vec2<f32>(0.0));
    let hi = min(c + 0.5 * r, size);
    var sum = vec4<f32>(0.0);
    for (var y = floor(lo.y); y < hi.y; y += 1.0) {
        let wy = min(hi.y, y + 1.0) - max(lo.y, y);
        for (var x = floor(lo.x); x < hi.x; x += 1.0) {
            let wx = min(hi.x, x + 1.0) - max(lo.x, x);
            sum += wx * wy * textureLoad(t, origin + vec2<i32>(i32(x), i32(y)), 0);
        }
    }
    return sum / (r.x * r.y);
}

// Cubic B-spline filtering from four bilinear fetches: a smooth (C2)
// upsample of a blurred level, with no blocky bilinear facets.
fn sample_bspline(coord: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let grid = coord - 0.5;
    let index = floor(grid);
    let f = grid - index;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    let w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    let w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    let w3 = f3 / 6.0;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let t0 = (index - 1.0 + w1 / g0 + 0.5) / size;
    let t1 = (index + 1.0 + w3 / g1 + 0.5) / size;
    let a = textureSampleLevel(effect, smooth_sampler, vec2<f32>(t0.x, t0.y), 0.0);
    let b = textureSampleLevel(effect, smooth_sampler, vec2<f32>(t1.x, t0.y), 0.0);
    let c = textureSampleLevel(effect, smooth_sampler, vec2<f32>(t0.x, t1.y), 0.0);
    let d = textureSampleLevel(effect, smooth_sampler, vec2<f32>(t1.x, t1.y), 0.0);
    return g0.y * (g0.x * a + g1.x * b) + g1.y * (g0.x * c + g1.x * d);
}

// --- Primitives ------------------------------------------------------------

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let inst = insts[in.id];
    // Where the fragment is, from its own device position rather than
    // interpolated across a triangle: the same however the box is split
    // into triangles (a ring or the whole box), to the last bit.
    let screen = (in.pos.xy + view.origin) / view.scale;
    let a = inst.xf0;
    let det = a.x * a.w - a.z * a.y;
    let d = screen - inst.xf1.xy;
    var local = in.local;
    if (det != 0.0) {
        local = vec2<f32>(a.w * d.x - a.z * d.y, a.x * d.y - a.y * d.x) / det;
    }
    let kind = u32(inst.xf1.z);
    let flags = u32(inst.xf1.w);
    let squircle = (flags & 1u) != 0u;
    let half = inst.rect.zw * 0.5;
    let p = local - inst.rect.xy - half;
    let clipped = clip_coverage(inst, screen);
    if (clipped <= 0.0) {
        discard;
    }
    // The fragment's device position on the target, wherever the
    // attachment sits.
    let frag = in.pos.xy + view.origin;
    var out = vec4<f32>(0.0);
    var dither = true;
    switch kind {
        case 0u: {
            var cov = 0.0;
            if (all(inst.xf0 == vec4<f32>(1.0, 0.0, 0.0, 1.0))) {
                // A pure move, so the rect was snapped to device pixels.
                // Measure in device pixels from the fragment's own position:
                // a snapped edge then covers exactly 0 or 1 at every scale.
                // (In points, 1.5x leaves thirds, and an edge pixel came out
                // 0.99999, a level short.) Snapped to the frame's device
                // pixels, not a reduced attachment's.
                let s = view.scale * view.reduce;
                let near = round(apply_xf(inst.xf0, inst.xf1.xy, inst.rect.xy) * s) / view.reduce;
                let far = round(apply_xf(inst.xf0, inst.xf1.xy, inst.rect.xy + inst.rect.zw) * s) / view.reduce;
                let hd = (far - near) * 0.5;
                cov = clamp(0.5 - sd_shape(frag - near - hd, hd, inst.radii * view.scale, squircle), 0.0, 1.0);
            } else {
                cov = coverage(sd_shape(p, half, inst.radii, squircle), in.aa);
            }
            out = paint_at(inst, local, frag) * cov;
            dither = u32(inst.paint.x) != 0u && (u32(inst.paint.w) & 2u) == 0u;
        }
        case 1u: {
            let w = inst.p0;
            let k = inst.p1.x;
            let wmax = max(max(w.x, w.y), max(w.z, w.w));
            let o0 = inst.rect.xy - vec2<f32>(w.w, w.x) * k;
            let o1 = inst.rect.xy + inst.rect.zw + vec2<f32>(w.y, w.z) * k;
            let oh = (o1 - o0) * 0.5;
            let orad = inst.radii + wmax * k * step(vec4<f32>(1e-4), inst.radii);
            let outer = coverage(sd_shape(local - o0 - oh, oh, orad, squircle), in.aa);
            let i0 = o0 + vec2<f32>(w.w, w.x);
            let i1 = o1 - vec2<f32>(w.y, w.z);
            var inner = 0.0;
            if (i1.x > i0.x && i1.y > i0.y) {
                let ih = (i1 - i0) * 0.5;
                let irad = max(orad - vec4<f32>(wmax), vec4<f32>(0.0));
                inner = coverage(sd_shape(local - i0 - ih, ih, irad, squircle), in.aa);
            }
            out = paint_at(inst, local, frag) * max(outer - inner, 0.0);
            dither = u32(inst.paint.x) != 0u && (u32(inst.paint.w) & 2u) == 0u;
        }
        case 2u: {
            var a = 0.0;
            // A knockout shadow shows only outside its own shape: where the
            // shape covers the fragment whole there is nothing to work out
            // (most of a large panel's shadow lies under the panel).
            var outside = 1.0;
            if ((flags & 4u) != 0u) {
                outside = 1.0 - coverage(sd_shape(p, half, inst.radii, squircle), in.aa);
                if (outside <= 0.0) {
                    discard;
                }
            }
            if ((flags & 8u) != 0u) {
                // The order of operations matters to the last bit: the moved,
                // spread box covered out to whole device pixels (`cover_bounds`:
                // floor the near edges, ceil the far ones), measured from
                // the fragment's own device position, with the element's
                // radii unspread. (Only produced for untransformed boxes,
                // like GpuiLinear.) The element box is first snapped
                // (absolute edges, midpoints toward zero).
                let s = view.scale * view.reduce;
                let e0 = gpui_round(apply_xf(inst.xf0, inst.xf1.xy, inst.rect.xy) * s) / s;
                let e1 = gpui_round(apply_xf(inst.xf0, inst.xf1.xy, inst.rect.xy + inst.rect.zw) * s) / s;
                let spread = vec2<f32>(inst.p0.w);
                let near = floor((e0 + inst.p0.xy - spread) * s) / view.reduce;
                let far = max(ceil((e1 + inst.p0.xy + spread) * s) / view.reduce, near);
                let h = (far - near) / 2.0;
                let center = near + h;
                a = gpui_shadow(frag - center, h, inst.radii * view.scale, inst.p0.z * view.scale);
                // Undithered.
                dither = false;
            } else {
                a = shadow_shape(inst, p - inst.p0.xy, half, squircle, inst.p0.w, inst.p0.z, in.aa);
            }
            out = inst.color * a * outside;
        }
        case 3u: {
            let own = coverage(sd_shape(p, half, inst.radii, squircle), in.aa);
            let lit = shadow_shape(inst, p - inst.p0.xy, half, squircle, -inst.p0.w, inst.p0.z, in.aa);
            out = inst.color * own * (1.0 - lit);
        }
        case 4u: {
            let own = coverage(sd_shape(p, half, inst.radii, squircle), in.aa);
            // `p0.x` is `a` above: the darkening a fully dark grain pixel
            // takes. A phone's three pixels to the point are about half as
            // large as a computer's two, and the eye mixes grain that fine
            // into a flat colour. There a grain is two pixels wide, which is
            // as large as on the computer.
            let wide = max(1.0, round(view.scale) - 1.0);
            let a = grain_noise((local - inst.rect.xy) * in.aa / wide) * inst.p0.x * own;
            out = vec4<f32>(0.0, 0.0, 0.0, a);
            dither = false;
        }
        case 5u: {
            var cov = 0.0;
            if (view.reduce != 1.0) {
                // On a reduced attachment a fragment covers several texels.
                let c = (local - inst.rect.xy) / inst.rect.zw * inst.p0.zw;
                let r = inst.p0.zw / (inst.rect.zw * view.scale);
                cov = box_load(glyph_atlas, vec2<i32>(inst.p0.xy), inst.p0.zw, c, r).r;
            } else if ((flags & 2u) != 0u) {
                // Glyph quads sit on whole device pixels, so each fragment
                // maps to exactly one texel: no filtering, no blur.
                let texel = inst.p0.xy + (local - inst.rect.xy) * view.scale;
                cov = textureLoad(glyph_atlas, vec2<i32>(floor(texel)), 0).r;
            } else {
                let texel = inst.p0.xy + (local - inst.rect.xy) / inst.rect.zw * inst.p0.zw;
                cov = textureSampleLevel(glyph_atlas, smooth_sampler, texel / vec2<f32>(textureDimensions(glyph_atlas)), 0.0).r;
            }
            if (inst.p1.z > 0.5) {
                // A line running past its box fades out toward its end.
                let way = select(1.0, -1.0, inst.p1.y < inst.p1.x);
                cov *= smoothstep(0.0, 1.0, clamp(way * (inst.p1.y - local.x) / max(way * (inst.p1.y - inst.p1.x), 0.001), 0.0, 1.0));
            }
            out = inst.color * cov;
            dither = false;
        }
        case 6u: {
            let own = coverage(sd_shape(p, half, inst.radii, squircle), in.aa);
            let dest = inst.p2;
            let dh = dest.zw * 0.5;
            let inside = coverage(sd_shape(local - dest.xy - dh, dh, vec4<f32>(0.0), false), in.aa);
            let uv = clamp((local - dest.xy) / dest.zw, vec2<f32>(0.0), vec2<f32>(1.0));
            let texel = clamp(inst.p0.xy + uv * inst.p0.zw, inst.p0.xy + 0.5, inst.p0.xy + inst.p0.zw - 0.5);
            let s = textureSampleLevel(image_atlas, smooth_sampler, texel / vec2<f32>(textureDimensions(image_atlas)), 0.0);
            out = s * inst.color.a * own * inside;
            dither = false;
        }
        case 7u: {
            let d = sd_shape(p, half, inst.radii, squircle);
            let own = coverage(d, in.aa);
            // Refraction: near the rim the backdrop is sampled from further
            // inside, as through the curved edge of a slab of glass. (On the
            // frame's device pixels, which the levels are made of, also from
            // a reduced backdrop canvas.)
            var at = frag * view.reduce;
            let refract = inst.p1.w;
            let band = 3.0 * refract;
            if (refract > 0.0 && d > -band) {
                let e = vec2<f32>(0.5, 0.0);
                let g = vec2<f32>(
                    sd_shape(p + e.xy, half, inst.radii, squircle) - sd_shape(p - e.xy, half, inst.radii, squircle),
                    sd_shape(p + e.yx, half, inst.radii, squircle) - sd_shape(p - e.yx, half, inst.radii, squircle),
                );
                let n = g / max(length(g), 1e-5);
                let k = 1.0 - clamp(-d / band, 0.0, 1.0);
                let shift = -n * refract * k * k;
                at = at + vec2<f32>(inst.xf0.x * shift.x + inst.xf0.z * shift.y, inst.xf0.y * shift.x + inst.xf0.w * shift.y) * view.scale * view.reduce;
            }
            var s = vec4<f32>(0.0);
            if (inst.p1.x <= 1.0) {
                s = textureLoad(effect, vec2<i32>(clamp(floor(at), vec2<f32>(0.0), vec2<f32>(textureDimensions(effect)) - 1.0)), 0);
            } else {
                s = sample_bspline(at / inst.p1.x, inst.p1.yz);
            }
            if (inst.p2.w > 0.0) {
                // Transparent regions of a host-embedded overlay layer carry
                // alpha < 1 behind glass, which would drop out.a below 1 near
                // opaque/transparent boundaries and leak sharp unblurred host
                // pixels from beneath. By linearity of the blur and
                // associativity of source-over, filling (1 - s.a) with the
                // host's underlying base color is mathematically identical to
                // compositing the overlay over that base before blurring.
                let fill_a = max(0.0, 1.0 - s.a) * inst.p2.w;
                s = vec4<f32>(s.rgb + inst.p2.rgb * fill_a, s.a + fill_a);
            }
            if (s.a > 1e-5) {
                var lab = srgb_to_oklab(s.rgb / s.a);
                lab.x = mix(inst.p0.z, inst.p0.w, clamp(lab.x * inst.p0.y, 0.0, 1.0));
                lab = vec3<f32>(lab.x, lab.yz * inst.p0.x);
                s = vec4<f32>(oklab_to_srgb(lab) * s.a, s.a);
            }
            s = inst.color + s * (1.0 - inst.color.a);
            out = s * own;
        }
        case 8u: {
            out = vec4<f32>(0.0, 0.0, 0.0, inst.color.a * coverage(sd_shape(p, half, inst.radii, squircle), in.aa));
            dither = false;
        }
        case 10u: {
            // A host texture: sampled over its fitted rect, clipped to the
            // element's own shape. p0.x > 0.5 forces it opaque.
            let own = coverage(sd_shape(p, half, inst.radii, squircle), in.aa);
            let dest = inst.p2;
            let dh = dest.zw * 0.5;
            let inside = coverage(sd_shape(local - dest.xy - dh, dh, vec4<f32>(0.0), false), in.aa);
            let uv = clamp((local - dest.xy) / dest.zw, vec2<f32>(0.0), vec2<f32>(1.0));
            var s = textureSampleLevel(effect, smooth_sampler, uv, 0.0);
            if (inst.p0.x > 0.5) {
                s = vec4<f32>(s.rgb, 1.0);
            }
            out = s * inst.color.a * own * inside;
            dither = false;
        }
        default: {
            // A canvas or layer, texel for pixel; p0 is where its first
            // texel sits on the target.
            if (view.reduce == 1.0) {
                out = textureLoad(effect, vec2<i32>(floor(frag - inst.p0.xy)), 0) * inst.color.a;
            } else {
                // On a reduced attachment, the texels a fragment covers.
                let size = vec2<f32>(textureDimensions(effect));
                out = box_load(effect, vec2<i32>(0), size, frag * view.reduce - inst.p0.xy, vec2<f32>(view.reduce)) * inst.color.a;
            }
            // Apply the mask to the premultiplied group exactly once. Its
            // coordinates are independent of the backing sheet's origin.
            if (inst.p1.w > 0.0) {
                let distance = dot(inst.p1.xyz, vec3<f32>(screen, 1.0));
                out *= mix(1.0, smoothstep(0.0, 1.0, distance), inst.p1.w);
            }
        }
    }
    out = out * clipped;
    if (dither) {
        out = dithered(out, frag);
    }
    return out;
}
"#;

/// The backdrop chain: box downsamples, then a separable Gaussian at the
/// lowest level. Each draw is one full-target triangle, scissored to the
/// region the chain needs; its parameters come by instance index.
pub(crate) const CHAIN: &str = r#"
struct Step {
    // 1 / source size in texels.
    src_texel: vec2<f32>,
    // Gaussian direction in texels, or (0, 0) for a downsample.
    dir: vec2<f32>,
    sigma: f32,
    taps: f32,
    src_size: vec2<f32>,
    // Where the source's first texel sits on the target, device pixels.
    src_origin: vec2<f32>,
};

@group(0) @binding(0) var<storage, read> chain: array<Step>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(1) @binding(0) var src: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VsOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    out.id = ii;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let step = chain[in.id];
    if (step.dir.x == 0.0 && step.dir.y == 0.0) {
        // A 4x4 box over the source: four bilinear taps one source texel
        // either side of this texel's center.
        let c = in.pos.xy * 2.0 - step.src_origin;
        let t = step.src_texel;
        // Clamped to the source's used size, as the sampler clamps to its
        // edge: a source may be a larger texture than what it holds.
        let lo = vec2<f32>(0.5);
        let hi = step.src_size - 0.5;
        let a = textureSampleLevel(src, smooth_sampler, clamp(c + vec2<f32>(-1.0, -1.0), lo, hi) * t, 0.0);
        let b = textureSampleLevel(src, smooth_sampler, clamp(c + vec2<f32>(1.0, -1.0), lo, hi) * t, 0.0);
        let d = textureSampleLevel(src, smooth_sampler, clamp(c + vec2<f32>(-1.0, 1.0), lo, hi) * t, 0.0);
        let e = textureSampleLevel(src, smooth_sampler, clamp(c + vec2<f32>(1.0, 1.0), lo, hi) * t, 0.0);
        return (a + b + d + e) * 0.25;
    }
    let center = vec2<i32>(floor(in.pos.xy - step.src_origin));
    let limit = vec2<i32>(step.src_size) - 1;
    let n = i32(step.taps);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = -n; i <= n; i = i + 1) {
        let w = exp(-0.5 * f32(i * i) / (step.sigma * step.sigma));
        let at = clamp(center + vec2<i32>(step.dir) * i, vec2<i32>(0), limit);
        sum += textureLoad(src, at, 0) * w;
        total += w;
    }
    return sum / total;
}
"#;
