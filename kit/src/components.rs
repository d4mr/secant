//! Components: the kit's controls, each a builder that becomes an [`El`].
//!
//! Every component names its role and label for assistive technology,
//! takes the keyboard (Tab to reach it, Enter or Space to press, arrows
//! inside groups), shows hover, pressed, focused and disabled states
//! without rebuilding the tree, and paints its text with inks the theme
//! solves against the component's own surface.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::Id;
use secant::theme::Theme;

use crate::elevation::lifted;
use crate::finish::{in_surface, wash};
use crate::{Finish, Kit, Material, Themed};

type Press = Rc<dyn Fn(&mut Act)>;

/// What a button is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// The one thing to do here: a sheen in the theme's accent.
    Primary,
    /// Everything else: a flat wash of the surface it sits on.
    Secondary,
    /// No body until the pointer is on it: toolbars and dense rows.
    Ghost,
    /// Destroys something: a sheen in a red at the accent's lightness.
    Danger,
    /// A pane of thin glass with a rim, for controls floating over content.
    Glass,
    /// Goes ahead with something good (install, update, confirm): a green
    /// sheen at the theme's lightness.
    Positive,
}

/// How big a button is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    /// Height, horizontal padding and font size.
    fn metrics(self) -> (f32, f32, f32) {
        match self {
            Size::Small => (24.0, 10.0, 12.0),
            Size::Medium => (30.0, 14.0, 13.0),
            Size::Large => (38.0, 18.0, 15.0),
        }
    }
}

/// The red a danger button is made of: the accent's lightness and chroma
/// at a red hue, so it sits in the same family as the theme.
fn danger(theme: &Theme) -> Oklch {
    let a = theme.accent;
    let c = a.c.max(0.12).min(0.9 * secant::color::gamut_max_chroma(a.l, 27.0));
    Oklch::new(a.l, c, 27.0)
}

/// The green a positive button is made of: muted, like the rest of the
/// theme, at a lightness white text can sit on.
fn positive(theme: &Theme) -> Oklch {
    let l = if theme.dark { 0.49 } else { 0.55 };
    let c = (theme.accent.c.max(0.05) * 0.8).clamp(0.05, 0.075).min(0.9 * secant::color::gamut_max_chroma(l, 150.0));
    Oklch::new(l, c, 150.0)
}

/// A push button. Build with [`button`], finish with `.into()` or by
/// passing it to `.child(..)`.
pub struct Button {
    theme: Theme,
    label: String,
    variant: Variant,
    size: Size,
    finish: Option<Finish>,
    elevation: u8,
    disabled: bool,
    icon: Option<Bitmap>,
    key: Option<Id>,
    grow: bool,
    lit_by: Option<String>,
    drift: Option<bool>,
    inert: bool,
    on_press: Option<Press>,
}

/// A button labelled `label`.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn buttons(cx: &mut Cx) -> El {
///     column().gap(16.0).align(Align::Center).children([
///         row().gap(10.0).children([
///             button(cx, "Continue").primary().on_press(|_| {}),
///             button(cx, "Not now").on_press(|_| {}),
///             button(cx, "Skip").variant(Variant::Ghost).on_press(|_| {}),
///         ]),
///         row().gap(10.0).children([
///             button(cx, "Install").variant(Variant::Positive).on_press(|_| {}),
///             button(cx, "Delete").variant(Variant::Danger).on_press(|_| {}),
///             button(cx, "Later").disabled(true),
///         ]),
///     ])
/// }
/// ```
pub fn button(cx: &impl Themed, label: impl Into<String>) -> Button {
    Button {
        theme: cx.kit_theme().clone(),
        label: label.into(),
        variant: Variant::Secondary,
        size: Size::Medium,
        finish: None,
        elevation: 0,
        disabled: false,
        icon: None,
        key: None,
        grow: false,
        lit_by: None,
        drift: None,
        inert: false,
        on_press: None,
    }
}

impl Button {
    /// What the button is for.
    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    /// The one thing to do here.
    pub fn primary(self) -> Self {
        self.variant(Variant::Primary)
    }

    /// How big it is.
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Override the variant's finish.
    pub fn finish(mut self, finish: Finish) -> Self {
        self.finish = Some(finish);
        self
    }

    /// Raise a candy or matte button `level` steps (0 to 4): it rises a
    /// step on hover and settles a step when pressed.
    pub fn elevation(mut self, level: u8) -> Self {
        self.elevation = level;
        self
    }

