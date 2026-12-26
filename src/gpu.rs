//! The wgpu renderer.
//!
//! Embed-first: [`Renderer`] never creates a device, a surface or a window.
//! The host passes its own device, an encoder and the texture view to draw
//! into, and chooses whether Secant clears that view or composites over what
//! the host already drew there. [`snapshot`] is the one place that makes its
//! own device, for headless PNG output.
//!
//! Every primitive kind (fills, gradient fills, borders, drop and inner
//! shadows, grain, glyphs, images, backdrops, cuts, group composites) is one
//! instance of one shader, read from a storage buffer: a scene whose
//! primitives share a blend mode is one draw call. Shapes are signed
//! distance fields (per-corner radii, round or squircle corners), so every
//! edge is antialiased to exactly one device pixel; rects are snapped to
//! device pixels whenever they are only translated. Shadows are the exact
//! Gaussian blur of the shape, computed analytically per pixel. Text is
//! glyph coverage masks rasterized once into an atlas at the target's pixel
//! density and placed on whole device pixels.
//!
//! # Cost model
//!
//! * A scene with no backdrop and no group opacity draws straight into the
//!   target: one render pass, one draw call per run of primitives with the
//!   same blend mode (a cut, and each backdrop, breaks a run).
//! * A backdrop draws what its chain reads into a *backdrop canvas*: a
//!   float texture covering only the chains' regions, one pass per run of
//!   primitives between chains. Then the whole frame is drawn straight
//!   into the target in one pass, each backdrop composited from its
//!   chain's result.
//! * A group opacity not on the layer sheet (below), or a cut over the
//!   host's painting in a frame with a backdrop or a layer, switches the
//!   frame to an offscreen float canvas the size of the target instead,
//!   blitted (and dithered) into the target by the frame's last pass,
//!   which then draws whatever came after the last chain or layer
//!   straight into the target.
//! * Backdrops are grouped into *chains*. A chain snapshots what has been
//!   painted so far, box-downsamples it `k` times (`k` grows with the blur
//!   radius, so the work at the bottom level stays a few texels wide) and
//!   blurs the bottom level with a separable Gaussian: `k + 2` small passes,
//!   scissored to the union of the backdrops it serves. Every later backdrop
//!   with the same blur radius whose neighborhood nothing has painted over
//!   since the snapshot shares the chain, so a sidebar of glass tiles is one
//!   chain however many tiles it has. Each backdrop then costs two instances
//!   (an erase and an additive composite, which replace the pixels under it
//!   exactly, transparency included).
//! * A group opacity (an element with children at opacity < 1) draws its
//!   subtree into a float layer and composites it. A layer with no layer
//!   and no backdrop inside, clear of the other such layers, goes on the
//!   *layer sheet*: one float texture covering just those layers, drawn in
//!   one pass before anything else, so it costs neither a pass break nor
//!   the canvas. Any other layer has a texture the size of the target and
//!   costs two pass breaks.
//! * Per frame, the CPU fills one instance buffer (224 bytes per instance),
//!   one stop buffer and one chain-parameter buffer, reusing their memory.
//!   GPU textures are allocated once per target size.
//!
//! [`Renderer::stats`] reports the passes, draw calls, instances, chains
//! and layers of the last frame.

use std::collections::HashMap;

/// The wgpu this renderer is built on, so hosts and tests name the same
/// version.
pub use wgpu;
use std::ops::Range;
use std::path::Path;

use bytemuck::{Pod, Zeroable};
use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Format, Vector};

use crate::gpu_shaders::*;
use crate::image::Bitmap;
use crate::image::ExternalTexture;
use crate::scene::{
    Affine, BorderPlace, Clip, GradientGeometry, GradientRef, Picture, Prim, Quad, Scene, ShadowFx, TextureDraw,
};
use crate::text::GlyphRun;

#[cfg(target_vendor = "apple")]
mod io_surface;
#[cfg(target_os = "ios")]
mod coretext;

const ATLAS_INITIAL: u32 = 512;
const ATLAS_SIZE: u32 = 2048;
const IMAGE_ATLAS_INITIAL: u32 = 512;
const IMAGE_ATLAS: u32 = 2048;
use crate::pixel::SUBPIXEL_BINS;
/// Offscreen canvases and layers: float, so blending in them never bands.
const FLOAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Deepest nesting of group opacities drawn as layers; deeper ones fade
/// each primitive instead.
const MAX_LAYERS: usize = 6;
/// Vertices per instance: a strip around a ring of four quads (see the
/// vertex shader), closed on itself.
const RING_VERTICES: u32 = 10;
/// Most downsample levels of a backdrop chain.
const MAX_LEVEL: usize = 7;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Inst {
    rect: [f32; 4],
    radii: [f32; 4],
    xf0: [f32; 4],
    xf1: [f32; 4],
    clip_rect: [f32; 4],
    clip_radii: [f32; 4],
    clip0: [f32; 4],
    clip1: [f32; 4],
    color: [f32; 4],
    paint: [f32; 4],
    geo: [f32; 4],
    p0: [f32; 4],
    p1: [f32; 4],
    p2: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GStop {
    lab: [f32; 4],
    at: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ChainStep {
    src_texel: [f32; 2],
    dir: [f32; 2],
    sigma: f32,
    taps: f32,
    src_size: [f32; 2],
    /// Where the source's first texel sits on the target, device pixels.
    src_origin: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    size: [f32; 2],
    scale: f32,
    dither: f32,
    origin: [f32; 2],
    /// 1 to draw whole boxes, not rings ([`Renderer::draw_whole_boxes`]).
    whole: f32,
    /// How many times smaller than the frame's device pixels the
    /// attachment's are: 1, or more on a backdrop canvas drawn at a blur
    /// level (see `regionize`).
    reduce: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: u64,
    index: u32,
    glyph: u32,
    /// Font size in device pixels, as bits.
    size: u32,
    bin: u8,
    coords: u64,
}

/// Keep .notdef's advance in the layout, but use a quiet hollow box
/// instead of the font's diagnostic artwork. Like any mask this inherits
/// the run's ink, clip and fade, and is cached in the glyph atlas.
fn missing_glyph(size: f32) -> swash::scale::image::Image {
    let w = (size * 0.42).round().clamp(3.0, 1024.0) as u32;
    let h = (size * 0.56).round().clamp(3.0, 1024.0) as u32;
    let stroke = (size * 0.045).round().clamp(1.0, 64.0) as u32;
    let mut mask = swash::scale::image::Image::new();
    mask.placement = swash::zeno::Placement { left: stroke as i32, top: h as i32, width: w, height: h };
    mask.data = (0..w * h).map(|i| {
        let (x, y) = (i % w, i / w);
        if x.min(w - x - 1).min(y.min(h - y - 1)) < stroke { 128 } else { 0 }
    }).collect();
    mask
}

/// Where a rasterized glyph lives in the atlas, and where its bitmap sits
/// relative to the glyph origin. `None` in the cache means "nothing to draw"
/// (a space).
#[derive(Clone, Copy)]
struct GlyphSlot {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    left: i32,
    top: i32,
}

/// A glyph a font draws in color (emoji): its pixels go in the image
/// atlas, placed like a coverage glyph.
#[derive(Clone)]
struct ColorGlyph {
    bitmap: Bitmap,
    left: i32,
    top: i32,
}

/// Shelf packing in a square texture.
struct Shelves {
    size: u32,
    cursor: (u32, u32),
    shelf: u32,
}

impl Shelves {
    fn new(size: u32) -> Self {
        Shelves { size, cursor: (1, 1), shelf: 0 }
    }

    fn clear(&mut self) {
        self.cursor = (1, 1);
        self.shelf = 0;
    }

    fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width + 2 > self.size || height + 2 > self.size {
            return None;
        }
        if self.cursor.0 + width + 1 > self.size {
            self.cursor = (1, self.cursor.1 + self.shelf + 1);
            self.shelf = 0;
        }
        if self.cursor.1 + height + 1 > self.size {
            return None;
        }
        let at = self.cursor;
        self.cursor.0 += width + 1;
        self.shelf = self.shelf.max(height);
        Some(at)
    }
}

/// A shelf-packed coverage atlas with a CPU copy, grown lazily from 0 -> 512 -> 1024 -> 2048.
struct Atlas {
    size: u32,
    pixels: Vec<u8>,
    shelves: Shelves,
    /// Rows changed since the last upload.
    dirty: Option<(u32, u32)>,
    slots: HashMap<GlyphKey, Option<GlyphSlot>>,
    /// Icons by id and device-pixel size.
    vectors: HashMap<(u64, u32, u32), Option<GlyphSlot>>,
    /// Color glyphs, keyed with bin 0: bitmaps do not move by subpixels.
    colors: HashMap<GlyphKey, ColorGlyph>,
}

impl Atlas {
    fn new() -> Self {
        Atlas {
            size: 0,
            pixels: Vec::new(),
            shelves: Shelves::new(0),
            dirty: None,
            slots: HashMap::new(),
            vectors: HashMap::new(),
            colors: HashMap::new(),
        }
    }

    fn resize(&mut self, size: u32) {
        self.size = size;
        self.pixels.clear();
        self.pixels.resize((size * size) as usize, 0);
        self.shelves = Shelves::new(size);
        self.dirty = Some((0, size));
        self.slots.clear();
        self.vectors.clear();
        self.colors.clear();
    }

    fn clear(&mut self) {
        self.pixels.fill(0);
        self.shelves.clear();
        self.dirty = (self.size > 0).then_some((0, self.size));
        self.slots.clear();
        self.vectors.clear();
        self.colors.clear();
    }

    /// Copy a coverage bitmap in. `None` when the atlas is full or unallocated.
    fn insert(&mut self, width: u32, height: u32, data: &[u8]) -> Option<(u32, u32)> {
        let (x, y) = self.shelves.place(width, height)?;
        for row in 0..height {
            let from = (row * width) as usize;
            let to = ((y + row) * self.size + x) as usize;
            self.pixels[to..to + width as usize].copy_from_slice(&data[from..from + width as usize]);
        }
        let (lo, hi) = self.dirty.unwrap_or((y, y + height));
        self.dirty = Some((lo.min(y), hi.max(y + height)));
        Some((x, y))
    }
}

/// Bitmaps in an RGBA atlas, each stored at the power-of-two reduction
/// nearest above the size it is drawn at. Doubled as it fills, from 512 to 2048;
/// once full at max size, emptied and refilled with what the frame draws.
struct ImageAtlas {
    size: u32,
    texture: Option<wgpu::Texture>,
    shelves: Shelves,
    /// `(bitmap id, halvings)` to the texel rect.
    slots: HashMap<(u64, u32), [u32; 4]>,
    /// Bitmaps uploaded since the atlas was created, for stats and tests.
    uploads: u64,
    /// Bytes uploaded, to see which reductions were stored.
    bytes: u64,
    evictions: u64,
}

fn halve(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let mut sum = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(width - 1);
                    let sy = (y * 2 + dy).min(height - 1);
                    sum += rgba[((sy * width + sx) * 4 + c) as usize] as u32;
                }
                out[((y * w + x) * 4 + c) as usize] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (w, h, out)
}

impl ImageAtlas {
    /// The texel rect of `bitmap` reduced `halvings` times, uploading it if
    /// needed. `None` when the atlas is full or unallocated.
    fn slot(&mut self, queue: &wgpu::Queue, bitmap: &Bitmap, halvings: u32) -> Option<[u32; 4]> {
        let texture = self.texture.as_ref()?;
        if let Some(slot) = self.slots.get(&(bitmap.id(), halvings)) {
            return Some(*slot);
        }
        let (mut w, mut h) = (bitmap.width(), bitmap.height());
        let mut owned: Option<Vec<u8>> = None;
        for _ in 0..halvings {
            let (nw, nh, next) = halve(w, h, owned.as_deref().unwrap_or(bitmap.pixels()));
            (w, h, owned) = (nw, nh, Some(next));
        }
        let (x, y) = self.shelves.place(w, h)?;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            owned.as_deref().unwrap_or(bitmap.pixels()),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.uploads += 1;
        self.bytes += (w * h * 4) as u64;
        let slot = [x, y, w, h];
        self.slots.insert((bitmap.id(), halvings), slot);
        Some(slot)
    }

    fn resize(&mut self, size: u32, texture: wgpu::Texture) {
        self.size = size;
        self.texture = Some(texture);
        self.shelves = Shelves::new(size);
        self.slots.clear();
    }

    fn clear(&mut self) {
        self.shelves.clear();
        self.slots.clear();
        self.evictions += 1;
    }
}

/// What the last frame cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Render passes, including the backdrop chains' and the final blit.
    pub passes: u32,
    pub draw_calls: u32,
    pub instances: u32,
    /// Backdrop chains run (snapshot, downsample, blur).
    pub chains: u32,
    /// Group-opacity layers drawn offscreen.
    pub layers: u32,
    /// Boxes whose fill went undrawn where an opaque box painted later
    /// covers it.
    pub holes: u32,
    /// Whether the frame went through the offscreen canvas.
    pub canvas: bool,
    /// Bitmaps (and bytes) uploaded to the image atlas so far, and times
    /// it was emptied.
    pub image_uploads: u64,
    pub image_bytes: u64,
    pub image_evictions: u64,
    /// `texture(..)` elements not drawn because the host has not supplied
    /// their view with `set_texture`.
    pub missing_textures: u32,
    /// Device pixels of the target drawn again.
    pub pixels: u64,
}

impl FrameStats {
    /// Count another part of the same frame: what each part costs adds up,
    /// what describes the scene or counts for good does not.
    fn add(&mut self, part: &FrameStats) {
        self.passes += part.passes;
        self.draw_calls += part.draw_calls;
        self.instances += part.instances;
        self.chains += part.chains;
        self.pixels += part.pixels;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pipe {
    Over,
    Erase,
    Add,
}

/// The texture a draw samples as its effect input.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tex {
    None,
    /// The canvas or a layer: 0 is the canvas.
    Target(usize),
    /// The layer sheet.
    Sheet,
    /// The backdrop canvas.
    Region,
    Down(usize),
    Tmp(usize),
    Res(usize),
    /// A host texture, by `ExternalTexture::id`.
    External(u64),
}

struct Call {
    pipe: Pipe,
    effect: Tex,
    range: Range<u32>,
}

enum Step {
    /// Draw calls into the canvas (0), a layer, or (direct mode) the host's
    /// target.
    Pass { target: usize, clear: Option<wgpu::Color>, calls: Range<usize> },
    /// Snapshot `source` and blur it into `Res(level)`.
    Chain { source: usize, level: usize, region: [f32; 4], params: u32 },
    /// The canvas into the host's target, then `calls` straight into the
    /// target: what was painted after the last chain or layer reads
    /// nothing back, so it skips a trip through the canvas.
    Blit { calls: Range<usize> },
}

struct Binds {
    target: wgpu::BindGroup,
    float: wgpu::BindGroup,
    sheet: wgpu::BindGroup,
    region: wgpu::BindGroup,
    chain: wgpu::BindGroup,
}

/// The target index of the layer sheet while planning.
const SHEET: usize = usize::MAX;
/// The target index of the backdrop canvas.
const REGION: usize = usize::MAX - 1;

/// How a frame is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Straight into the target.
    Direct,
    /// Straight into the target, after the backdrop chains have read a
    /// canvas covering only what they read.
    Region,
    /// Into a canvas the size of the target, blitted into it.
    Canvas,
}

/// The chain currently open for backdrops to share.
struct Epoch {
    step: usize,
    /// The target the chain reads (under every open layer).
    target: usize,
    level: usize,
    sigma: f32,
}

/// Offscreen textures sized to the target.
struct Offscreen {
    size: (u32, u32),
    canvas: Option<(wgpu::Texture, wgpu::TextureView)>,
    layers: Vec<(wgpu::Texture, wgpu::TextureView)>,
    down: Vec<Option<(wgpu::Texture, wgpu::TextureView)>>,
    tmp: Vec<Option<(wgpu::Texture, wgpu::TextureView)>>,
    res: Vec<Option<(wgpu::Texture, wgpu::TextureView)>>,
    binds: HashMap<Tex, wgpu::BindGroup>,
}

/// The smallest blur level the backdrop canvas is drawn at: half size at
/// most, below which the scene's detail (text, hairlines) would alias before
/// the blur reaches it.
const REGION_LEVEL_MAX: usize = 1;

/// The variance, in device pixels squared, a backdrop canvas drawn at half
/// size spreads its content less than one drawn whole and halved (as
/// `chain_shape` counts the halving). Measured: the value at which the
/// half-size canvas blurs like the whole one (within 2 levels, against
/// 7 with none) and an edge's profile stays the asked Gaussian (blur 4 at
/// 1x is off by 3.6 levels with none). 1 and 2 are each a level worse.
const HALF_CANVAS_SPREAD: f32 = 1.5;

fn level_size(size: (u32, u32), level: usize) -> (u32, u32) {
    let d = 1u32 << level;
    (size.0.div_ceil(d).max(1), size.1.div_ceil(d).max(1))
}

fn float_texture(device: &wgpu::Device, size: (u32, u32), label: &str) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FLOAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// The blur chain's shape for a Gaussian of `sigma` device pixels: how many
/// times to halve, and the Gaussian left to apply at that level (in its
/// texels). The variances of the box downsamples and of the final B-spline
/// upsample are subtracted, so the total is the asked-for blur; the level is
/// the deepest that still leaves at least 1.3 texels, which keeps the result
/// steady when content moves by a pixel.
fn chain_shape(sigma: f32) -> (usize, f32) {
    let want = sigma * sigma;
    let mut level = 0;
    let mut residual = sigma;
    for k in 1..=MAX_LEVEL {
        let scale = (1u32 << (2 * k)) as f32;
        let used = 1.25 * (scale - 1.0) / 3.0 + scale / 3.0;
        let left = (want - used) / scale;
        if left < 1.3 * 1.3 {
            break;
        }
        level = k;
        residual = left.sqrt();
    }
    (level, residual.max(0.05))
}

/// Compiled shaders, pipelines, layouts and shared sampler cached per target
/// format on [`GpuContext`], so additional surfaces and windows skip shader
/// compilation altogether.
#[derive(Debug)]
struct Pipelines {
    target_pipes: [wgpu::RenderPipeline; 3],
    float_pipes: [wgpu::RenderPipeline; 3],
    blit_replace: wgpu::RenderPipeline,
    chain_pipe: wgpu::RenderPipeline,
    main_layout: wgpu::BindGroupLayout,
    effect_layout: wgpu::BindGroupLayout,
    chain_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    blank_bind: wgpu::BindGroup,
}

fn atlas_texture(device: &wgpu::Device, label: &str, size: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Draws a [`Scene`] with the host's own device, into the host's own texture.
pub struct Renderer {
    format: wgpu::TextureFormat,
    /// Draw every primitive's whole box ([`Renderer::draw_whole_boxes`]).
    whole_boxes: bool,
    /// Leave out the boxes that leave holes ([`Renderer::leave_out_covers`]).
    leave_out_covers: bool,
    pipes: std::sync::Arc<Pipelines>,
    view_target: wgpu::Buffer,
    view_float: wgpu::Buffer,
    view_sheet: wgpu::Buffer,
    /// Main bindings for the target, the canvas and the sheet, and the
    /// chain's.
    binds: Option<Binds>,
    /// The layer sheet: its texture, view and binding, and this frame's
    /// rect on the target (device pixels; `None` when no layer is on it).
    sheet: Option<(wgpu::Texture, wgpu::TextureView, wgpu::BindGroup)>,
    sheet_rect: Option<[f32; 4]>,
    /// Draw calls into the sheet, drawn before anything else.
    sheet_calls: Vec<Call>,
    view_region: wgpu::Buffer,
    /// The backdrop canvas: what the chains read, covering only what they
    /// read; and this frame's rect on its level's grid (device pixels at
    /// level 0, halved at each level after).
    region: Option<(wgpu::Texture, wgpu::TextureView, wgpu::BindGroup)>,
    region_rect: Option<[f32; 4]>,
    /// The blur level the backdrop canvas is drawn at.
    region_level: usize,
    /// Per layer in the scene, in order: whether it goes on the sheet.
    hoist: Vec<bool>,
    /// Per primitive, the part of its box an opaque box painted later
    /// covers, left undrawn (see `occlusion_holes`); and that pass's lists.
    holes: Vec<Option<[f32; 4]>>,
    covers: Vec<bool>,
    occluders: Vec<(usize, [f32; 4])>,
    reads: Vec<(usize, [f32; 4])>,
    /// While drawing part of a frame ([`Renderer::render_rect`]): where the
    /// target sits on the frame, device pixels.
    target_rect: Option<[f32; 4]>,
    /// And how much of the target, from its top left, the part covers: the
    /// only pixels drawn.
    part_extent: Option<[u32; 2]>,
    glyph_bind: wgpu::BindGroup,
    image_bind: wgpu::BindGroup,
    /// Host textures, by id.
    textures: HashMap<u64, wgpu::BindGroup>,
    /// The `IOSurface`s each host texture showed lately, where it shows one:
    /// the one bound now is last.
    #[cfg(target_vendor = "apple")]
    io_surfaces: HashMap<u64, Vec<io_surface::Imported>>,
    #[cfg(target_vendor = "apple")]
    io_surface_imports: u64,
    atlas_texture: Option<wgpu::Texture>,
    atlas: Atlas,
    images: ImageAtlas,
    scaler: ScaleContext,
    instances: wgpu::Buffer,
    stops: wgpu::Buffer,
    chain_params: wgpu::Buffer,
    offscreen: Offscreen,
    // Per-frame scratch, kept for its capacity.
    insts: Vec<Inst>,
    gstops: Vec<GStop>,
    params: Vec<ChainStep>,
    calls: Vec<Call>,
    steps: Vec<Step>,
    /// The plan's dirty boxes and open layers, kept between frames.
    scratch: (Vec<[f32; 4]>, Vec<OpenLayer>),
    stats: FrameStats,
    /// Texture draws skipped this frame for want of a view.
    stats_missing: u32,
    last_scale: f32,
}

fn storage_buffer(device: &wgpu::Device, bytes: usize, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(256) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn coords_hash(coords: &[i16]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    coords.hash(&mut hasher);
    hasher.finish()
}

fn texture_layout(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    })
}

