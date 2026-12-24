//! Which font draws a terminal cell: the grid's font when it has the
//! character, else the first fallback family that does (Nerd Font icons
//! live in the private use area, which no system font covers), else the
//! system's own fallback.
//!
//! Core picks fonts per run, not per glyph, and falls a named family back
//! to the system UI font, so each choice here is checked by shaping: a
//! glyph id of 0 is the font's "missing" glyph.

use std::cell::RefCell;
use std::collections::HashMap;

use secant::text::{Font, shape_line_in};

type Key = (Box<str>, Font, &'static [&'static str], u32, u32);

thread_local! {
    static RESOLVED: RefCell<HashMap<Key, (Font, f32)>> = RefCell::new(HashMap::new());
    static USABLE: RefCell<HashMap<&'static str, bool>> = RefCell::new(HashMap::new());
}

/// Whether `family` is installed and monospaced, so it can set a grid.
/// Not installed, core draws the name in the system UI font, which is
/// how it shows here.
pub(crate) fn usable(family: &'static str) -> bool {
    if let Some(u) = USABLE.with(|m| m.borrow().get(family).copied()) {
        return u;
    }
    let face = |text: &str, font: Font| {
        let shaped = shape_line_in(text, font, 13.0, 400.0);
        let id = shaped.runs.first().map(|r| (r.font.data.id(), r.font.index));
        (id, shaped.width)
    };
    let (named, m) = face("MMMM", Font::Family(family));
    let (system, _) = face("MMMM", Font::System);
    let (_, i) = face("iiii", Font::Family(family));
    let ok = named.is_some() && named != system && (m - i).abs() < 0.01 * m;
    USABLE.with(|u| u.borrow_mut().insert(family, ok));
    ok
}

/// Whether every glyph of `text` in `font` is a real one.
fn covers(text: &str, font: Font, size: f32, weight: f32) -> Option<f32> {
    let shaped = shape_line_in(text, font, size, weight);
    let all = !shaped.runs.is_empty() && shaped.runs.iter().all(|r| !r.glyphs.is_empty() && r.glyphs.iter().all(|g| g.0 != 0));
    all.then_some(shaped.width)
}

/// The font to draw `text` in, and its width there: `primary` when it
/// covers it, else the first of `fallback` that does, else `primary`
/// anyway (the system's fallback, or the missing-glyph box: never a blank).
pub(crate) fn resolve(text: &str, primary: Font, fallback: &'static [&'static str], size: f32, weight: f32) -> (Font, f32) {
    let key: Key = (text.into(), primary, fallback, size.to_bits(), weight.to_bits());
    if let Some(r) = RESOLVED.with(|m| m.borrow().get(&key).copied()) {
        return r;
    }
    let found = covers(text, primary, size, weight).map(|w| (primary, w)).or_else(|| {
        fallback.iter().find_map(|&family| covers(text, Font::Family(family), size, weight).map(|w| (Font::Family(family), w)))
    });
    let r = found.unwrap_or_else(|| (primary, shape_line_in(text, primary, size, weight).width));
    RESOLVED.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 4096 {
            m.clear();
        }
        m.insert(key, r);
    });
    r
}

/// Characters drawn as symbols, scaled to fit their cells: the private
/// use areas (Nerd Font icons) and the arrow, dingbat, emoticon, symbol,
/// enclosed alphanumeric and pictograph blocks (Ghostty's set).
pub(crate) fn is_symbol(c: char) -> bool {
    matches!(
        c as u32,
        0xE000..=0xF8FF
            | 0xF0000..=0xFFFFD
            | 0x100000..=0x10FFFD
            | 0x2190..=0x21FF
            | 0x2460..=0x24FF
            | 0x2600..=0x26FF
            | 0x2700..=0x27BF
            | 0x1F100..=0x1F1FF
            | 0x1F300..=0x1F5FF
            | 0x1F600..=0x1F64F
            | 0x1F680..=0x1F6FF
    )
}
