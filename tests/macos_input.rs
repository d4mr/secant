//! The tables that turn AppKit's events into Secant's input, shared by
//! every macOS host.

use secant::macos_input::{self as mac, mac_code, mac_flag, mac_phase};
use secant::prelude::*;

#[test]
fn key_codes_and_characters_become_keys() {
    let table = [
        (mac_code::RETURN, "\r", Some(Key::Enter)),
        (mac_code::KEYPAD_ENTER, "\u{3}", Some(Key::Enter)),
        (mac_code::TAB, "\t", Some(Key::Tab)),
        (mac_code::ESCAPE, "\u{1b}", Some(Key::Escape)),
        (mac_code::DELETE, "\u{7f}", Some(Key::Backspace)),
        (mac_code::FORWARD_DELETE, "\u{F728}", Some(Key::Delete)),
        (mac_code::LEFT, "\u{F702}", Some(Key::Left)),
        (mac_code::RIGHT, "\u{F703}", Some(Key::Right)),
        (mac_code::UP, "\u{F700}", Some(Key::Up)),
        (mac_code::DOWN, "\u{F701}", Some(Key::Down)),
        (mac_code::HOME, "\u{F729}", Some(Key::Home)),
        (mac_code::END, "\u{F72B}", Some(Key::End)),
        (mac_code::PAGE_UP, "\u{F72C}", Some(Key::PageUp)),
        (mac_code::PAGE_DOWN, "\u{F72D}", Some(Key::PageDown)),
        (0, "a", Some(Key::Char('a'))),
        (1, "\u{19}", Some(Key::Tab)),
        (122, "\u{F704}", Some(Key::F(1))),
        (111, "\u{F70F}", Some(Key::F(12))),
        (90, "\u{F717}", Some(Key::F(20))),
        (mac_code::HELP, "\u{F746}", Some(Key::Insert)),
        (83, "1", Some(Key::Keypad('1'))),
        (91, "8", Some(Key::Keypad('8'))),
        (92, "9", Some(Key::Keypad('9'))),
        (78, "-", Some(Key::Keypad('-'))),
        (81, "=", Some(Key::Keypad('='))),
        // Keypad Clear has no name.
        (71, "\u{F739}", None),
        (2, "", None),
    ];
    for (code, chars, want) in table {
        assert_eq!(mac::mac_key(code, chars), want, "key code {code} with {chars:?}");
    }
}

#[test]
fn every_function_and_keypad_code_is_a_distinct_key() {
    let mut seen = std::collections::HashSet::new();
    for (i, &code) in mac_code::F.iter().enumerate() {
        assert_eq!(mac::mac_key(code, "\u{F704}"), Some(Key::F(i as u8 + 1)));
        assert!(seen.insert(code));
    }
    for &(code, c) in &mac_code::KEYPAD {
        assert_eq!(mac::mac_key(code, &c.to_string()), Some(Key::Keypad(c)));
        assert!(seen.insert(code));
    }
}

#[test]
fn option_chords_are_offered_as_keys_before_the_input_method() {
    let alt = Modifiers::ALT;
    assert!(mac::offered_before_input_method(Key::Char('x'), alt));
    assert!(mac::offered_before_input_method(Key::Char('X'), alt | Modifiers::SHIFT));
    assert!(mac::offered_before_input_method(Key::Keypad('1'), alt));
    assert!(!mac::offered_before_input_method(Key::Char('x'), Modifiers::NONE));
    assert!(!mac::offered_before_input_method(Key::Char('x'), Modifiers::SHIFT));
    // Named keys go through the input method's commands, as before.
    assert!(!mac::offered_before_input_method(Key::Left, alt));
    assert_eq!(mac::unmodified_char("x"), Some('x'));
    assert_eq!(mac::unmodified_char(""), None);
    assert_eq!(mac::unmodified_char("xy"), None);
    assert_eq!(mac::unmodified_char("\u{1b}"), None);
    assert_eq!(mac::unmodified_char("\u{F704}"), None);
}

#[test]
fn modifier_flags_become_modifiers() {
    assert_eq!(mac::modifiers(0), Modifiers::NONE);
    let all = mac::modifiers(mac_flag::SHIFT | mac_flag::CONTROL | mac_flag::OPTION | mac_flag::COMMAND | 0x100);
    assert_eq!(all, Modifiers { shift: true, ctrl: true, alt: true, cmd: true });
    assert_eq!(mac::modifiers(mac_flag::COMMAND), Modifiers { cmd: true, ..Modifiers::NONE });
}

