//! Decoded images. A [`Bitmap`] is plain RGBA pixels in memory, shared
//! cheaply; the renderer uploads it to a texture atlas on first use and
//! evicts it when the atlas is needed for others.

use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// RGBA pixels, 8 bits per channel, non-linear sRGB with premultiplied
/// alpha. Cloning shares the pixels.
#[derive(Clone)]
pub struct Bitmap(Rc<Pixels>);

struct Pixels {
    id: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl PartialEq for Bitmap {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bitmap#{}({}x{})", self.0.id, self.0.width, self.0.height)
    }
}

impl Bitmap {
    /// From straight-alpha RGBA rows, as most decoders and hosts hand them
    /// over.
    pub fn from_rgba(width: u32, height: u32, mut rgba: Vec<u8>) -> Result<Self, String> {
        check(width, height, &rgba)?;
        for pixel in rgba.chunks_exact_mut(4) {
            let a = pixel[3] as u32;
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u32 * a + 127) / 255) as u8;
            }
        }
        Ok(Self::new(width, height, rgba))
    }

    /// From RGBA rows whose color is already multiplied by alpha.
    pub fn from_premultiplied_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, String> {
        check(width, height, &rgba)?;
        Ok(Self::new(width, height, rgba))
    }

    /// Decode a PNG of any color type and bit depth.
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().map_err(|e| format!("not a PNG Secant can read: {e}"))?;
        let size = reader.output_buffer_size().ok_or("the PNG is too large to decode")?;
        let mut buffer = vec![0; size];
        let info = reader.next_frame(&mut buffer).map_err(|e| format!("the PNG is damaged: {e}"))?;
        buffer.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => buffer,
            png::ColorType::GrayscaleAlpha => buffer.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
            png::ColorType::Rgb => buffer.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            png::ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => return Err(format!("PNG color type {other:?} was not expanded to RGBA")),
        };
        Self::from_rgba(info.width, info.height, rgba)
    }

    fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Bitmap(Rc::new(Pixels { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), width, height, rgba }))
    }

    /// Unique per decoded image; the renderer's cache key.
    pub fn id(&self) -> u64 {
        self.0.id
    }

    /// Pixels across.
    pub fn width(&self) -> u32 {
        self.0.width
    }

    /// Pixels down.
    pub fn height(&self) -> u32 {
        self.0.height
    }

    /// Premultiplied RGBA rows.
    pub fn pixels(&self) -> &[u8] {
        &self.0.rgba
    }
}

fn check(width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(format!("a bitmap needs pixels; this one is {width}x{height}"));
    }
    let want = width as usize * height as usize * 4;
    if rgba.len() != want {
        return Err(format!(
            "a {width}x{height} RGBA bitmap needs {want} bytes (4 per pixel, rows without padding); got {}",
            rgba.len()
        ));
    }
    Ok(())
}

/// A texture the host owns and draws into (a video frame, a page frame
/// from an IOSurface), shown by a [`texture`](crate::texture) element. The
/// core only knows its identity and size; the host hands the actual
/// texture view to the renderer with `Renderer::set_texture` (or the same
/// call on `Surface` and `Headless`), on the same device, and may replace
/// it every frame without the tree rebuilding.
///
/// It is painted in paint order like any element, so a `.backdrop(..)`
/// above it blurs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalTexture {
    id: u64,
    width: u32,
    height: u32,
    opaque: bool,
}

impl ExternalTexture {
    /// A new texture identity of this pixel size. Make it once and keep it.
    pub fn new(width: u32, height: u32) -> Self {
        ExternalTexture { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), width: width.max(1), height: height.max(1), opaque: false }
    }

    /// Ignore the texture's alpha: draw it fully opaque. For BGRA page
    /// frames whose alpha channel is undefined.
    pub fn opaque(mut self) -> Self {
        self.opaque = true;
        self
    }

    /// The same texture at a new size (the page was resized).
    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = width.max(1);
        self.height = height.max(1);
        self
    }

    /// What tells it from other textures.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Pixels across.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Pixels down.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Whether nothing behind it can show through.
    pub fn is_opaque(&self) -> bool {
        self.opaque
    }
}
