//! A host's `IOSurface` as an [`ExternalTexture`], without a copy.
//!
//! The Metal texture made here has the surface as its storage, so what the
//! producer draws into the surface is what the next frame samples: a frame
//! that only changes the surface's pixels needs no call at all. The texture
//! holds the surface alive until the last frame using it is done on the GPU,
//! so the host may release its own reference as soon as the call returns.
//!
//! Pixels are bound as plain `Unorm`, never `Srgb`: Secant composites in
//! non-linear sRGB, so an sRGB view would decode them once too often.

use std::ffi::c_void;

use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
use wgpu::hal::api::Metal;

use super::{Renderer, texture_bind};
use crate::image::ExternalTexture;

const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const RGBA: u32 = u32::from_be_bytes(*b"RGBA");

/// How many surfaces of one host texture keep their Metal texture. A
/// producer of frames draws into a few surfaces in turn (one shown, one the
/// GPU may still read, one or two being drawn), and making the texture costs
/// milliseconds for a page, so each is made once and not for every frame.
const KEPT: usize = 4;

/// A surface with the texture made on it.
pub(super) struct Imported {
    /// The surface's id. The texture under `bind` keeps the surface alive,
    /// so the id cannot have passed to another surface.
    surface: u32,
    size: [u32; 2],
    bind: wgpu::BindGroup,
}

/// A pixel format as its four characters, for messages.
fn four_cc(format: u32) -> String {
    format.to_be_bytes().iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '?' }).collect()
}

/// A wgpu texture whose storage is `surface`.
fn import(device: &wgpu::Device, surface: &IOSurfaceRef) -> Result<wgpu::Texture, String> {
    let (format, metal) = match surface.pixel_format() {
        BGRA => (wgpu::TextureFormat::Bgra8Unorm, MTLPixelFormat::BGRA8Unorm),
        RGBA => (wgpu::TextureFormat::Rgba8Unorm, MTLPixelFormat::RGBA8Unorm),
        other => {
            return Err(format!(
                "an IOSurface of pixel format '{}' cannot be shown; Secant takes the 8-bit packed 'BGRA' and 'RGBA'",
                four_cc(other)
            ));
        }
    };
    if surface.plane_count() > 1 {
        return Err(format!("an IOSurface of {} planes cannot be shown; Secant takes one plane", surface.plane_count()));
    }
    let (width, height) = (surface.width(), surface.height());
    if width == 0 || height == 0 {
        return Err(format!("an IOSurface needs pixels; this one is {width}x{height}"));
    }
    // Safety: a 2D format and a size the surface has.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(metal, width, height, false)
    };
    descriptor.setUsage(MTLTextureUsage::ShaderRead);
    // What Metal asks of a texture on an IOSurface: managed on macOS,
    // shared where there is one memory and no managed mode.
    let storage = if cfg!(target_os = "macos") { MTLStorageMode::Managed } else { MTLStorageMode::Shared };
    descriptor.setStorageMode(storage);
    let raw = {
        // Safety: the device is only read, for the call below.
        let hal = unsafe { device.as_hal::<Metal>() }.ok_or("IOSurface import needs a Metal device")?;
        hal.raw_device()
            .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
            .ok_or_else(|| format!("Metal could not make a {width}x{height} texture on this IOSurface"))?
    };
    let (width, height) = (width as u32, height as u32);
    // Safety: `raw` is a live 2D texture of this format and size, one level
    // and one layer, as stated here and in the descriptor below.
    let texture = unsafe {
        let hal = wgpu::hal::metal::Device::texture_from_raw(
            raw,
            format,
            MTLTextureType::Type2D,
            1,
            1,
            wgpu::hal::CopyExtent { width, height, depth: 1 },
        );
        device.create_texture_from_hal::<Metal>(
            hal,
            &wgpu::TextureDescriptor {
                label: Some("secant io surface"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
        )
    };
    Ok(texture)
}

impl Renderer {
    /// Show `surface`'s pixels as `texture`, without copying them, on this
    /// renderer's device. Returns `texture` at the surface's size: the same
    /// identity, to build the element with.
    ///
    /// Call it when the host has a *different* surface; the same one again
    /// costs nothing, and one of the last few of this size next to nothing,
    /// for a producer that takes turns between some surfaces. Those are held
    /// until a surface of another size comes or the texture is removed. Pixels drawn into a surface already set appear in the
    /// next frame with no call. It replaces whatever `texture` showed, and
    /// on an error `texture` keeps showing it.
    ///
    /// The formats are the 8-bit packed `'BGRA'` and `'RGBA'`, read as
    /// premultiplied non-linear sRGB ([`ExternalTexture::opaque`] for page
    /// frames whose alpha is undefined). The host keeps the producer from
    /// writing while a frame reads, as with any shared surface.
    ///
    /// # Safety
    /// `surface` must be null (an error) or a valid `IOSurfaceRef` for the
    /// length of this call. Secant holds its own reference after that.
    pub unsafe fn set_io_surface(
        &mut self,
        device: &wgpu::Device,
        texture: &ExternalTexture,
        surface: *mut c_void,
    ) -> Result<ExternalTexture, String> {
        // Safety: null or valid, from the caller.
        let surface = unsafe { surface.cast::<IOSurfaceRef>().as_ref() }.ok_or("the IOSurface is null")?;
        let sized = texture.with_size(surface.width() as u32, surface.height() as u32);
        let id = surface.id();
        let size = [surface.width() as u32, surface.height() as u32];
        let kept = self.io_surfaces.get(&texture.id());
        if kept.and_then(|kept| kept.last()).is_some_and(|bound| bound.surface == id) {
            return Ok(sized);
        }
        let imported = match kept.and_then(|kept| kept.iter().find(|it| it.surface == id)) {
            Some(again) => Imported { surface: id, size, bind: again.bind.clone() },
            None => {
                let view = import(device, surface)?.create_view(&wgpu::TextureViewDescriptor::default());
                self.io_surface_imports += 1;
                Imported { surface: id, size, bind: texture_bind(device, &self.pipes.effect_layout, &view) }
            }
        };
        self.textures.insert(texture.id(), imported.bind.clone());
        let kept = self.io_surfaces.entry(texture.id()).or_default();
        kept.retain(|it| it.surface != id && it.size == size);
        kept.push(imported);
        if kept.len() > KEPT {
            kept.remove(0);
        }
        Ok(sized)
    }

    /// Metal textures made for `IOSurface`s so far. For tests that setting
    /// the same surface again makes none.
    #[doc(hidden)]
    pub fn io_surface_imports(&self) -> u64 {
        self.io_surface_imports
    }
}