fn texture_bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, view: &wgpu::TextureView) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("secant texture"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }],
    })
}

fn dither_for(format: wgpu::TextureFormat) -> f32 {
    use wgpu::TextureFormat as F;
    match format {
        F::Rgb10a2Unorm => 1.0 / 1023.0,
        F::Rgba16Float | F::Rgba32Float | F::Rg11b10Ufloat => 0.0,
        _ => 1.0 / 255.0,
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("secant"),
            source: wgpu::ShaderSource::Wgsl(MAIN.into()),
        });
        let chain_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("secant chain"),
            source: wgpu::ShaderSource::Wgsl(CHAIN.into()),
        });
        let storage = |binding: u32, visibility: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let sampler_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let main_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("secant main"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
                storage(2, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(3),
            ],
        });
        let effect_layout = texture_layout(device, "secant texture");
        let chain_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("secant chain"),
            entries: &[storage(0, wgpu::ShaderStages::FRAGMENT), sampler_entry(1)],
        });
        let main_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("secant"),
            bind_group_layouts: &[Some(&main_layout), Some(&effect_layout), Some(&effect_layout), Some(&effect_layout)],
            immediate_size: 0,
        });
        let chain_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("secant chain"),
            bind_group_layouts: &[Some(&chain_layout), Some(&effect_layout)],
            immediate_size: 0,
        });
        let pipeline = |label: &str,
                        module: &wgpu::ShaderModule,
                        layout: &wgpu::PipelineLayout,
                        format: wgpu::TextureFormat,
                        blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // An erase multiplies what is already there by (1 - coverage): it
        // removes color and alpha together and adds nothing.
        let erase_component = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let erase = wgpu::BlendState { color: erase_component, alpha: erase_component };
        let add_component = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let add = wgpu::BlendState { color: add_component, alpha: add_component };
        let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let target_pipes = [
            pipeline("secant over", &shader, &main_pipeline_layout, format, Some(over)),
            pipeline("secant erase", &shader, &main_pipeline_layout, format, Some(erase)),
            pipeline("secant add", &shader, &main_pipeline_layout, format, Some(add)),
        ];
        let float_pipes = [
            pipeline("secant over (canvas)", &shader, &main_pipeline_layout, FLOAT, Some(over)),
            pipeline("secant erase (canvas)", &shader, &main_pipeline_layout, FLOAT, Some(erase)),
            pipeline("secant add (canvas)", &shader, &main_pipeline_layout, FLOAT, Some(add)),
        ];
        let blit_replace = pipeline("secant blit", &shader, &main_pipeline_layout, format, None);
        let chain_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("secant chain"),
            layout: Some(&chain_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &chain_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &chain_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FLOAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("secant linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = atlas_texture(device, "secant blank", 1, FLOAT);
        let blank_bind = texture_bind(device, &effect_layout, &blank.create_view(&Default::default()));
        Pipelines {
            target_pipes,
            float_pipes,
            blit_replace,
            chain_pipe,
            main_layout,
            effect_layout,
            chain_layout,
            sampler,
            blank_bind,
        }
    }
}

