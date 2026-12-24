//! Parts of small sheets (one that makes a space, say): the
//! field row, an icon button and a bare field on one hairline row; and the
//! hover note, a line of glass that hangs above a row while one of its
//! controls is under the pointer.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

use super::glaze;
use crate::{Kit, Material, Themed};

/// A sheet row's height.
pub const SHEET_ROW_HEIGHT: f32 = 34.0;
/// Its corner.
const ROW_RADIUS: f32 = 8.5;
/// The icon button's corner.
const BUTTON_RADIUS: f32 = 4.0;
/// The row's text size.
const ROW_TEXT: f32 = 12.0;
/// The note's text size.
const NOTE_TEXT: f32 = 10.0;

type Handler = Rc<dyn Fn(&mut Act)>;

/// An icon button and a bare field on one hairline row ("Space name…"
/// beside the space's icon): a hairline at rest that fills under the pointer and
/// firms (filled, lifted) while the field has focus. The icon button acts
/// as the button goes down; the rest of the row is the field's.
pub struct FieldRow {
    theme: Theme,
    value: State<String>,
    key: String,
    icon: Option<El>,
    icon_label: String,
    on_icon: Option<Handler>,
    placeholder: String,
    on_edit: Option<Rc<dyn Fn(&mut Act, &str)>>,
    on_submit: Option<Handler>,
    disabled: bool,
}

/// A field row editing `value`; its field is keyed `key` (focus it by key).
pub fn field_row(cx: &impl Themed, key: &str, value: State<String>) -> FieldRow {
    FieldRow {
        theme: cx.kit_theme().clone(),
        value,
        key: key.to_string(),
        icon: None,
        icon_label: String::new(),
        on_icon: None,
        placeholder: String::new(),
        on_edit: None,
        on_submit: None,
        disabled: false,
    }
}

impl FieldRow {
    /// The icon button: what it shows (sized by the caller), what it is
    /// called, and what it does as it goes down.
    pub fn icon(mut self, shows: impl Into<El>, label: impl Into<String>, on_press: impl Fn(&mut Act) + 'static) -> Self {
        self.icon = Some(shows.into());
        self.icon_label = label.into();
        self.on_icon = Some(Rc::new(on_press));
        self
    }

    /// The field's placeholder, which also names it.
    pub fn placeholder(mut self, words: impl Into<String>) -> Self {
        self.placeholder = words.into();
        self
    }

    pub fn on_edit(mut self, handler: impl Fn(&mut Act, &str) + 'static) -> Self {
        self.on_edit = Some(Rc::new(handler));
        self
    }

    /// Enter in the field.
    pub fn on_submit(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// Neither the field nor the icon button takes input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<FieldRow> for El {
    fn from(f: FieldRow) -> El {
        let t = f.theme.clone();
        let g = glaze(&t);
        let mut words = field(f.value)
            .key(f.key.clone())
            .grow()
            .margin_sides([4.0, 0.0, 0.0, 0.0])
            .font_size(ROW_TEXT)
            .focus_ring(false)
            .placeholder(f.placeholder.clone())
            .label(f.placeholder)
            .disabled(f.disabled);
        if let Some(edit) = f.on_edit {
            words = words.on_edit(move |act, text| edit(act, text));
        }
        if let Some(submit) = f.on_submit {
            words = words.on_submit(move |act| submit(act));
        }
        let lifted = t.clone();
        let mut line = row()
            .key(format!("{}-row", f.key))
            .local_states()
            .fill_width()
            .height(SHEET_ROW_HEIGHT)
            .padding_sides([2.0, 0.0, 8.0, 0.0])
            .align(Align::Center)
            .radius(ROW_RADIUS)
            .squircle()
            .border(1.0, g.rule)
            .border_place(BorderPlace::Inside)
            .focused(move |s| s.fill(g.row_hover).elevation(&lifted, 1));
        if !f.disabled {
            line = line.cursor(Cursor::Text).hover(move |s| s.fill(g.row_hover));
        }
        if let Some(shows) = f.icon {
            let side = SHEET_ROW_HEIGHT - 4.0;
            let mut button = row()
                .key("icon")
                .size(side, side)
                .radius(BUTTON_RADIUS)
                .align(Align::Center)
                .justify(Justify::Center)
                .role(Role::Button)
                .label(f.icon_label)
                .disabled(f.disabled)
                .child(shows);
            if let (Some(press), false) = (f.on_icon, f.disabled) {
                button = button.cursor(Cursor::Pointer)
                    .hover(move |s| s.fill(g.row_hover))
                    .pressed(|s| s.fill(Tok::Press))
                    .press_scale(0.94)
                    .on_press_down(move |act| press(act));
            }
            line = line.child(button);
        }
        line.child(words)
    }
}

/// A note on glass that hangs above the row holding it, edge to edge, while
/// one control is under the pointer ("Profiles keep browsing data
/// separate." over the profile row): shown as the pointer comes onto the
/// control, gone as it leaves. Wire the control with [`HoverNote::on`] and
/// put [`HoverNote::note`] last in the row (a `stack()` or anything it can
/// sit over).
pub struct HoverNote {
    theme: Theme,
    shown: State<bool>,
    open: bool,
    words: String,
    above: f32,
}

/// A hover note kept under `name`: `above` is how far its bottom sits over
/// the row's bottom (the row's height and a gap).
pub fn hover_note(cx: &mut Cx, name: &str, words: impl Into<String>, above: f32) -> HoverNote {
    let shown = cx.component("hover-note", |cx| cx.state(name, || false));
    let open = shown.get(cx);
    HoverNote { theme: cx.kit_theme().clone(), shown, open, words: words.into(), above }
}

impl HoverNote {
    /// The control the note is about: hovering it shows the note, and its
    /// description carries the note's words for assistive technology.
    pub fn on(&self, control: El) -> El {
        let shown = self.shown;
        control.description(self.words.clone()).on_hover(move |act, inside| shown.set(act, inside))
    }

    /// The note itself, while its control is hovered.
    pub fn note(&self) -> Option<El> {
        self.open.then(|| {
            column()
                .key("note")
                .left(0.0)
                .right(0.0)
                .bottom(self.above)
                .padding(8.0)
                .radius(10.0)
                .squircle()
                .material(&self.theme, Material::Regular)
                .elevation(&self.theme, 3)
                .pass_through()
                .decorative()
                .child(text(self.words.clone()).font_size(NOTE_TEXT).ink(Ink::Quiet).wrap())
        })
    }
}
