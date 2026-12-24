//! Fontique asks CoreText about a sample of the run's script and adds
//! a Han face for punctuation. Neither guarantees coverage of the text.

use std::collections::HashMap;
use std::ops::Range;

use objc2_core_foundation::{CFRange, CFString};
use objc2_core_text::{CTFont, CTFontUIFontType};
use parley::{FontContext, Layout};

/// Resolve a whole cluster (including any combining marks or selectors).
fn substitute(fonts: &mut FontContext, cluster: &str) -> Option<String> {
    let string = CFString::from_str(cluster);
    let all = CFRange { location: 0, length: string.length() };
    let mut family = |font: &CTFont| {
        // SAFETY: the string owns the full UTF-16 range, and the returned
        // font is retained until we have copied its family name.
        let name = unsafe { font.for_string(&string, all).family_name() }.to_string();
        if name == ".LastResort" || name == "LastResort" {
            return None;
        }
        fonts.collection.family_by_name(&name).map(|_| name)
    };
    // SAFETY: use the default UI size and language and no custom transform.
    let base = unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, 0.0, None) }?;
    family(&base).or_else(|| {
        // Private UI faces can be absent from Fontique (e.g. unsupported
        // hvgl outlines). Try the document cascade in that case.
        let doc = unsafe { CTFont::with_name(&CFString::from_str("Helvetica"), 0.0, std::ptr::null()) };
        family(&doc)
    })
}

/// Only a cache miss with a .notdef needs CoreText. Keep the lookup local
/// to this layout so text in another label or window cannot alter the result.
pub(super) fn missing_families(fonts: &mut FontContext, layout: &Layout<u32>, text: &str) -> Vec<(Range<usize>, String)> {
    let mut result: Vec<(Range<usize>, String)> = Vec::new();
    if text.is_ascii() {
        return result;
    }
    let mut matches = HashMap::new();
    for line in layout.lines() {
        for run in line.runs() {
            for cluster in run.clusters() {
                if !cluster.glyphs().any(|g| g.id == 0) {
                    continue;
                }
                let range = cluster.text_range();
                let Some(s) = text.get(range.clone()).filter(|s| !s.is_empty()) else { continue };
                let Some(name) = matches.entry(s).or_insert_with(|| substitute(fonts, s)) else { continue };
                if let Some((prev, face)) = result.last_mut()
                    && prev.end == range.start
                    && face == name
                {
                    prev.end = range.end;
                } else {
                    result.push((range, name.clone()));
                }
            }
        }
    }
    result
}