    /// Show it, and let nobody press it.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A small image before the label.
    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// Its key among its siblings.
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Take the width the parent offers.
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    /// Out of reach without looking disabled: presses, focus and keys pass
    /// it by, but it keeps its look. For a control that is hidden rather
    /// than unavailable, such as one in a closed notice's body, which would
    /// otherwise dim the moment the notice starts to close.
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    /// A sheen button (the default for primary, danger and positive) that
    /// is flat until the pointer is inside the hover group `group`, then
    /// glows: [`crate::NOTICE_GROUP`] for a notice's body. Other finishes
    /// ignore it.
    pub fn lit_by(mut self, group: impl Into<String>) -> Self {
        self.lit_by = Some(group.into());
        self
    }

    /// A second hue drifting through the body ([`drift`](crate::drift)),
    /// from the button's own colour; with [`lit_by`](Self::lit_by), only
    /// while it is lit. `still` is Reduce Motion (`cx.reduced_motion()`):
    /// the band rests instead.
    pub fn drift(mut self, still: bool) -> Self {
        self.drift = Some(still);
        self
    }

    /// What it does.
    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }
}

impl From<Button> for El {
    fn from(b: Button) -> El {
        let theme = &b.theme;
        let (height, pad, font) = b.size.metrics();
        let mut el = row()
            .height(height)
            .padding_xy(pad, 0.0)
            .gap(6.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .radius(height * 0.32)
            .squircle()
            .role(Role::Button)
            .label(b.label.clone())
            .focusable()
            // A press does not focus it (nor take focus from a field), as
            // a macOS push button; Tab still reaches it.
            .press_keeps_focus()
            .cursor(Cursor::Pointer);
        if let Some(key) = b.key {
            el = el.key(key);
        }
        if b.grow {
            el = el.grow();
        }
        let sheen_base = match b.variant {
            Variant::Primary => Some(theme.accent),
            Variant::Danger => Some(danger(theme)),
            Variant::Positive => Some(positive(theme)),
            _ => None,
        };
        el = match (b.variant, b.finish, sheen_base, &b.lit_by) {
            (_, None | Some(Finish::Sheen), Some(base), Some(group)) => crate::finish::apply_lit_by(el, theme, base, b.elevation, group),
            (variant, finish, _, _) => match (variant, finish) {
            (Variant::Glass, _) => el.material(theme, Material::Thin).hover(|s| s.fill(Tok::Hover)).pressed(|s| s.fill(Tok::Press)),
            (Variant::Ghost, _) => el
                .fill(Paint::Clear)
                .hover(|s| s.fill(Tok::Hover))
                .pressed(|s| s.fill(Tok::Press))
                .animate(motion::SNAPPY),
            (Variant::Primary, finish) => el.finish_elevated(theme, finish.unwrap_or(Finish::Sheen), theme.accent, b.elevation),
            (Variant::Danger, finish) => el.finish_elevated(theme, finish.unwrap_or(Finish::Sheen), danger(theme), b.elevation),
            (Variant::Positive, finish) => el.finish_elevated(theme, finish.unwrap_or(Finish::Sheen), positive(theme), b.elevation),
            (Variant::Secondary, None) if b.elevation == 0 => in_surface(el, theme),
            (Variant::Secondary, finish) => {
                let base = match lifted(theme, 1) {
                    Paint::Raw(color, _) => color,
                    _ => theme.raised,
                };
                el.finish_elevated(theme, finish.unwrap_or(Finish::Matte), base, b.elevation)
            }
            },
        };
        if let (Some(still), Some(base)) = (b.drift, sheen_base) {
            let mut band = crate::finish::drift(base, still);
            if let Some(group) = &b.lit_by {
                // With the sheen's light: on the moment the pointer is in
                // the group, off the moment it leaves.
                band = band.opacity(0.0).group_hover(group, |s| s.opacity(1.0)).animate(motion::INSTANT);
            }
            el = el.clip().child(band);
        }
        if let Some(icon) = &b.icon {
            el = el.child(image(icon).size(font + 3.0, font + 3.0).radius(3.0));
        }
        el = el.child(text(b.label).font_size(font).weight(600.0).ink(Ink::Primary));
        if let Some(press) = b.on_press {
            el = el.on_press(move |act| press(act));
        }
        if b.disabled {
            el = el.disabled(true).opacity(0.45).cursor(Cursor::Default);
        } else if b.inert {
            el = el.disabled(true);
        }
        el
    }
}

/// A text field: core's `field` in the kit's chrome.
pub struct TextField {
    theme: Theme,
    value: State<String>,
    placeholder: String,
    label: Option<String>,
    disabled: bool,
    key: Option<Id>,
}

/// A single-line text field editing `value`.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn name(cx: &mut Cx) -> El {
///     let name = cx.state("name", String::new);
///     column().width(280.0).child(text_field(cx, name).label("Name").placeholder("Name this space"))
/// }
/// ```
pub fn text_field(cx: &impl Themed, value: State<String>) -> TextField {
    TextField { theme: cx.kit_theme().clone(), value, placeholder: String::new(), label: None, disabled: false, key: None }
}

impl TextField {
    /// What it says while it is empty.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// The name assistive technology reads.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Show it, and let nobody edit it.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Its key among its siblings.
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }
}

