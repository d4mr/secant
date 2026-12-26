//! What a phone or tablet tells its app, and what the app asks of it: the
//! safe area, the software keyboard's height, the person's text size and
//! accessibility settings; haptics; and what the keyboard should be like for
//! a field.
//!
//! The host pushes facts in with the `Ui::set_*` calls; views read them from
//! [`Cx`] and are built again when one they read changes. Requests go the
//! other way: `act.haptic(..)` queues one, and the host drains them with
//! [`Ui::take_haptics`] after each frame.
//!
//! ```
//! use secant::prelude::*;
//!
//! fn page(cx: &mut Cx) -> El {
//!     let [top, right, bottom, left] = cx.safe_area();
//!     // Above the home indicator, or above the keyboard while it is up.
//!     let bottom = bottom.max(cx.keyboard_inset());
//!     column().padding_sides([left, top, right, bottom])
//!         .child(el().size(80.0, 44.0).label("Save").on_press(|act| act.haptic(Haptic::Success)))
//! }
//!
//! let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
//! let mut ui = Ui::new(theme, page);
//! ui.set_safe_area([59.0, 0.0, 34.0, 0.0]);
//! ui.frame(402.0, 874.0, 0.0);
//! let (x, y) = ui.find_label("Save").unwrap();
//! assert!(y > 59.0);
//! ui.input(Input::PointerDown { x, y });
//! ui.input(Input::PointerUp { x, y });
//! ui.frame(402.0, 874.0, 1.0 / 120.0);
//! assert_eq!(ui.take_haptics(), [Haptic::Success]);
//! ```

use std::rc::Rc;

use crate::el::El;
use crate::store::{Act, Cx, Dep};
use crate::ui::Ui;

/// A tap the person feels, played by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Haptic {
    /// A choice moved to the next value (a picker, a slider's step).
    Selection,
    /// Something small landed or snapped into place.
    Light,
    Medium,
    Rigid,
    Soft,
    /// A task finished.
    Success,
    Warning,
    Error,
}

/// What a text is, for its size ([`Cx::font_size`]): iOS's text styles. The
/// system does not make all text larger by the same factor: at the largest
/// sizes a title grows by little and a caption by much.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKind {
    LargeTitle,
    Title1,
    Title2,
    Title3,
    Headline,
    Body,
    Callout,
    Subheadline,
    Footnote,
    Caption1,
    Caption2,
}

impl TextKind {
    pub const ALL: [TextKind; 11] = {
        use TextKind::*;
        [LargeTitle, Title1, Title2, Title3, Headline, Body, Callout, Subheadline, Footnote, Caption1, Caption2]
    };

    /// Its size where the person set no other, as iOS has it.
    pub const fn size(self) -> f32 {
        [34.0, 28.0, 22.0, 20.0, 17.0, 17.0, 16.0, 15.0, 13.0, 12.0, 11.0][self as usize]
    }
}

/// A part of the surface the device keeps for itself or folds along, apart
/// from its edges ([`Ui::set_reserved`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reserved {
    pub kind: ReservedKind,
    /// `[x, y, width, height]`, logical pixels, with room around it.
    pub rect: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReservedKind {
    /// Something covers it.
    Covered,
    /// Content is better laid out on either side of it than across it: a
    /// fold.
    Division,
}

/// What a drag of a scroll area does to the software keyboard
/// ([`El::keyboard_dismiss`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardDismiss {
    /// It stays.
    #[default]
    Never,
    /// It goes as soon as the area scrolls: for a list of results, whose
    /// reader is done typing.
    OnDrag,
    /// It is pushed down by a finger that moves into it, and comes back with
    /// it: for a conversation. Where the host can't, it stays.
    Interactive,
}

/// What else the person set for every app, beside their text size, motion,
/// transparency and contrast. The host says them with [`Ui::set_preferences`]
/// and views read them with [`Cx::preferences`].
///
/// Bold Text needs nothing of a view: all text is set heavier. The rest are
/// for a view that has something to say by them: a status that is only a
/// colour, a button that is only a word, a toggle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Preferences {
    /// Text is heavier, by as much as the system makes its own.
    pub bold_text: bool,
    /// Say what a colour says in another way too.
    pub differentiate_without_color: bool,
    /// Give a button that is only text a shape or an underline.
    pub button_shapes: bool,
    /// Mark a switch with a line and a circle for on and off.
    pub switch_labels: bool,
    /// The system inverts what the app draws, but for pictures it is told
    /// to leave (Smart Invert).
    pub inverted_colors: bool,
    /// Fade between screens instead of sliding them (with Reduce Motion).
    pub cross_fades: bool,
    /// The person or a hot, nearly empty device asks for less work: leave
    /// out what only decorates.
    pub save_power: bool,
    /// The app's language is read from right to left.
    pub right_to_left: bool,
    /// The display shows more colours than sRGB (Display P3).
    pub wide_gamut: bool,
    /// The language the app is shown in, as a BCP 47 tag (`pt-PT`). Empty
    /// until the host says.
    pub language: String,
}

