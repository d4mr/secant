//! What the host feeds in: pointer, wheel, keys and text. And what it gets
//! back: whether Secant used the input, and which cursor to show.
//!
//! Secant never talks to the OS. The host translates its events into
//! [`Input`], and supplies a [`Clipboard`] if copy and paste should reach the
//! system pasteboard.

/// Input, in logical pixels from the surface's top-left.
///
/// Text reaches a field only through [`Input::Commit`] (and
/// [`Input::Compose`] while an input method is composing). `KeyDown` carries
/// commands: arrows, deletion, shortcuts, Tab. A macOS host routes a key
/// event through `interpretKeyEvents:` while `ui.text_input_rect()` is
/// `Some`, sends `insertText:` as `Commit`, `setMarkedText:` as `Compose`,
/// and the event itself as `KeyDown` when the input context turns it into a
/// command (`doCommandBySelector:`), or whenever cmd or ctrl is held.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    PointerMove { x: f32, y: f32 },
    PointerDown { x: f32, y: f32 },
    PointerUp { x: f32, y: f32 },
    PointerLeave,
    /// A button going down or up, with the host's click count (2 for the
    /// second press of a double click) and the modifiers held.
    /// `PointerDown`/`PointerUp` are this with the primary button, one
    /// click and no modifiers.
    PointerButton { x: f32, y: f32, button: crate::pointer::Button, down: bool, clicks: u8, modifiers: Modifiers },
    /// A wheel or trackpad scroll at `(x, y)`. `dx`/`dy` are how far the
    /// content should move, as macOS reports them: positive `dy` moves the
    /// content down, toward the start of the document. With `precise` they
    /// are pixels (trackpads); without, lines (mouse wheels).
    Scroll { x: f32, y: f32, dx: f32, dy: f32, precise: bool, phase: ScrollPhase },
    KeyDown { key: Key, modifiers: Modifiers, repeat: bool },
    KeyUp { key: Key, modifiers: Modifiers },
    /// A key going down, with everything the host knows about it.
    /// `KeyDown` is this with no unmodified character.
    Key(KeyPress),
    /// An input method's in-progress text (marked text). It is shown in the
    /// focused field, underlined, but is not part of the field's value until
    /// a `Commit`. `selection` is a byte range within `text`; `None` hides
    /// the caret. An empty `text` cancels the composition.
    Compose { text: String, selection: Option<(usize, usize)> },
    /// Final text: typed characters, an accepted composition, dictation.
    Commit { text: String },
    /// A finger on a touch screen. Send every finger, with the coalesced
    /// samples in order; pointer input is not sent for the same finger.
    Touch(Touch),
}

/// One sample of one finger, in logical pixels from the surface's top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// The same for every sample of one finger, from `Began` to `Ended` or
    /// `Cancelled`, and different from every other finger on the glass.
    pub id: u64,
    pub phase: TouchPhase,
    pub x: f32,
    pub y: f32,
    /// When the finger was there, in seconds on the clock
    /// `CACurrentMediaTime`, `UITouch.timestamp` and `CADisplayLink` share.
    /// Velocity is measured with it, so it is the sample's own time, not the
    /// time it was delivered.
    pub time: f64,
    /// Where the host expects the finger to be by the next frame
    /// (`UIEvent.predictedTouches`). Only drawing may use it; decisions and
    /// velocity never do.
    pub predicted: Option<(f32, f32)>,
}

impl Touch {
    /// A sample with no prediction.
    pub fn new(id: u64, phase: TouchPhase, x: f32, y: f32, time: f64) -> Touch {
        Touch { id, phase, x, y, time, predicted: None }
    }
}

/// Whose the fingers on the glass are ([`Ui::touch_claim`](crate::Ui::touch_claim)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TouchClaim {
    /// Nothing of Secant's wants them (any more).
    #[default]
    Free,
    /// Something could still have them: a tap, a scroll that has not begun.
    Undecided,
    /// Something has them: a scroll area moves, a gesture began.
    Taken,
}

/// Where a finger is in its touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TouchPhase {
    Began,
    Moved,
    Ended,
    /// The system took the touch away (a call, a system edge gesture): what
    /// it started is undone, never completed.
    Cancelled,
}

