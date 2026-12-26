//! Hardware keyboard keys as Secant's.

use objc2_ui_kit::{UIKey, UIKeyModifierFlags, UIKeyboardHIDUsage as Usage};
use secant::{Key, KeyPress, Modifiers};

pub(crate) fn press(key: &UIKey) -> Option<KeyPress> {
    let flags = key.modifierFlags();
    let modifiers = Modifiers {
        shift: flags.contains(UIKeyModifierFlags::Shift),
        ctrl: flags.contains(UIKeyModifierFlags::Control),
        alt: flags.contains(UIKeyModifierFlags::Alternate),
        cmd: flags.contains(UIKeyModifierFlags::Command),
    };
    let code = key.keyCode();
    let named = match code {
        Usage::KeyboardReturnOrEnter | Usage::KeypadEnter => Key::Enter,
        Usage::KeyboardEscape => Key::Escape,
        Usage::KeyboardDeleteOrBackspace => Key::Backspace,
        Usage::KeyboardTab => Key::Tab,
        Usage::KeyboardDeleteForward => Key::Delete,
        Usage::KeyboardInsert => Key::Insert,
        Usage::KeyboardHome => Key::Home,
        Usage::KeyboardEnd => Key::End,
        Usage::KeyboardPageUp => Key::PageUp,
        Usage::KeyboardPageDown => Key::PageDown,
        Usage::KeyboardLeftArrow => Key::Left,
        Usage::KeyboardRightArrow => Key::Right,
        Usage::KeyboardUpArrow => Key::Up,
        Usage::KeyboardDownArrow => Key::Down,
        Usage(n) if (Usage::KeyboardF1.0..=Usage::KeyboardF12.0).contains(&n) => Key::F((n - Usage::KeyboardF1.0 + 1) as u8),
        Usage(n) if (Usage::KeyboardF13.0..=Usage::KeyboardF24.0).contains(&n) => Key::F((n - Usage::KeyboardF13.0 + 13) as u8),
        _ => {
            let typed = key.charactersIgnoringModifiers().to_string();
            let mut chars = typed.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if !c.is_control() => Key::Char(c),
                _ => return None,
            }
        }
    };
    let unmodified = match named {
        Key::Char(c) => c.to_lowercase().next(),
        _ => None,
    };
    Some(KeyPress { key: named, modifiers, repeat: false, unmodified })
}

/// Whether a focused field's key that no handler took is Secant's to act on
/// rather than UIKit's text system's: moving between fields and pages, Home
/// and End, the control keys of Emacs that UIKit gives its own text views only, and undo.
/// UIKit moves the caret (by the way the text reads, and again while the key
/// is held), deletes, and pastes without asking the person.
pub(crate) fn edits_in_secant(press: &KeyPress) -> bool {
    let m = press.modifiers;
    match press.key {
        Key::Home | Key::End | Key::Tab | Key::Escape | Key::PageUp | Key::PageDown | Key::F(_) => true,
        Key::Char(letter) => m.ctrl || m.cmd && letter.eq_ignore_ascii_case(&'z'),
        _ => false,
    }
}
