//! What a macOS event becomes in Secant, for any host of an `NSView`.
//!
//! Pure functions over the plain numbers and strings `NSEvent` carries, so
//! every host translates input the same way. They use no AppKit and compile
//! on every platform, which is also how they are tested.
//!
//! `NSRange`s count UTF-16 code units and Secant counts bytes:
//! [`utf16_to_bytes`], [`bytes_to_utf16`] and [`utf16_substring`] cross
//! between them. The focused field's ranges for `NSTextInputClient` are
//! [`Ui::focused_field_selection_utf16`](crate::Ui::focused_field_selection_utf16)
//! and its neighbours.

use crate::{Button, Cursor, Key, Modifiers, ScrollPhase};

/// macOS virtual key codes (`kVK_*` in Carbon's `Events.h`) for the keys
/// Secant names. Everything else arrives as a character.
pub mod mac_code {
    pub const RETURN: u16 = 36;
    pub const TAB: u16 = 48;
    pub const DELETE: u16 = 51;
    pub const ESCAPE: u16 = 53;
    pub const KEYPAD_ENTER: u16 = 76;
    pub const HOME: u16 = 115;
    pub const PAGE_UP: u16 = 116;
    pub const FORWARD_DELETE: u16 = 117;
    pub const END: u16 = 119;
    pub const PAGE_DOWN: u16 = 121;
    pub const LEFT: u16 = 123;
    pub const RIGHT: u16 = 124;
    pub const DOWN: u16 = 125;
    pub const UP: u16 = 126;
    /// Help on Apple keyboards, Insert on PC keyboards.
    pub const HELP: u16 = 114;
    /// F1 to F20, in order.
    pub const F: [u16; 20] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];
    /// Keypad keys and the character each is named by.
    pub const KEYPAD: [(u16, char); 16] = [
        (82, '0'),
        (83, '1'),
        (84, '2'),
        (85, '3'),
        (86, '4'),
        (87, '5'),
        (88, '6'),
        (89, '7'),
        (91, '8'),
        (92, '9'),
        (65, '.'),
        (67, '*'),
        (69, '+'),
        (75, '/'),
        (78, '-'),
        (81, '='),
    ];
}

/// A macOS key event as Secant's [`Key`]: the virtual key code for named,
/// function and keypad keys, else the first character of
/// `charactersIgnoringModifiers`. `None` for keys Secant has no name for
/// (other keys AppKit reports in the private-use range U+F700..U+F8FF,
/// such as keypad Clear) and for empty events (dead keys).
pub fn mac_key(code: u16, chars_ignoring_modifiers: &str) -> Option<Key> {
    use mac_code::*;
    Some(match code {
        RETURN | KEYPAD_ENTER => Key::Enter,
        TAB => Key::Tab,
        ESCAPE => Key::Escape,
        DELETE => Key::Backspace,
        FORWARD_DELETE => Key::Delete,
        LEFT => Key::Left,
        RIGHT => Key::Right,
        UP => Key::Up,
        DOWN => Key::Down,
        HOME => Key::Home,
        END => Key::End,
        PAGE_UP => Key::PageUp,
        PAGE_DOWN => Key::PageDown,
        HELP => Key::Insert,
        code if F.contains(&code) => Key::F(F.iter().position(|&f| f == code).map_or(1, |i| i as u8 + 1)),
        code if KEYPAD.iter().any(|&(k, _)| k == code) => Key::Keypad(KEYPAD.iter().find(|&&(k, _)| k == code).map_or('0', |&(_, c)| c)),
        _ => {
            let c = chars_ignoring_modifiers.chars().next()?;
            if ('\u{F700}'..='\u{F8FF}').contains(&c) {
                return None;
            }
            // Shift-tab arrives as a back-tab character on some layouts.
            if c == '\u{19}' {
                return Some(Key::Tab);
            }
            Key::Char(c)
        }
    })
}

/// `NSEventModifierFlags` bits.
pub mod mac_flag {
    pub const SHIFT: u64 = 1 << 17;
    pub const CONTROL: u64 = 1 << 18;
    pub const OPTION: u64 = 1 << 19;
    pub const COMMAND: u64 = 1 << 20;
}

/// `NSEvent.modifierFlags` as [`Modifiers`].
pub fn modifiers(flags: u64) -> Modifiers {
    Modifiers {
        shift: flags & mac_flag::SHIFT != 0,
        ctrl: flags & mac_flag::CONTROL != 0,
        alt: flags & mac_flag::OPTION != 0,
        cmd: flags & mac_flag::COMMAND != 0,
    }
}

/// `NSEventPhase` bits.
pub mod mac_phase {
    pub const BEGAN: u64 = 1;
    pub const STATIONARY: u64 = 2;
    pub const CHANGED: u64 = 4;
    pub const ENDED: u64 = 8;
    pub const CANCELLED: u64 = 16;
    pub const MAY_BEGIN: u64 = 32;
}