impl Renderer {
    /// Build the pipelines for a target of this format, on the host's device.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::with_pipelines(device, format, std::sync::Arc::new(Pipelines::new(device, format)))
    }

    /// Build a renderer sharing the context's compiled pipelines for `format`.
    pub fn new_in(context: &GpuContext, format: wgpu::TextureFormat) -> Self {
        Self::with_pipelines(&context.device, format, context.pipelines(format))
    }

    fn with_pipelines(device: &wgpu::Device, format: wgpu::TextureFormat, pipes: std::sync::Arc<Pipelines>) -> Self {
        let uniform = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<ViewUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let glyph_bind = pipes.blank_bind.clone();
        let image_bind = pipes.blank_bind.clone();
        Renderer {
            format,
            whole_boxes: false,
            leave_out_covers: false,
            pipes,
            view_target: uniform("secant view"),
            view_float: uniform("secant view (canvas)"),
            view_sheet: uniform("secant view (sheet)"),
            binds: None,
            sheet: None,
            sheet_rect: None,
            sheet_calls: Vec::new(),
            view_region: uniform("secant view (backdrop canvas)"),
            region: None,
            region_rect: None,
            region_level: 0,
            hoist: Vec::new(),
            holes: Vec::new(),
            covers: Vec::new(),
            occluders: Vec::new(),
            reads: Vec::new(),
            target_rect: None,
            part_extent: None,
            glyph_bind,
            image_bind,
            textures: HashMap::new(),
            #[cfg(target_vendor = "apple")]
            io_surfaces: HashMap::new(),
            #[cfg(target_vendor = "apple")]
            io_surface_imports: 0,
            atlas_texture: None,
            atlas: Atlas::new(),
            images: ImageAtlas {
                size: 0,
                texture: None,
                shelves: Shelves::new(0),
                slots: HashMap::new(),
                uploads: 0,
                bytes: 0,
                evictions: 0,
            },
            scaler: ScaleContext::new(),
            instances: storage_buffer(device, 512 * size_of::<Inst>(), "secant instances"),
            stops: storage_buffer(device, 256 * size_of::<GStop>(), "secant stops"),
            chain_params: storage_buffer(device, 64 * size_of::<ChainStep>(), "secant chain"),
            offscreen: Offscreen {
                size: (0, 0),
                canvas: None,
                layers: Vec::new(),
                down: Vec::new(),
                tmp: Vec::new(),
                res: Vec::new(),
                binds: HashMap::new(),
            },
            insts: Vec::new(),
            gstops: Vec::new(),
            params: Vec::new(),
            calls: Vec::new(),
            steps: Vec::new(),
            scratch: (Vec::new(), Vec::new()),
            stats: FrameStats::default(),
            stats_missing: 0,
            last_scale: 1.0,
        }
    }

    /// Drop transient offscreen textures (canvas, layers, blur levels, sheet,
    /// backdrop region). Re-allocated on demand if a later frame needs them.
    pub fn trim(&mut self) {
        self.offscreen.size = (0, 0);
        self.offscreen.canvas = None;
        self.offscreen.layers.clear();
        self.offscreen.down.clear();
        self.offscreen.tmp.clear();
        self.offscreen.res.clear();
        self.offscreen.binds.clear();
        self.sheet = None;
        self.region = None;
    }

    /// [`trim`](Renderer::trim), and let go of the glyphs and pictures kept
    /// for the frames to come: up to 4 MB of glyphs twice over (on the GPU
    /// and off it) and 16 MB of pictures. The next frame puts back what it
    /// shows, which costs it the time to rasterize its glyphs again.
    pub fn release(&mut self) {
        self.trim();
        self.glyph_bind = self.pipes.blank_bind.clone();
        self.image_bind = self.pipes.blank_bind.clone();
        self.atlas_texture = None;
        self.atlas = Atlas::new();
        self.images.size = 0;
        self.images.texture = None;
        self.images.shelves = Shelves::new(0);
        self.images.slots.clear();
        self.scaler = ScaleContext::new();
        self.binds = None;
    }

    /// Draw every primitive over its whole box, as if nothing inside it
    /// could be left out (borders and knockout shadows are drawn as rings
    /// around the part they leave as it is). For tests that the rings
    /// change no pixel.
    #[doc(hidden)]
    pub fn draw_whole_boxes(&mut self, on: bool) {
        self.whole_boxes = on;
    }

    /// Leave out every opaque box that leaves a hole in a box beneath it,
    /// so the hole shows. For tests that the holes are left undrawn.
    #[doc(hidden)]
    pub fn leave_out_covers(&mut self, on: bool) {
        self.leave_out_covers = on;
    }

    /// What the last [`Renderer::render`] cost.
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// Supply the pixels of `texture` (a view of a texture on this
    /// renderer's device, any filterable color format; `TEXTURE_BINDING`
    /// usage). Call again with a new view whenever the host has a new frame;
    /// the tree need not rebuild. A `texture(..)` element whose texture has
    /// no view yet draws nothing.
    pub fn set_texture(&mut self, device: &wgpu::Device, texture: &ExternalTexture, view: &wgpu::TextureView) {
        self.textures.insert(texture.id(), texture_bind(device, &self.pipes.effect_layout, view));
        #[cfg(target_vendor = "apple")]
        self.io_surfaces.remove(&texture.id());
    }

    /// Forget a host texture's view, and the `IOSurface` under it if it has
    /// one: Metal's texture and its hold on the surface go once the frames
    /// using them are done on the GPU.
    pub fn remove_texture(&mut self, texture: &ExternalTexture) {
        self.textures.remove(&texture.id());
        #[cfg(target_vendor = "apple")]
        self.io_surfaces.remove(&texture.id());
    }

    /// Place one run's glyphs, rasterizing any the atlas does not hold yet.
    /// Fails with the atlas that filled up.
    #[allow(clippy::too_many_arguments)]
    fn place_run(
        &mut self,
        queue: &wgpu::Queue,
        run: &GlyphRun,
        origin: [f32; 2],
        color: [f32; 4],
        clip: Option<Clip>,
        xf: Affine,
        fade: Option<[f32; 2]>,
        scale: f32,
    ) -> Result<(), Overflow> {
        let size = run.size * scale;
        let coords = coords_hash(&run.coords);
        // A pure translation is folded into the origin, so glyphs still land
        // on whole device pixels.
        let snapped = xf.is_translation();
        // The fade moves with the text when its move is folded in.
        let fade = if snapped { fade.map(|[a, b]| [a + xf.0[4], b + xf.0[4]]) } else { fade };
        let (origin, xf) =
            if snapped { ([origin[0] + xf.0[4], origin[1] + xf.0[5]], Affine::IDENTITY) } else { (origin, xf) };
        for &(glyph, x, y) in &run.glyphs {
            let (whole, bin, baseline) = crate::pixel::glyph_origin(origin[0] + x, origin[1] + y, scale);
            let bin = bin as f32;
            let key = GlyphKey {
                font: run.font.data.id(),
                index: run.font.index,
                glyph,
                size: size.to_bits(),
                bin: bin as u8,
                coords,
            };
            let slot = match self.atlas.slots.get(&key) {
                Some(slot) => *slot,
                None => {
                    let rendered = if glyph == 0 {
                        Some(missing_glyph(size))
                    } else if let Some(image) = apple_glyph(&run.font, glyph, size, &run.coords, bin / SUBPIXEL_BINS) {
                        image
                    } else {
                        FontRef::from_index(run.font.data.data(), run.font.index as usize).and_then(|font| {
                            let mut scaler = self
                                .scaler
                                .builder(font)
                                .size(size)
                                .hint(false)
                                .normalized_coords(run.coords.iter())
                                .build();
                            Render::new(&[
                                Source::ColorOutline(0),
                                Source::ColorBitmap(StrikeWith::BestFit),
                                Source::Outline,
                            ])
                            .format(Format::Alpha)
                            .offset(Vector::new(bin / SUBPIXEL_BINS, 0.0))
                            .render(&mut scaler, glyph as u16)
                        })
                    };
                    let slot = match rendered {
                        Some(image)
                            if image.content == Content::Color
                                && image.placement.width > 0
                                && image.placement.height > 0 =>
                        {
                            let placement = image.placement;
                            if let Ok(bitmap) = Bitmap::from_rgba(placement.width, placement.height, image.data) {
                                let glyph = ColorGlyph { bitmap, left: placement.left, top: placement.top };
                                self.atlas.colors.insert(GlyphKey { bin: 0, ..key }, glyph);
                            }
                            None
                        }
                        Some(image) if image.placement.width > 0 && image.placement.height > 0 => {
                            let placement = image.placement;
                            let Some((x, y)) = self.atlas.insert(placement.width, placement.height, &image.data) else {
                                return Err(Overflow::Glyphs);
                            };
                            Some(GlyphSlot {
                                x,
                                y,
                                width: placement.width,
                                height: placement.height,
                                left: placement.left,
                                top: placement.top,
                            })
                        }
                        _ => None,
                    };
                    self.atlas.slots.insert(key, slot);
                    slot
                }
            };
            if let Some(slot) = slot {
                let rect = [
                    (whole + slot.left as f32) / scale,
                    (baseline - slot.top as f32) / scale,
                    slot.width as f32 / scale,
                    slot.height as f32 / scale,
                ];
                // A glyph wholly outside its clip costs nothing to skip.
                if clip.is_some_and(|clip| clip.xf.is_identity() && xf.is_identity() && !clip.overlaps(rect)) {
                    continue;
                }
                let mut inst = base(rect, [0.0; 4], false, xf, clip, scale, K_GLYPH, false);
                inst.xf1[3] = if snapped { F_SNAPPED as f32 } else { 0.0 };
                inst.p0 = [slot.x as f32, slot.y as f32, slot.width as f32, slot.height as f32];
                if let Some([a, b]) = fade {
                    inst.p1 = [a, b, 1.0, 0.0];
                }
                inst.color = color;
                self.insts.push(inst);
            } else if let Some(glyph) = self.atlas.colors.get(&GlyphKey { bin: 0, ..key }) {
                // Drawn as a picture, in its own colors at the ink's opacity.
                let (width, height) = (glyph.bitmap.width() as f32, glyph.bitmap.height() as f32);
                let rect = [
                    (whole.round() + glyph.left as f32) / scale,
                    (baseline - glyph.top as f32) / scale,
                    width / scale,
                    height / scale,
                ];
                if clip.is_some_and(|clip| clip.xf.is_identity() && xf.is_identity() && !clip.overlaps(rect)) {
                    continue;
                }
                let bitmap = glyph.bitmap.clone();
                let Some(texels) = self.images.slot(queue, &bitmap, 0) else { return Err(Overflow::Images) };
                let mut inst = base(rect, [0.0; 4], false, xf, clip, scale, K_PICTURE, false);
                inst.xf1[3] = 0.0;
                inst.p0 = texels.map(|v| v as f32);
                inst.p2 = rect;
                // A color glyph fades as a whole, by where its middle is.
                let faded = fade.map_or(1.0, |[a, b]| {
                    let way = if b < a { -1.0 } else { 1.0 };
                    (way * (b - (rect[0] + rect[2] * 0.5)) / (way * (b - a)).max(1e-3)).clamp(0.0, 1.0)
                });
                inst.color = [0.0, 0.0, 0.0, color[3] * faded];
                self.insts.push(inst);
            }
        }
        Ok(())
    }

    /// Place an icon, rasterizing it at this device size if the atlas does
    /// not hold it yet. Returns false if the atlas filled up.
    fn place_vector(&mut self, draw: &crate::scene::VectorDraw, scale: f32) -> bool {
        use swash::zeno::{Cap, Command, Fill, Join, Mask, Stroke, Transform};
        let [x, y, w, h] = draw.rect;
        // On whole device pixels, edge by edge as a box's are, so an icon
        // meets the boxes beside it: a pure translation is folded in first.
        let snapped = draw.xf.is_translation();
        let (ox, oy, xf) = if snapped { (x + draw.xf.0[4], y + draw.xf.0[5], Affine::IDENTITY) } else { (x, y, draw.xf) };
        let edges = |at: f32, size: f32| {
            let (start, across) = (crate::pixel::round_half_toward_zero(at * scale), size * scale);
            // A size of whole pixels stays it wherever the icon goes: the
            // two edges' own rounding errors have no say.
            let whole = across.round();
            if (across - whole).abs() < 1e-3 { (start, whole) } else { (start, crate::pixel::round_half_toward_zero((at + size) * scale) - start) }
        };
        let ((left, dw), (top, dh)) = (edges(ox, w), edges(oy, h));
        if !(dw >= 1.0 && dh >= 1.0 && left.is_finite() && top.is_finite()) {
            return true;
        }
        // Rasterized at most this big; larger icons are drawn scaled up.
        let most = (ATLAS_SIZE / 4) as f32;
        let fit = (most / dw.max(dh)).min(1.0);
        let (pw, ph) = (((dw * fit).round() as u32).max(1), ((dh * fit).round() as u32).max(1));
        let key = (draw.icon.0.id, pw, ph);
        let slot = match self.atlas.vectors.get(&key) {
            Some(slot) => *slot,
            None => {
                let icon = &draw.icon.0;
                let [vx, vy, vw, vh] = icon.view;
                let (sx, sy) = (pw as f32 / vw, ph as f32 / vh);
                let transform = Transform::scale(sx, sy).pre_translate(-vx, -vy);
                let mut coverage = vec![0u8; (pw * ph) as usize];
                let mut commands = Vec::new();
                // The rasterizer works in fixed point: a shape reaching far
                // outside the mask (or with an absurd stroke) is not drawn.
                let reach = 4.0 * (pw.max(ph) as f32) + 64.0;
                let tame = |p: [f32; 2]| {
                    let (x, y) = ((p[0] - vx) * sx, (p[1] - vy) * sy);
                    x.is_finite() && y.is_finite() && x.abs() < reach && y.abs() < reach
                };
                for shape in &icon.shapes {
                    let stroke_ok = match shape.draw {
                        crate::vector::Draw::Stroke { width, .. } => width.is_finite() && width * sx.max(sy) < reach,
                        crate::vector::Draw::Fill { .. } => true,
                    };
                    let points_ok = shape.segs.iter().all(|seg| match *seg {
                        crate::vector::Seg::Move(p) | crate::vector::Seg::Line(p) => tame(p),
                        crate::vector::Seg::Quad(c, p) => tame(c) && tame(p),
                        crate::vector::Seg::Cubic(a, b, p) => tame(a) && tame(b) && tame(p),
                        crate::vector::Seg::Close => true,
                    });
                    if !stroke_ok || !points_ok {
                        continue;
                    }
                    commands.clear();
                    for seg in &shape.segs {
                        commands.push(match *seg {
                            crate::vector::Seg::Move(p) => Command::MoveTo(p.into()),
                            crate::vector::Seg::Line(p) => Command::LineTo(p.into()),
                            crate::vector::Seg::Quad(c, p) => Command::QuadTo(c.into(), p.into()),
                            crate::vector::Seg::Cubic(a, b, p) => Command::CurveTo(a.into(), b.into(), p.into()),
                            crate::vector::Seg::Close => Command::Close,
                        });
                    }
                    let mut mask = Mask::new(&commands[..]);
                    mask.size(pw, ph).transform(Some(transform)).format(Format::Alpha);
                    match shape.draw {
                        crate::vector::Draw::Fill { even_odd } => {
                            mask.style(if even_odd { Fill::EvenOdd } else { Fill::NonZero });
                        }
                        crate::vector::Draw::Stroke { width, cap, join } => {
                            let mut stroke = Stroke::new(width);
                            stroke.cap(match cap {
                                crate::vector::Cap::Butt => Cap::Butt,
                                crate::vector::Cap::Round => Cap::Round,
                                crate::vector::Cap::Square => Cap::Square,
                            });
                            stroke.join(match join {
                                crate::vector::Join::Miter => Join::Miter,
                                crate::vector::Join::Round => Join::Round,
                                crate::vector::Join::Bevel => Join::Bevel,
                            });
                            mask.style(stroke);
                        }
                    }
                    let mut layer = vec![0u8; (pw * ph) as usize];
                    mask.render_into(&mut layer, None);
                    // Shapes in one color add up as coverage over coverage.
                    for (out, &add) in coverage.iter_mut().zip(&layer) {
                        let (a, b) = (*out as u32, add as u32);
                        *out = (a + b - a * b / 255).min(255) as u8;
                    }
                }
                let slot = if coverage.iter().any(|&c| c > 0) {
                    let Some((ax, ay)) = self.atlas.insert(pw, ph, &coverage) else {
                        return false;
                    };
                    Some(GlyphSlot { x: ax, y: ay, width: pw, height: ph, left: 0, top: 0 })
                } else {
                    None
                };
                self.atlas.vectors.insert(key, slot);
                slot
            }
        };
        if let Some(slot) = slot {
            let rect = [left / scale, top / scale, dw / scale, dh / scale];
            let mut inst = base(rect, [0.0; 4], false, xf, draw.clip, scale, K_GLYPH, false);
            // Texel for pixel, unless the mask was made smaller and is
            // stretched (then it is filtered).
            let exact = slot.width as f32 == dw && slot.height as f32 == dh;
            inst.xf1[3] = if snapped && exact { F_SNAPPED as f32 } else { 0.0 };
            inst.p0 = [slot.x as f32, slot.y as f32, slot.width as f32, slot.height as f32];
            inst.color = draw.color;
            self.insts.push(inst);
        }
        true
    }

    /// Turn the scene into instances, draw calls and steps.
    fn prepare(&mut self, queue: &wgpu::Queue, scene: &Scene, scale: f32, clear: Option<wgpu::Color>, mode: Mode) -> Result<(), Overflow> {
        let effects = mode != Mode::Direct;
        self.insts.clear();
        self.stats_missing = 0;
        // Clips around clips come first, never drawn: an instance's clip
        // names the one around it by its place here.
        for clip in &scene.clips {
            let mut inst = Inst::default();
            clip_inputs(&mut inst, clip, scale);
            self.insts.push(inst);
        }
        self.gstops.clear();
        self.params.clear();
        self.calls.clear();
        self.sheet_calls.clear();
        self.steps.clear();
        for stop in &scene.stops {
            self.gstops.push(GStop {
                lab: [stop.oklab[0], stop.oklab[1], stop.oklab[2], stop.alpha],
                at: [stop.at, 0.0, 0.0, 0.0],
            });
        }
        if self.gstops.is_empty() {
            self.gstops.push(GStop::zeroed());
        }
        let first_clear = if effects { Some(clear.unwrap_or(wgpu::Color::TRANSPARENT)) } else { clear };
        // The first pass clears (or loads) the target before anything,
        // a backdrop chain included, reads it.
        self.steps.push(Step::Pass { target: 0, clear: first_clear, calls: 0..0 });
        // The plan's lists live on the renderer between frames, so a frame
        // allocates nothing that grows with the scene beyond the instance
        // buffers.
        let (mut dirty, mut layers) = std::mem::take(&mut self.scratch);
        dirty.clear();
        layers.clear();
        let hoist = std::mem::take(&mut self.hoist);
        let mut plan = Plan { target: 0, clear: None, epoch: None, dirty, layers, layer_count: 0, skipped: 0, hoist, next_layer: 0 };
        self.occlusion_holes(scene, scale);
        let planned = self.plan_prims(queue, scene, scale, effects, &mut plan);
        self.stats.layers = plan.layer_count;
        self.stats.holes = self.holes.iter().filter(|h| h.is_some()).count() as u32;
        self.scratch = (plan.dirty, plan.layers);
        self.hoist = plan.hoist;
        planned?;
        if mode == Mode::Canvas {
            // The blit is the last instance: the whole canvas, opaque.
            let size = self.offscreen.size;
            let rect = [0.0, 0.0, size.0 as f32 / scale, size.1 as f32 / scale];
            let mut inst = base(rect, [0.0; 4], false, Affine::IDENTITY, None, scale, K_COMPOSITE, false);
            inst.color = [0.0, 0.0, 0.0, 1.0];
            self.insts.push(inst);
            // A last canvas pass that only loads draws into the target after
            // the blit instead: the canvas is stored and read once fewer.
            let calls = match self.steps.last() {
                Some(Step::Pass { target: 0, clear: None, calls }) => {
                    let calls = calls.clone();
                    self.steps.pop();
                    calls
                }
                _ => self.calls.len()..self.calls.len(),
            };
            self.steps.push(Step::Blit { calls });
        }
        Ok(())
    }

    fn plan_prims(&mut self, queue: &wgpu::Queue, scene: &Scene, scale: f32, effects: bool, plan: &mut Plan) -> Result<(), Overflow> {
        // Drawing part of a frame that reads nothing back, what lies outside
        // the part is left out, whole groups at a time.
        let part = self.target_rect.zip(self.part_extent).filter(|_| !effects).map(|(at, px)| drawn_part(at, px, scale));
        let mut left_out = 0;
        for (at, prim) in scene.prims.iter().enumerate() {
            if left_out > 0 {
                match prim {
                    Prim::Layer(_) => {
                        plan.next_layer += 1;
                        left_out += 1;
                    }
                    Prim::EndLayer => left_out -= 1,
                    _ => {}
                }
                continue;
            }
            if let Some(part) = part
                && !matches!(prim, Prim::EndLayer)
                && !crate::ui::prim_bounds(prim, scene).is_some_and(|b| overlaps(b, part))
            {
                if matches!(prim, Prim::Layer(_)) {
                    plan.next_layer += 1;
                    left_out = 1;
                }
                continue;
            }
            match prim {
                Prim::Quad(_) if self.leave_out_covers && self.covers[at] => {}
                Prim::Quad(quad) => self.quad(scene, quad, scale, plan, self.holes.get(at).copied().flatten()),
                Prim::Text(text) => {
                    let start = self.insts.len();
                    for run in &text.shaped.runs {
                        self.place_run(queue, run, text.origin, text.color_of(run.style, scene), text.clip, text.xf, text.fade, scale)?;
                    }
                    let end = self.insts.len();
                    self.call_range(plan, Pipe::Over, Tex::None, start..end);
                    if let Some(b) = crate::ui::prim_bounds(prim, scene) {
                        plan.dirty(b);
                    }
                }
                Prim::Picture(picture) => {
                    if !self.picture(queue, picture, scale, plan) {
                        return Err(Overflow::Images);
                    }
                    if let Some(b) = crate::ui::prim_bounds(prim, scene) {
                        plan.dirty(b);
                    }
                }
                Prim::Vector(vector) => {
                    let start = self.insts.len();
                    if !self.place_vector(vector, scale) {
                        return Err(Overflow::Glyphs);
                    }
                    let end = self.insts.len();
                    self.call_range(plan, Pipe::Over, Tex::None, start..end);
                    if let Some(b) = crate::ui::prim_bounds(prim, scene) {
                        plan.dirty(b);
                    }
                }
                Prim::Texture(texture) => {
                    self.external(texture, scale, plan);
                    if let Some(b) = crate::ui::prim_bounds(prim, scene) {
                        plan.dirty(b);
                    }
                }
                Prim::Layer(layer) => {
                    let hoisted = plan.hoist.get(plan.next_layer).copied().unwrap_or(false);
                    plan.next_layer += 1;
                    if hoisted && plan.skipped == 0 && plan.target != SHEET {
                        // Onto the sheet; the epoch stays, since nothing
                        // here touches the target until the composite.
                        plan.layers.push((plan.target, *layer));
                        plan.target = SHEET;
                        plan.layer_count += 1;
                        continue;
                    }
                    if !effects || plan.layers.len() >= MAX_LAYERS || plan.skipped > 0 {
                        plan.skipped += 1;
                        continue;
                    }
                    plan.epoch = None;
                    let depth = plan.layers.len() + 1;
                    plan.layers.push((plan.target, *layer));
                    plan.target = depth;
                    plan.clear = Some(wgpu::Color::TRANSPARENT);
                    plan.layer_count += 1;
                    self.steps.push(Step::Pass { target: depth, clear: plan.clear.take(), calls: self.calls.len()..self.calls.len() });
                }
                Prim::EndLayer => {
                    if plan.skipped > 0 {
                        plan.skipped -= 1;
                        continue;
                    }
                    let Some((parent, layer)) = plan.layers.pop() else { continue };
                    let bounds = layer.bounds;
                    let mut inst = base(bounds, [0.0; 4], false, Affine::IDENTITY, None, scale, K_COMPOSITE, false);
                    inst.color = [0.0, 0.0, 0.0, layer.opacity];
                    if let Some(mask) = layer.mask {
                        let [a, b, c] = mask.ramp;
                        inst.p1 = [a, b, c, mask.strength];
                    }
                    if plan.target == SHEET {
                        plan.target = parent;
                        let origin = self.sheet_rect.map_or([0.0; 2], |r| [r[0], r[1]]);
                        inst.p0 = [origin[0], origin[1], 0.0, 0.0];
                        self.push(plan, inst, Pipe::Over, Tex::Sheet);
                        plan.dirty(bounds);
                        continue;
                    }
                    plan.epoch = None;
                    let depth = plan.target;
                    plan.target = parent;
                    self.push(plan, inst, Pipe::Over, Tex::Target(depth));
                    plan.dirty(bounds);
                }
            }
        }
        Ok(())
    }

    /// Under an opaque box painted later in the same pass, an earlier box's
    /// fill and grain need not be drawn: the later one replaces those
    /// pixels exactly (an opaque fill over anything is itself). Per
    /// primitive, the largest such part of its box, inside the later box's
    /// fully covered interior, into `self.holes` (in the box's own
    /// coordinates). Only boxes outside every layer, moved and not
    /// otherwise transformed; and never where a backdrop painted between
    /// the two reads, which must see what is under the later box.
    fn occlusion_holes(&mut self, scene: &Scene, scale: f32) {
        let (holes, covers, occluders, reads) = (&mut self.holes, &mut self.covers, &mut self.occluders, &mut self.reads);
        holes.clear();
        holes.resize(scene.prims.len(), None);
        covers.clear();
        covers.resize(scene.prims.len(), false);
        occluders.clear();
        reads.clear();
        if self.whole_boxes {
            return;
        }
        let moved = |q: &Quad| q.xf.is_translation().then(|| [q.rect[0] + q.xf.0[4], q.rect[1] + q.xf.0[5], q.rect[2], q.rect[3]]);
        let mut depth = 0usize;
        for (at, prim) in scene.prims.iter().enumerate() {
            match prim {
                Prim::Layer(_) => depth += 1,
                Prim::EndLayer => depth = depth.saturating_sub(1),
                Prim::Quad(q) => {
                    if let Some(fx) = q.backdrop.filter(|fx| !fx.is_identity()) {
                        // What its chain reads, generously: the blur's reach
                        // and the chain's own margin.
                        let reach = 6.0 * fx.sigma + 2.0 * fx.refraction + 16.0 + 64.0 / scale;
                        let b = q.xf.bounds(q.rect);
                        reads.push((at, [b[0] - reach, b[1] - reach, b[2] + 2.0 * reach, b[3] + 2.0 * reach]));
                    }
                    let opaque = depth == 0 && !q.cut && q.color[3] >= 1.0 && q.gradient.is_none() && q.clip.is_none();
                    if let (true, Some(r)) = (opaque, moved(q)) {
                        // In by the roundest corner and a device pixel, every
                        // fragment is covered whole: the corner's center (a
                        // squircle's reaches further but holds it too) and
                        // the antialiased edge's half a pixel.
                        let pad = q.radii.iter().fold(0.0f32, |m, &v| m.max(v)) + 1.0 / scale;
                        let inner = [r[0] + pad, r[1] + pad, r[2] - 2.0 * pad, r[3] - 2.0 * pad];
                        if inner[2] * inner[3] >= MIN_HOLE {
                            occluders.push((at, inner));
                        }
                    }
                }
                _ => {}
            }
        }
        if occluders.is_empty() {
            return;
        }
        let mut depth = 0usize;
        for (at, prim) in scene.prims.iter().enumerate() {
            let q = match prim {
                Prim::Layer(_) => {
                    depth += 1;
                    continue;
                }
                Prim::EndLayer => {
                    depth = depth.saturating_sub(1);
                    continue;
                }
                Prim::Quad(q) if depth == 0 && !q.cut && (q.color[3] > 0.0 || q.gradient.is_some() || q.grain > 0.0) => q,
                _ => continue,
            };
            let Some(r) = moved(q) else { continue };
            let mut best: Option<([f32; 4], usize)> = None;
            for &(later, inner) in occluders.iter().filter(|(o, _)| *o > at) {
                let x0 = inner[0].max(r[0]);
                let y0 = inner[1].max(r[1]);
                let x1 = (inner[0] + inner[2]).min(r[0] + r[2]);
                let y1 = (inner[1] + inner[3]).min(r[1] + r[3]);
                let hole = [x0, y0, x1 - x0, y1 - y0];
                if hole[2] <= 0.0 || hole[3] <= 0.0 || hole[2] * hole[3] < best.map_or(MIN_HOLE, |(b, _)| b[2] * b[3]) {
                    continue;
                }
                if reads.iter().any(|&(read, region)| read > at && read < later && overlaps(region, hole)) {
                    continue;
                }
                best = Some((hole, later));
            }
            if let Some((h, later)) = best {
                holes[at] = Some([h[0] - q.xf.0[4], h[1] - q.xf.0[5], h[2], h[3]]);
                covers[later] = true;
            }
        }
    }

    fn quad(&mut self, scene: &Scene, quad: &Quad, scale: f32, plan: &mut Plan, hole: Option<[f32; 4]>) {
        let flags = if quad.squircle { F_SQUIRCLE } else { 0 };
        let shape = |kind: u32| {
            let mut inst = base(quad.rect, quad.radii, quad.squircle, quad.xf, quad.clip, scale, kind, true);
            inst.xf1[3] = flags as f32;
            inst
        };
        if quad.cut {
            let mut inst = shape(K_ERASE);
            inst.color = quad.color;
            self.push(plan, inst, Pipe::Erase, Tex::None);
            if let Some(b) = crate::ui::prim_bounds(&Prim::Quad(*quad), scene) {
                plan.dirty(b);
            }
            return;
        }
        let shadows: &[ShadowFx] = scene.shadows_of(quad);
        for shadow in shadows.iter().filter(|s| !s.inset) {
            let mut inst = shape(K_SHADOW);
            inst.p0 = [shadow.offset[0], shadow.offset[1], shadow.sigma, shadow.spread];
            inst.color = shadow.color;
            let mut shadow_flags = flags;
            if shadow.knockout {
                shadow_flags |= F_KNOCKOUT;
            }
            if shadow.gpui {
                shadow_flags |= F_GPUI_SHADOW;
            }
            inst.xf1[3] = shadow_flags as f32;
            self.push(plan, inst, Pipe::Over, Tex::None);
        }
        if let Some(fx) = quad.backdrop {
            let identity = fx.is_identity();
            if identity {
                // Nothing to do to the backdrop: the tint is a plain fill.
                if fx.tint[3] > 0.0 {
                    let mut inst = shape(K_FILL);
                    inst.color = fx.tint;
                    self.push(plan, inst, Pipe::Over, Tex::None);
                }
            } else {
                let sigma = fx.sigma * scale;
                let bounds = quad.xf.bounds(quad.rect);
                let reach = 3.0 * fx.sigma + 2.0;
                let need = [bounds[0] - reach, bounds[1] - reach, bounds[2] + 2.0 * reach, bounds[3] + 2.0 * reach];
                let level = self.epoch_for(plan, sigma, need, scale);
                let mut erase = shape(K_ERASE);
                erase.color = [0.0, 0.0, 0.0, 1.0];
                self.push(plan, erase, Pipe::Erase, Tex::None);
                let mut inst = shape(K_BACKDROP);
                inst.p0 = [fx.saturation, fx.brightness, fx.lightness[0], fx.lightness[1]];
                let (w, h) = level_size(self.target_px(scale), level);
                inst.p1 = [(1u32 << level) as f32, w as f32, h as f32, fx.refraction];
                inst.p2 = fx.under;
                inst.color = fx.tint;
                self.push(plan, inst, Pipe::Add, Tex::Res(level));
            }
        }
        // The part an opaque box painted later covers is left undrawn.
        let holed = |mut inst: Inst| {
            if let Some(hole) = hole {
                inst.xf1[3] = (flags | F_HOLE) as f32;
                inst.p2 = hole;
            }
            inst
        };
        if quad.color[3] > 0.0 || quad.gradient.is_some() {
            let mut inst = holed(shape(K_FILL));
            inst.color = quad.color;
            if let Some(gradient) = &quad.gradient {
                gradient_inputs(&mut inst, gradient);
            }
            self.push(plan, inst, Pipe::Over, Tex::None);
        }
        if quad.grain > 0.0 {
            let mut inst = holed(shape(K_GRAIN));
            inst.p0 = [quad.grain, 0.0, 0.0, 0.0];
            self.push(plan, inst, Pipe::Over, Tex::None);
        }
        for shadow in shadows.iter().filter(|s| s.inset) {
            let mut inst = shape(K_INNER);
            inst.p0 = [shadow.offset[0], shadow.offset[1], shadow.sigma, shadow.spread];
            inst.color = shadow.color;
            self.push(plan, inst, Pipe::Over, Tex::None);
        }
        if quad.has_border() {
            let mut inst = shape(K_BORDER);
            let device = 1.0 / scale;
            inst.p0 = if quad.hairline {
                quad.border_widths.map(|w| if w > 0.0 { device } else { 0.0 })
            } else if quad.xf.is_translation() {
                // Whole device pixels, at least one: see `pixel`.
                quad.border_widths.map(|w| crate::pixel::snap_stroke(w, scale))
            } else {
                quad.border_widths
            };
            inst.p1 = [
                match quad.border_place {
                    BorderPlace::Inside => 0.0,
                    BorderPlace::Center => 0.5,
                    BorderPlace::Outside => 1.0,
                },
                0.0,
                0.0,
                0.0,
            ];
            inst.color = quad.border_color;
            if let Some(gradient) = &quad.border_gradient {
                gradient_inputs(&mut inst, gradient);
            }
            self.push(plan, inst, Pipe::Over, Tex::None);
        }
        if let Some(b) = crate::ui::prim_bounds(&Prim::Quad(*quad), scene) {
            plan.dirty(b);
        }
    }

    fn target_px(&self, _scale: f32) -> (u32, u32) {
        self.offscreen.size
    }

    /// The chain a backdrop needing `need` (target space) at `sigma` device
    /// pixels samples: the open one when nothing painted since its snapshot
    /// touches `need`, or a new one.
    ///
    /// Inside a layer the chain reads the target under the whole open layer
    /// stack, not the layer: a layer starts out empty, and what a faded
    /// group's glass shows is the page beneath the group. The layer then
    /// holds that page blurred, and its composite at the group's opacity
    /// blends the blur over the sharp page, as the fade asks, instead of
    /// blurring nothing until the fade ends.
    fn epoch_for(&mut self, plan: &mut Plan, sigma: f32, need: [f32; 4], scale: f32) -> usize {
        let (level, residual) = chain_shape(sigma);
        let margin = (4.0 * (1u32 << level) as f32 + 2.0 * (1u32 << level) as f32) / scale;
        let need = [need[0] - margin, need[1] - margin, need[2] + 2.0 * margin, need[3] + 2.0 * margin];
        let source = plan.layers.first().map_or(plan.target, |&(root, ..)| root);
        if let Some(epoch) = &mut plan.epoch
            && epoch.target == source
            && epoch.level == level
            && (epoch.sigma - sigma).abs() < 0.01
            && !plan.dirty.iter().any(|d| overlaps(*d, need))
            && let Step::Chain { region, .. } = &mut self.steps[epoch.step]
        {
            *region = union(*region, need);
            return level;
        }
        let params = self.params.len() as u32;
        let size = self.offscreen.size;
        for k in 1..=level {
            let (w, h) = level_size(size, k - 1);
            self.params.push(ChainStep {
                src_texel: [1.0 / w as f32, 1.0 / h as f32],
                dir: [0.0, 0.0],
                sigma: 0.0,
                taps: 0.0,
                src_size: [w as f32, h as f32],
                src_origin: [0.0; 2],
            });
        }
        let (w, h) = level_size(size, level);
        let taps = (3.0 * residual).ceil().min(32.0);
        for dir in [[1.0, 0.0], [0.0, 1.0]] {
            self.params.push(ChainStep {
                src_texel: [1.0 / w as f32, 1.0 / h as f32],
                dir,
                sigma: residual,
                taps,
                src_size: [w as f32, h as f32],
                src_origin: [0.0; 2],
            });
        }
        let step = self.steps.len();
        self.steps.push(Step::Chain { source, level, region: need, params });
        plan.epoch = Some(Epoch { step, target: source, level, sigma });
        plan.dirty.clear();
        level
    }

    fn picture(&mut self, queue: &wgpu::Queue, picture: &Picture, scale: f32, plan: &mut Plan) -> bool {
        let shown = picture.xf.scale_factor() * scale;
        let (dw, dh) = (picture.dest[2] * shown, picture.dest[3] * shown);
        // The smallest reduction that is still at least as large as it is
        // drawn: a 128 px favicon shown at 32 device px is stored at 32.
        let mut halvings = 0;
        let (mut w, mut h) = (picture.bitmap.width() as f32, picture.bitmap.height() as f32);
        while (w / 2.0 >= dw && h / 2.0 >= dh && w >= 2.0 && h >= 2.0) || w > IMAGE_ATLAS as f32 - 2.0 || h > IMAGE_ATLAS as f32 - 2.0 {
            w /= 2.0;
            h /= 2.0;
            halvings += 1;
        }
        let Some(slot) = self.images.slot(queue, &picture.bitmap, halvings) else { return false };
        let flags = if picture.squircle { F_SQUIRCLE } else { 0 };
        let mut inst = base(picture.rect, picture.radii, picture.squircle, picture.xf, picture.clip, scale, K_PICTURE, true);
        inst.xf1[3] = flags as f32;
        inst.p0 = slot.map(|v| v as f32);
        inst.p2 = picture.dest;
        inst.color = [0.0, 0.0, 0.0, picture.opacity];
        self.push(plan, inst, Pipe::Over, Tex::None);
        true
    }

    fn external(&mut self, texture: &TextureDraw, scale: f32, plan: &mut Plan) {
        let id = texture.texture.id();
        if !self.textures.contains_key(&id) {
            self.stats_missing += 1;
            return;
        }
        let flags = if texture.squircle { F_SQUIRCLE } else { 0 };
        let mut inst = base(texture.rect, texture.radii, texture.squircle, texture.xf, texture.clip, scale, K_TEXTURE, true);
        inst.xf1[3] = flags as f32;
        inst.p0 = [if texture.texture.is_opaque() { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0];
        inst.p2 = texture.dest;
        inst.color = [0.0, 0.0, 0.0, texture.opacity];
        self.push(plan, inst, Pipe::Over, Tex::External(id));
    }

    fn push(&mut self, plan: &mut Plan, inst: Inst, pipe: Pipe, effect: Tex) {
        let at = self.insts.len() as u32;
        self.insts.push(inst);
        self.call_range(plan, pipe, effect, at as usize..at as usize + 1);
    }

    /// Record a draw of `range` instances, extending the last call when it
    /// is the same kind of draw into the same target.
    fn call_range(&mut self, plan: &mut Plan, pipe: Pipe, effect: Tex, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let range = range.start as u32..range.end as u32;
        if plan.target == SHEET {
            if let Some(last) = self.sheet_calls.last_mut()
                && last.pipe == pipe
                && last.effect == effect
                && last.range.end == range.start
            {
                last.range.end = range.end;
            } else {
                self.sheet_calls.push(Call { pipe, effect, range });
            }
            return;
        }
        let open = matches!(self.steps.last(), Some(Step::Pass { target, .. }) if *target == plan.target);
        if !open {
            let at = self.calls.len();
            self.steps.push(Step::Pass { target: plan.target, clear: plan.clear.take(), calls: at..at });
        }
        let count = self.calls.len();
        if let Some(Step::Pass { calls, .. }) = self.steps.last()
            && calls.end == count
            && calls.start < calls.end
            && let Some(last) = self.calls.last_mut()
            && last.pipe == pipe
            && last.effect == effect
            && last.range.end == range.start
        {
            last.range.end = range.end;
            return;
        }
        self.calls.push(Call { pipe, effect, range });
        if let Some(Step::Pass { calls, .. }) = self.steps.last_mut() {
            calls.end = self.calls.len();
        }
    }

    /// Make the offscreen textures match a target of `size` device pixels.
    fn ensure_offscreen(&mut self, device: &wgpu::Device, size: (u32, u32), layers: usize, levels: u32, canvas: bool) {
        let level = (levels != 0).then(|| 31 - levels.leading_zeros() as usize);
        let off = &mut self.offscreen;
        if off.size != size {
            off.size = size;
            off.canvas = None;
            off.layers.clear();
            off.down.clear();
            off.tmp.clear();
            off.res.clear();
            off.binds.clear();
        }
        if canvas && off.canvas.is_none() {
            let canvas = float_texture(device, size, "secant canvas");
            off.binds.insert(Tex::Target(0), texture_bind(device, &self.pipes.effect_layout, &canvas.1));
            off.canvas = Some(canvas);
        }
        while off.layers.len() < layers {
            let layer = float_texture(device, size, "secant layer");
            off.binds.insert(Tex::Target(off.layers.len() + 1), texture_bind(device, &self.pipes.effect_layout, &layer.1));
            off.layers.push(layer);
        }
        if let Some(level) = level {
            for list in [&mut off.down, &mut off.tmp, &mut off.res] {
                while list.len() <= level {
                    list.push(None);
                }
            }
            for k in 0..=level {
                let dims = level_size(size, k);
                if k > 0 && off.down[k].is_none() {
                    let t = float_texture(device, dims, "secant blur level");
                    off.binds.insert(Tex::Down(k), texture_bind(device, &self.pipes.effect_layout, &t.1));
                    off.down[k] = Some(t);
                }
                if levels & (1 << k) != 0 {
                    if off.tmp[k].is_none() {
                        let t = float_texture(device, dims, "secant blur");
                        off.binds.insert(Tex::Tmp(k), texture_bind(device, &self.pipes.effect_layout, &t.1));
                        off.tmp[k] = Some(t);
                    }
                    if off.res[k].is_none() {
                        let t = float_texture(device, dims, "secant blurred");
                        off.binds.insert(Tex::Res(k), texture_bind(device, &self.pipes.effect_layout, &t.1));
                        off.res[k] = Some(t);
                    }
                }
            }
        }
    }

    /// Which of the scene's layers go on the sheet, into `self.hoist`:
    /// those with no layer and no backdrop inside (nothing on them reads
    /// what is under them, so they can be drawn before everything) whose
    /// bounds stay clear of every other such layer's (they share one
    /// texture). Returns whether any layer is left for the canvas, and the
    /// union of the sheet's layers, those outside `part` left out.
    fn hoisting(&mut self, scene: &Scene, scale: f32, part: Option<[f32; 4]>) -> (bool, Option<[f32; 4]>) {
        self.hoist.clear();
        let mut taken: Vec<[f32; 4]> = Vec::new();
        let mut unhoisted = false;
        let mut sheet: Option<[f32; 4]> = None;
        // Room for antialiasing past a layer's bounds, logical pixels.
        let pad = 2.0 / scale;
        for (at, prim) in scene.prims.iter().enumerate() {
            let Prim::Layer(layer) = prim else { continue };
            let mut depth = 0;
            let mut leaf = true;
            for inner in &scene.prims[at + 1..] {
                match inner {
                    Prim::Layer(_) => {
                        leaf = false;
                        depth += 1;
                    }
                    Prim::EndLayer if depth == 0 => break,
                    Prim::EndLayer => depth -= 1,
                    Prim::Quad(q) if q.backdrop.is_some_and(|fx| !fx.is_identity()) => leaf = false,
                    _ => {}
                }
            }
            let b = layer.bounds;
            let padded = [b[0] - pad, b[1] - pad, b[2] + 2.0 * pad, b[3] + 2.0 * pad];
            let fits = leaf && b.iter().all(|v| v.is_finite()) && !taken.iter().any(|t| overlaps(*t, padded));
            self.hoist.push(fits);
            if fits {
                taken.push(padded);
                if b[2] > 0.0 && b[3] > 0.0 && part.is_none_or(|part| overlaps(b, part)) {
                    sheet = Some(sheet.map_or(b, |u| union(u, b)));
                }
            } else {
                unhoisted = true;
            }
        }
        (unhoisted, sheet)
    }

    /// Turn a frame planned onto the canvas into one drawn straight into the
    /// target: everything up to the last chain is drawn into the backdrop
    /// canvas, which covers only what the chains read, and then all of it
    /// into the target in one pass.
    fn regionize(&mut self, device: &wgpu::Device, px: (u32, u32), scale: f32, clear: Option<wgpu::Color>) {
        let Some(last) = self.steps.iter().rposition(|s| matches!(s, Step::Chain { .. })) else {
            // No backdrop on screen: one pass, as if there were none.
            self.steps.clear();
            self.steps.push(Step::Pass { target: 0, clear, calls: 0..self.calls.len() });
            return;
        };
        let mut read: Option<[f32; 4]> = None;
        for step in &mut self.steps[..=last] {
            match step {
                Step::Pass { target, .. } => *target = REGION,
                Step::Chain { source, region, .. } => {
                    *source = REGION;
                    read = Some(read.map_or(*region, |u| union(u, *region)));
                }
                Step::Blit { .. } => {}
            }
        }
        self.steps.truncate(last + 1);
        self.steps.push(Step::Pass { target: 0, clear, calls: 0..self.calls.len() });
        // Every chain downsamples before it blurs; the canvas is drawn
        // straight at the first levels they all share, not at full size and
        // then halved: a quarter (or a sixteenth) of the pixels, and the
        // passes that would have halved it skipped. Its antialiased edges
        // cover a level texel as the halving averaged them, and the blur
        // that follows is wider than the difference.
        let level = self
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Chain { level, .. } => Some(*level),
                _ => None,
            })
            .min()
            .unwrap_or(0)
            .min(REGION_LEVEL_MAX);
        self.region_level = level;
        let d = (1u32 << level) as f32;
        let (lw, lh) = level_size(px, level);
        let rect = read.and_then(|u| {
            let x0 = (u[0] * scale / d).floor().max(0.0);
            let y0 = (u[1] * scale / d).floor().max(0.0);
            let x1 = ((u[0] + u[2]) * scale / d).ceil().min(lw as f32);
            let y1 = ((u[1] + u[3]) * scale / d).ceil().min(lh as f32);
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
        });
        // Off screen entirely, the chains still run on a texel of nothing.
        let rect = rect.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let need = (rect[2] as u32, rect[3] as u32);
        if !self.region.as_ref().is_some_and(|(t, ..)| t.width() >= need.0 && t.height() >= need.1) {
            let size = (need.0.next_multiple_of(256).min(lw.max(need.0)), need.1.next_multiple_of(256).min(lh.max(need.1)));
            let (texture, view) = float_texture(device, size, "secant backdrop canvas");
            let bind = texture_bind(device, &self.pipes.effect_layout, &view);
            self.region = Some((texture, view, bind));
        }
        self.region_rect = Some(rect);
        let (w, h) = self.region.as_ref().map(|(t, ..)| (t.width() as f32, t.height() as f32)).expect("allocated");
        // Each chain's first step reads the backdrop canvas (the
        // downsamples into the levels it is drawn at are skipped): texels of
        // the texture, clamped to the part of it this frame uses. The
        // spread the half-size canvas lacks against a halving (see
        // `HALF_CANVAS_SPREAD`) goes to the Gaussian at the chain's bottom.
        for step in &self.steps {
            if let Step::Chain { params, level: bottom, .. } = step {
                if level > 0 {
                    let at = *params as usize + bottom;
                    let extra = HALF_CANVAS_SPREAD / (1u32 << (2 * bottom)) as f32;
                    for p in &mut self.params[at..at + 2] {
                        p.sigma = (p.sigma * p.sigma + extra).sqrt();
                        p.taps = (3.0 * p.sigma).ceil().min(32.0);
                    }
                }
                let first = &mut self.params[*params as usize + level];
                first.src_texel = [1.0 / w, 1.0 / h];
                first.src_size = [rect[2], rect[3]];
                first.src_origin = [rect[0], rect[1]];
            }
        }
    }

    /// A sheet of at least `need` device pixels.
    fn ensure_sheet(&mut self, device: &wgpu::Device, need: (u32, u32), px: (u32, u32)) {
        if let Some((texture, ..)) = &self.sheet
            && texture.width() >= need.0
            && texture.height() >= need.1
        {
            return;
        }
        // Rounded up, so a layer that grows a little reuses it.
        let size = (need.0.next_multiple_of(256).min(px.0.max(need.0)), need.1.next_multiple_of(256).min(px.1.max(need.1)));
        let (texture, view) = float_texture(device, size, "secant layer sheet");
        let bind = texture_bind(device, &self.pipes.effect_layout, &view);
        self.sheet = Some((texture, view, bind));
    }

    fn effect_bind(&self, tex: Tex) -> &wgpu::BindGroup {
        if let Tex::External(id) = tex {
            return self.textures.get(&id).unwrap_or(&self.pipes.blank_bind);
        }
        if let (Tex::Sheet, Some((.., bind))) = (tex, &self.sheet) {
            return bind;
        }
        if let (Tex::Region, Some((.., bind))) = (tex, &self.region) {
            return bind;
        }
        self.offscreen.binds.get(&tex).unwrap_or(&self.pipes.blank_bind)
    }

    /// Draw `scene` into `target`.
    ///
    /// `size` is the target in logical pixels and `scale` its device pixel
    /// ratio. With `clear: Some(color)` the target is cleared first; with
    /// `None` Secant composites over what the host already drew. (With a
    /// backdrop or a group opacity in the scene, Secant paints offscreen and
    /// composites the result: backdrops then sample Secant's own painting,
    /// and a `.cut()` erases Secant's painting but not the host's.)
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (f32, f32),
        scale: f32,
        scene: &Scene,
        clear: Option<[f64; 4]>,
    ) {
        self.render_part(device, queue, encoder, target, size, scale, scene, clear, None);
    }

    /// Draw part of the frame [`Renderer::render`] would draw into `target`:
    /// `rect` is where `target` sits on the frame, its origin and the
    /// target's own size, device pixels; only `extent` of it, from its top
    /// left, is drawn (a target kept at the largest part's size draws a
    /// small part's pixels, not its own). Everything that reaches into it is
    /// drawn exactly as the whole frame has it there.
    /// Returns false, having drawn nothing, for a frame that has to go
    /// through the full canvas (a layer that nests or overlaps another, or
    /// a cut over the host's painting with a backdrop or layer).
    #[allow(clippy::too_many_arguments)]
    pub fn render_rect(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (f32, f32),
        scale: f32,
        scene: &Scene,
        clear: Option<[f64; 4]>,
        rect: [u32; 4],
        extent: [u32; 2],
    ) -> bool {
        self.part_extent = Some([extent[0].min(rect[2]), extent[1].min(rect[3])]);
        let drawn = self.render_part(device, queue, encoder, target, size, scale, scene, clear, Some(rect));
        self.part_extent = None;
        drawn
    }

    #[allow(clippy::too_many_arguments)]
    fn render_part(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (f32, f32),
        scale: f32,
        scene: &Scene,
        clear: Option<[f64; 4]>,
        part: Option<[u32; 4]>,
    ) -> bool {
        let px = (((size.0 * scale).round() as u32).max(1), ((size.1 * scale).round() as u32).max(1));
        let backdrops = scene.prims.iter().any(|prim| matches!(prim, Prim::Quad(quad) if quad.backdrop.is_some_and(|fx| !fx.is_identity())));
        let shown = part.zip(self.part_extent).filter(|_| !backdrops).map(|(at, px)| drawn_part(at.map(|v| v as f32), px, scale));
        let (unhoisted, sheet) = self.hoisting(scene, scale, shown);
        // Over the host's painting, a cut in a scene with a backdrop or a
        // layer erases Secant's painting and not the host's: the canvas
        // keeps that.
        let cut = clear.is_none() && scene.prims.iter().any(|p| matches!(p, Prim::Quad(q) if q.cut));
        let mode = if unhoisted || (cut && (backdrops || !self.hoist.is_empty())) {
            Mode::Canvas
        } else if backdrops {
            Mode::Region
        } else {
            Mode::Direct
        };
        let effects = mode != Mode::Direct;
        if part.is_some() && mode == Mode::Canvas {
            return false;
        }
        self.target_rect = part.map(|r| r.map(|v| v as f32));
        self.sheet_rect = sheet.and_then(|u| {
            let x0 = ((u[0] * scale).floor() - 2.0).max(0.0);
            let y0 = ((u[1] * scale).floor() - 2.0).max(0.0);
            let x1 = (((u[0] + u[2]) * scale).ceil() + 2.0).min(px.0 as f32);
            let y1 = (((u[1] + u[3]) * scale).ceil() + 2.0).min(px.1 as f32);
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
        });
        if let Some(rect) = self.sheet_rect {
            self.ensure_sheet(device, (rect[2] as u32, rect[3] as u32), px);
        }
        if effects && self.offscreen.size != px {
            self.ensure_offscreen(device, px, 0, 0, false);
        }
        self.last_scale = scale;
        let clear = clear.map(|[r, g, b, a]| wgpu::Color { r, g, b, a });
        let mut evicted_glyphs = false;
        let mut evicted_images = false;
        for _ in 0..8 {
            match self.prepare(queue, scene, scale, clear, mode) {
                Ok(()) => break,
                Err(Overflow::Glyphs) => {
                    if self.atlas.size < ATLAS_SIZE {
                        let next = if self.atlas.size == 0 { ATLAS_INITIAL } else { (self.atlas.size * 2).min(ATLAS_SIZE) };
                        let tex = atlas_texture(device, "secant glyph atlas", next, wgpu::TextureFormat::R8Unorm);
                        self.glyph_bind = texture_bind(device, &self.pipes.effect_layout, &tex.create_view(&Default::default()));
                        self.atlas_texture = Some(tex);
                        self.atlas.resize(next);
                    } else if !evicted_glyphs {
                        evicted_glyphs = true;
                        self.atlas.clear();
                    } else {
                        break;
                    }
                }
                Err(Overflow::Images) => {
                    if self.images.size < IMAGE_ATLAS {
                        let next = if self.images.size == 0 { IMAGE_ATLAS_INITIAL } else { (self.images.size * 2).min(IMAGE_ATLAS) };
                        let tex = atlas_texture(device, "secant image atlas", next, wgpu::TextureFormat::Rgba8Unorm);
                        self.image_bind = texture_bind(device, &self.pipes.effect_layout, &tex.create_view(&Default::default()));
                        self.images.resize(next, tex);
                    } else if !evicted_images {
                        evicted_images = true;
                        self.images.clear();
                    } else {
                        break;
                    }
                }
            }
        }
        self.region_rect = None;
        if mode == Mode::Region {
            self.regionize(device, px, scale, clear);
        }
        if effects {
            let levels = self
                .steps
                .iter()
                .fold(0u32, |mask, step| match step {
                    Step::Chain { level, .. } => mask | (1 << level),
                    _ => mask,
                });
            // Every layer on the canvas opens a pass on its own texture
            // (those on the sheet need none).
            let depth = self.steps.iter().fold(0, |d, step| match step {
                Step::Pass { target, .. } if *target < REGION => d.max(*target),
                _ => d,
            });
            self.ensure_offscreen(device, px, depth, levels, mode == Mode::Canvas);
        }
        if let (Some((from, to)), Some(tex)) = (self.atlas.dirty.take(), &self.atlas_texture) {
            let stride = self.atlas.size;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: from, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &self.atlas.pixels[(from * stride) as usize..(to * stride) as usize],
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
                wgpu::Extent3d { width: stride, height: to - from, depth_or_array_layers: 1 },
            );
        }
        self.upload(device, queue, size, scale);
        self.execute(encoder, target, px, mode, clear.is_some());
        if mode == Mode::Direct && self.sheet_rect.is_none() && (self.offscreen.canvas.is_some() || !self.offscreen.layers.is_empty() || !self.offscreen.down.is_empty() || self.region.is_some() || self.sheet.is_some()) {
            self.trim();
        }
        true
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, size: (f32, f32), scale: f32) {
        let mut rebind = self.binds.is_none();
        let grow = |buffer: &mut wgpu::Buffer, bytes: usize, label: &str| {
            if buffer.size() < bytes as u64 {
                *buffer = storage_buffer(device, bytes.next_power_of_two(), label);
                true
            } else {
                false
            }
        };
        rebind |= grow(&mut self.instances, self.insts.len().max(1) * size_of::<Inst>(), "secant instances");
        rebind |= grow(&mut self.stops, self.gstops.len().max(1) * size_of::<GStop>(), "secant stops");
        rebind |= grow(&mut self.chain_params, self.params.len().max(1) * size_of::<ChainStep>(), "secant chain");
        if rebind {
            let main = |uniform: &wgpu::Buffer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("secant main"),
                    layout: &self.pipes.main_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: self.instances.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: self.stops.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.pipes.sampler) },
                    ],
                })
            };
            let chain = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("secant chain"),
                layout: &self.pipes.chain_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.chain_params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.pipes.sampler) },
                ],
            });
            self.binds = Some(Binds {
                target: main(&self.view_target),
                float: main(&self.view_float),
                sheet: main(&self.view_sheet),
                region: main(&self.view_region),
                chain,
            });
        }
        if !self.insts.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.insts));
        }
        queue.write_buffer(&self.stops, 0, bytemuck::cast_slice(&self.gstops));
        if !self.params.is_empty() {
            queue.write_buffer(&self.chain_params, 0, bytemuck::cast_slice(&self.params));
        }
        let whole = if self.whole_boxes { 1.0 } else { 0.0 };
        let view = |dither: f32| ViewUniform { size: [size.0, size.1], scale, dither, origin: [0.0; 2], whole, reduce: 1.0 };
        let target = match self.target_rect {
            Some(r) => ViewUniform { size: [r[2] / scale, r[3] / scale], origin: [r[0], r[1]], ..view(dither_for(self.format)) },
            None => view(dither_for(self.format)),
        };
        queue.write_buffer(&self.view_target, 0, bytemuck::bytes_of(&target));
        queue.write_buffer(&self.view_float, 0, bytemuck::bytes_of(&view(0.0)));
        if let (Some(rect), Some((texture, ..))) = (self.sheet_rect, &self.sheet) {
            let sheet = ViewUniform {
                size: [texture.width() as f32 / scale, texture.height() as f32 / scale],
                scale,
                dither: 0.0,
                origin: [rect[0], rect[1]],
                whole,
                reduce: 1.0,
            };
            queue.write_buffer(&self.view_sheet, 0, bytemuck::bytes_of(&sheet));
        }
        if let (Some(rect), Some((texture, ..))) = (self.region_rect, &self.region) {
            let reduce = (1u32 << self.region_level) as f32;
            let scale = scale / reduce;
            let region = ViewUniform {
                size: [texture.width() as f32 / scale, texture.height() as f32 / scale],
                scale,
                dither: 0.0,
                origin: [rect[0], rect[1]],
                whole,
                reduce,
            };
            queue.write_buffer(&self.view_region, 0, bytemuck::bytes_of(&region));
        }
    }

    fn execute(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, px: (u32, u32), mode: Mode, cleared: bool) {
        let mut stats = FrameStats {
            layers: self.stats.layers,
            holes: self.stats.holes,
            canvas: mode == Mode::Canvas,
            instances: self.insts.len() as u32,
            image_uploads: self.images.uploads,
            image_bytes: self.images.bytes,
            image_evictions: self.images.evictions,
            missing_textures: self.stats_missing,
            pixels: self.part_extent.map_or(px.0 as u64 * px.1 as u64, |[w, h]| w as u64 * h as u64),
            ..FrameStats::default()
        };
        let Some(Binds { target: main_target, float: main_float, sheet: main_sheet, region: main_region, chain: chain_bind }) = &self.binds else { return };
        if let (false, Some(_), Some((_, view, _))) = (self.sheet_calls.is_empty(), self.sheet_rect, &self.sheet) {
            // The layer sheet first: nothing on it reads anything drawn after.
            let mut pass = begin(encoder, view, Some(wgpu::Color::TRANSPARENT), "secant sheet");
            stats.passes += 1;
            pass.set_bind_group(0, main_sheet, &[]);
            pass.set_bind_group(1, &self.glyph_bind, &[]);
            pass.set_bind_group(2, &self.image_bind, &[]);
            for call in &self.sheet_calls {
                pass.set_pipeline(match call.pipe {
                    Pipe::Over => &self.pipes.float_pipes[0],
                    Pipe::Erase => &self.pipes.float_pipes[1],
                    Pipe::Add => &self.pipes.float_pipes[2],
                });
                pass.set_bind_group(3, self.effect_bind(call.effect), &[]);
                pass.draw(0..RING_VERTICES, call.range.clone());
                stats.draw_calls += 1;
            }
        }
        // Drawing part of the frame, the chains matter only if one reads
        // for a backdrop that reaches into it.
        let scale = self.last_scale;
        let skip_chains = self.target_rect.is_some_and(|r| {
            !self.steps.iter().any(|step| match step {
                Step::Chain { region, .. } => overlaps(region.map(|v| v * scale), r),
                _ => false,
            })
        });
        for step in &self.steps {
            if skip_chains && matches!(step, Step::Chain { .. } | Step::Pass { target: REGION, .. }) {
                continue;
            }
            match step {
                Step::Pass { target: index, clear, calls } => {
                    let direct = (mode != Mode::Canvas) && *index == 0;
                    let region = *index == REGION;
                    let view = if direct {
                        target
                    } else if region {
                        &self.region.as_ref().expect("backdrop canvas allocated").1
                    } else if *index == 0 {
                        &self.offscreen.canvas.as_ref().expect("canvas allocated").1
                    } else {
                        &self.offscreen.layers[*index - 1].1
                    };
                    let mut pass = begin(encoder, view, *clear, "secant");
                    stats.passes += 1;
                    if let (true, Some([w, h])) = (direct, self.part_extent) {
                        pass.set_scissor_rect(0, 0, w, h);
                    }
                    pass.set_bind_group(0, if direct { main_target } else if region { main_region } else { main_float }, &[]);
                    pass.set_bind_group(1, &self.glyph_bind, &[]);
                    pass.set_bind_group(2, &self.image_bind, &[]);
                    for call in &self.calls[calls.clone()] {
                        let pipe = if direct {
                            match call.pipe {
                                Pipe::Over => &self.pipes.target_pipes[0],
                                Pipe::Erase => &self.pipes.target_pipes[1],
                                Pipe::Add => &self.pipes.target_pipes[2],
                            }
                        } else {
                            match call.pipe {
                                Pipe::Over => &self.pipes.float_pipes[0],
                                Pipe::Erase => &self.pipes.float_pipes[1],
                                Pipe::Add => &self.pipes.float_pipes[2],
                            }
                        };
                        pass.set_pipeline(pipe);
                        pass.set_bind_group(3, self.effect_bind(call.effect), &[]);
                        pass.draw(0..RING_VERTICES, call.range.clone());
                        stats.draw_calls += 1;
                    }
                }
                Step::Chain { source, level, region, params, .. } => {
                    stats.chains += 1;
                    let scale = self.last_scale;
                    let mut run = |src: Tex, dst: &wgpu::TextureView, k: usize, param: u32| {
                        let (w, h) = level_size(px, k);
                        let mut pass = begin(encoder, dst, Some(wgpu::Color::TRANSPARENT), "secant chain");
                        stats.passes += 1;
                        let d = (1u32 << k) as f32;
                        let x0 = ((region[0] * scale) / d).floor().clamp(0.0, w as f32) as u32;
                        let y0 = ((region[1] * scale) / d).floor().clamp(0.0, h as f32) as u32;
                        let x1 = (((region[0] + region[2]) * scale) / d).ceil().clamp(0.0, w as f32) as u32;
                        let y1 = (((region[1] + region[3]) * scale) / d).ceil().clamp(0.0, h as f32) as u32;
                        if x1 <= x0 || y1 <= y0 {
                            return;
                        }
                        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                        pass.set_pipeline(&self.pipes.chain_pipe);
                        pass.set_bind_group(0, chain_bind, &[]);
                        pass.set_bind_group(1, self.effect_bind(src), &[]);
                        pass.draw(0..3, param..param + 1);
                        stats.draw_calls += 1;
                    };
                    let mut param = *params;
                    // The backdrop canvas is drawn at a level already.
                    let first = if *source == REGION { self.region_level } else { 0 };
                    for k in 1..=*level {
                        if k <= first {
                            param += 1;
                            continue;
                        }
                        let src = if k - 1 == first {
                            if *source == REGION { Tex::Region } else { Tex::Target(*source) }
                        } else {
                            Tex::Down(k - 1)
                        };
                        let dst = &self.offscreen.down[k].as_ref().expect("level allocated").1;
                        run(src, dst, k, param);
                        param += 1;
                    }
                    let bottom = match (*level, *source) {
                        (level, REGION) if level == first => Tex::Region,
                        (0, source) => Tex::Target(source),
                        (level, _) => Tex::Down(level),
                    };
                    let tmp = &self.offscreen.tmp[*level].as_ref().expect("level allocated").1;
                    run(bottom, tmp, *level, param);
                    let res = &self.offscreen.res[*level].as_ref().expect("level allocated").1;
                    run(Tex::Tmp(*level), res, *level, param + 1);
                }
                Step::Blit { calls } => {
                    let mut pass = begin(encoder, target, None, "secant blit");
                    stats.passes += 1;
                    pass.set_bind_group(0, main_target, &[]);
                    pass.set_bind_group(1, &self.glyph_bind, &[]);
                    pass.set_bind_group(2, &self.image_bind, &[]);
                    pass.set_bind_group(3, self.effect_bind(Tex::Target(0)), &[]);
                    pass.set_pipeline(if cleared { &self.pipes.blit_replace } else { &self.pipes.target_pipes[0] });
                    // The blit instance is the last one in the buffer.
                    let at = self.insts.len() as u32 - 1;
                    pass.draw(0..RING_VERTICES, at..at + 1);
                    stats.draw_calls += 1;
                    for call in &self.calls[calls.clone()] {
                        pass.set_pipeline(match call.pipe {
                            Pipe::Over => &self.pipes.target_pipes[0],
                            Pipe::Erase => &self.pipes.target_pipes[1],
                            Pipe::Add => &self.pipes.target_pipes[2],
                        });
                        pass.set_bind_group(3, self.effect_bind(call.effect), &[]);
                        pass.draw(0..RING_VERTICES, call.range.clone());
                        stats.draw_calls += 1;
                    }
                }
            }
        }
        self.stats = stats;
    }
}

