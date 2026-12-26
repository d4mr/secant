//! Glyphs only CoreText can draw on iOS: emoji in its own `emjc` strikes,
//! and PingFang's `hvgl` outlines. The face is opened from the file its
//! data was mapped from; shaping already happened, so this is one glyph at
//! one size into one bitmap.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{NonNull, null, null_mut};

use objc2_core_foundation::{CFArray, CFNumber, CFRetained, CFURL, CGPoint, CGRect};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_core_text::{CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromURL, CTFontOrientation, CTFontSymbolicTraits, kCTFontNameAttribute};
use parley::FontData;
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use swash::scale::image::{Content, Image};
use swash::zeno::Placement;

thread_local! {
    /// Faces opened, by data and index within it.
    static FACES: RefCell<HashMap<(u64, u32), Option<CFRetained<CTFontDescriptor>>>> = RefCell::new(HashMap::new());
    /// Whether a face's glyphs are CoreText's to draw, by the same.
    static OURS: RefCell<HashMap<(u64, u32), bool>> = RefCell::new(HashMap::new());
}

/// Whether only CoreText can draw this face. Such a face may still have
/// outlines: the emoji's are empty boxes, for its metrics.
pub(super) fn draws(font: &FontData) -> bool {
    OURS.with(|ours| {
        *ours.borrow_mut().entry((font.data.id(), font.index)).or_insert_with(|| {
            let has = |tag: &[u8; 4]| skrifa::FontRef::from_index(font.data.data(), font.index).is_ok_and(|f| f.table_data(skrifa::Tag::new(tag)).is_some());
            has(b"sbix") || has(&crate::text::ios::HVGL)
        })
    })
}

fn descriptor(font: &FontData, face: &skrifa::FontRef) -> Option<CFRetained<CTFontDescriptor>> {
    let path = crate::text::ios::path_of(font.data.id())?;
    let url = CFURL::from_file_path(path)?;
    let string = |id| face.localized_strings(id).english_or_first().map(|s| s.to_string());
    let (name, family) = (string(StringId::POSTSCRIPT_NAME), string(StringId::FAMILY_NAME));
    // SAFETY: the array holds font descriptors, as documented.
    let all: CFRetained<CFArray<CTFontDescriptor>> = unsafe { CFRetained::cast_unchecked(CTFontManagerCreateFontDescriptorsFromURL(&url)?) };
    let attribute = |d: &CTFontDescriptor, key| {
        // SAFETY: `key` is one of CoreText's constants with a string value.
        unsafe { d.attribute(key) }.and_then(|v| v.downcast::<objc2_core_foundation::CFString>().ok()).map(|s| s.to_string())
    };
    // A variable face is listed once per named instance: any will do, since
    // its axes are set below.
    // SAFETY: reading CoreText's constants.
    let (by_name, by_family) = unsafe { (kCTFontNameAttribute, objc2_core_text::kCTFontFamilyNameAttribute) };
    all.iter()
        .find(|d| name.is_some() && attribute(d, by_name) == name)
        .or_else(|| all.iter().find(|d| family.is_some() && attribute(d, by_family) == family))
        .or_else(|| all.get(font.index as usize))
}

/// An axis value from its normalized coordinate: `avar` undone, then `fvar`.
fn user_value(axis: &skrifa::Axis, map: Option<&[(f32, f32)]>, coord: i16) -> f32 {
    let mut v = coord as f32 / 16384.0;
    if let Some(pair) = map.and_then(|map| map.windows(2).find(|w| v >= w[0].1 && v <= w[1].1)) {
        let ((from_a, to_a), (from_b, to_b)) = (pair[0], pair[1]);
        v = if to_b > to_a { from_a + (v - to_a) / (to_b - to_a) * (from_b - from_a) } else { from_a };
    }
    let (min, default, max) = (axis.min_value(), axis.default_value(), axis.max_value());
    if v < 0.0 { default + v * (default - min) } else { default + v * (max - default) }
}

