//! Fonts on iOS. Nothing scans the system's font folders: a phone has 140
//! MB of emoji and 60 MB of PingFang that a launch should not open. The UI
//! font and its italic and monospaced companions are mapped from the files
//! CoreText names; every other face is mapped when a text first needs it,
//! by CoreText's own substitution or by name.
//!
//! The files are the system's, on a volume the app cannot write, so mapping
//! them is safe: they do not change while the process runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CFType, CFURL, CFURLPathStyle};
use objc2_core_text::{CTFont, CTFontDescriptor, CTFontSymbolicTraits, CTFontManagerCopyAvailableFontFamilyNames, CTFontUIFontType, kCTFontFamilyNameAttribute, kCTFontURLAttribute};
use parley::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, FontStyle, GenericFamily, SourceCache};

/// The family the system UI face is registered under.
const SYSTEM_FAMILY: &str = "Secant System";

/// Each font file mapped so far, once per process, and the file each came
/// from: the renderer opens it again through CoreText for the glyphs only
/// CoreText can draw.
#[derive(Default)]
struct Files {
    blobs: HashMap<PathBuf, Option<Blob<u8>>>,
    paths: HashMap<u64, PathBuf>,
}

fn files() -> &'static Mutex<Files> {
    static FILES: OnceLock<Mutex<Files>> = OnceLock::new();
    FILES.get_or_init(Default::default)
}

/// What `hvgl` is called in the fonts mapped here.
pub(crate) const HVGL: [u8; 4] = *b"hvgx";

/// Fontique refuses a face whose outlines are in Apple's `hvgl` table
/// (PingFang's), as it can draw none of them; here CoreText draws them
/// (`gpu/coretext.rs`). So the table goes by another name, one that sorts to
/// the same place in the face's directory.
fn admit(data: &mut [u8]) {
    let long = |data: &[u8], at: usize| data.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let faces: Vec<usize> = match data.get(..4) {
        Some(b"ttcf") => (0..long(data, 8).unwrap_or(0).min(256)).filter_map(|i| long(data, 12 + 4 * i)).collect(),
        _ => vec![0],
    };
    for face in faces {
        let tables = data.get(face + 4..face + 6).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]) as usize);
        for entry in (0..tables).map(|i| face + 12 + 16 * i) {
            if let Some(tag) = data.get_mut(entry..entry + 4).filter(|tag| *tag == b"hvgl") {
                tag.copy_from_slice(&HVGL);
            }
        }
    }
}

fn open(path: &Path) -> Option<Blob<u8>> {
    let mut files = files().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(blob) = files.blobs.get(path) {
        return blob.clone();
    }
    // Private to this process and written only by `admit`.
    // SAFETY: a system font file, which nothing writes to (see above).
    let mapped = std::fs::File::open(path).and_then(|file| unsafe { memmap2::MmapOptions::new().map_copy(&file) });
    let blob = mapped.ok().map(|mut map| {
        admit(&mut map);
        Blob::new(Arc::new(map))
    });
    if let Some(blob) = &blob {
        files.paths.insert(blob.id(), path.to_path_buf());
    }
    files.blobs.insert(path.to_path_buf(), blob.clone());
    blob
}

/// The file a font's data was mapped from.
#[cfg(feature = "gpu")]
pub(crate) fn path_of(blob: u64) -> Option<PathBuf> {
    files().lock().unwrap_or_else(|e| e.into_inner()).paths.get(&blob).cloned()
}

fn url_path(url: Option<CFRetained<CFType>>) -> Option<PathBuf> {
    let url = url?.downcast::<CFURL>().ok()?;
    Some(PathBuf::from(url.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle)?.to_string()))
}

fn path_of_font(font: &CTFont) -> Option<PathBuf> {
    // SAFETY: a constant attribute name; the value is typed by the downcast.
    url_path(unsafe { font.attribute(kCTFontURLAttribute) })
}

/// The names of every installed family.
pub(super) fn installed() -> Vec<String> {
    // SAFETY: an array of strings, as documented.
    let names = unsafe { CFRetained::cast_unchecked::<CFArray<CFString>>(CTFontManagerCopyAvailableFontFamilyNames()) };
    names.iter().map(|name| name.to_string()).collect()
}