#[test]
fn scroll_phases_follow_the_gesture() {
    use mac_phase::*;
    let table = [
        (0, 0, Some(ScrollPhase::Wheel)),
        (MAY_BEGIN, 0, None),
        (BEGAN, 0, Some(ScrollPhase::Began)),
        (CHANGED, 0, Some(ScrollPhase::Changed)),
        (STATIONARY, 0, Some(ScrollPhase::Changed)),
        (ENDED, 0, Some(ScrollPhase::Ended)),
        (CANCELLED, 0, Some(ScrollPhase::Ended)),
        (0, BEGAN, Some(ScrollPhase::Momentum)),
        (0, CHANGED, Some(ScrollPhase::Momentum)),
        (0, ENDED, Some(ScrollPhase::MomentumEnded)),
    ];
    for (phase, momentum, want) in table {
        assert_eq!(mac::scroll_phase(phase, momentum), want, "phase {phase}, momentum {momentum}");
    }
}

#[test]
fn every_cursor_has_an_nscursor() {
    let cursors = [
        Cursor::Default,
        Cursor::Pointer,
        Cursor::Text,
        Cursor::Grab,
        Cursor::Grabbing,
        Cursor::NotAllowed,
        Cursor::ResizeColumn,
        Cursor::ResizeRow,
        Cursor::Crosshair,
    ];
    let names: Vec<_> = cursors.iter().map(|c| mac::cursor(*c)).collect();
    assert_eq!(names[1], "pointingHandCursor");
    assert_eq!(names[2], "IBeamCursor");
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "two cursors share a shape: {names:?}");
}

#[test]
fn input_method_ranges_in_utf16_become_byte_ranges() {
    assert_eq!(mac::utf16_to_bytes("abc", 1, 1), Some((1, 2)));
    // é is 2 bytes and 1 unit; 😀 is 4 bytes and 2 units.
    assert_eq!(mac::utf16_to_bytes("é😀x", 1, 2), Some((2, 6)));
    assert_eq!(mac::utf16_to_bytes("é😀x", 4, 0), Some((7, 7)));
    assert_eq!(mac::utf16_to_bytes("😀", 1, 0), None, "inside a surrogate pair");
    assert_eq!(mac::utf16_to_bytes("abc", 5, 0), None, "past the end");
    assert_eq!(mac::utf16_to_bytes("abc", usize::MAX, 1), None, "NSNotFound");
}

#[test]
fn byte_offsets_become_utf16_offsets() {
    let text = "é😀x";
    for (byte, units) in [(0, 0), (2, 1), (6, 3), (7, 4)] {
        assert_eq!(mac::bytes_to_utf16(text, byte), units, "byte {byte}");
    }
    assert_eq!(mac::bytes_to_utf16(text, 1), 0, "inside é: back to its start");
    assert_eq!(mac::bytes_to_utf16(text, 4), 1, "inside 😀: back to its start");
    assert_eq!(mac::bytes_to_utf16(text, 99), 4, "past the end: the end");
}

#[test]
fn utf16_ranges_name_substrings() {
    let text = "é😀x";
    assert_eq!(mac::utf16_substring(text, 0, 1), Some("é"));
    assert_eq!(mac::utf16_substring(text, 1, 2), Some("😀"));
    assert_eq!(mac::utf16_substring(text, 3, 1), Some("x"));
    assert_eq!(mac::utf16_substring(text, 4, 0), Some(""), "the end is a place");
    assert_eq!(mac::utf16_substring(text, 1, 99), Some("😀x"), "stops at the end");
    assert_eq!(mac::utf16_substring(text, 3, usize::MAX), Some("x"), "no overflow");
    assert_eq!(mac::utf16_substring(text, 5, 0), None, "past the end");
    assert_eq!(mac::utf16_substring(text, isize::MAX as usize, 0), None, "NSNotFound");
    assert_eq!(mac::utf16_substring(text, 2, 1), None, "starts inside the pair");
    assert_eq!(mac::utf16_substring(text, 1, 1), None, "ends inside the pair");
}

#[test]
fn only_plain_typing_in_a_field_goes_to_the_input_method() {
    assert!(mac::goes_to_input_method(Modifiers::NONE, true));
    assert!(mac::goes_to_input_method(Modifiers::SHIFT, true));
    assert!(!mac::goes_to_input_method(Modifiers::NONE, false));
    assert!(!mac::goes_to_input_method(Modifiers { cmd: true, ..Modifiers::NONE }, true));
    assert!(!mac::goes_to_input_method(Modifiers::CTRL, true));
}

#[test]
fn mouse_buttons_by_number() {
    assert_eq!(mac::button(0), Button::Primary);
    assert_eq!(mac::button(1), Button::Secondary);
    assert_eq!(mac::button(2), Button::Middle);
    assert_eq!(mac::button(4), Button::Other(4));
    assert_eq!(mac::button(-1), Button::Other(3), "out of range stays a button");
    assert_eq!(mac::button(9999), Button::Other(255));
}