impl From<TextField> for El {
    fn from(f: TextField) -> El {
        let dark = f.theme.dark;
        let accent = f.theme.accent;
        let glow = move |alpha: f32| Shadow::drop(0.0, 6.0).spread(1.5).paint(Paint::Raw(accent, alpha)).show_under();
        let edge = if dark { Paint::white(0.12) } else { Paint::black(0.14) };
        let mut el = field(f.value)
            .placeholder(f.placeholder)
            .fill_width()
            .height(30.0)
            .padding_xy(10.0, 6.0)
            .radius(8.0)
            .squircle()
            .fill(Tok::Sunken)
            .shadows([glow(0.0)])
            .border(1.0, edge)
            .border_place(BorderPlace::Inside)
            .focus_ring(false)
            .hover(move |s| s.border(1.0, if dark { Paint::white(0.2) } else { Paint::black(0.22) }))
            .focused(move |s| s.border(1.5, Tok::Accent).shadows([glow(0.35)]))
            .animate(motion::SNAPPY);
        if let Some(label) = f.label {
            el = el.label(label);
        }
        if let Some(key) = f.key {
            el = el.key(key);
        }
        if f.disabled {
            el = el.disabled(true).opacity(0.5);
        }
        el
    }
}

/// How strongly a selected row is washed with the accent: as much as the
/// theme's surface allows before its text would lose contrast.
fn selection_alpha(theme: &Theme) -> f32 {
    let mut alpha: f32 = if theme.dark { 0.24 } else { 0.16 };
    for _ in 0..12 {
        let l = theme.surface.l * (1.0 - alpha) + theme.accent.l * alpha;
        let (_, lc) = secant::color::ink_l_for(l, Ink::Primary.target_lc());
        if lc >= Ink::Primary.guaranteed_lc() + 0.25 {
            break;
        }
        alpha *= 0.75;
    }
    alpha
}

/// A row in a list: an optional icon, a title, an optional detail.
pub struct ListRow {
    theme: Theme,
    title: String,
    detail: Option<String>,
    icon: Option<Bitmap>,
    selected: bool,
    key: Option<Id>,
    on_press: Option<Press>,
}

/// A row with a title, for a list of things to choose from.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn spaces(cx: &mut Cx) -> El {
///     let pick = cx.state("pick", || 0usize);
///     let rows = [("Evening", "4 tabs"), ("Garden", "2 tabs"), ("Workshop", "11 tabs")];
///     let rows: Vec<El> = rows.iter().enumerate().map(|(i, (title, detail))| {
///         list_row(cx, *title).detail(*detail).key(*title)
///             .selected(pick.get(cx) == i)
///             .on_press(move |act| pick.set(act, i))
///             .into()
///     }).collect();
///     column().width(280.0).gap(2.0).children(rows)
/// }
/// ```
pub fn list_row(cx: &impl Themed, title: impl Into<String>) -> ListRow {
    ListRow { theme: cx.kit_theme().clone(), title: title.into(), detail: None, icon: None, selected: false, key: None, on_press: None }
}

impl ListRow {
    /// Quieter words at the end of the row.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// A picture at the start of the row.
    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// Whether this is the chosen row.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Its key among its siblings.
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// What pressing it does.
    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }
}