/// A context with the system UI face and its companions, and nothing else.
pub(super) fn context() -> FontContext {
    let mut collection = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    let mut register = |path: Option<PathBuf>, family: &str, style: FontStyle| {
        let Some(blob) = path.as_deref().and_then(open) else { return };
        let info = FontInfoOverride { family_name: Some(family), style: Some(style), ..Default::default() };
        collection.register_fonts(blob, Some(info));
    };
    // SAFETY: the default UI face, size and language.
    if let Some(ui) = unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, 17.0, None) } {
        let upright = path_of_font(&ui);
        let italic = CTFontSymbolicTraits::TraitItalic;
        // SAFETY: a null matrix keeps the font's own.
        let slanted = unsafe { ui.copy_with_symbolic_traits(17.0, std::ptr::null(), italic, italic) };
        let slanted = slanted.and_then(|font| path_of_font(&font)).filter(|path| Some(path) != upright.as_ref());
        let beside = |name: &str| upright.as_ref().map(|path| path.with_file_name(name)).filter(|path| path.exists());
        register(upright.clone(), SYSTEM_FAMILY, FontStyle::Normal);
        register(slanted, SYSTEM_FAMILY, FontStyle::Italic);
        // CoreText keeps the monospaced system face's file to itself; it
        // lies beside the UI face.
        register(beside("SFUIMono.ttf"), super::MONO_FAMILY, FontStyle::Normal);
        register(beside("SFUIMonoItalic.ttf"), super::MONO_FAMILY, FontStyle::Italic);
    }
    let system = collection.family_id(SYSTEM_FAMILY);
    collection.set_generic_families(GenericFamily::SystemUi, system.into_iter());
    let mut fonts = FontContext { collection, source_cache: SourceCache::default() };
    if fonts.collection.family_id(SYSTEM_FAMILY).is_none() {
        // No system file could be opened: a face an app may always use.
        if let Some(id) = named(&mut fonts, "Helvetica Neue").then(|| fonts.collection.family_id("Helvetica Neue")).flatten() {
            fonts.collection.set_generic_families(GenericFamily::SystemUi, std::iter::once(id));
        }
    }
    if fonts.collection.family_id(super::MONO_FAMILY).is_none() {
        named(&mut fonts, "Menlo");
    }
    fonts
}

/// Map the face CoreText chose for some text. Returns the family it can be
/// asked for by.
pub(super) fn chosen(fonts: &mut FontContext, font: &CTFont) -> Option<String> {
    // SAFETY: a valid font; the name is copied.
    let family = unsafe { font.family_name() }.to_string();
    if fonts.collection.family_id(&family).is_none() {
        let blob = open(&path_of_font(font)?)?;
        fonts.collection.register_fonts(blob.clone(), None);
        if fonts.collection.family_id(&family).is_none() {
            // The file calls it something else.
            let info = FontInfoOverride { family_name: Some(&family), ..Default::default() };
            fonts.collection.register_fonts(blob, Some(info));
        }
    }
    fonts.collection.family_id(&family).map(|_| family)
}

/// Map an installed family's files by its name. False if there is none.
pub(super) fn named(fonts: &mut FontContext, family: &str) -> bool {
    if fonts.collection.family_id(family).is_some() {
        return true;
    }
    // Names asked for and not installed, so that each is looked up once.
    static MISSING: Mutex<Vec<String>> = Mutex::new(Vec::new());
    if MISSING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|name| name == family) {
        return false;
    }
    let name = CFString::from_str(family);
    // SAFETY: a constant attribute name with a string value, as CoreText
    // documents for it; the array holds descriptors.
    let found = unsafe {
        let attributes = CFDictionary::from_slices(&[kCTFontFamilyNameAttribute], &[&*name]);
        let descriptor = CTFontDescriptor::with_attributes(attributes.as_opaque());
        descriptor.matching_font_descriptors(None).map(|array| CFRetained::cast_unchecked::<CFArray<CTFontDescriptor>>(array))
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for descriptor in found.iter().flat_map(|array| array.iter()) {
        // SAFETY: as in `path_of_font`.
        if let Some(path) = url_path(unsafe { descriptor.attribute(kCTFontURLAttribute) })
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    for path in &paths {
        if let Some(blob) = open(path) {
            fonts.collection.register_fonts(blob, None);
        }
    }
    let there = fonts.collection.family_id(family).is_some();
    if !there {
        MISSING.lock().unwrap_or_else(|e| e.into_inner()).push(family.to_string());
    }
    there
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hvgl_table_is_renamed_in_every_face_and_nothing_else_is() {
        let mut face = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
        face.extend(b"cmap\0\0\0\0\0\0\0\0\0\0\0\0hvgl\0\0\0\0\0\0\0\0\0\0\0\0");
        let mut data = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14".to_vec();
        data.extend((20 + face.len() as u32).to_be_bytes());
        data.extend(face.iter().chain(&face));
        let mut expected = data.clone();
        for at in [20 + 28, 20 + face.len() + 28] {
            assert_eq!(&expected[at..at + 4], b"hvgl");
            expected[at + 3] = b'x';
        }
        admit(&mut data);
        assert_eq!(data, expected);
        // Cut short or not a font: left alone, not read past.
        for n in 0..data.len() {
            admit(&mut data[..n].to_vec());
        }
    }
}