/// Where a scroll event is in its gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPhase {
    /// A device without gesture phases: a mouse wheel notch.
    Wheel,
    /// Fingers touched down and started moving.
    Began,
    Changed,
    /// Fingers lifted. Momentum events may follow.
    Ended,
    /// Inertia the OS generates after the fingers lift.
    Momentum,
    MomentumEnded,
}

/// A key, as far as Secant cares. Printable keys are `Char`, including
/// space; the char is compared case-insensitively against shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Enter,
    Tab,
    Escape,
    Backspace,
    /// Forward delete.
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Insert (the Help key on Apple keyboards).
    Insert,
    /// A function key, F1 and up.
    F(u8),
    /// A numeric keypad key: `'0'..='9'`, `'.'`, `'+'`, `'-'`, `'*'`, `'/'`
    /// or `'='`. Keypad Enter is [`Key::Enter`]. In a field the keypad types
    /// its character as usual; `on_key` sees which key it was.
    Keypad(char),
    Char(char),
}

impl Key {
    /// Its name in a chord, such as `"enter"` or `"f5"`.
    pub fn name(self) -> String {
        match self {
            Key::Enter => "enter".into(),
            Key::Tab => "tab".into(),
            Key::Escape => "escape".into(),
            Key::Backspace => "backspace".into(),
            Key::Delete => "delete".into(),
            Key::Left => "left".into(),
            Key::Right => "right".into(),
            Key::Up => "up".into(),
            Key::Down => "down".into(),
            Key::Home => "home".into(),
            Key::End => "end".into(),
            Key::PageUp => "pageup".into(),
            Key::PageDown => "pagedown".into(),
            Key::Insert => "insert".into(),
            Key::F(n) => format!("f{n}"),
            Key::Keypad('-') => "kpminus".into(),
            Key::Keypad('+') => "kpplus".into(),
            Key::Keypad(c) => format!("kp{c}"),
            Key::Char(' ') => "space".into(),
            Key::Char(c) => c.to_lowercase().collect(),
        }
    }

    /// The same key with any letter lowercased, for comparing.
    pub(crate) fn folded(self) -> Key {
        match self {
            Key::Char(c) => Key::Char(c.to_lowercase().next().unwrap_or(c)),
            other => other,
        }
    }
}

/// Modifier keys held during a key press. `cmd` is ⌘ on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub cmd: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, cmd: false };
    pub const SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::NONE };
    pub const CTRL: Modifiers = Modifiers { ctrl: true, ..Modifiers::NONE };
    pub const ALT: Modifiers = Modifiers { alt: true, ..Modifiers::NONE };
    pub const CMD: Modifiers = Modifiers { cmd: true, ..Modifiers::NONE };

    /// Whether none of them is held.
    pub fn is_empty(self) -> bool {
        self == Modifiers::NONE
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Modifiers;
    fn bitor(self, other: Modifiers) -> Modifiers {
        Modifiers {
            shift: self.shift || other.shift,
            ctrl: self.ctrl || other.ctrl,
            alt: self.alt || other.alt,
            cmd: self.cmd || other.cmd,
        }
    }
}

/// One key going down, as an `.on_key(..)` handler sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub modifiers: Modifiers,
    /// Auto-repeat from the key being held.
    pub repeat: bool,
    /// For a printable key, the character it types with no modifiers at
    /// all (no shift, no ⌥): `'x'` for ⇧⌥X. `None` when the host does not
    /// say. For ⌥-as-Alt and protocols that report the base key.
    pub unmodified: Option<char>,
}

impl KeyPress {
    /// A press of `key` with `modifiers`: not a repeat, no unmodified
    /// character.
    pub fn new(key: Key, modifiers: Modifiers) -> KeyPress {
        KeyPress { key, modifiers, repeat: false, unmodified: None }
    }

    /// True for exactly this key with exactly these modifiers.
    pub fn is(&self, key: Key, modifiers: Modifiers) -> bool {
        self.key.folded() == key.folded() && self.modifiers == modifiers
    }
}

/// Whether Secant used an input. `No` means the host should do with it what
/// it would have done without Secant: a browser forwards the key or the
/// scroll to the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    Yes,
    No,
}

impl Handled {
    /// Whether Secant used the input.
    pub fn yes(self) -> bool {
        self == Handled::Yes
    }
}