/// Seconds within which the same haptic asked for again is one haptic: two
/// taps this close are felt as a buzz, not as two.
const HAPTIC_GAP: f64 = 0.03;

/// The facts a host reports, and the haptics waiting for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Device {
    pub(crate) safe_area: [f32; 4],
    pub(crate) keyboard: f32,
    text_scale: f32,
    text_sizes: [f32; TextKind::ALL.len()],
    reduced_transparency: bool,
    increased_contrast: bool,
    pub(crate) preferences: Rc<Preferences>,
    reserved: Vec<Reserved>,
    haptics: Vec<Haptic>,
    /// The last haptic asked for, and when.
    last_haptic: Option<(Haptic, f64)>,
    /// The host draws the caret and the selection of the focused field.
    pub(crate) native_caret: bool,
}

impl Default for Device {
    fn default() -> Self {
        Device {
            safe_area: [0.0; 4],
            keyboard: 0.0,
            text_scale: 1.0,
            text_sizes: TextKind::ALL.map(TextKind::size),
            reduced_transparency: false,
            increased_contrast: false,
            preferences: Rc::default(),
            reserved: Vec::new(),
            haptics: Vec::new(),
            last_haptic: None,
            native_caret: false,
        }
    }
}

/// One of the facts, for the views that read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Fact {
    SafeArea,
    Keyboard,
    TextScale,
    Transparency,
    Contrast,
    Preferences,
    Reserved,
}

impl Ui {
    /// Whether dragging the scroll area at `path` ends typing in a field.
    pub(crate) fn puts_keyboard_away(&self, path: &str) -> bool {
        let on_drag = |index: usize| self.nodes[index].bound.as_ref().is_some_and(|bound| bound.puts_away == KeyboardDismiss::OnDrag);
        self.focused_field_traits().is_some() && self.index_of(path).is_some_and(on_drag)
    }

    /// What dragging at this point does to the software keyboard, for a
    /// host whose system can push it down with the finger: the innermost
    /// scroll area there that says.
    pub fn keyboard_dismiss_at(&self, x: f32, y: f32) -> KeyboardDismiss {
        let here = self.chain_at(x, y).into_iter().filter_map(|index| self.nodes[index].bound.as_ref()).map(|bound| bound.puts_away);
        here.into_iter().find(|how| *how != KeyboardDismiss::Never).unwrap_or_default()
    }

    fn device_fact(&mut self, fact: Fact, changed: bool) {
        if changed {
            self.store.dirty = true;
            self.store.changed.insert(Dep::Device(fact));
        }
    }

    /// How far the surface's edges are covered by the device (the camera
    /// housing, the home indicator, rounded corners): `[top, right, bottom,
    /// left]`, logical pixels. Views read it with [`Cx::safe_area`]. Values
    /// that are not finite or are negative count as 0.
    pub fn set_safe_area(&mut self, insets: [f32; 4]) {
        let insets = insets.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
        let device = &mut self.store.device;
        let changed = std::mem::replace(&mut device.safe_area, insets) != insets;
        self.device_fact(Fact::SafeArea, changed);
    }

    /// How much of the surface's bottom the software keyboard covers now,
    /// logical pixels, 0 when it is away. A host that follows the system's
    /// animation sets it every frame while the keyboard moves. Views read it
    /// with [`Cx::keyboard_inset`].
    pub fn set_keyboard_inset(&mut self, inset: f32) {
        let inset = if inset.is_finite() { inset.max(0.0) } else { 0.0 };
        let changed = std::mem::replace(&mut self.store.device.keyboard, inset) != inset;
        self.device_fact(Fact::Keyboard, changed);
    }