/// Planning state while a scene is turned into steps.
/// A layer being drawn: its parent target, its opacity and its bounds.
type OpenLayer = (usize, crate::scene::Layer);

struct Plan {
    /// The target being drawn into: 0 is the canvas (or the host target),
    /// above that a layer.
    target: usize,
    /// The clear for the next pass on `target`, used once.
    clear: Option<wgpu::Color>,
    epoch: Option<Epoch>,
    /// Target-space boxes painted on the epoch's target since its snapshot.
    dirty: Vec<[f32; 4]>,
    /// Open layers: the parent target and the group to composite.
    layers: Vec<OpenLayer>,
    layer_count: u32,
    /// Layers too deep to draw offscreen, still open.
    skipped: usize,
    /// Per layer, whether it goes on the sheet; and the next layer's index.
    hoist: Vec<bool>,
    next_layer: usize,
}

impl Plan {
    fn dirty(&mut self, bounds: [f32; 4]) {
        if let Some(epoch) = &self.epoch
            && epoch.target == self.target
        {
            self.dirty.push(bounds);
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Overflow {
    Glyphs,
    Images,
}

/// The smallest part of a box worth leaving undrawn under a later opaque
/// one, logical pixels squared: below it the ring's extra triangles cost
/// about what the hole saves.
const MIN_HOLE: f32 = 64.0 * 64.0;

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    [x0, y0, (a[0] + a[2]).max(b[0] + b[2]) - x0, (a[1] + a[3]).max(b[1] + b[3]) - y0]
}

fn begin<'a>(encoder: &'a mut wgpu::CommandEncoder, view: &'a wgpu::TextureView, clear: Option<wgpu::Color>, label: &str) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: match clear {
                    Some(color) => wgpu::LoadOp::Clear(color),
                    None => wgpu::LoadOp::Load,
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Snap a rect's edges to device pixels when its transform is a pure move:
/// edges land on pixel boundaries, so they are crisp at any scale.
fn snap(rect: [f32; 4], xf: &Affine, scale: f32) -> [f32; 4] {
    if !xf.is_translation() {
        return rect;
    }
    crate::pixel::snap_rect(rect, [xf.0[4], xf.0[5]], scale)
}

/// An instance's shared inputs: shape, transform and clip.
#[allow(clippy::too_many_arguments)]
fn base(rect: [f32; 4], radii: [f32; 4], squircle: bool, xf: Affine, clip: Option<Clip>, scale: f32, kind: u32, snapped: bool) -> Inst {
    let rect = if snapped { snap(rect, &xf, scale) } else { rect };
    let [a, b, c, d, tx, ty] = xf.0;
    let mut inst = Inst {
        rect,
        radii,
        xf0: [a, b, c, d],
        xf1: [tx, ty, kind as f32, if squircle { F_SQUIRCLE as f32 } else { 0.0 }],
        ..Inst::default()
    };
    if let Some(clip) = clip {
        clip_inputs(&mut inst, &clip, scale);
    }
    inst
}

fn clip_inputs(inst: &mut Inst, clip: &Clip, scale: f32) {
    let [a, b, c, d, tx, ty] = clip.xf.inverse().0;
    inst.clip_rect = snap(clip.shape, &clip.xf, scale);
    inst.clip_radii = clip.radii;
    inst.clip0 = [a, b, c, d];
    let flags = 1 | if clip.squircle { 2 } else { 0 } | clip.outer << 2;
    inst.clip1 = [tx, ty, flags as f32, scale * clip.xf.scale_factor()];
}

fn gradient_inputs(inst: &mut Inst, gradient: &GradientRef) {
    let (kind, geo) = match gradient.geometry {
        GradientGeometry::Linear(g) => (1.0, g),
        GradientGeometry::Radial(g) => (2.0, g),
        GradientGeometry::Conic(g) => (3.0, g),
        GradientGeometry::GpuiLinear(g) => (4.0, g),
    };
    let mut flags = 0;
    if gradient.interpolation == crate::paint::Interpolation::Gpui {
        flags |= G_GPUI;
    }
    if !gradient.dither {
        flags |= G_UNDITHERED;
    }
    inst.paint = [kind, gradient.stops.start as f32, gradient.stops.len as f32, flags as f32];
    inst.geo = geo;
}

/// A rendered frame: straight-alpha RGBA, 8 bits per channel.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// `[r, g, b, a]` at a device pixel.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }

    /// Save it as a PNG.
    pub fn write_png(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let file = std::fs::File::create(path.as_ref()).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&self.rgba).map_err(|e| e.to_string())
    }
}
/// Emoji strikes and outlines in formats of Apple's own, which CoreText
/// draws. The outer `None`: the face is one swash can draw.
#[cfg(target_os = "ios")]
fn apple_glyph(font: &parley::FontData, glyph: u32, size: f32, coords: &[i16], shift: f32) -> Option<Option<swash::scale::image::Image>> {
    coretext::draws(font).then(|| coretext::glyph(font, glyph, size, coords, shift))
}