/// The pointer shape an element asks for. `ui.cursor()` reports the one
/// under the pointer; showing it is the host's job.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cursor {
    /// The arrow.
    #[default]
    Default,
    /// The pointing hand, for links and buttons.
    Pointer,
    /// The I-beam, for text.
    Text,
    Grab,
    Grabbing,
    NotAllowed,
    ResizeColumn,
    ResizeRow,
    Crosshair,
}

impl Cursor {
    /// Its name in CSS.
    pub fn name(self) -> &'static str {
        match self {
            Cursor::Default => "default",
            Cursor::Pointer => "pointer",
            Cursor::Text => "text",
            Cursor::Grab => "grab",
            Cursor::Grabbing => "grabbing",
            Cursor::NotAllowed => "not-allowed",
            Cursor::ResizeColumn => "col-resize",
            Cursor::ResizeRow => "row-resize",
            Cursor::Crosshair => "crosshair",
        }
    }
}

/// The system pasteboard, as the host provides it. Without one, copy and
/// paste work inside the `Ui` only.
pub trait Clipboard {
    fn read(&mut self) -> Option<String>;
    fn write(&mut self, text: String);
}

/// The clipboard a `Ui` starts with: in memory, private to the `Ui`.
#[derive(Default)]
pub(crate) struct MemoryClipboard(Option<String>);

impl Clipboard for MemoryClipboard {
    fn read(&mut self) -> Option<String> {
        self.0.clone()
    }
    fn write(&mut self, text: String) {
        self.0 = Some(text);
    }
}

/// A key with modifiers, as written in `.shortcut("cmd-shift-t", ..)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chord {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl Chord {
    pub(crate) fn matches(&self, press: &KeyPress) -> bool {
        press.is(self.key, self.modifiers)
    }
}

/// Parse `cmd-l`, `cmd-shift-t`, `ctrl-tab`, `escape`, `cmd--`.
pub(crate) fn parse_chord(spec: &str) -> Result<Chord, String> {
    let help = "Write modifiers (cmd, ctrl, alt, shift) and then one key, joined by `-`: \
                `cmd-l`, `cmd-shift-t`, `ctrl-tab`, `escape`.";
    let lower = spec.trim().to_lowercase();
    if lower.is_empty() {
        return Err(format!("`.shortcut(\"{spec}\", ..)` is empty. {help}"));
    }
    // A trailing `--` means the key is `-` itself.
    let (mods, key) = if let Some(rest) = lower.strip_suffix("--") {
        (rest, "-")
    } else if lower == "-" {
        ("", "-")
    } else {
        match lower.rsplit_once('-') {
            Some((mods, key)) => (mods, key),
            None => ("", lower.as_str()),
        }
    };
    let mut modifiers = Modifiers::NONE;
    for part in mods.split('-').filter(|part| !part.is_empty()) {
        match part {
            "cmd" | "command" | "meta" | "super" => modifiers.cmd = true,
            "ctrl" | "control" => modifiers.ctrl = true,
            "alt" | "option" | "opt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            other => {
                return Err(format!("`.shortcut(\"{spec}\", ..)`: `{other}` is not a modifier. {help}"));
            }
        }
    }
    let key = match key {
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "escape" | "esc" => Key::Escape,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "insert" | "ins" => Key::Insert,
        "space" => Key::Char(' '),
        "kpminus" => Key::Keypad('-'),
        "kpplus" => Key::Keypad('+'),
        f if f.len() > 1 && f.starts_with('f') && f[1..].bytes().all(|b| b.is_ascii_digit()) => match f[1..].parse::<u8>() {
            Ok(n @ 1..=35) => Key::F(n),
            _ => return Err(format!("`.shortcut(\"{spec}\", ..)`: `{f}` is not a key. Function keys are f1 to f35. {help}")),
        },
        kp if kp.len() == 3 && kp.starts_with("kp") && "0123456789.+*/=".contains(&kp[2..]) => {
            Key::Keypad(kp[2..].chars().next().unwrap_or('0'))
        }
        other => {
            let mut chars = other.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => {
                    return Err(format!(
                        "`.shortcut(\"{spec}\", ..)`: `{other}` is not a key. Keys are one \
                         character or one of enter, tab, escape, backspace, delete, left, right, \
                         up, down, home, end, pageup, pagedown, insert, space, f1 to f35, or a keypad \
                         key (kp0 to kp9, kp., kp*, kp/, kp=, kpplus, kpminus). {help}"
                    ));
                }
            }
        }
    };
    Ok(Chord { key, modifiers })
}