    /// The person's text size setting, as a multiple of the default (iOS's
    /// Dynamic Type). Nothing scales by itself: views read it with
    /// [`Cx::text_scale`] and decide what grows.
    pub fn set_text_scale(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            let changed = std::mem::replace(&mut self.store.device.text_scale, scale) != scale;
            self.device_fact(Fact::TextScale, changed);
        }
    }

    /// The size of each [kind of text](TextKind) at the person's setting, in
    /// the order of [`TextKind::ALL`]. A host with only one factor for all
    /// calls [`Ui::set_text_scale`] alone, which this does not change.
    pub fn set_text_sizes(&mut self, sizes: [f32; TextKind::ALL.len()]) {
        if sizes.iter().all(|size| size.is_finite() && *size > 0.0) {
            let changed = std::mem::replace(&mut self.store.device.text_sizes, sizes) != sizes;
            self.device_fact(Fact::TextScale, changed);
        }
    }

    /// Follow the person's Reduce Transparency setting. While it is on,
    /// backdrops paint as opaque tints
    /// ([`Ui::set_backdrop_opaque_fallback`]); views read it with
    /// [`Cx::reduced_transparency`] to fill a [`cut`](El::cut) of the host's
    /// glass too.
    pub fn set_reduced_transparency(&mut self, on: bool) {
        let changed = std::mem::replace(&mut self.store.device.reduced_transparency, on) != on;
        if changed {
            self.set_backdrop_opaque_fallback(on);
        }
        self.device_fact(Fact::Transparency, changed);
    }

    /// Follow the person's Increase Contrast setting. Views read it with
    /// [`Cx::increased_contrast`].
    pub fn set_increased_contrast(&mut self, on: bool) {
        let changed = std::mem::replace(&mut self.store.device.increased_contrast, on) != on;
        self.device_fact(Fact::Contrast, changed);
    }

    /// The person's other settings ([`Preferences`]). A change builds what
    /// reads them again; Bold Text and the direction set everything anew.
    /// Where the app's language reads from right to left, rows, grids,
    /// columns and text start at their right edge, and so do empty fields
    /// ([`El::mirrored`]).
    pub fn set_preferences(&mut self, preferences: Preferences) {
        let before = self.store.device.preferences.clone();
        if *before != preferences {
            if before.bold_text != preferences.bold_text || before.right_to_left != preferences.right_to_left {
                self.store.everything = true;
            }
            self.store.device.preferences = Rc::new(preferences);
            self.device_fact(Fact::Preferences, true);
        }
    }

    /// The folds and covered parts of the surface now. They come and go while
    /// the app runs (a phone opened, a window moved). Views read them with
    /// [`Cx::reserved`].
    pub fn set_reserved(&mut self, reserved: &[Reserved]) {
        let changed = self.store.device.reserved != reserved;
        if changed {
            self.store.device.reserved = reserved.to_vec();
        }
        self.device_fact(Fact::Reserved, changed);
    }

    /// The haptics handlers asked for since the last call, in order. The
    /// host plays them after each frame.
    pub fn take_haptics(&mut self) -> Vec<Haptic> {
        std::mem::take(&mut self.store.device.haptics)
    }

    /// The host's clock passed to `now` (as [`Ui::frame_at`]'s) while no
    /// frame ran because nothing moved. A host that stops its display link
    /// calls this when it starts again, before it feeds input: without it
    /// the first frame's step is the whole rest, and a spring that begins in
    /// that frame would be over at once. The caret and scrollbars, which age
    /// while nothing else happens, take the time in.
    pub fn idle_until(&mut self, now: f64) {
        if now.is_finite() && now > self.time {
            let dt = ((now - self.time) as f32).min(60.0);
            self.time = now;
            self.advance_caret(dt);
            self.advance_scrolls(dt);
        }
    }

    /// The host draws the focused field's caret and selection itself (UIKit's
    /// own, with its loupe and handles): fields then paint neither, and the
    /// caret's blink asks for no frames.
    pub fn set_native_caret(&mut self, on: bool) {
        if std::mem::replace(&mut self.store.device.native_caret, on) != on {
            self.store.dirty = true;
        }
    }

    /// Whether a touch at this point is Secant's: it lands on something
    /// Secant draws or handles (not on a [`cut`](El::cut) or bare surface),
    /// or something open is waiting to hear about a press outside it (a
    /// modal layer, a menu). A host that shows other views under the surface
    /// asks this in its hit test and lets the rest through to them.
    pub fn takes_touch_at(&self, x: f32, y: f32) -> bool {
        self.listens_everywhere() || self.takes_at(x, y)
    }
}