#[cfg(not(target_os = "ios"))]
fn apple_glyph(_: &parley::FontData, _: u32, _: f32, _: &[i16], _: f32) -> Option<Option<swash::scale::image::Image>> {
    None
}

/// Render `scene` offscreen on a transparent background and read it back.
/// `width` and `height` are logical pixels; the image is `scale` times larger.
pub fn snapshot(scene: &Scene, width: f32, height: f32, scale: f32) -> Result<Image, String> {
    Headless::new()?.render(scene, width, height, scale)
}

/// One GPU device and queue, shared by every surface, renderer and
/// headless target made from it. Cloning shares the device.
///
/// A host that already has a wgpu device passes it in with
/// [`GpuContext::from_parts`]; otherwise [`GpuContext::new`] makes one. A
/// window with an underlay and an overlay surface, or many windows, should
/// share one context: textures (a host page frame, say) can then be drawn
/// by any of them.
#[derive(Clone, Debug)]
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pipelines: std::sync::Arc<std::sync::Mutex<HashMap<wgpu::TextureFormat, std::sync::Arc<Pipelines>>>>,
    health: std::sync::Arc<Health>,
}

/// What went wrong on a device ([`Surface::take_failure`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuFailure {
    pub message: String,
    /// The device is gone: nothing drawn with it will show. Make a new
    /// [`GpuContext`], and the surfaces on it anew. Otherwise only the
    /// frames under way were lost, and the next one is drawn in full.
    pub lost: bool,
}

/// What a device's callbacks, which come on any thread, say of it.
#[derive(Debug, Default)]
struct Health {
    lost: std::sync::atomic::AtomicBool,
    failed: std::sync::Mutex<Option<String>>,
}

impl Health {
    fn fail(&self, message: String, lost: bool) {
        if lost {
            self.lost.store(true, std::sync::atomic::Ordering::Release);
        }
        // The first says why; the rest follow from it.
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(message);
    }

    fn lost(&self) -> bool {
        self.lost.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl GpuContext {
    /// Make a device on the default adapter.
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|e| format!("no GPU adapter: {e}"))?;
        // Timestamps, where the adapter has them, for the GPU time of a
        // presented frame (`PresentTiming::gpu`).
        let descriptor = wgpu::DeviceDescriptor {
            required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
            // The iOS simulator's Metal passes one value fewer between
            // shader stages than the default asks for; Secant passes three.
            required_limits: wgpu::Limits::default().or_worse_values_from(&adapter.limits()),
            ..Default::default()
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&descriptor)).map_err(|e| format!("no GPU device: {e}"))?;
        Ok(GpuContext { instance, adapter, device, queue, pipelines: Default::default(), health: Default::default() })
    }

    /// Go on when the device fails or is lost, where wgpu would panic:
    /// [`Surface::take_failure`] says so instead. For a host that can draw
    /// again; it takes the device's two error callbacks.
    pub fn outlive_errors(&self) {
        let health = self.health.clone();
        self.device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                health.fail(format!("the GPU device was lost: {message}"), true);
            }
        });
        let health = self.health.clone();
        self.device.on_uncaptured_error(std::sync::Arc::new(move |error: wgpu::Error| health.fail(error.to_string(), false)));
    }

    /// Whether the device is gone ([`GpuFailure::lost`]).
    pub fn is_lost(&self) -> bool {
        self.health.lost()
    }

    /// Use the host's own device. `adapter` and `instance` must be the ones
    /// `device` came from: surfaces ask them what they support.
    pub fn from_parts(instance: wgpu::Instance, adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Self {
        GpuContext { instance, adapter, device, queue, pipelines: Default::default(), health: Default::default() }
    }

    /// Whether two contexts share one device.
    pub fn same_device(&self, other: &GpuContext) -> bool {
        self.device == other.device
    }

    fn pipelines(&self, format: wgpu::TextureFormat) -> std::sync::Arc<Pipelines> {
        let mut cache = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        cache.entry(format).or_insert_with(|| std::sync::Arc::new(Pipelines::new(&self.device, format))).clone()
    }
}

/// What [`Redraw::draw`] drew.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drawn {
    /// Nothing changed: the frame is as it was.
    Nothing,
    /// Only this part of the frame, device pixels: x, y, width, height.
    Part([u32; 4]),
    /// The whole frame.
    #[default]
    All,
}

/// The frame drawn last, kept in a texture, and what drew it: a frame
/// that changes a little (a spinner turning, a hover fading) draws again
/// only the part that changed, into a small texture copied into the kept
/// one. Anything it cannot be sure of draws the whole frame.
pub struct Redraw {
    format: wgpu::TextureFormat,
    frame: Option<wgpu::Texture>,
    /// What parts are drawn into, by shape: a frame's parts can be wide, tall
    /// and small in turn.
    patches: Vec<wgpu::Texture>,
    /// The kept frame with an overlay drawn over it.
    overlaid: Option<wgpu::Texture>,
    last: Option<Kept>,
}

struct Kept {
    scene: Scene,
    px: (u32, u32),
    scale: f32,
    clear: Option<[f64; 4]>,
}

/// Kept shapes of patch: one for parts as wide as the frame, one for those as
/// tall, and one between.
const MOST_PATCHES: usize = 3;

/// A part larger than this share of the frame draws the whole frame.
const MOST: f32 = 0.5;

/// Two parts whose joint rect adds less than this share of the frame are
/// drawn as one: a part has passes and a command buffer of its own, which
/// cost more than a few pixels.
const WORTH_A_PART: f32 = 0.03;

fn area(rect: &[u32; 4]) -> f32 {
    rect[2] as f32 * rect[3] as f32
}

/// Make those of `parts` one that cover hardly more together.
fn join(parts: &mut Vec<[u32; 4]>, waste: f32) {
    let mut i = 0;
    while i < parts.len() {
        let a = parts[i];
        let near = (i + 1..parts.len()).find_map(|j| {
            let b = parts[j];
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            let around = [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y];
            (area(&around) - area(&a) - area(&b) < waste).then_some((j, around))
        });
        match near {
            // The larger one can meet parts passed over before.
            Some((j, around)) => {
                parts[i] = around;
                parts.swap_remove(j);
                i = 0;
            }
            None => i += 1,
        }
    }
}

/// The part of the frame at `at` (device pixels) that is `px` large, logical
/// pixels, with the edge pixels around it.
fn drawn_part(at: [f32; 4], px: [u32; 2], scale: f32) -> [f32; 4] {
    [(at[0] - 1.0) / scale, (at[1] - 1.0) / scale, (px[0] as f32 + 2.0) / scale, (px[1] as f32 + 2.0) / scale]
}

impl Redraw {
    pub fn new(format: wgpu::TextureFormat) -> Redraw {
        Redraw { format, frame: None, patches: Vec::new(), overlaid: None, last: None }
    }

    /// The kept frame: what the last [`Redraw::draw`] left.
    pub fn frame(&self) -> Option<&wgpu::Texture> {
        self.frame.as_ref()
    }

    /// Forget the kept frame: the next draw draws all of it.
    pub fn invalidate(&mut self) {
        self.last = None;
    }

    /// Drop the kept frame and scratch textures; re-allocated on the next draw.
    pub fn trim(&mut self) {
        self.frame = None;
        self.patches.clear();
        self.overlaid = None;
        self.last = None;
    }