impl From<ListRow> for El {
    fn from(r: ListRow) -> El {
        let theme = &r.theme;
        let selected_fill = Paint::Raw(theme.accent, selection_alpha(theme));
        let rim = if theme.dark { Paint::white(0.10) } else { Paint::black(0.06) };
        let mut el = row()
            .fill_width()
            .height(32.0)
            .padding_xy(10.0, 0.0)
            .gap(10.0)
            .align(Align::Center)
            .radius(8.0)
            .role(Role::ListItem)
            .label(r.title.clone())
            .selected(r.selected)
            .focusable()
            .cursor(Cursor::Pointer);
        el = if r.selected {
            el.fill(selected_fill).hairline(rim).hover(move |s| s.fill(selected_fill))
        } else {
            el.fill(Paint::Clear).hairline(Paint::Clear).hover(|s| s.fill(Tok::Hover)).pressed(|s| s.fill(Tok::Press))
        };
        el = el.animate(motion::SNAPPY);
        if let Some(key) = r.key {
            el = el.key(key);
        }
        if let Some(icon) = &r.icon {
            el = el.child(image(icon).size(16.0, 16.0).radius(4.0).squircle());
        }
        el = el.child(text(r.title).font_size(13.0).weight(if r.selected { 600.0 } else { 500.0 }).truncate().grow());
        if let Some(detail) = r.detail {
            el = el.child(text(detail).font_size(12.0).ink(Ink::Quiet));
        }
        if let Some(press) = r.on_press {
            el = el.on_press(move |act| press(act));
        }
        el
    }
}

/// What a control calls with its new choice.
type OnChange = Rc<dyn Fn(&mut Act, usize)>;

/// A segmented control: one of `options`, the selected one a deeper wash
/// in a flat, hairlined track. Arrow keys move the selection while it has focus.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn range(cx: &mut Cx) -> El {
///     let pick = cx.state("pick", || 1usize);
///     let names = ["Day", "Week", "Month"];
///     let control = segmented(cx, &names, pick.get(cx), move |act, i| pick.set(act, i));
///     column().width(280.0).child(control)
/// }
/// ```
pub fn segmented(
    cx: &impl Themed,
    options: &[&str],
    selected: usize,
    on_change: impl Fn(&mut Act, usize) + 'static,
) -> El {
    let theme = cx.kit_theme();
    let count = options.len();
    let change: OnChange = Rc::new(on_change);
    let keys = change.clone();
    let mut track = row()
        .height(30.0)
        .padding(2.0)
        .gap(2.0)
        .radius(9.0)
        .squircle()
        .fill(wash(theme).rest)
        .hairline(wash(theme).rim)
        .border_place(BorderPlace::Inside)
        .role(Role::RadioGroup)
        .focusable()
        // Arrow keys move the selection at once: no transition.
        .on_key(move |act, press| crate::behave::Roving::SEGMENTED.key(act, &press, selected, count, |act, next| keys(act, next)));
    for (i, name) in options.iter().enumerate() {
        let on = i == selected;
        let change = change.clone();
        let segment = row()
            .key(i)
            .grow()
            .fill_height()
            .padding_xy(12.0, 0.0)
            .radius(7.0)
            .squircle()
            .align(Align::Center)
            .justify(Justify::Center)
            .role(Role::Radio)
            .label(*name)
            .selected(on)
            .cursor(Cursor::Pointer)
            .on_press(move |act| change(act, i))
            .child(text(*name).font_size(12.5).weight(if on { 600.0 } else { 500.0 }).ink(if on { Ink::Primary } else { Ink::Quiet }));
        let w = wash(theme);
        let segment = if on {
            segment.fill(w.selected).hairline(w.rim).border_place(BorderPlace::Inside)
        } else {
            segment.fill(Paint::Clear).hairline(Paint::Clear).hover(move |s| s.fill(w.rest))
        };
        track = track.child(segment.press_scale(0.97).pressed(move |s| s.fill(w.press)).animate(motion::SNAPPY));
    }
    track
}

/// An on/off switch.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn sunset(cx: &mut Cx) -> El {
///     let on = cx.state("on", || true);
///     row().gap(12.0).align(Align::Center)
///         .child(toggle(cx, "Follow the sunset", on.get(cx), move |act, now| on.set(act, now)))
///         .child(text("Follow the sunset"))
/// }
/// ```
pub fn toggle(cx: &impl Themed, label: impl Into<String>, on: bool, on_change: impl Fn(&mut Act, bool) + 'static) -> El {
    let theme = cx.kit_theme();
    let knob = el()
        .key("knob")
        .size(18.0, 18.0)
        .offset(2.0, 2.0)
        .radius(9.0)
        .fill(Paint::Raw(Oklch::new(0.985, 0.0, 0.0), 1.0))
        .elevation(theme, 1)
        .translate(if on { 16.0 } else { 0.0 }, 0.0)
        .animate(motion::BOUNCY);
    let track = stack().size(38.0, 22.0).radius(11.0);
    // The track lives in its surface; only the knob sits on top of it.
    let w = wash(theme);
    let track = if on { track.fill(Tok::Accent).hairline(Paint::white(0.10)) } else { track.fill(w.rest).hairline(w.rim) }
        .border_place(BorderPlace::Inside)
        .animate(motion::SNAPPY);
    track
        .role(Role::Switch)
        .press_scale(0.95)
        .pressed(|s| s.opacity(0.8))
        .label(label)
        .selected(on)
        .focusable()
        .cursor(Cursor::Pointer)
        .on_press(move |act| on_change(act, !on))
        .child(knob)
}

