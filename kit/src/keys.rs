//! Keys as they are on the keyboard: a shortcut shown as keycaps.
//!
//! A font draws ⌘ as thin as a letter, sets a comma on the baseline, and has
//! no two of these symbols the same size. Here the symbols are drawn, on the
//! chrome glyphs' 24-unit grid and in one weight, and each sits in the middle
//! of its key; letters and words are set in the theme's font.

use std::cell::RefCell;
use std::collections::HashMap;

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::vector::{Icon, Path};

use crate::Themed;

/// The symbols that are drawn, what each is called, and how: a letter is
/// about as heavy as a line this wide.
const DRAWN: [(&str, &str, &str); 19] = [
    // A square whose sides run on into a loop at each corner.
    ("\u{2318}", "Command", "M9 9 L15 9 L15 15 L9 15 Z M9 9 L6.6 9 A2.4 2.4 0 1 1 9 6.6 Z M15 9 L15 6.6 A2.4 2.4 0 1 1 17.4 9 Z M15 15 L17.4 15 A2.4 2.4 0 1 1 15 17.4 Z M9 15 L9 17.4 A2.4 2.4 0 1 1 6.6 15 Z"),
    ("\u{2325}", "Option", "M4.5 7 L9 7 L15 17 L19.5 17 M14.5 7 L19.5 7"),
    ("\u{2303}", "Control", "M6.5 14.5 L12 9 L17.5 14.5"),
    ("\u{21e7}", "Shift", "M12 4.6 L19 11.8 L15.2 11.8 L15.2 18.6 L8.8 18.6 L8.8 11.8 L5 11.8 Z"),
    ("\u{21a9}", "Return", "M18.5 6.5 L18.5 11 Q18.5 13.6 15.9 13.6 L5.5 13.6 M9.4 9.7 L5.5 13.6 L9.4 17.5"),
    ("\u{232b}", "Delete", "M9 6.5 L18 6.5 Q20 6.5 20 8.5 L20 15.5 Q20 17.5 18 17.5 L9 17.5 L4 12 Z M11.6 9.9 L15.8 14.1 M15.8 9.9 L11.6 14.1"),
    ("\u{21e5}", "Tab", "M4.5 12 L15.2 12 M10.9 7.7 L15.2 12 L10.9 16.3 M19.5 6.8 L19.5 17.2"),
    ("\u{2191}", "Up", "M12 18 L12 6 M7 11 L12 6 L17 11"),
    ("\u{2193}", "Down", "M12 6 L12 18 M7 13 L12 18 L17 13"),
    ("\u{2190}", "Left", "M18 12 L6 12 M11 7 L6 12 L11 17"),
    ("\u{2192}", "Right", "M6 12 L18 12 M13 7 L18 12 L13 17"),
    // What a font sets low or high, brought to the middle.
    (",", "Comma", "M11.9 9.6 L12.9 9.6 L12.9 10.6 L11.9 10.6 Z M12.9 10.4 Q13.1 13.3 11 15"),
    (".", "Period", "M12 12 L12.01 12"),
    (";", "Semicolon", "M11.9 7.2 L12.9 7.2 L12.9 8.2 L11.9 8.2 Z M11.9 12.6 L12.9 12.6 L12.9 13.6 L11.9 13.6 Z M12.9 13.4 Q13 15.7 11.2 17"),
    ("'", "Quote", "M12 9.6 L12 14"),
    ("`", "Backquote", "M10.6 10.2 L13.2 13.6"),
    ("-", "Minus", "M8 12 L16 12"),
    ("=", "Equals", "M7.6 9.6 L16.4 9.6 M7.6 14.4 L16.4 14.4"),
    ("/", "Slash", "M9.4 17.4 L14.6 6.6"),
];

/// The stroke of a letter at the size a key has, in the grid's units.
const STROKE: f32 = 2.1;
/// Marks that are a dot or nearly, which need more to be seen.
const DOT: f32 = 3.5;