    /// Bring the kept frame (`px` device pixels at `scale`) up to `scene`
    /// (cleared to `clear` first), drawing as little as it safely can.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        renderer: &mut Renderer,
        px: (u32, u32),
        scale: f32,
        scene: &Scene,
        clear: Option<[f64; 4]>,
    ) -> Drawn {
        let size = (px.0 as f32 / scale, px.1 as f32 / scale);
        if self.frame.as_ref().is_none_or(|t| (t.width(), t.height()) != px) {
            self.frame = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("secant kept frame"),
                size: wgpu::Extent3d { width: px.0, height: px.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
            self.last = None;
        }
        let drawn = match self.parts(scene, px, scale, clear) {
            Some(rects) if rects.is_empty() => Drawn::Nothing,
            Some(rects) if self.draw_parts(device, queue, encoder, renderer, size, scale, scene, clear, &rects) => {
                let around = rects.iter().copied().reduce(|a, b| {
                    let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
                    let (x1, y1) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
                    [x0, y0, x1 - x0, y1 - y0]
                });
                Drawn::Part(around.expect("not empty"))
            }
            _ => {
                let view = self.frame.as_ref().expect("made above").create_view(&wgpu::TextureViewDescriptor::default());
                renderer.render(device, queue, encoder, &view, size, scale, scene, clear);
                Drawn::All
            }
        };
        match &mut self.last {
            Some(kept) => {
                kept.scene.clone_from(scene);
                (kept.px, kept.scale, kept.clear) = (px, scale, clear);
            }
            None => self.last = Some(Kept { scene: scene.clone(), px, scale, clear }),
        }
        drawn
    }

    /// The parts of the frame to draw, device pixels (none: nothing
    /// changed); `None` for all of it.
    fn parts(&self, scene: &Scene, px: (u32, u32), scale: f32, clear: Option<[f64; 4]>) -> Option<Vec<[u32; 4]>> {
        use crate::damage::{Damage, damage};
        let kept = self.last.as_ref()?;
        if kept.px != px || kept.scale != scale || kept.clear != clear {
            return None;
        }
        let rects = match damage(&kept.scene, scene) {
            Damage::None => return Some(Vec::new()),
            Damage::All => return None,
            Damage::Rects(rects) => rects,
        };
        let mut parts = Vec::with_capacity(rects.len());
        for r in rects {
            let x0 = (r[0] * scale).floor().clamp(0.0, px.0 as f32);
            let y0 = (r[1] * scale).floor().clamp(0.0, px.1 as f32);
            let x1 = ((r[0] + r[2]) * scale).ceil().clamp(0.0, px.0 as f32);
            let y1 = ((r[1] + r[3]) * scale).ceil().clamp(0.0, px.1 as f32);
            if x1 > x0 && y1 > y0 {
                parts.push([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]);
            }
        }
        let frame = (px.0 * px.1) as f32;
        join(&mut parts, WORTH_A_PART * frame);
        if parts.iter().map(area).sum::<f32>() > MOST * frame {
            return None;
        }
        Some(parts)
    }

    /// Draw each of `rects` ([`Redraw::draw_part`]). A part's draw writes
    /// the renderer's buffers, which a command buffer reads only when it
    /// runs: every part but the last goes in a command buffer of its own,
    /// submitted before the next is written. False, having changed
    /// nothing, where the frame cannot be drawn in parts.
    #[allow(clippy::too_many_arguments)]
    fn draw_parts(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        renderer: &mut Renderer,
        size: (f32, f32),
        scale: f32,
        scene: &Scene,
        clear: Option<[f64; 4]>,
        rects: &[[u32; 4]],
    ) -> bool {
        let Some((last, rest)) = rects.split_last() else { return true };
        // The frame's stats are those of all its parts.
        let mut spent = FrameStats::default();
        for &rect in rest {
            let mut own = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            if !self.draw_part(device, queue, &mut own, renderer, size, scale, scene, clear, rect) {
                return false;
            }
            queue.submit([own.finish()]);
            spent.add(&renderer.stats);
        }
        let drawn = self.draw_part(device, queue, encoder, renderer, size, scale, scene, clear, *last);
        renderer.stats.add(&spent);
        drawn
    }

    /// The kept frame with `overlay` drawn over it (by `renderer`), in a
    /// texture of its own: an overlay is drawn whole every frame and never
    /// kept, so its changes never count against the frame's.
    #[allow(clippy::too_many_arguments)]
    pub fn overlaid(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        renderer: &mut Renderer,
        scale: f32,
        overlay: &Scene,
    ) -> Option<&wgpu::Texture> {
        let frame = self.frame.as_ref()?;
        let px = (frame.width(), frame.height());
        if self.overlaid.as_ref().is_none_or(|t| (t.width(), t.height()) != px) {
            self.overlaid = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("secant overlaid frame"),
                size: wgpu::Extent3d { width: px.0, height: px.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        let out = self.overlaid.as_ref().expect("made above");
        encoder.copy_texture_to_texture(frame.as_image_copy(), out.as_image_copy(), wgpu::Extent3d { width: px.0, height: px.1, depth_or_array_layers: 1 });
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        let size = (px.0 as f32 / scale, px.1 as f32 / scale);
        renderer.render(device, queue, encoder, &view, size, scale, overlay, None);
        Some(out)
    }

    /// Draw `rect` of the frame into the patch and copy it into the kept
    /// frame. False, having changed nothing, where it cannot.
    #[allow(clippy::too_many_arguments)]
    fn draw_part(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        renderer: &mut Renderer,
        size: (f32, f32),
        scale: f32,
        scene: &Scene,
        clear: Option<[f64; 4]>,
        rect: [u32; 4],
    ) -> bool {
        let area = |t: &wgpu::Texture| t.width() as u64 * t.height() as u64;
        // Large ones for a small part are not filled, only cleared: any that
        // holds it will do, the smallest first.
        let holds = |t: &&wgpu::Texture| t.width() >= rect[2] && t.height() >= rect[3];
        if !self.patches.iter().any(|t| holds(&t)) {
            let (frame_w, frame_h) = self.frame.as_ref().map_or((rect[2], rect[3]), |t| (t.width(), t.height()));
            let w = rect[2].next_multiple_of(256).min(frame_w.max(rect[2]));
            let h = rect[3].next_multiple_of(256).min(frame_h.max(rect[3]));
            // One that this one can stand in for goes; and the oldest, past a few.
            self.patches.retain(|t| t.width() > w || t.height() > h);
            if self.patches.len() >= MOST_PATCHES {
                self.patches.remove(0);
            }
            self.patches.push(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("secant patch"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            }));
        }
        let patch = self.patches.iter().filter(holds).min_by_key(|t| area(t)).expect("made above");
        let at = [rect[0], rect[1], patch.width(), patch.height()];
        let view = patch.create_view(&wgpu::TextureViewDescriptor::default());
        if !renderer.render_rect(device, queue, encoder, &view, size, scale, scene, clear, at, [rect[2], rect[3]]) {
            return false;
        }
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: patch, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo {
                texture: self.frame.as_ref().expect("made in draw"),
                mip_level: 0,
                origin: wgpu::Origin3d { x: rect[0], y: rect[1], z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d { width: rect[2], height: rect[3], depth_or_array_layers: 1 },
        );
        true
    }
}

/// An offscreen renderer that keeps its device, atlases and textures
/// between frames: for tests, thumbnails and measuring frame costs.
pub struct Headless {
    context: GpuContext,
    renderer: Renderer,
    /// For [`Headless::redraw`].
    redraw: Redraw,
    overlay: Renderer,
}

impl Headless {
    /// On a device of its own.
    pub fn new() -> Result<Self, String> {
        Ok(Self::with_context(&GpuContext::new()?))
    }

    /// On a shared device.
    pub fn with_context(context: &GpuContext) -> Self {
        let renderer = Renderer::new_in(context, wgpu::TextureFormat::Rgba8Unorm);
        let overlay = Renderer::new_in(context, wgpu::TextureFormat::Rgba8Unorm);
        Headless { context: context.clone(), renderer, redraw: Redraw::new(wgpu::TextureFormat::Rgba8Unorm), overlay }
    }

    pub fn context(&self) -> &GpuContext {
        &self.context
    }

    /// See [`Renderer::set_texture`].
    pub fn set_texture(&mut self, texture: &ExternalTexture, view: &wgpu::TextureView) {
        self.renderer.set_texture(&self.context.device, texture, view);
    }

    /// See [`Renderer::remove_texture`].
    pub fn remove_texture(&mut self, texture: &ExternalTexture) {
        self.renderer.remove_texture(texture);
    }

    /// See [`Renderer::set_io_surface`].
    ///
    /// # Safety
    /// `surface` must be null (an error) or a valid `IOSurfaceRef` for the
    /// length of this call.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn set_io_surface(
        &mut self,
        texture: &ExternalTexture,
        surface: *mut std::ffi::c_void,
    ) -> Result<ExternalTexture, String> {
        // Safety: forwarded from the caller.
        unsafe { self.renderer.set_io_surface(&self.context.device, texture, surface) }
    }

    /// See [`Renderer::io_surface_imports`].
    #[cfg(target_vendor = "apple")]
    #[doc(hidden)]
    pub fn io_surface_imports(&self) -> u64 {
        self.renderer.io_surface_imports()
    }

    /// See [`Renderer::draw_whole_boxes`].
    #[doc(hidden)]
    pub fn draw_whole_boxes(&mut self, on: bool) {
        self.renderer.draw_whole_boxes(on);
    }

    /// See [`Renderer::leave_out_covers`].
    #[doc(hidden)]
    pub fn leave_out_covers(&mut self, on: bool) {
        self.renderer.leave_out_covers(on);
    }

    /// What the last render cost.
    pub fn stats(&self) -> FrameStats {
        self.renderer.stats()
    }

    /// Render `scene` on a transparent background and read it back.
    pub fn render(&mut self, scene: &Scene, width: f32, height: f32, scale: f32) -> Result<Image, String> {
        self.read_back(scene, width, height, scale, None)
    }

    /// Render `scene` as a host compositing over its own painting would:
    /// into a target already filled with `under` (premultiplied), without
    /// clearing it.
    pub fn render_over(&mut self, scene: &Scene, width: f32, height: f32, scale: f32, under: [f64; 4]) -> Result<Image, String> {
        self.read_back(scene, width, height, scale, Some(under))
    }

    /// Draw `scene`, with `overlay` over it, as a window does: keeping the
    /// frame between calls and drawing only what changed ([`Redraw`]).
    /// Returns the frame and what was drawn.
    pub fn redraw(&mut self, scene: &Scene, width: f32, height: f32, scale: f32, overlay: Option<&Scene>) -> Result<(Image, Drawn), String> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        let px = (((width * scale).round() as u32).max(1), ((height * scale).round() as u32).max(1));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let drawn = self.redraw.draw(device, queue, &mut encoder, &mut self.renderer, px, scale, scene, Some([0.0; 4]));
        let frame = match overlay {
            Some(overlay) => self.redraw.overlaid(device, queue, &mut encoder, &mut self.overlay, scale, overlay),
            None => self.redraw.frame(),
        }
        .expect("drawn")
        .clone();
        Ok((read_texture(device, queue, encoder, &frame)?, drawn))
    }

    /// Forget the frame [`Headless::redraw`] keeps: the next draws whole.
    pub fn forget(&mut self) {
        self.redraw.invalidate();
    }

    fn read_back(&mut self, scene: &Scene, width: f32, height: f32, scale: f32, under: Option<[f64; 4]>) -> Result<Image, String> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        let px_width = ((width * scale).round() as u32).max(1);
        let px_height = ((height * scale).round() as u32).max(1);
        let extent = wgpu::Extent3d { width: px_width, height: px_height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("secant snapshot"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if let Some([r, g, b, a]) = under {
            drop(begin(&mut encoder, &view, Some(wgpu::Color { r, g, b, a }), "secant underlay"));
        }
        let clear = if under.is_some() { None } else { Some([0.0; 4]) };
        self.renderer.render(device, queue, &mut encoder, &view, (width, height), scale, scene, clear);

        read_texture(device, queue, encoder, &texture)
    }
}

/// Read a 2D RGBA8 texture back, as straight alpha, after `encoder`'s work.
fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, mut encoder: wgpu::CommandEncoder, texture: &wgpu::Texture) -> Result<Image, String> {
    let (px_width, px_height) = (texture.width(), texture.height());
    let extent = wgpu::Extent3d { width: px_width, height: px_height, depth_or_array_layers: 1 };
    // Rows in a readback buffer must be padded to 256 bytes.
    let row_bytes = px_width * 4;
    let padded = row_bytes.div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("secant readback"),
        size: (padded * px_height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(px_height),
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);

    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
    receiver
        .recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("readback failed: {e}"))?;

    let mapped = buffer.slice(..).get_mapped_range();
    let mut rgba = Vec::with_capacity((row_bytes * px_height) as usize);
    for row in mapped.chunks(padded as usize) {
        // The target holds premultiplied color; PNG wants straight alpha.
        for pixel in row[..row_bytes as usize].chunks_exact(4) {
            let alpha = pixel[3] as f32 / 255.0;
            let straight = |channel: u8| {
                if alpha <= 0.0 {
                    0
                } else {
                    (channel as f32 / alpha).round().min(255.0) as u8
                }
            };
            rgba.extend_from_slice(&[straight(pixel[0]), straight(pixel[1]), straight(pixel[2]), pixel[3]]);
        }
    }
    Ok(Image { width: px_width, height: px_height, rgba })
}

/// A surface the host owns, driven by Secant.
///
/// The host creates the view or layer, decides when frames happen and what
/// sits underneath. Secant only draws into it. The surface is transparent
/// wherever the scene is, so a `.cut()` shows the host's own content.
pub struct Surface {
    surface: wgpu::Surface<'static>,
    context: GpuContext,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    /// Draws [`Surface::present_with`]'s overlay, with buffers of its own.
    overlay: Option<Renderer>,
    timing: PresentTiming,
    /// Timestamps around each frame, while [`Surface::measure_gpu`] asks.
    clock: Option<GpuClock>,
    pacing: Pacing,
    /// The frame, kept between presents and drawn again only where it
    /// changed, then copied into a drawable (the direct path).
    kept: Redraw,
    /// The scene with the overlay appended, drawn as one.
    merged: Scene,
    /// What each recent present drew (its number and the part), and which
    /// present each of the layer's drawables last took (its texture's
    /// address): a drawable takes only what changed since its own frame.
    history: std::collections::VecDeque<(u64, Drawn)>,
    copies: Vec<(usize, u64)>,
    /// The last direct present put the kept frame on the glass. Until one
    /// does again, a frame that changes nothing must still be presented.
    shown: bool,
    /// What the last present drew.
    drawn: Drawn,
    /// The host's layer, where frames are presented without wgpu's
    /// swapchain ([`Pacing`] beyond the default, or a drawable handed in).
    #[cfg(target_vendor = "apple")]
    layer: Option<objc2::rc::Retained<objc2_quartz_core::CAMetalLayer>>,
    /// Frames presented on the direct path, and when each reached the
    /// glass, as the drawable's presented handler reports it.
    presents: u64,
    presented: std::sync::Arc<std::sync::Mutex<Presentations>>,
    /// Frames go to the host's layer directly, never through wgpu's
    /// swapchain: every present then reports when it reached the glass.
    direct: bool,
    /// Direct presents whose GPU work is not done.
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    #[cfg(target_vendor = "apple")]
    last_commit: Option<objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_metal::MTLCommandBuffer>>>,
}

/// Metal finishes a drawable asynchronously, including dropped frames.
/// Reading timing samples never controls whether a surface may draw.
#[derive(Default)]
struct Presentations {
    completed: std::collections::VecDeque<(u64, f64)>,
    pending: Vec<(u64, crate::clock::Instant)>,
}

impl Presentations {
    #[cfg(target_vendor = "apple")]
    fn submitted(&mut self, frame: u64, now: crate::clock::Instant, budget: usize) {
        // Hosts may submit without checking readiness. Only the most recent
        // drawable budget can still be outstanding.
        if self.pending.len() == budget {
            self.pending.remove(0);
        }
        self.pending.push((frame, now));
    }

    fn ready(&mut self, now: crate::clock::Instant, budget: usize) -> bool {
        // A layer reconfiguration can lose a callback. After 100 ms let
        // Metal retry acquisition instead of starving the surface forever.
        const STALE: std::time::Duration = std::time::Duration::from_millis(100);
        self.pending.retain(|&(_, sent)| now.duration_since(sent) < STALE);
        self.pending.len() < budget
    }

    #[cfg(target_vendor = "apple")]
    fn finished(&mut self, frame: u64, at: f64) {
        self.pending.retain(|&(id, _)| id != frame);
        if self.completed.len() == 64 {
            self.completed.pop_front();
        }
        self.completed.push_back((frame, at));
    }
}

/// How a surface hands its frames to the display.
///
/// The default: three drawables, not synced to the display, the drawable
/// taken before the frame is drawn, presented as soon as the GPU is done
/// (directly into a layer of the host's, so each present reports when it
/// reached the glass). Frames are paced by the host's clock (a
/// `CADisplayLink` tick each vsync), not by waiting on the display: on a
/// ProMotion panel under a window blur that measured 7 to 8 ms from a
/// frame's end to the glass, where every synced pacing measured 31 to 41.
/// It cannot tear: the window server composites the layer into the
/// window's own buffer and the display scans that out, so a frame the
/// layer takes mid-scan waits for the next composite like any other.
/// A surface on a host layer starts with it. The rest are there to
/// measure the others against it on a real display (the shell's
/// `SECANT_BENCH=pacing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pacing {
    /// Drawables the layer keeps: 2 or 3.
    pub drawables: u32,
    /// Present on the display's vsync (false: as soon as the GPU is done,
    /// where the system allows it).
    pub display_sync: bool,
    /// Take a drawable after the frame's work is on the GPU, not before:
    /// the wait for one comes after the work.
    pub acquire_late: bool,
    /// Present at the vsync the frame is for (`presentDrawable:atTime:`
    /// with the time [`Surface::present_at`] is given), not as soon as the
    /// GPU is done.
    pub at_target: bool,
    /// Drawables are handed in ([`Surface::present_drawable`], from a
    /// `CAMetalDisplayLink`): the layer's drawables take the frame's copy,
    /// [`Surface::present_at`] draws nothing (the link's next drawable
    /// will), and a resize changes only the layer's drawable size. Such a
    /// link owns the layer's drawable count: make it after
    /// [`Surface::set_pacing`] and invalidate it before the next call.
    pub handed: bool,
    /// Present in step with Core Animation's transaction
    /// (`presentsWithTransaction`): the frame is committed, scheduled, and
    /// the drawable presented from the CPU after it, so it lands in the
    /// same window-server update as the layer's other changes. Direct
    /// path only.
    pub transaction: bool,
}

impl Default for Pacing {
    fn default() -> Self {
        Pacing { drawables: 3, display_sync: false, acquire_late: false, at_target: false, handed: false, transaction: false }
    }
}

/// GPU time per frame from timestamp queries: a marker pass before the
/// frame's passes and one after, read back a frame or two later without
/// waiting.
struct GpuClock {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    /// A 1x1 target for the marker passes.
    marker: wgpu::TextureView,
    slots: Vec<(wgpu::Buffer, std::sync::Arc<std::sync::atomic::AtomicU8>)>,
    next: usize,
    period_ns: f64,
    last: Option<std::time::Duration>,
}

/// A slot's read-back buffer: free, mapping, or mapped and ready.
const SLOT_FREE: u8 = 0;
const SLOT_MAPPING: u8 = 1;
const SLOT_READY: u8 = 2;

impl GpuClock {
    const SLOTS: usize = 4;

    fn new(context: &GpuContext) -> Option<GpuClock> {
        if !context.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let device = &context.device;
        let set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("secant frame clock"),
            ty: wgpu::QueryType::Timestamp,
            count: 2 * Self::SLOTS as u32,
        });
        let size = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT * Self::SLOTS as u64;
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("secant frame clock resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = (0..Self::SLOTS)
            .map(|_| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("secant frame clock read"),
                    size: 16,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                (buffer, std::sync::Arc::new(std::sync::atomic::AtomicU8::new(SLOT_FREE)))
            })
            .collect();
        let marker = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("secant frame clock marker"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let period_ns = context.queue.get_timestamp_period() as f64;
        Some(GpuClock { set, resolve, marker, slots, next: 0, period_ns, last: None })
    }

    /// Take in whatever earlier frames' read-backs have finished.
    fn collect(&mut self, device: &wgpu::Device) {
        let _ = device.poll(wgpu::PollType::Poll);
        for (buffer, state) in &self.slots {
            if state.load(std::sync::atomic::Ordering::Acquire) != SLOT_READY {
                continue;
            }
            {
                let data = buffer.slice(..).get_mapped_range();
                let stamps: &[u64] = bytemuck::cast_slice(&data[..]);
                if stamps[1] > stamps[0] {
                    let ns = (stamps[1] - stamps[0]) as f64 * self.period_ns;
                    self.last = Some(std::time::Duration::from_nanos(ns as u64));
                }
            }
            buffer.unmap();
            state.store(SLOT_FREE, std::sync::atomic::Ordering::Release);
        }
    }

    /// A marker pass writing timestamp `index` at its start or its end.
    fn mark(&self, encoder: &mut wgpu::CommandEncoder, index: u32, end: bool) {
        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("secant frame clock"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.marker,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                query_set: &self.set,
                beginning_of_pass_write_index: (!end).then_some(index),
                end_of_pass_write_index: end.then_some(index),
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
}

/// Where the last [`Surface::present`] spent its time on the CPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PresentTiming {
    /// Waiting for a drawable: long when frames queue up ahead of the
    /// display.
    pub acquire: std::time::Duration,
    /// Encoding the scene's draws.
    pub encode: std::time::Duration,
    /// Submitting them and queueing the present.
    pub submit: std::time::Duration,
    /// The GPU's time on a recent frame (a frame or two back: it is read
    /// without waiting), from timestamp queries, while
    /// [`Surface::measure_gpu`] is on; None otherwise, or where the adapter
    /// has none.
    pub gpu: Option<std::time::Duration>,
    /// This present's number, for [`Surface::take_presented`]; 0 where
    /// its time on the glass is not reported (wgpu's swapchain).
    pub frame: u64,
}