impl Cx<'_> {
    fn fact(&self, fact: Fact) -> &Device {
        self.reads.borrow_mut().push(Dep::Device(fact));
        &self.store.device
    }

    /// How far the device covers the surface's edges: `[top, right, bottom,
    /// left]`, logical pixels ([`Ui::set_safe_area`]). Zero until the host
    /// says.
    pub fn safe_area(&self) -> [f32; 4] {
        self.fact(Fact::SafeArea).safe_area
    }

    /// How much of the surface's bottom the software keyboard covers this
    /// frame ([`Ui::set_keyboard_inset`]). It counts from the surface's
    /// edge, so it includes the bottom safe area: use the larger of the two.
    /// It moves with the system's own animation: do not add a spring.
    pub fn keyboard_inset(&self) -> f32 {
        self.fact(Fact::Keyboard).keyboard
    }

    /// The person's text size, as a multiple of the default
    /// ([`Ui::set_text_scale`]).
    pub fn text_scale(&self) -> f32 {
        self.fact(Fact::TextScale).text_scale
    }

    /// The size to set a [kind of text](TextKind) in, at the person's text
    /// size: `text(title).font_size(cx.font_size(TextKind::Title2))`. For the
    /// app's own fonts as for the system's.
    pub fn font_size(&self, kind: TextKind) -> f32 {
        self.scaled(kind, kind.size())
    }

    /// A size of the app's own design, grown as the system grows that
    /// [kind of text](TextKind) (`UIFontMetrics`).
    pub fn scaled(&self, kind: TextKind, size: f32) -> f32 {
        let device = self.fact(Fact::TextScale);
        let of_kind = device.text_sizes[kind as usize] / kind.size();
        // A host that says one factor for all.
        size * if device.text_sizes == TextKind::ALL.map(TextKind::size) { device.text_scale } else { of_kind }
    }

    /// True when the person asked for less transparency
    /// ([`Ui::set_reduced_transparency`]).
    pub fn reduced_transparency(&self) -> bool {
        self.fact(Fact::Transparency).reduced_transparency
    }

    /// True when the person asked for more contrast
    /// ([`Ui::set_increased_contrast`]).
    pub fn increased_contrast(&self) -> bool {
        self.fact(Fact::Contrast).increased_contrast
    }

    /// True when the app's language reads from right to left
    /// ([`Preferences::right_to_left`]).
    pub fn right_to_left(&self) -> bool {
        self.fact(Fact::Preferences).preferences.right_to_left
    }

    /// The person's other settings ([`Ui::set_preferences`]).
    pub fn preferences(&self) -> Rc<Preferences> {
        self.fact(Fact::Preferences).preferences.clone()
    }

    /// The folds and covered parts of the surface now, empty on most devices
    /// ([`Ui::set_reserved`]).
    pub fn reserved(&self) -> Vec<Reserved> {
        self.fact(Fact::Reserved).reserved.clone()
    }
}

impl Act<'_> {
    /// Play a haptic. The host plays it after this frame; one without
    /// haptics ignores it. The same haptic again within 30 ms is dropped:
    /// two that close are felt as a buzz.
    pub fn haptic(&mut self, haptic: Haptic) {
        self.store.haptic(haptic);
    }
}

impl crate::store::Store {
    /// Ask the host to play a haptic ([`Act::haptic`]), also for gestures
    /// the runtime recognises itself.
    pub(crate) fn haptic(&mut self, haptic: Haptic) {
        let now = self.now;
        if self.device.last_haptic.is_some_and(|(last, at)| last == haptic && now - at < HAPTIC_GAP) {
            return;
        }
        self.device.last_haptic = Some((haptic, now));
        self.device.haptics.push(haptic);
        // Ask for the frame that drains it, even if nothing else changed.
        self.dirty = true;
    }
}

/// Which keys a software keyboard shows for a field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Keyboard {
    #[default]
    Text,
    /// Letters with `.`, `/` and `.com` at hand.
    Url,
    Email,
    /// For an address bar: space and `.` both at hand.
    WebSearch,
    /// Digits only.
    Digits,
    Decimal,
    Phone,
    /// Numbers and punctuation first.
    Numbers,
    Ascii,
}

/// What a software keyboard's return key says. It always acts as Enter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReturnKey {
    #[default]
    Return,
    Go,
    Search,
    Next,
    Done,
    Send,
    Join,
    Continue,
}

/// What the software keyboard capitalises by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Capitals {
    None,
    Words,
    #[default]
    Sentences,
    All,
}