/// A raised card: lifted fill, elevation 2, generous padding.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn forecast(cx: &mut Cx) -> El {
///     card(cx).width(280.0).gap(6.0)
///         .child(text("Rain by evening").font_size(17.0).weight(650.0))
///         .child(text("The street is a canal until morning.").ink(Ink::Quiet).wrap())
/// }
/// ```
pub fn card(cx: &impl Themed) -> El {
    let theme = cx.kit_theme();
    column().padding(16.0).gap(10.0).radius(14.0).squircle().fill(lifted(theme, 2)).elevation(theme, 2)
}

/// A pane of `material`: the kit's glass with padding and a radius.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn panes(cx: &mut Cx) -> El {
///     let sky = Gradient::linear(120.0)
///         .stop(0.0, Oklch::new(0.80, 0.13, 60.0))
///         .stop(0.5, Oklch::new(0.62, 0.19, 350.0))
///         .stop(1.0, Oklch::new(0.50, 0.17, 265.0));
///     let kinds = [
///         ("Thin", Material::Thin),
///         ("Regular", Material::Regular),
///         ("Thick", Material::Thick),
///     ];
///     let wall = row().padding(22.0).gap(12.0).radius(22.0).squircle().fill(sky);
///     wall.children(kinds.map(|(name, material)| {
///         panel(cx, material).key(name).width(90.0).child(text(name).weight(600.0))
///     }))
/// }
/// ```
pub fn panel(cx: &impl Themed, material: Material) -> El {
    column().padding(16.0).gap(10.0).radius(18.0).squircle().material(cx, material)
}

/// A one-device-pixel rule across the parent.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn about(cx: &mut Cx) -> El {
///     column().width(280.0).gap(12.0)
///         .child(text("Above the line"))
///         .child(divider(cx))
///         .child(text("Below it").ink(Ink::Quiet))
/// }
/// ```
pub fn divider(cx: &impl Themed) -> El {
    let dark = cx.kit_theme().dark;
    el().fill_width()
        .height(1.0)
        .role(Role::Separator)
        .hairline_sides([true, false, false, false], if dark { Paint::white(0.10) } else { Paint::black(0.10) })
}

/// A checkbox: a small flat box with a hairline, and its label. It lives in
/// its surface: no shadow, no gloss; checked, the box fills with the accent.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn packing(cx: &mut Cx) -> El {
///     let boots = cx.state("boots", || true);
///     let boat = cx.state("boat", || false);
///     column().gap(12.0).children([
///         checkbox(cx, "Boots", boots.get(cx), move |act, on| boots.set(act, on)),
///         checkbox(cx, "Paper boat", boat.get(cx), move |act, on| boat.set(act, on)),
///     ])
/// }
/// ```
pub fn checkbox(cx: &impl Themed, label: impl Into<String>, on: bool, on_change: impl Fn(&mut Act, bool) + 'static) -> El {
    let theme = cx.kit_theme();
    let label = label.into();
    let edge = if theme.dark { Paint::white(0.45) } else { Paint::black(0.35) };
    let mut boxed = row()
        .key("box")
        .size(14.0, 14.0)
        .radius(3.5)
        .align(Align::Center)
        .justify(Justify::Center)
        .border(1.0, edge)
        .border_place(BorderPlace::Inside)
        .animate(motion::SNAPPY);
    boxed = if on {
        // The builder's accent (a space's, say), not the window's.
        boxed.fill(Paint::Raw(theme.accent, 1.0)).border(1.0, Paint::Clear).child(text("\u{2713}").font_size(10.5).weight(700.0).ink(Ink::Primary))
    } else {
        boxed.fill(Paint::Clear)
    };
    row()
        .height(24.0)
        .gap(7.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .role(Role::Checkbox)
        .label(label.clone())
        .selected(on)
        .focusable()
        .cursor(Cursor::Pointer)
        .on_press(move |act| on_change(act, !on))
        .children([boxed, text(label).font_size(12.5).weight(500.0).ink(Ink::Quiet)])
}