impl Surface {
    /// Draw into a `CAMetalLayer` the host owns, on a device of its own.
    /// `width` and `height` are in device pixels. Prefer
    /// [`Surface::from_core_animation_layer_in`] when there is more than one
    /// surface.
    ///
    /// # Safety
    /// `layer` must point to a valid `CAMetalLayer`, and it must stay alive
    /// for as long as this `Surface` does.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn from_core_animation_layer(
        layer: *mut std::ffi::c_void,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let context = GpuContext::new()?;
        // Safety: forwarded from the caller.
        unsafe { Self::from_core_animation_layer_in(&context, layer, width, height) }
    }

    /// Draw into a `CAMetalLayer` the host owns, on a shared device: one
    /// context for every surface of every window.
    ///
    /// # Safety
    /// `layer` must point to a valid `CAMetalLayer`, and it must stay alive
    /// for as long as this `Surface` does.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn from_core_animation_layer_in(
        context: &GpuContext,
        layer: *mut std::ffi::c_void,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        // Safety: forwarded from the caller.
        unsafe { Self::from_core_animation_layer_with_pacing(context, layer, width, height, Pacing::default()) }
    }

    /// Draw into a `CAMetalLayer` on a shared device, configured once with `pacing`.
    ///
    /// # Safety
    /// `layer` must point to a valid `CAMetalLayer`, and it must stay alive
    /// for as long as this `Surface` does.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn from_core_animation_layer_with_pacing(
        context: &GpuContext,
        layer: *mut std::ffi::c_void,
        width: u32,
        height: u32,
        pacing: Pacing,
    ) -> Result<Self, String> {
        // Safety: the caller guarantees the layer is valid and outlives us.
        let surface = unsafe {
            context.instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))
        }
        .map_err(|e| format!("could not create a surface on the host layer: {e}"))?;
        let mut made = Self::new_unconfigured(context, surface, width, height)?;
        // Safety: the caller guarantees `layer` is a valid CAMetalLayer.
        made.layer = unsafe { objc2::rc::Retained::retain(layer.cast::<objc2_quartz_core::CAMetalLayer>()) };
        made.set_pacing(pacing);
        Ok(made)
    }

    fn new_unconfigured(context: &GpuContext, surface: wgpu::Surface<'static>, width: u32, height: u32) -> Result<Self, String> {
        let caps = surface.get_capabilities(&context.adapter);
        if caps.formats.is_empty() {
            return Err("the shared GPU adapter cannot draw to this host layer; make the context on an adapter \
                        compatible with it"
                .to_string());
        }
        // Colors are blended in non-linear sRGB, so avoid an sRGB target that
        // would encode them a second time.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .or(caps.formats.first().copied())
            .ok_or("the host surface supports no texture format")?;
        // Secant writes premultiplied color. Metal reports its transparent
        // mode as PostMultiplied, and composites it as premultiplied.
        let alpha_mode = [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::PostMultiplied]
            .into_iter()
            .find(|mode| caps.alpha_modes.contains(mode))
            .ok_or("the host surface cannot be transparent")?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            alpha_mode,
            view_formats: Vec::new(),
        };
        let renderer = Renderer::new_in(context, format);
        Ok(Surface {
            surface,
            context: context.clone(),
            config,
            renderer,
            overlay: None,
            timing: PresentTiming::default(),
            clock: None,
            pacing: Pacing::default(),
            kept: Redraw::new(format),
            merged: Scene::default(),
            history: Default::default(),
            copies: Vec::new(),
            shown: false,
            drawn: Drawn::All,
            #[cfg(target_vendor = "apple")]
            layer: None,
            presents: 0,
            presented: Default::default(),
            direct: false,
            in_flight: Default::default(),
            #[cfg(target_vendor = "apple")]
            last_commit: None,
        })
    }

    /// Release cached staging and offscreen GPU textures (kept frame, patch,
    /// float canvases/layers) while leaving the surface configured.
    pub fn trim(&mut self) {
        self.renderer.trim();
        if let Some(overlay) = &mut self.overlay {
            overlay.trim();
        }
        self.kept.trim();
        self.history.clear();
        self.copies.clear();
        self.shown = false;
    }

    /// [`trim`](Surface::trim) and everything else it can draw again from
    /// the next scene ([`Renderer::release`]): when the system runs out of
    /// memory, or the host leaves the screen for longer.
    pub fn release(&mut self) {
        self.trim();
        self.renderer.release();
        self.overlay = None;
        self.merged = Scene::default();
    }

    /// What failed on the GPU since the last call. The frame kept from
    /// before is not trusted any more: the next present draws all of it.
    /// wgpu's own errors are among them only after
    /// [`GpuContext::outlive_errors`].
    pub fn take_failure(&mut self) -> Option<GpuFailure> {
        let message = self.context.health.failed.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        self.trim();
        Some(GpuFailure { message, lost: self.context.is_lost() })
    }

    /// Frames handed to the GPU that it has not finished (0 where they go
    /// through wgpu's swapchain). When it reaches the layer's drawables less
    /// one, the next present would wait on this thread for a drawable: a
    /// host that skips the tick instead keeps up with its input.
    pub fn frames_in_flight(&self) -> usize {
        self.in_flight.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Return once the system has scheduled every frame presented so far.
    /// An iOS host calls it before it returns from its notice of going to the
    /// background: work scheduled later is refused, and the app may be ended
    /// for it. Short, and nothing when no frame is under way.
    #[cfg(target_vendor = "apple")]
    pub fn wait_until_scheduled(&mut self) {
        use objc2_metal::MTLCommandBuffer;
        // The queue schedules in order, so the last stands for all.
        if let Some(buffer) = self.last_commit.take() {
            buffer.waitUntilScheduled();
        }
    }

    /// Change how frames reach the display. Settings the surface cannot
    /// have (no immediate present, no copy into a drawable, a frame time
    /// without a layer of the host's) fall back to the default's.
    pub fn set_pacing(&mut self, pacing: Pacing) {
        let caps = self.surface.get_capabilities(&self.context.adapter);
        let mut pacing = Pacing { drawables: pacing.drawables.clamp(2, 3), ..pacing };
        if !pacing.display_sync && !caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
            pacing.display_sync = true;
        }
        let copies = caps.usages.contains(wgpu::TextureUsages::COPY_DST);
        if !copies {
            pacing.acquire_late = false;
            pacing.at_target = false;
            pacing.handed = false;
        }
        #[cfg(target_vendor = "apple")]
        let direct_ok = self.layer.is_some();
        #[cfg(not(target_vendor = "apple"))]
        let direct_ok = false;
        if !direct_ok {
            pacing.acquire_late = false;
            pacing.at_target = false;
            pacing.handed = false;
            pacing.transaction = false;
        }
        self.pacing = pacing;
        if let Ok(mut log) = self.presented.lock() {
            log.pending.clear();
        }
        // With a layer of the host's, every pacing presents directly (the
        // swapchain's own present says nothing of when it was shown).
        self.direct = direct_ok && copies;
        self.config.desired_maximum_frame_latency = pacing.drawables - 1;
        self.config.present_mode = if pacing.display_sync { wgpu::PresentMode::Fifo } else { wgpu::PresentMode::Immediate };
        // The direct path copies each frame into a drawable.
        self.config.usage = if self.direct {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };
        self.kept.invalidate();
        self.copies.clear();
        self.surface.configure(&self.context.device, &self.config);
        #[cfg(target_vendor = "apple")]
        if let Some(layer) = &self.layer {
            layer.setPresentsWithTransaction(pacing.transaction);
        }
    }

    /// Present the next frames in step with Core Animation's transaction, or
    /// stop: [`Pacing::transaction`] for as long as a frame has to land with
    /// the host's own layer changes (a view moving behind a `.cut()`). Unlike
    /// [`Surface::set_pacing`] it drops nothing already drawn, so a host may
    /// switch it from frame to frame. Only on a layer of the host's.
    #[cfg(target_vendor = "apple")]
    pub fn set_transaction(&mut self, on: bool) {
        if self.direct
            && self.pacing.transaction != on
            && let Some(layer) = &self.layer
        {
            self.pacing.transaction = on;
            if let Ok(mut log) = self.presented.lock() {
                log.pending.clear();
            }
            layer.setPresentsWithTransaction(on);
        }
    }

    /// How frames reach the display.
    pub fn pacing(&self) -> Pacing {
        self.pacing
    }

    /// The device this surface draws with.
    pub fn context(&self) -> &GpuContext {
        &self.context
    }

    /// See [`Renderer::set_texture`].
    pub fn set_texture(&mut self, texture: &ExternalTexture, view: &wgpu::TextureView) {
        self.renderer.set_texture(&self.context.device, texture, view);
    }

    /// See [`Renderer::remove_texture`].
    pub fn remove_texture(&mut self, texture: &ExternalTexture) {
        self.renderer.remove_texture(texture);
    }

    /// See [`Renderer::set_io_surface`]: a host's `IOSurface` as `texture`,
    /// on this surface's device, without a copy.
    ///
    /// # Safety
    /// `surface` must be null (an error) or a valid `IOSurfaceRef` for the
    /// length of this call.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn set_io_surface(
        &mut self,
        texture: &ExternalTexture,
        surface: *mut std::ffi::c_void,
    ) -> Result<ExternalTexture, String> {
        // Safety: forwarded from the caller.
        unsafe { self.renderer.set_io_surface(&self.context.device, texture, surface) }
    }

    /// The host's view changed size. Device pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if (self.config.width, self.config.height) != (width, height) {
            self.config.width = width;
            self.config.height = height;
            self.kept.invalidate();
            self.copies.clear();
            // A CAMetalDisplayLink's layer may not be configured again
            // (that sets its drawable count); its drawables are made at
            // the layer's size.
            #[cfg(target_vendor = "apple")]
            if self.pacing.handed
                && let Some(layer) = &self.layer
            {
                layer.setDrawableSize(objc2_core_foundation::CGSize::new(width as f64, height as f64));
                return;
            }
            self.surface.configure(&self.context.device, &self.config);
        }
    }

    /// Size in device pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    // A transaction-bound layer can have one drawable on screen. The
    // configured frame latency is the remaining drawable count.
    fn transaction_budget(&self) -> Option<usize> {
        (self.direct && self.pacing.transaction && !self.pacing.handed)
            .then_some(self.config.desired_maximum_frame_latency as usize)
    }

    /// May a host start another frame without waiting on its own pending
    /// Core Animation transaction? Check before doing UI work and retry on
    /// the next tick if full. Other pacing modes use Metal's backpressure.
    pub fn ready_to_present(&self) -> bool {
        let Some(budget) = self.transaction_budget() else { return true };
        self.presented.lock().map_or(true, |mut log| log.ready(crate::clock::Instant::now(), budget))
    }

    /// What the last presented frame cost.
    pub fn stats(&self) -> FrameStats {
        self.renderer.stats()
    }

    /// How much of the frame the last present drew again.
    pub fn drawn(&self) -> Drawn {
        self.drawn
    }

    /// Draw `scene` and present it. Returns false when the frame was skipped
    /// (the view is hidden, or the surface had to be reconfigured); the host
    /// just calls again on its next tick.
    pub fn present(&mut self, scene: &Scene, scale: f32) -> bool {
        self.present_with(scene, None, scale)
    }

    /// [`Surface::present`], with `overlay` drawn over `scene` (a heads-up
    /// display) by a renderer of its own. The overlay must use no backdrops
    /// or group opacity: it draws straight onto the frame.
    pub fn present_with(&mut self, scene: &Scene, overlay: Option<&Scene>, scale: f32) -> bool {
        self.present_at(scene, overlay, scale, None)
    }

    /// [`Surface::present_with`] for the vsync at `at` (seconds on the
    /// host clock `CACurrentMediaTime` uses), which [`Pacing::at_target`]
    /// presents at.
    pub fn present_at(&mut self, scene: &Scene, overlay: Option<&Scene>, scale: f32, at: Option<f64>) -> bool {
        // The link hands over the drawables.
        if self.pacing.handed {
            return false;
        }
        #[cfg(target_vendor = "apple")]
        if self.direct && self.layer.is_some() {
            return self.present_direct(scene, overlay, scale, at, None);
        }
        let _ = at;
        let started = crate::clock::Instant::now();
        if let Some(clock) = &mut self.clock {
            clock.collect(&self.context.device);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.context.device, &self.config);
                return false;
            }
            _ => return false,
        };
        let acquired = crate::clock::Instant::now();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.context.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let slot = self.begin_clock(&mut encoder);
        self.draw_into(&mut encoder, &view, scene, overlay, scale);
        self.end_clock(&mut encoder, slot);
        let encoded = crate::clock::Instant::now();
        self.context.queue.submit([encoder.finish()]);
        self.read_clock(slot);
        frame.present();
        self.timing = PresentTiming {
            acquire: acquired - started,
            encode: encoded - acquired,
            submit: encoded.elapsed(),
            gpu: self.clock.as_ref().and_then(|clock| clock.last),
            frame: 0,
        };
        true
    }

    /// Draw a frame into `drawable`, a `CAMetalDrawable` of this surface's
    /// layer that the host was handed (by a `CAMetalDisplayLink`), and
    /// present it.
    ///
    /// # Safety
    /// `drawable` must point to a valid `CAMetalDrawable` from the layer
    /// this surface was made on.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn present_drawable(&mut self, scene: &Scene, overlay: Option<&Scene>, scale: f32, drawable: *mut std::ffi::c_void) -> bool {
        use objc2::runtime::ProtocolObject;
        use objc2_quartz_core::CAMetalDrawable;
        // Safety: the caller guarantees a valid CAMetalDrawable.
        let given: Option<objc2::rc::Retained<ProtocolObject<dyn CAMetalDrawable>>> =
            unsafe { objc2::rc::Retained::retain(drawable.cast()) };
        let Some(given) = given.filter(|_| self.layer.is_some()) else { return false };
        // The frame is copied in: the layer's drawables must take a copy.
        // One made before that cannot, and is let go undrawn.
        if !self.config.usage.contains(wgpu::TextureUsages::COPY_DST) {
            self.config.usage |= wgpu::TextureUsages::COPY_DST;
            self.surface.configure(&self.context.device, &self.config);
        }
        if objc2_metal::MTLTexture::isFramebufferOnly(&*given.texture()) {
            return false;
        }
        self.present_direct(scene, overlay, scale, None, Some(given))
    }

    /// A free read-back slot for this frame's GPU time, its start marked
    /// (none free: the frame goes unmeasured).
    fn begin_clock(&mut self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        // Any free slot, from the next in turn: a read-back the system
        // never finishes (possible across a reconfigure) costs that slot,
        // not every frame after it.
        let clock = self.clock.as_ref()?;
        let n = GpuClock::SLOTS;
        let k = (0..n)
            .map(|i| (clock.next + i) % n)
            .find(|&k| clock.slots[k].1.load(std::sync::atomic::Ordering::Acquire) == SLOT_FREE)?;
        clock.mark(encoder, 2 * k as u32, false);
        Some(k)
    }

    fn end_clock(&mut self, encoder: &mut wgpu::CommandEncoder, slot: Option<usize>) {
        if let (Some(clock), Some(k)) = (&mut self.clock, slot) {
            let first = 2 * k as u32;
            clock.mark(encoder, first + 1, true);
            let at = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT * k as u64;
            encoder.resolve_query_set(&clock.set, first..first + 2, &clock.resolve, at);
            encoder.copy_buffer_to_buffer(&clock.resolve, at, &clock.slots[k].0, 0, 16);
            clock.next = (k + 1) % GpuClock::SLOTS;
        }
    }

    /// After the submit: read the slot back when the GPU is done.
    fn read_clock(&self, slot: Option<usize>) {
        if let (Some(clock), Some(k)) = (&self.clock, slot) {
            let (buffer, state) = &clock.slots[k];
            state.store(SLOT_MAPPING, std::sync::atomic::Ordering::Release);
            let state = state.clone();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |done| {
                state.store(if done.is_ok() { SLOT_READY } else { SLOT_FREE }, std::sync::atomic::Ordering::Release);
            });
        }
    }

    fn draw_into(&mut self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, scene: &Scene, overlay: Option<&Scene>, scale: f32) {
        let size = (self.config.width as f32 / scale, self.config.height as f32 / scale);
        self.renderer.render(&self.context.device, &self.context.queue, encoder, view, size, scale, scene, Some([0.0; 4]));
        if let Some(overlay) = overlay {
            let format = self.config.format;
            let context = &self.context;
            let renderer = self.overlay.get_or_insert_with(|| Renderer::new_in(context, format));
            renderer.render(&context.device, &context.queue, encoder, view, size, scale, overlay, None);
        }
    }

    /// Present without wgpu's swapchain. The frame is drawn into a texture
    /// of the surface's own and copied into a drawable of the layer (or the
    /// one handed in) by a command buffer of Secant's: the drawable never
    /// passes through wgpu, which would keep it until it next cleans up,
    /// and a layer with two drawables would run out. The drawable is taken
    /// before the frame is drawn or after ([`Pacing::acquire_late`]), and
    /// presented as soon as the GPU is done or at `at`
    /// ([`Pacing::at_target`]).
    #[cfg(target_vendor = "apple")]
    fn present_direct(
        &mut self,
        scene: &Scene,
        overlay: Option<&Scene>,
        scale: f32,
        at: Option<f64>,
        mut given: Option<objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_quartz_core::CAMetalDrawable>>>,
    ) -> bool {
        /// `MTLCommandBufferErrorAccessRevoked` and `..DeviceRemoved`.
        const GONE: [isize; 2] = [4, 11];
        use objc2_metal::{MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue, MTLDrawable, MTLOrigin, MTLSize, MTLTexture};
        use objc2_quartz_core::CAMetalDrawable;
        let started = crate::clock::Instant::now();
        // Cleared until this frame is presented, so one that fails on the
        // way is not taken for shown by the next.
        let shown = std::mem::replace(&mut self.shown, false);
        let handed = given.is_some();
        if let Some(clock) = &mut self.clock {
            clock.collect(&self.context.device);
        }
        let (width, height) = (self.config.width, self.config.height);
        let mut waited = std::time::Duration::ZERO;
        let mut drawable = None;
        if !self.pacing.acquire_late {
            drawable = Some(match given.take().or_else(|| self.next_drawable()) {
                Some(next) => next,
                None => return false,
            });
            waited = started.elapsed();
        }
        let mut encoder = self.context.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let slot = self.begin_clock(&mut encoder);
        // The overlay is part of the frame: one pass, and only its own
        // corner drawn again when it alone changes.
        let scene = match overlay {
            Some(overlay) => {
                self.merged.clone_from(scene);
                self.merged.append(overlay);
                &self.merged
            }
            None => scene,
        };
        let drawn = self.kept.draw(&self.context.device, &self.context.queue, &mut encoder, &mut self.renderer, (width, height), scale, scene, Some([0.0; 4]));
        self.drawn = drawn;
        // The glass shows this very frame already. A present would take a
        // drawable, and make the window server compose the layer again, to
        // change nothing.
        if drawn == Drawn::Nothing && shown && !handed {
            self.shown = true;
            self.timing = PresentTiming { encode: started.elapsed(), ..Default::default() };
            return true;
        }
        if !shown {
            // A frame drawn since the last present never got a place in
            // the history: no drawable's own frame can be trusted.
            self.copies.clear();
        }
        self.end_clock(&mut encoder, slot);
        let Some(staging) = self.kept.frame().cloned() else { return false };
        self.context.queue.submit([encoder.finish()]);
        self.read_clock(slot);
        let encoded = crate::clock::Instant::now();
        let drawable = match drawable {
            Some(drawable) => drawable,
            None => {
                let Some(next) = given.or_else(|| self.next_drawable()) else { return false };
                waited = encoded.elapsed();
                next
            }
        };
        // Safety: the device and queue are Metal's (the surface is on a
        // Metal layer). The queue runs command buffers in the order they
        // are committed, so the copy follows the frame's work.
        let source = unsafe { staging.as_hal::<wgpu::hal::api::Metal>() };
        let queue = unsafe { self.context.queue.as_hal::<wgpu::hal::api::Metal>() };
        let (Some(source), Some(queue)) = (source, queue) else { return false };
        let presented = objc2::rc::autoreleasepool(|_| {
            let Some(buffer) = queue.as_raw().commandBuffer() else { return false };
            let Some(blit) = buffer.blitCommandEncoder() else { return false };
            let target = drawable.texture();
            let frame = self.presents + 1;
            let [x, y, w, h] = self.copy_rect(objc2::rc::Retained::as_ptr(&target) as usize, frame, drawn, (width, height));
            let size = MTLSize { width: (w as usize).min(target.width().saturating_sub(x as usize)), height: (h as usize).min(target.height().saturating_sub(y as usize)), depth: 1 };
            let origin = MTLOrigin { x: x as usize, y: y as usize, z: 0 };
            // SAFETY: both textures are 2D, one slice and one level, in the
            // layer's format, and the copy fits inside both.
            if size.width > 0 && size.height > 0 { unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    source.raw_handle(),
                    0,
                    0,
                    origin,
                    size,
                    &target,
                    0,
                    0,
                    origin,
                );
            } }
            blit.endEncoding();
            let shown: &objc2::runtime::ProtocolObject<dyn MTLDrawable> = objc2::runtime::ProtocolObject::from_ref(&*drawable);
            self.presents += 1;
            // The iOS simulator's drawables cannot say when they were shown.
            // SAFETY: every Objective-C object answers this.
            let tells: bool = unsafe { objc2::msg_send![shown, respondsToSelector: objc2::sel!(addPresentedHandler:)] };
            if tells {
                // When the frame actually reaches the glass (0: never shown).
                let (frame, sink) = (self.presents, self.presented.clone());
                if let Some(budget) = self.transaction_budget() && let Ok(mut log) = sink.lock() {
                    log.submitted(frame, crate::clock::Instant::now(), budget);
                }
                let handler = block2::RcBlock::new(move |drawable: std::ptr::NonNull<objc2::runtime::ProtocolObject<dyn MTLDrawable>>| {
                    // SAFETY: Metal hands the handler the drawable it was added to.
                    let at = unsafe { drawable.as_ref() }.presentedTime();
                    if let Ok(mut sink) = sink.lock() {
                        sink.finished(frame, at);
                    }
                });
                // SAFETY: the block lives as long as Metal keeps it (it copies it).
                unsafe { shown.addPresentedHandler(block2::RcBlock::as_ptr(&handler)) };
            }
            let (health, in_flight) = (self.context.health.clone(), self.in_flight.clone());
            in_flight.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            let done = block2::RcBlock::new(move |buffer: std::ptr::NonNull<objc2::runtime::ProtocolObject<dyn MTLCommandBuffer>>| {
                in_flight.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                // SAFETY: Metal hands the handler the buffer it was added to.
                let buffer = unsafe { buffer.as_ref() };
                if buffer.status() == MTLCommandBufferStatus::Error {
                    // SAFETY: an NSError's code, or 0 of nil.
                    let code: isize = unsafe {
                        let error: *mut objc2::runtime::AnyObject = objc2::msg_send![buffer, error];
                        if error.is_null() { 0 } else { objc2::msg_send![error, code] }
                    };
                    health.fail(format!("the GPU did not finish a frame (MTLCommandBufferError {code})"), GONE.contains(&code));
                }
            });
            // SAFETY: the block lives as long as Metal keeps it (it copies it).
            unsafe { buffer.addCompletedHandler(block2::RcBlock::as_ptr(&done)) };
            self.last_commit = Some(buffer.clone());
            if self.pacing.transaction {
                // Committed and scheduled first; then presented from here,
                // inside the current Core Animation transaction.
                buffer.commit();
                buffer.waitUntilScheduled();
                match at {
                    Some(time) if self.pacing.at_target => shown.presentAtTime(time),
                    _ => shown.present(),
                }
                return true;
            }
            match at {
                Some(time) if self.pacing.at_target => buffer.presentDrawable_atTime(shown, time),
                _ => buffer.presentDrawable(shown),
            }
            buffer.commit();
            true
        });
        let encode = encoded.duration_since(started).saturating_sub(if self.pacing.acquire_late { std::time::Duration::ZERO } else { waited });
        self.timing = PresentTiming {
            acquire: waited,
            encode,
            submit: encoded.elapsed().saturating_sub(if self.pacing.acquire_late { waited } else { std::time::Duration::ZERO }),
            gpu: self.clock.as_ref().and_then(|clock| clock.last),
            frame: if presented { self.presents } else { 0 },
        };
        self.shown = presented;
        presented
    }

    /// The part of the kept frame a drawable (its texture's address) needs
    /// to show present `frame`, which drew `drawn`: what changed since the
    /// present it last took, or all of it for a drawable not seen lately.
    /// Records that it now holds `frame`. Device pixels: x, y, w, h.
    fn copy_rect(&mut self, texture: usize, frame: u64, drawn: Drawn, (width, height): (u32, u32)) -> [u32; 4] {
        let all = [0, 0, width, height];
        self.history.push_back((frame, drawn));
        while self.history.len() > 8 {
            self.history.pop_front();
        }
        let since = self.copies.iter().find(|(t, _)| *t == texture).map(|&(_, f)| f);
        self.copies.retain(|(t, _)| *t != texture);
        self.copies.push((texture, frame));
        if self.copies.len() > 4 {
            self.copies.remove(0);
        }
        // History must reach back to the present after the drawable's own.
        let Some(since) = since.filter(|&f| self.history.front().is_some_and(|&(first, _)| first <= f + 1)) else { return all };
        let mut rect: Option<[u32; 4]> = None;
        for &(_, part) in self.history.iter().filter(|(n, _)| *n > since) {
            match part {
                Drawn::Nothing => {}
                Drawn::All => return all,
                Drawn::Part(r) => {
                    rect = Some(match rect {
                        None => r,
                        Some(u) => {
                            let (x0, y0) = (u[0].min(r[0]), u[1].min(r[1]));
                            let (x1, y1) = ((u[0] + u[2]).max(r[0] + r[2]), (u[1] + u[3]).max(r[1] + r[3]));
                            [x0, y0, x1 - x0, y1 - y0]
                        }
                    })
                }
            }
        }
        rect.unwrap_or([0, 0, 0, 0])
    }

    /// Whether the host window is currently occluded off-screen (macOS
    /// `NSWindowOcclusionStateVisible == 0`), in which case `nextDrawable`
    /// would stall or be skipped. iOS windows are never: a host there stops
    /// drawing when its app goes to the background.
    pub fn is_occluded(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            use objc2::runtime::AnyObject;
            let Some(layer) = self.layer.as_ref() else {
                return false;
            };
            let mut current: Option<objc2::rc::Retained<objc2_quartz_core::CALayer>> =
                Some(objc2::rc::Retained::into_super(layer.clone()));
            while let Some(at) = current {
                // SAFETY: CALayer's delegate and NSView's window and
                // NSWindow's occlusionState, as wgpu's own acquire reads them.
                let delegate: Option<objc2::rc::Retained<AnyObject>> = unsafe { objc2::msg_send![&*at, delegate] };
                if let Some(delegate) = delegate {
                    let responds: bool = unsafe { objc2::msg_send![&*delegate, respondsToSelector: objc2::sel!(window)] };
                    if responds {
                        let window: Option<objc2::rc::Retained<AnyObject>> = unsafe { objc2::msg_send![&*delegate, window] };
                        if let Some(window) = window {
                            let state: usize = unsafe { objc2::msg_send![&*window, occlusionState] };
                            return state & (1 << 1) == 0;
                        }
                    }
                    break;
                }
                current = at.superlayer();
            }
        }
        false
    }

    /// The layer's next drawable, unless the window is hidden: then
    /// `nextDrawable` would wait up to a second for one.
    #[cfg(target_vendor = "apple")]
    fn next_drawable(&self) -> Option<objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_quartz_core::CAMetalDrawable>>> {
        if self.is_occluded() {
            return None;
        }
        let layer = self.layer.as_ref()?;
        objc2::rc::autoreleasepool(|_| layer.nextDrawable())
    }

    /// Time each frame on the GPU ([`PresentTiming::gpu`]), with a
    /// timestamp before and after it. Off by default: the timestamps are
    /// two render passes a frame of their own, which a frame log or a HUD
    /// is worth and a frame nobody reads is not.
    pub fn measure_gpu(&mut self, on: bool) {
        match (on, self.clock.is_some()) {
            (true, false) => self.clock = GpuClock::new(&self.context),
            (false, true) => self.clock = None,
            _ => {}
        }
    }

    /// Where the last present spent its time.
    pub fn timing(&self) -> PresentTiming {
        self.timing
    }

    /// The presents that have reached the glass (or been dropped) since
    /// the last call: each [`PresentTiming::frame`] with the host time it
    /// was shown at, 0 for one never shown.
    pub fn take_presented(&self) -> Vec<(u64, f64)> {
        self.presented.lock().map(|mut log| Vec::from(std::mem::take(&mut log.completed))).unwrap_or_default()
    }
}