fn drawn(key: &str) -> Option<Icon> {
    thread_local! {
        static MADE: RefCell<HashMap<&'static str, Icon>> = RefCell::new(HashMap::new());
    }
    let &(name, _, path) = DRAWN.iter().find(|(name, ..)| *name == key)?;
    MADE.with(|made| {
        let make = || {
            let width = if [".", "'", "`"].contains(&name) { DOT } else { STROKE };
            Icon::new([0.0, 0.0, 24.0, 24.0], vec![Path::parse(path).expect("a valid key path").stroke(width)])
        };
        Some(made.borrow_mut().entry(name).or_insert_with(make).clone())
    })
}

/// A shortcut as keycaps `height` points tall, a string for each key:
/// a symbol, a letter or a word.
///
/// They rest in their surface, for the end of a row or among a line's words
/// (17 is a cap that fits a 12-point line, 20 a row, 26 a setting). Assistive
/// technology reads the keys' names: "Command Comma".
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn settings(cx: &mut Cx) -> El {
///     row().gap(10.0).align(Align::Center).children([text("Settings"), keycaps(cx, &["⌘", ","], 20.0)])
/// }
/// ```
pub fn keycaps(cx: &impl Themed, keys: &[impl AsRef<str>], height: f32) -> El {
    let spoken = |key: &str| DRAWN.iter().find(|(name, ..)| *name == key).map_or(key, |d| d.1).to_owned();
    let label = keys.iter().map(|key| spoken(key.as_ref())).collect::<Vec<_>>().join(" ");
    let caps = keys.iter().map(|key| keycap(cx, key.as_ref(), height).decorative());
    row().gap((height * 0.15).round()).align(Align::Center).role(Role::Image).label(label).children(caps)
}

/// A shortcut written as one word, as a menu writes it ("⇧⌘J"), as
/// [`keycaps`]: a key for each modifier it opens with, and one for the rest.
pub fn shortcut(cx: &impl Themed, keys: &str, height: f32) -> El {
    let last = keys.find(|c| !"⌃⌥⇧⌘".contains(c)).unwrap_or(keys.len());
    let (modifiers, key) = keys.split_at(last);
    let mut each: Vec<String> = modifiers.chars().map(String::from).collect();
    each.extend((!key.is_empty()).then(|| key.to_owned()));
    keycaps(cx, &each, height)
}

/// A key: a body lit from above, an edge under it for its side, and a soft
/// shadow where it meets what it lies on.
fn keycap(cx: &impl Themed, key: &str, height: f32) -> El {
    let dark = cx.kit_theme().dark;
    let body = if dark {
        Gradient::vertical().stop(0.0, Paint::white(0.17)).stop(1.0, Paint::white(0.09))
    } else {
        Gradient::vertical().stop(0.0, Paint::white(1.0)).stop(1.0, Paint::white(0.78))
    };
    let face = match drawn(key) {
        Some(symbol) => icon(&symbol).size(height * 0.68, height * 0.68).ink(Ink::Primary),
        None => text(key.to_owned()).font_size((height * 0.54 * 2.0).round() / 2.0).weight(560.0).ink(Ink::Primary),
    };
    row()
        .height(height)
        .min_width(height)
        .padding_xy(if key.chars().count() > 1 { height * 0.32 } else { 0.0 }, 0.0)
        .radius(height * 0.27)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .fill(body)
        .hairline(if dark { Paint::white(0.14) } else { Paint::black(0.12) })
        .border_place(BorderPlace::Inside)
        .shadows([
            Shadow::drop(1.0, 0.0).paint(Paint::black(if dark { 0.42 } else { 0.16 })),
            Shadow::drop(2.0, 3.0).paint(Paint::black(if dark { 0.22 } else { 0.08 })),
            Shadow::inner(1.0, 0.0).paint(Paint::white(if dark { 0.10 } else { 0.9 })),
        ])
        .child(face)
}