/// A scroll event's place in its gesture, from `phase` and `momentumPhase`.
/// `None` for `MayBegin` (fingers resting, nothing moved yet), which a
/// host drops.
pub fn scroll_phase(phase: u64, momentum: u64) -> Option<ScrollPhase> {
    use mac_phase::*;
    if momentum != 0 {
        return Some(if momentum & (ENDED | CANCELLED) != 0 { ScrollPhase::MomentumEnded } else { ScrollPhase::Momentum });
    }
    if phase == 0 {
        return Some(ScrollPhase::Wheel);
    }
    if phase & BEGAN != 0 {
        return Some(ScrollPhase::Began);
    }
    if phase & (CHANGED | STATIONARY) != 0 {
        return Some(ScrollPhase::Changed);
    }
    if phase & (ENDED | CANCELLED) != 0 {
        return Some(ScrollPhase::Ended);
    }
    if phase & MAY_BEGIN != 0 {
        return None;
    }
    Some(ScrollPhase::Wheel)
}

/// The `NSCursor` class method that shows `cursor`.
pub fn cursor(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::Default => "arrowCursor",
        Cursor::Pointer => "pointingHandCursor",
        Cursor::Text => "IBeamCursor",
        Cursor::Grab => "openHandCursor",
        Cursor::Grabbing => "closedHandCursor",
        Cursor::NotAllowed => "operationNotAllowedCursor",
        Cursor::ResizeColumn => "resizeLeftRightCursor",
        Cursor::ResizeRow => "resizeUpDownCursor",
        Cursor::Crosshair => "crosshairCursor",
    }
}

/// An input method's selection, given in UTF-16 code units of `text`
/// (as `NSRange` is), as the byte range `Input::Compose` wants. `None`
/// when the location is `NSNotFound`, past the end, or either end falls
/// inside a surrogate pair.
pub fn utf16_to_bytes(text: &str, location: usize, length: usize) -> Option<(usize, usize)> {
    let byte_at = |units: usize| -> Option<usize> {
        let mut seen = 0;
        for (byte, c) in text.char_indices() {
            if seen >= units {
                return (seen == units).then_some(byte);
            }
            seen += c.len_utf16();
        }
        (seen == units).then_some(text.len())
    };
    let start = byte_at(location)?;
    let end = byte_at(location.checked_add(length)?)?;
    Some((start, end))
}

/// How many UTF-16 code units of `text` come before byte offset `byte`
/// (clamped to the text, moved back to a character boundary).
pub fn bytes_to_utf16(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].chars().map(char::len_utf16).sum()
}

/// The part of `text` an `NSRange` names. A range running past the end
/// stops at the end, so the actual range is `location` and the result's
/// UTF-16 length. `None` when `location` is past the end (`NSNotFound`
/// is) or either end falls inside a surrogate pair: half a character is
/// not text.
pub fn utf16_substring(text: &str, location: usize, length: usize) -> Option<&str> {
    let total = bytes_to_utf16(text, text.len());
    let length = length.min(total.checked_sub(location)?);
    let (start, end) = utf16_to_bytes(text, location, length)?;
    Some(&text[start..end])
}

/// Whether a key event should go through the input method (as text) rather
/// than straight to Secant (as a command): only while a field takes text,
/// and never with cmd or ctrl held, the way AppKit text views route them.
pub fn goes_to_input_method(modifiers: Modifiers, text_input_active: bool) -> bool {
    text_input_active && !modifiers.cmd && !modifiers.ctrl
}

/// Whether a key that goes to the input method is first offered to Secant
/// as a key press: printable keys with ⌥ held, so a view can take ⌥X as
/// Alt-X (a terminal's option-as-Alt). If no handler takes it, the input
/// method types its character ("≈") as usual.
pub fn offered_before_input_method(key: Key, modifiers: Modifiers) -> bool {
    modifiers.alt && matches!(key, Key::Char(_) | Key::Keypad(_))
}

/// The character a key types with no modifiers, from
/// `charactersByApplyingModifiers:` with none: `None` unless it is one
/// printable character.
pub fn unmodified_char(chars: &str) -> Option<char> {
    let mut it = chars.chars();
    match (it.next(), it.next()) {
        (Some(c), None) if !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(&c) => Some(c),
        _ => None,
    }
}

/// `NSEvent.buttonNumber` as a pointer button: 0 primary, 1 secondary,
/// 2 middle, others by number.
pub fn button(number: i64) -> Button {
    match number {
        0 => Button::Primary,
        1 => Button::Secondary,
        2 => Button::Middle,
        n => Button::Other(n.clamp(3, 255) as u8),
    }
}