#[cfg(all(test, target_vendor = "apple"))]
mod tests {
    use super::*;

    /// A layer no window shows: it has drawables all the same.
    fn surface(context: &GpuContext) -> (objc2::rc::Retained<objc2_quartz_core::CAMetalLayer>, Surface) {
        let layer = objc2_quartz_core::CAMetalLayer::new();
        let at = objc2::rc::Retained::as_ptr(&layer).cast_mut().cast();
        // SAFETY: a CAMetalLayer, returned beside the surface.
        let surface = unsafe { Surface::from_core_animation_layer_in(context, at, 64, 64) }.expect("a surface");
        (layer, surface)
    }

    fn words() -> Scene {
        use crate::prelude::*;
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Light }, |_| {
            text("Ab").font_size(20.0)
        });
        ui.frame(64.0, 64.0, 0.0);
        ui.scene().clone()
    }

    #[test]
    fn memory_given_back_is_filled_again_by_the_next_frame() {
        let mut headless = Headless::new().expect("a GPU");
        let scene = words();
        let before = headless.render(&scene, 64.0, 64.0, 2.0).unwrap().rgba;
        assert!(headless.renderer.atlas.size > 0 && before.iter().any(|v| *v > 0));
        headless.renderer.release();
        assert_eq!((headless.renderer.atlas.size, headless.renderer.atlas.pixels.len()), (0, 0));
        assert_eq!(headless.render(&scene, 64.0, 64.0, 2.0).unwrap().rgba, before);
    }

    #[test]
    fn frames_in_flight_come_down_and_a_failure_draws_the_whole_frame_again() {
        let context = GpuContext::new().expect("a GPU");
        context.outlive_errors();
        let (_layer, mut surface) = surface(&context);
        let scene = words();
        assert!(surface.present(&scene, 1.0));
        surface.wait_until_scheduled();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while surface.frames_in_flight() > 0 && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(surface.frames_in_flight(), 0);
        assert_eq!(surface.take_failure(), None);

        // A mistake no host should make, in place of one the GPU makes.
        let _ = context.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::MAX / 2, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let failure = surface.take_failure().expect("said, not a panic");
        assert!(!failure.lost && !failure.message.is_empty());
        assert_eq!(surface.take_failure(), None);
        assert!(surface.present(&scene, 1.0));
        assert_eq!(surface.drawn(), Drawn::All);

        context.health.fail("gone".into(), true);
        assert_eq!(surface.take_failure(), Some(GpuFailure { message: "gone".into(), lost: true }));
        assert!(context.is_lost());
    }

    #[test]
    fn transaction_capacity_follows_drawables_and_retires_out_of_order() {
        let now = std::time::Instant::now();
        for budget in [1, 2] {
            let mut log = Presentations::default();
            for frame in 1..=budget {
                assert!(log.ready(now, budget));
                log.submitted(frame as u64, now, budget);
            }
            assert!(!log.ready(now, budget));
            log.finished(budget as u64, 0.0); // dropped
            assert!(log.ready(now, budget));
            log.submitted(3, now, budget);
            log.finished(budget as u64, 0.0); // stale duplicate
            log.completed.clear();
            assert!(!log.ready(now, budget));
            log.finished(3, 1.0);
            assert!(log.ready(now, budget));
            log.submitted(4, now, budget);
            assert!(log.ready(now + std::time::Duration::from_secs(1), budget));
        }
    }

    /// A layer of its own, in no window: its drawables come and go as a
    /// window's would, and nothing reaches a screen.
    fn layer() -> objc2::rc::Retained<objc2_quartz_core::CAMetalLayer> {
        let layer = objc2_quartz_core::CAMetalLayer::new();
        layer.setDrawableSize(objc2_core_foundation::CGSize::new(64.0, 48.0));
        layer
    }

    fn scene() -> Scene {
        use crate::prelude::*;
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.5, 0.1, 30.0), appearance: Appearance::Dark }, |_| el().size(20.0, 10.0).fill(Paint::Raw(crate::color::Oklch::from_hex("#ff0000").unwrap(), 1.0)));
        ui.frame(32.0, 24.0, 0.0);
        ui.scene().clone()
    }

    /// Every pacing presents, and each lands on the layer as asked: its
    /// drawable count, its sync, and a copy target when drawn first.
    #[test]
    fn every_pacing_presents_its_frames() {
        let layer = layer();
        let ptr = objc2::rc::Retained::as_ptr(&layer) as *mut std::ffi::c_void;
        // Safety: the layer outlives the surface.
        let mut surface = unsafe { Surface::from_core_animation_layer(ptr, 64, 48) }.expect("a surface");
        let (scene, other) = (scene(), Scene::default());
        for drawables in [2, 3] {
            for display_sync in [true, false] {
                for acquire_late in [false, true] {
                    for at_target in [false, true] {
                        let asked = Pacing { drawables, display_sync, acquire_late, at_target, handed: false, transaction: at_target && !acquire_late };
                        surface.set_pacing(asked);
                        assert_eq!(surface.pacing().drawables, drawables);
                        assert_eq!(surface.transaction_budget(), asked.transaction.then_some(drawables as usize - 1));
                        assert!(surface.ready_to_present());
                        assert_eq!(layer.maximumDrawableCount(), drawables as usize, "{asked:?}");
                        assert_eq!(surface.pacing().acquire_late, acquire_late, "{asked:?}");
                        assert_eq!(surface.pacing().at_target, at_target, "{asked:?}");
                        assert_eq!(layer.displaySyncEnabled(), surface.pacing().display_sync, "{asked:?}");
                        // Every pacing presents directly: the drawable takes a copy.
                        assert!(!layer.framebufferOnly(), "a copy target: {asked:?}");
                        assert_eq!(layer.presentsWithTransaction(), asked.transaction, "{asked:?}");
                        for i in 0..4 {
                            let soon = objc2_quartz_core::CACurrentMediaTime() + 0.002 * i as f64;
                            let before = surface.timing().frame;
                            let next = if i % 2 == 0 { &scene } else { &other };
                            assert!(surface.present_at(next, None, 2.0, Some(soon)), "{asked:?} frame {i}");
                            // Numbered, for the time it reaches the glass.
                            assert!(surface.timing().frame > before, "{asked:?} frame {i}");
                        }
                    }
                }
            }
        }
        let _ = surface.context().device.poll(wgpu::PollType::wait_indefinitely());
        assert!(surface.present(&scene, 2.0));
        assert!(surface.clock.is_none() && surface.timing().gpu.is_none(), "no timestamps unless asked");
        surface.measure_gpu(true);
        if surface.clock.is_some() {
            // A pair of stamps around a frame this small can read equal (no
            // time passed on the GPU's clock), which reads as no measure;
            // some frame among many reads a duration.
            for i in 0..60 {
                assert!(surface.present(if i % 2 == 0 { &other } else { &scene }, 2.0));
                let _ = surface.context().device.poll(wgpu::PollType::wait_indefinitely());
                if surface.timing().gpu.is_some() {
                    break;
                }
            }
            assert!(surface.timing().gpu.is_some(), "GPU time measured on the direct path too");
        }
        surface.measure_gpu(false);
        assert!(surface.clock.is_none());
    }

    /// A surface on a host layer starts on the default pacing: three
    /// drawables, no display sync, frames copied into the layer's drawables
    /// and numbered for the time they reach the glass.
    #[test]
    fn a_host_layer_starts_on_the_default_pacing() {
        let layer = layer();
        let ptr = objc2::rc::Retained::as_ptr(&layer) as *mut std::ffi::c_void;
        // Safety: the layer outlives the surface.
        let mut surface = unsafe { Surface::from_core_animation_layer(ptr, 64, 48) }.expect("a surface");
        assert_eq!(surface.pacing(), Pacing::default());
        assert_eq!((Pacing::default().drawables, Pacing::default().display_sync), (3, false));
        assert_eq!(layer.maximumDrawableCount(), 3);
        assert!(!layer.displaySyncEnabled());
        assert!(!layer.framebufferOnly(), "the direct path copies into the drawable");
        assert!(surface.present_at(&scene(), None, 2.0, None));
        assert_eq!(surface.timing().frame, 1, "numbered for its time on the glass");
    }

    /// A frame that changes nothing takes no drawable: it would wait for one
    /// while the GPU is busy, to show what the glass shows. A frame that
    /// never got there is owed, whole, whatever the next one draws.
    #[test]
    fn a_frame_that_changes_nothing_takes_no_drawable() {
        let layer = layer();
        let ptr = objc2::rc::Retained::as_ptr(&layer) as *mut std::ffi::c_void;
        // Safety: the layer outlives the surface.
        let mut surface = unsafe { Surface::from_core_animation_layer(ptr, 64, 48) }.expect("a surface");
        let scene = scene();
        assert!(surface.present(&scene, 2.0));
        assert_eq!((surface.drawn(), surface.presents), (Drawn::All, 1));
        for _ in 0..5 {
            assert!(surface.present(&scene, 2.0), "it counts as shown");
            assert_eq!((surface.drawn(), surface.presents, surface.timing().frame), (Drawn::Nothing, 1, 0));
        }
        assert!(surface.present(&Scene::default(), 2.0));
        assert_eq!(surface.presents, 2, "a change is presented");
        // Drawn, but never shown.
        surface.shown = false;
        assert!(surface.present(&Scene::default(), 2.0));
        assert_eq!((surface.drawn(), surface.presents), (Drawn::Nothing, 3), "owed");
        assert_eq!(surface.copies.len(), 1, "every drawable takes all of it");
        surface.resize(32, 24);
        assert!(surface.present(&Scene::default(), 2.0));
        assert_eq!((surface.drawn(), surface.presents), (Drawn::All, 4), "a new size is a new frame");
        surface.trim();
        assert!(surface.present(&Scene::default(), 2.0));
        assert_eq!(surface.presents, 5, "nothing kept to compare with");
    }

    /// Each drawable takes only what changed since the frame it holds:
    /// the parts drawn since, all of it after a frame drawn whole, nothing
    /// after frames that drew nothing, and all of it when it is new or
    /// was last seen too long ago to know.
    #[test]
    fn a_drawable_takes_what_changed_since_its_own_frame() {
        let layer = layer();
        let ptr = objc2::rc::Retained::as_ptr(&layer) as *mut std::ffi::c_void;
        // Safety: the layer outlives the surface.
        let mut surface = unsafe { Surface::from_core_animation_layer(ptr, 64, 48) }.expect("a surface");
        let size = (100, 80);
        let all = [0, 0, 100, 80];
        let (a, b, c) = (1, 2, 3);
        let r = |x, y| Drawn::Part([x, y, 10, 10]);
        assert_eq!(surface.copy_rect(a, 1, Drawn::All, size), all, "new");
        assert_eq!(surface.copy_rect(b, 2, r(0, 0), size), all, "new");
        assert_eq!(surface.copy_rect(c, 3, r(20, 30), size), all, "new");
        // A holds frame 1: frames 2, 3 and 4 drew parts.
        assert_eq!(surface.copy_rect(a, 4, r(50, 5), size), [0, 0, 60, 40]);
        // B holds 2: 3 and 5 (nothing at 5).
        assert_eq!(surface.copy_rect(b, 5, Drawn::Nothing, size), [20, 5, 40, 35]);
        // C holds 3: 4, 5 and 6 nothing but 4.
        assert_eq!(surface.copy_rect(c, 6, Drawn::Nothing, size), [50, 5, 10, 10]);
        // A holds 4: 5, 6, 7 drew nothing.
        assert_eq!(surface.copy_rect(a, 7, Drawn::Nothing, size), [0, 0, 0, 0]);
        // B holds 5: 8 drew whole.
        assert_eq!(surface.copy_rect(b, 8, Drawn::All, size), all);
        // C holds 6: frames since include 8.
        assert_eq!(surface.copy_rect(c, 9, r(1, 1), size), all);
        // A last held 7; eight more frames go by elsewhere.
        for n in 10..18 {
            surface.copy_rect(b, n, Drawn::Nothing, size);
        }
        assert_eq!(surface.copy_rect(a, 18, Drawn::Nothing, size), all, "too long ago to know");
    }

    /// A drawable handed in (a `CAMetalDisplayLink`'s) is the one drawn.
    #[test]
    fn a_drawable_handed_in_is_drawn_and_presented() {
        let layer = layer();
        let ptr = objc2::rc::Retained::as_ptr(&layer) as *mut std::ffi::c_void;
        // Safety: the layer outlives the surface.
        let mut surface = unsafe { Surface::from_core_animation_layer(ptr, 64, 48) }.expect("a surface");
        let mut drawn = Vec::new();
        for _ in 0..4 {
            let drawable = layer.nextDrawable().expect("a drawable");
            let raw = objc2::rc::Retained::as_ptr(&drawable) as *mut std::ffi::c_void;
            // Safety: a drawable of this surface's layer.
            drawn.push(unsafe { surface.present_drawable(&scene(), None, 2.0, raw) });
            assert!(!layer.framebufferOnly(), "the layer's drawables take the frame's copy");
        }
        // One made before the layer took copies is let go undrawn; the
        // ones after are drawn.
        assert!(drawn.iter().skip(1).filter(|d| **d).count() >= 2, "{drawn:?}");
        // Said up front, every one is drawn.
        drop(surface);
        let mut surface = unsafe { Surface::from_core_animation_layer(ptr, 64, 48) }.expect("a surface");
        surface.set_pacing(Pacing { handed: true, ..Pacing::default() });
        for _ in 0..4 {
            let drawable = layer.nextDrawable().expect("a drawable");
            let raw = objc2::rc::Retained::as_ptr(&drawable) as *mut std::ffi::c_void;
            // Safety: a drawable of this surface's layer.
            assert!(unsafe { surface.present_drawable(&scene(), None, 2.0, raw) });
        }
    }
}