/// What a field holds, so the system can offer to fill it (a saved
/// password, a code from a message).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldContent {
    Url,
    Email,
    Username,
    Password,
    NewPassword,
    OneTimeCode,
    Name,
    GivenName,
    FamilyName,
    Organization,
    Phone,
    /// A whole postal address, in several lines.
    Address,
    AddressLine1,
    AddressLine2,
    City,
    /// The state, province or county.
    Region,
    PostalCode,
    Country,
    CardNumber,
    /// The name on a payment card.
    CardName,
    CardExpiration,
    /// The three or four digits on its back.
    CardCode,
    Birthday,
}

impl FieldContent {
    /// Whether it is a person's or a place's name: words that begin with a
    /// capital and that a dictionary would spoil.
    fn is_name(self) -> bool {
        use FieldContent::*;
        matches!(self, Name | GivenName | FamilyName | Organization | Address | AddressLine1 | AddressLine2 | City | Region | Country | CardName)
    }
}

/// How a software keyboard should treat a field ([`Ui::focused_field_traits`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextTraits {
    pub keyboard: Keyboard,
    pub return_key: ReturnKey,
    /// `None`: sentences, or nothing for an address, an email or a code.
    pub capitals: Option<Capitals>,
    /// Correct and predict words. `None`: yes, but for the same.
    pub autocorrect: Option<bool>,
    pub content: Option<FieldContent>,
    /// What a password made for this field must be like
    /// ([`El::password_rules`]).
    pub password_rules: Option<&'static str>,
    /// The return key is off while the field is empty.
    pub return_needs_text: bool,
    /// From `.secure()`, `.multiline()` and `.read_only()`.
    pub secure: bool,
    pub multiline: bool,
    pub read_only: bool,
}

impl TextTraits {
    /// Whether the field holds words, rather than an address, a name to
    /// sign in with or a code.
    fn prose(&self) -> bool {
        let words = matches!(self.keyboard, Keyboard::Text);
        words && !self.secure && self.content.is_none_or(FieldContent::is_name)
    }

    /// The capitals to use, the default filled in.
    pub fn resolved_capitals(&self) -> Capitals {
        self.capitals.unwrap_or(match (self.prose(), self.content) {
            (true, Some(_)) => Capitals::Words,
            (true, _) => Capitals::Sentences,
            _ => Capitals::None,
        })
    }

    /// Whether to correct, the default filled in.
    pub fn resolved_autocorrect(&self) -> bool {
        self.autocorrect.unwrap_or(self.prose() && self.content.is_none())
    }
}

impl El {
    /// On a scroll area: what dragging it does to the software keyboard.
    /// It stays unless said.
    pub fn keyboard_dismiss(mut self, how: KeyboardDismiss) -> Self {
        self.bound().puts_away = how;
        self
    }

    fn traits(mut self, name: &str, set: impl FnOnce(&mut TextTraits)) -> Self {
        match &mut self.field {
            Some(field) => set(&mut field.options.traits),
            None => self.misuse.push(format!("`.{name}(..)` only applies to a `field(..)`.")),
        }
        self
    }

    /// Field only: which keys a software keyboard shows.
    pub fn keyboard(self, keyboard: Keyboard) -> Self {
        self.traits("keyboard", |t| t.keyboard = keyboard)
    }

    /// Field only: what a software keyboard's return key says.
    pub fn return_key(self, key: ReturnKey) -> Self {
        self.traits("return_key", |t| t.return_key = key)
    }

    /// Field only: a software keyboard's return key is off while the field
    /// is empty, as a search field's is.
    pub fn return_needs_text(self) -> Self {
        self.traits("return_needs_text", |t| t.return_needs_text = true)
    }

    /// Field only: what a software keyboard capitalises by itself.
    pub fn capitals(self, capitals: Capitals) -> Self {
        self.traits("capitals", |t| t.capitals = Some(capitals))
    }

    /// Field only: whether the system corrects and predicts words.
    pub fn autocorrect(self, on: bool) -> Self {
        self.traits("autocorrect", |t| t.autocorrect = Some(on))
    }

    /// Field only, for one that holds a [`FieldContent::NewPassword`]: what
    /// your service asks of a password, in Apple's password rules language
    /// (`"minlength: 12; required: digit;"`), so that the one the system
    /// makes up is accepted.
    pub fn password_rules(self, rules: &'static str) -> Self {
        self.traits("password_rules", |t| t.password_rules = Some(rules))
    }

    /// Field only: what it holds, so the system can offer to fill it.
    pub fn content(self, content: FieldContent) -> Self {
        self.traits("content", |t| t.content = Some(content))
    }
}
