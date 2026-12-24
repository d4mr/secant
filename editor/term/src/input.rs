//! Keys and the mouse, encoded the way the running program asked for:
//! legacy or Kitty keyboard protocol, cursor and keypad application modes,
//! X10/UTF-8/SGR/urxvt/SGR-pixel mouse reports. All of it is libghostty's
//! encoders; this module only translates a host's key into theirs.

use std::ffi::c_void;
use std::ptr;

use crate::sys::*;
use crate::vt::{Error, Terminal, check, sized};

/// A key by what it is, on a US layout for printable keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A printable key, named by the character it types without shift
    /// (`'a'`, `'1'`, `'['`, `' '`). Shifted characters (`'A'`, `'!'`) are
    /// accepted and mean their key with shift.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F25.
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// ⌘ on macOS.
    pub super_: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, super_: false };
    pub const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };
    pub const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };
    pub const ALT: Mods = Mods { alt: true, ..Mods::NONE };

    fn raw(self) -> GhosttyMods {
        let mut m = 0u32;
        if self.shift {
            m |= GHOSTTY_MODS_SHIFT;
        }
        if self.ctrl {
            m |= GHOSTTY_MODS_CTRL;
        }
        if self.alt {
            m |= GHOSTTY_MODS_ALT;
        }
        if self.super_ {
            m |= GHOSTTY_MODS_SUPER;
        }
        m as GhosttyMods
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Action {
    #[default]
    Press,
    Repeat,
    Release,
}

/// US-layout shifted characters and the key under them.
const SHIFTED: &[(char, char)] = &[
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
    ('~', '`'),
];

/// The physical key and unshifted character for a printable character, and
/// whether typing it needs shift.
fn printable(c: char) -> (GhosttyKey, Option<char>, bool) {
    let (base, shifted) = if c.is_ascii_uppercase() {
        (c.to_ascii_lowercase(), true)
    } else if let Some(&(_, b)) = SHIFTED.iter().find(|(s, _)| *s == c) {
        (b, true)
    } else {
        (c, false)
    };
    let key = match base {
        'a'..='z' => GHOSTTY_KEY_A + (base as u32 - 'a' as u32) as GhosttyKey,
        '0' => GHOSTTY_KEY_DIGIT_0,
        '1'..='9' => GHOSTTY_KEY_DIGIT_1 + (base as u32 - '1' as u32) as GhosttyKey,
        ' ' => GHOSTTY_KEY_SPACE,
        '-' => GHOSTTY_KEY_MINUS,
        '=' => GHOSTTY_KEY_EQUAL,
        '[' => GHOSTTY_KEY_BRACKET_LEFT,
        ']' => GHOSTTY_KEY_BRACKET_RIGHT,
        '\\' => GHOSTTY_KEY_BACKSLASH,
        ';' => GHOSTTY_KEY_SEMICOLON,
        '\'' => GHOSTTY_KEY_QUOTE,
        ',' => GHOSTTY_KEY_COMMA,
        '.' => GHOSTTY_KEY_PERIOD,
        '/' => GHOSTTY_KEY_SLASH,
        '`' => GHOSTTY_KEY_BACKQUOTE,
        // Not on a US keyboard: no physical key, the text carries it.
        _ => return (GHOSTTY_KEY_UNIDENTIFIED, Some(c), false),
    };
    (key, Some(base), shifted)
}

fn named(key: Key) -> GhosttyKey {
    match key {
        Key::Enter => GHOSTTY_KEY_ENTER,
        Key::Tab => GHOSTTY_KEY_TAB,
        Key::Backspace => GHOSTTY_KEY_BACKSPACE,
        Key::Escape => GHOSTTY_KEY_ESCAPE,
        Key::Delete => GHOSTTY_KEY_DELETE,
        Key::Insert => GHOSTTY_KEY_INSERT,
        Key::Left => GHOSTTY_KEY_ARROW_LEFT,
        Key::Right => GHOSTTY_KEY_ARROW_RIGHT,
        Key::Up => GHOSTTY_KEY_ARROW_UP,
        Key::Down => GHOSTTY_KEY_ARROW_DOWN,
        Key::Home => GHOSTTY_KEY_HOME,
        Key::End => GHOSTTY_KEY_END,
        Key::PageUp => GHOSTTY_KEY_PAGE_UP,
        Key::PageDown => GHOSTTY_KEY_PAGE_DOWN,
        Key::F(n @ 1..=12) => GHOSTTY_KEY_F1 + (n - 1) as GhosttyKey,
        Key::F(n @ 13..=25) => GHOSTTY_KEY_F13 + (n - 13) as GhosttyKey,
        Key::F(_) | Key::Char(_) => GHOSTTY_KEY_UNIDENTIFIED,
    }
}

/// Run libghostty's encoder into a growable buffer.
fn encode_with(mut run: impl FnMut(*mut u8, usize, &mut usize) -> GhosttyResult) -> Result<Vec<u8>, Error> {
    let mut buf = vec![0u8; 64];
    let mut written = 0usize;
    let mut result = run(buf.as_mut_ptr(), buf.len(), &mut written);
    if result == GHOSTTY_OUT_OF_SPACE && written > buf.len() {
        buf.resize(written, 0);
        result = run(buf.as_mut_ptr(), buf.len(), &mut written);
    }
    check(result)?;
    buf.truncate(written.min(buf.len()));
    Ok(buf)
}

/// Encodes key presses for the program in the terminal.
pub struct KeyEncoder {
    raw: GhosttyKeyEncoder,
    event: GhosttyKeyEvent,
}

impl KeyEncoder {
    pub fn new() -> Result<KeyEncoder, Error> {
        let mut enc = KeyEncoder { raw: ptr::null_mut(), event: ptr::null_mut() };
        // SAFETY: out-pointers into `enc`, whose Drop frees what was made.
        unsafe {
            check(ghostty_key_encoder_new(ptr::null(), &mut enc.raw))?;
            check(ghostty_key_event_new(ptr::null(), &mut enc.event))?;
        }
        Ok(enc)
    }

    /// Take the terminal's current modes: cursor and keypad application
    /// modes, Kitty keyboard flags, modifyOtherKeys, alt-sends-escape.
    pub fn sync(&mut self, terminal: &Terminal) {
        // SAFETY: both handles are live.
        let _ = unsafe { ghostty_key_encoder_set_from_terminal(self.raw, terminal.as_raw()) };
    }

    /// Treat ⌥ as Alt (send ESC-prefixed keys) instead of letting it type
    /// characters.
    pub fn set_option_as_alt(&mut self, on: bool) {
        let value: GhosttyOptionAsAlt = if on { GHOSTTY_OPTION_AS_ALT_TRUE } else { GHOSTTY_OPTION_AS_ALT_FALSE };
        // SAFETY: takes a GhosttyOptionAsAlt*.
        let _ = unsafe { ghostty_key_encoder_set(self.raw, GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT, &value as *const _ as *const c_void) };
    }

    /// The bytes a key sends. `text` is what the key typed on the layout
    /// (`"a"`, `"A"`, `"é"`), without ctrl/alt transformations; `None` for
    /// keys that type nothing. Empty for keys the program does not get
    /// (a release outside the Kitty protocol, a bare modifier).
    pub fn encode(&mut self, key: Key, mods: Mods, action: Action, text: Option<&str>) -> Result<Vec<u8>, Error> {
        let (physical, unshifted, needs_shift) = match key {
            Key::Char(c) => printable(c),
            other => (named(other), None, false),
        };
        let mut mods = mods;
        if needs_shift {
            mods.shift = true;
        }
        // Text the encoder may use: never control characters.
        let typed: Option<String> = match (text, key) {
            (Some(t), _) => Some(t.to_string()),
            (None, Key::Char(c)) => Some(c.to_string()),
            (None, _) => None,
        }
        .filter(|t| !t.is_empty() && !t.chars().any(|c| c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c)));
        let action = match action {
            Action::Press => GHOSTTY_KEY_ACTION_PRESS,
            Action::Repeat => GHOSTTY_KEY_ACTION_REPEAT,
            Action::Release => GHOSTTY_KEY_ACTION_RELEASE,
        };
        let utf8 = typed.as_deref().map_or(GhosttyString { ptr: ptr::null(), len: 0 }, |t| GhosttyString { ptr: t.as_ptr(), len: t.len() });
        // SAFETY: the event is live; `typed` outlives the encode call, and
        // the text is cleared again before it is dropped.
        unsafe {
            check(ghostty_key_event_set_action(self.event, action))?;
            check(ghostty_key_event_set_key(self.event, physical))?;
            check(ghostty_key_event_set_mods(self.event, mods.raw()))?;
            check(ghostty_key_event_set_consumed_mods(self.event, 0))?;
            check(ghostty_key_event_set_composing(self.event, false))?;
            check(ghostty_key_event_set_unshifted_codepoint(self.event, unshifted.map_or(0, |c| c as u32)))?;
            check(ghostty_key_event_set_utf8(self.event, utf8))?;
        }
        let out = encode_with(|buf, len, written| unsafe { ghostty_key_encoder_encode(self.raw, self.event, buf, len, written) });
        // SAFETY: clears the borrowed text before `typed` is dropped.
        unsafe { ghostty_key_event_set_utf8(self.event, GhosttyString { ptr: ptr::null(), len: 0 }) };
        out
    }
}