/// Draw `glyph` at `size` pixels, `shift` of a pixel right. `None` when the
/// face cannot be opened or the glyph has no ink.
pub(super) fn glyph(font: &FontData, glyph: u32, size: f32, coords: &[i16], shift: f32) -> Option<Image> {
    let face = skrifa::FontRef::from_index(font.data.data(), font.index).ok()?;
    let key = (font.data.id(), font.index);
    let mut found = FACES.with(|faces| faces.borrow_mut().entry(key).or_insert_with(|| descriptor(font, &face)).clone())?;
    let maps: Vec<Vec<(f32, f32)>> = face
        .avar()
        .map(|avar| {
            let maps = avar.axis_segment_maps().iter().flatten();
            maps.map(|m| m.axis_value_maps().iter().map(|p| (p.from_coordinate().to_f32(), p.to_coordinate().to_f32())).collect()).collect()
        })
        .unwrap_or_default();
    for (i, (axis, &coord)) in face.axes().iter().zip(coords).enumerate() {
        let tag = CFNumber::new_i32(u32::from_be_bytes(axis.tag().to_be_bytes()) as i32);
        let value = user_value(&axis, maps.get(i).map(Vec::as_slice), coord);
        // SAFETY: a variation axis tag and a value for it.
        found = unsafe { found.copy_with_variation(&tag, value as f64) };
    }
    let glyph = u16::try_from(glyph).ok()?;
    // SAFETY: null matrices and buffers are allowed; `glyph` outlives the
    // calls; the bitmap holds `height` rows of `row` bytes and outlives the
    // context, which is dropped before it is read.
    unsafe {
        let font = CTFont::with_font_descriptor(&found, size as f64, null());
        let ink: CGRect = font.bounding_rects_for_glyphs(CTFontOrientation::Default, NonNull::from(&glyph), null_mut(), 1);
        if !(ink.size.width > 0.0 && ink.size.height > 0.0) {
            return None;
        }
        let color = font.symbolic_traits().contains(CTFontSymbolicTraits::TraitColorGlyphs);
        // Color glyphs do not move by subpixels, as in the atlas.
        let shift = if color { 0.0 } else { shift as f64 };
        // A pixel of room for antialiasing.
        let (x0, y0) = ((ink.origin.x + shift).floor() - 1.0, ink.origin.y.floor() - 1.0);
        let width = ((ink.origin.x + shift + ink.size.width).ceil() + 1.0 - x0).clamp(1.0, 2048.0) as usize;
        let height = ((ink.origin.y + ink.size.height).ceil() + 1.0 - y0).clamp(1.0, 2048.0) as usize;
        let (row, space, info) = if color {
            (width * 4, CGColorSpace::new_device_rgb(), CGImageAlphaInfo::PremultipliedLast)
        } else {
            (width, None, CGImageAlphaInfo::Only)
        };
        let mut data = vec![0u8; row * height];
        {
            let context = CGBitmapContextCreate(data.as_mut_ptr().cast(), width, height, 8, row, space.as_deref(), info.0)?;
            CGContext::set_allows_font_smoothing(Some(&context), false);
            CGContext::set_should_antialias(Some(&context), true);
            // Where the glyph goes is exact: the bin is already in `shift`.
            CGContext::set_should_subpixel_position_fonts(Some(&context), true);
            CGContext::set_should_subpixel_quantize_fonts(Some(&context), false);
            let at = CGPoint { x: shift - x0, y: -y0 };
            font.draw_glyphs(NonNull::from(&glyph), NonNull::from(&at), 1, &context);
        }
        if color {
            // The atlas takes straight alpha.
            for p in data.chunks_exact_mut(4).filter(|p| p[3] > 0) {
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let mut image = Image::new();
        image.content = if color { Content::Color } else { Content::Mask };
        image.placement = Placement { left: x0 as i32, top: (y0 + height as f64) as i32, width: width as u32, height: height as u32 };
        image.data = data;
        Some(image)
    }
}