impl Drop for KeyEncoder {
    fn drop(&mut self) {
        // SAFETY: freed once; NULL-safe.
        unsafe {
            ghostty_key_event_free(self.event);
            ghostty_key_encoder_free(self.raw);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    /// Wheel up and down, left and right (buttons 4 to 7).
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

/// The rendered grid, for turning surface pixels into cells.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    pub width: u32,
    pub height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub padding_left: u32,
    pub padding_top: u32,
}

/// Encodes mouse events for programs that asked for mouse reports.
pub struct MouseEncoder {
    raw: GhosttyMouseEncoder,
    event: GhosttyMouseEvent,
}

impl MouseEncoder {
    pub fn new() -> Result<MouseEncoder, Error> {
        let mut enc = MouseEncoder { raw: ptr::null_mut(), event: ptr::null_mut() };
        // SAFETY: out-pointers into `enc`, whose Drop frees what was made.
        unsafe {
            check(ghostty_mouse_encoder_new(ptr::null(), &mut enc.raw))?;
            check(ghostty_mouse_event_new(ptr::null(), &mut enc.event))?;
        }
        Ok(enc)
    }

    /// Take the tracking mode and report format the program set.
    pub fn sync(&mut self, terminal: &Terminal) {
        // SAFETY: both handles are live.
        let _ = unsafe { ghostty_mouse_encoder_set_from_terminal(self.raw, terminal.as_raw()) };
    }

    pub fn set_geometry(&mut self, g: Geometry) {
        let mut size = sized::<GhosttyMouseEncoderSize>();
        size.screen_width = g.width.max(1);
        size.screen_height = g.height.max(1);
        size.cell_width = g.cell_width.max(1);
        size.cell_height = g.cell_height.max(1);
        size.padding_left = g.padding_left;
        size.padding_top = g.padding_top;
        // SAFETY: takes a sized GhosttyMouseEncoderSize*.
        let _ = unsafe { ghostty_mouse_encoder_set(self.raw, GHOSTTY_MOUSE_ENCODER_OPT_SIZE, &size as *const _ as *const c_void) };
    }

    /// Whether a button is held, for motion reports in button-event mode.
    pub fn set_any_button_pressed(&mut self, pressed: bool) {
        // SAFETY: takes a bool*.
        let _ = unsafe { ghostty_mouse_encoder_set(self.raw, GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED, &pressed as *const bool as *const c_void) };
    }

    /// The report for a mouse event at surface pixel `(x, y)`; empty when
    /// the program's mode does not report it.
    pub fn encode(&mut self, action: MouseAction, button: Option<MouseButton>, mods: Mods, x: f32, y: f32) -> Result<Vec<u8>, Error> {
        let action = match action {
            MouseAction::Press => GHOSTTY_MOUSE_ACTION_PRESS,
            MouseAction::Release => GHOSTTY_MOUSE_ACTION_RELEASE,
            MouseAction::Motion => GHOSTTY_MOUSE_ACTION_MOTION,
        };
        // SAFETY: the event is live.
        unsafe {
            check(ghostty_mouse_event_set_action(self.event, action))?;
            match button {
                Some(b) => check(ghostty_mouse_event_set_button(
                    self.event,
                    match b {
                        MouseButton::Left => GHOSTTY_MOUSE_BUTTON_LEFT,
                        MouseButton::Middle => GHOSTTY_MOUSE_BUTTON_MIDDLE,
                        MouseButton::Right => GHOSTTY_MOUSE_BUTTON_RIGHT,
                        MouseButton::WheelUp => GHOSTTY_MOUSE_BUTTON_FOUR,
                        MouseButton::WheelDown => GHOSTTY_MOUSE_BUTTON_FIVE,
                        MouseButton::WheelLeft => GHOSTTY_MOUSE_BUTTON_SIX,
                        MouseButton::WheelRight => GHOSTTY_MOUSE_BUTTON_SEVEN,
                    },
                ))?,
                None => check(ghostty_mouse_event_clear_button(self.event))?,
            }
            check(ghostty_mouse_event_set_mods(self.event, mods.raw()))?;
            check(ghostty_mouse_event_set_position(self.event, GhosttyMousePosition { x, y }))?;
        }
        encode_with(|buf, len, written| unsafe { ghostty_mouse_encoder_encode(self.raw, self.event, buf, len, written) })
    }
}

impl Drop for MouseEncoder {
    fn drop(&mut self) {
        // SAFETY: freed once; NULL-safe.
        unsafe {
            ghostty_mouse_event_free(self.event);
            ghostty_mouse_encoder_free(self.raw);
        }
    }
}
