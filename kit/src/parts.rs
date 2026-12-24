//! Small parts: icon buttons, tab items, menus, tooltips, toasts, badges,
//! progress bars, spinners and scrollbar thumbs.
//!
//! The same split as everywhere in the kit: what lives in its surface (icon
//! buttons, tab items, badges, progress tracks, scrollbar thumbs) is a flat
//! wash with a hairline; what floats above it (menus, tooltips, toasts) gets
//! a material and an elevation. Menus, tooltips and toasts are drawn where
//! they are placed; a view floats them with core's overlay layers
//! (`.layer(Place::MENU)`, `.tooltip(..)`) or puts them last in a `stack()`.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

use crate::finish::wash;
use crate::{Kit, Material, Themed};

/// What a part calls when it is pressed.
type Handler = Rc<dyn Fn(&mut Act)>;

/// A square button showing a glyph, for toolbars: clear at rest, the
/// surface's wash on hover and press. `label` is what assistive technology
/// reads (and what scripts find it by). Chain `.on_press` on the result.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn toolbar(cx: &mut Cx) -> El {
///     row().gap(4.0).children([
///         icon_button(cx, "←", "Back").on_press(|_| {}),
///         icon_button(cx, "→", "Forward").on_press(|_| {}),
///         icon_button(cx, "+", "New tab").on_press(|_| {}),
///     ])
/// }
/// ```
pub fn icon_button(cx: &impl Themed, glyph: impl Into<String>, label: impl Into<String>) -> El {
    let w = wash(cx.kit_theme());
    row()
        .size(28.0, 28.0)
        .radius(8.0)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .fill(Paint::Clear)
        .hairline(Paint::Clear)
        .border_place(BorderPlace::Inside)
        .hover(move |s| s.fill(w.rest).hairline(w.rim))
        .pressed(move |s| s.fill(w.press).hairline(w.rim))
        .animate(motion::SNAPPY)
        .role(Role::Button)
        .label(label)
        .focusable()
        .cursor(Cursor::Pointer)
        .child(text(glyph).font_size(14.0).weight(500.0).ink(Ink::Quiet))
}

/// A tab in a row or a sidebar list: its title, an optional icon, and a
/// close button that shows while the pointer is on the tab (always on the
/// selected one). The tab is a hover group, so showing the button costs no
/// state and no rebuild.
pub struct TabItem {
    theme: Theme,
    title: String,
    icon: Option<Bitmap>,
    selected: bool,
    on_press: Option<Handler>,
    on_close: Option<Handler>,
}

/// A tab in a sidebar. Its close button shows while the pointer is on it, and
/// always on the selected one.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn tabs(cx: &mut Cx) -> El {
///     let on = cx.state("on", || 0usize);
///     let titles = ["After the rain", "Two windows", "A tower of teacups"];
///     let tabs: Vec<El> = titles.iter().enumerate().map(|(i, title)| {
///         let tab = tab_item(cx, *title).selected(on.get(cx) == i)
///             .on_press(move |act| on.set(act, i))
///             .on_close(|_| {});
///         El::from(tab).key(*title)
///     }).collect();
///     column().width(240.0).gap(2.0).children(tabs)
/// }
/// ```
pub fn tab_item(cx: &impl Themed, title: impl Into<String>) -> TabItem {
    TabItem { theme: cx.kit_theme().clone(), title: title.into(), icon: None, selected: false, on_press: None, on_close: None }
}

/// The hover group a tab names, for its close button.
const TAB_GROUP: &str = "kit-tab";

impl TabItem {
    /// The page's picture.
    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// Whether this is the tab on show.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// What pressing it does.
    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    /// Show a close button; pressing it calls `handler`.
    pub fn on_close(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl From<TabItem> for El {
    fn from(t: TabItem) -> El {
        let w = wash(&t.theme);
        let mut el = row()
            .fill_width()
            .height(32.0)
            .padding_sides([10.0, 0.0, 4.0, 0.0])
            .gap(9.0)
            .align(Align::Center)
            .radius(8.0)
            .squircle()
            .border_place(BorderPlace::Inside)
            .role(Role::Tab)
            .label(t.title.clone())
            .selected(t.selected)
            .focusable()
            .cursor(Cursor::Pointer)
            .group(TAB_GROUP)
            .animate(motion::SNAPPY);
        el = if t.selected {
            el.fill(w.selected).hairline(w.rim)
        } else {
            el.fill(Paint::Clear).hairline(Paint::Clear).hover(move |s| s.fill(w.rest)).pressed(move |s| s.fill(w.press))
        };
        if let Some(icon) = &t.icon {
            el = el.child(image(icon).size(16.0, 16.0).radius(4.0).squircle());
        }
        el = el.child(
            text(t.title.clone())
                .font_size(13.0)
                .weight(if t.selected { 600.0 } else { 500.0 })
                .ink(if t.selected { Ink::Primary } else { Ink::Quiet })
                .truncate()
                .grow(),
        );
        if let Some(close) = t.on_close {
            // Shown on the selected tab, and on any tab while the pointer is
            // on it; the button itself washes under the pointer.
            let button = row()
                .key("close")
                .size(22.0, 22.0)
                .radius(6.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .hover(move |s| s.fill(w.press))
                .animate(motion::SNAPPY)
                .role(Role::Button)
                .label(format!("Close {}", t.title))
                .cursor(Cursor::Pointer)
                .on_press(move |act| close(act))
                .child(text("\u{00d7}").font_size(15.0).ink(Ink::Quiet));
            let mut holder = row().key("close-holder").opacity(if t.selected { 1.0 } else { 0.0 }).animate(motion::SNAPPY).child(button);
            if !t.selected {
                holder = holder.group_hover(TAB_GROUP, |s| s.opacity(1.0));
            }
            el = el.child(holder);
        }
        if let Some(press) = t.on_press {
            el = el.on_press(move |act| press(act));
        }
        el
    }
}

/// A menu surface: items with optional shortcut hints, and separators. It
/// floats above its surface: regular glass, elevation 3.
pub struct Menu {
    theme: Theme,
    rows: Vec<El>,
    /// The last item's row, while it can still be checked.
    last_item: Option<usize>,
    wide: bool,
}

/// A menu. Hang it under something with [`.layer(..)`](secant::El::layer).
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn tab_menu(cx: &mut Cx) -> El {
///     menu(cx)
///         .item("Copy link", Some("⌘⇧C"), |_| {})
///         .item("Duplicate", None, |_| {})
///         .separator()
///         .item("Close tab", Some("⌘W"), |_| {})
///         .into()
/// }
/// ```
pub fn menu(cx: &impl Themed) -> Menu {
    Menu { theme: cx.kit_theme().clone(), rows: Vec::new(), last_item: None, wide: false }
}

impl Menu {
    /// An item: its title, an optional shortcut hint ("⌘C"), and what it does.
    pub fn item(mut self, title: impl Into<String>, shortcut: Option<&str>, on_press: impl Fn(&mut Act) + 'static) -> Self {
        let w = wash(&self.theme);
        let title = title.into();
        let mut row = row()
            .fill_width()
            .height(26.0)
            .padding_xy(9.0, 0.0)
            .gap(16.0)
            .align(Align::Center)
            .radius(6.0)
            .hover(move |s| s.fill(w.press))
            .pressed(move |s| s.fill(w.press).opacity(0.8))
            .animate(motion::SNAPPY)
            .role(Role::MenuItem)
            .label(title.clone())
            .focusable()
            .on_press(on_press)
            .child(text(title).font_size(13.0).weight(500.0).grow());
        if let Some(hint) = shortcut {
            row = row.description(hint).child(text(hint).font_size(12.0).ink(Ink::Faint));
        }
        self.last_item = Some(self.rows.len());
        self.rows.push(row);
        self
    }

    /// The last item is a choice: selected, with a check at its end when
    /// `on`.
    pub fn checked(mut self, on: bool) -> Self {
        if let Some(at) = self.last_item {
            let row = std::mem::replace(&mut self.rows[at], el());
            let row = row.selected(on);
            self.rows[at] = if on { row.child(crate::chrome::mark(crate::chrome::Glyph::Check, 10.0, Ink::Quiet)) } else { row };
        }
        self
    }

    /// As wide as what holds it, instead of 220: a menu hung edge to edge
    /// under the row that opens it.
    pub fn anchor_width(mut self) -> Self {
        self.wide = true;
        self
    }

    /// A line between the items before and after.
    pub fn separator(mut self) -> Self {
        self.last_item = None;
        let rule = if self.theme.dark { Paint::white(0.10) } else { Paint::black(0.10) };
        self.rows.push(row().fill_width().padding_xy(9.0, 4.0).child(el().fill_width().height(1.0).role(Role::Separator).hairline_sides([true, false, false, false], rule)));
        self
    }
}

impl From<Menu> for El {
    fn from(m: Menu) -> El {
        let el = column();
        let el = if m.wide { el.fill_width() } else { el.width(220.0) };
        el
            .padding(5.0)
            .radius(11.0)
            .squircle()
            .material(&m.theme, Material::Regular)
            .elevation(&m.theme, 3)
            .role(Role::Menu)
            .children(m.rows)
    }
}

/// A tooltip: one short line on a space-tinted opaque pill capsule with crisp
/// rim and elevation, optionally paired with sculpted shortcut keycap badges
/// (e.g. `tooltip_with_keys(cx, "Archive this tab", &["⌘", "W"])`).
pub fn tooltip(cx: &impl Themed, line: impl Into<String>) -> El {
    tooltip_with_keys(cx, line, &[])
}

/// A stylized pill tooltip with keyboard shortcut keycap badges beside `line`.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::tooltip_with_keys;
///
/// fn hint(cx: &mut Cx) -> El {
///     tooltip_with_keys(cx, "Archive this tab", &["⌘", "W"])
/// }
/// ```
pub fn tooltip_with_keys(cx: &impl Themed, line: impl Into<String>, keys: &[&str]) -> El {
    let theme = cx.kit_theme();
    let line = line.into();
    let hue = theme.seed().h_deg;
    let fill = if theme.dark {
        Oklch::new(0.25, 0.042, hue)
    } else {
        Oklch::new(0.985, 0.008, hue)
    };
    let rim = if theme.dark { Paint::white(0.18) } else { Paint::black(0.12) };
    let pad_end = if keys.is_empty() { 11.0 } else { 6.0 };
    let mut chip = row()
        .height(28.0)
        .padding_sides([11.0, 0.0, pad_end, 0.0])
        .gap(7.0)
        .align(Align::Center)
        .radius(14.0)
        .squircle()
        .fill(Paint::Raw(fill, 0.96))
        .hairline(rim)
        .border_place(BorderPlace::Inside)
        .elevation(theme, 3)
        .enter(|s| s.opacity(0.0).scale(0.96))
        .animate_look(motion::SNAPPY)
        .role(Role::Tooltip)
        .label(line.clone())
        .child(text(line).font_size(12.0).weight(500.0).ink(Ink::Primary));
    if !keys.is_empty() {
        let cap_fill = if theme.dark {
            Paint::Raw(Oklch::new(0.84, 0.055, hue), 0.92)
        } else {
            Paint::Raw(Oklch::new(0.91, 0.014, hue), 1.0)
        };
        let cap_rim = if theme.dark { Paint::white(0.45) } else { Paint::black(0.10) };
        let mut caps = row().gap(3.0).align(Align::Center);
        for key in keys {
            caps = caps.child(
                row()
                    .min_width(19.0)
                    .height(19.0)
                    .padding_xy(5.0, 0.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .radius(5.0)
                    .squircle()
                    .fill(cap_fill.clone())
                    .hairline(cap_rim.clone())
                    .border_place(BorderPlace::Inside)
                    .child(text((*key).to_string()).font_size(11.0).weight(600.0).ink(Ink::Primary)),
            );
        }
        chip = chip.child(caps);
    }
    chip
}

/// A toast: a title, an optional detail line and an optional action, on
/// glass that floats well above everything (elevation 4).
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn saved(cx: &mut Cx) -> El {
///     toast(cx, "Moved to Garden", Some("After the rain"))
/// }
/// ```
pub fn toast(cx: &impl Themed, title: impl Into<String>, detail: Option<&str>) -> El {
    let theme = cx.kit_theme();
    let title = title.into();
    let mut words = column().gap(2.0).grow().child(text(title.clone()).font_size(13.0).weight(600.0));
    if let Some(detail) = detail {
        words = words.child(text(detail).font_size(12.0).ink(Ink::Quiet));
    }
    row()
        .width(320.0)
        .padding_xy(14.0, 11.0)
        .gap(12.0)
        .align(Align::Center)
        .radius(14.0)
        .squircle()
        .material(theme, Material::Regular)
        .elevation(theme, 4)
        .role(Role::Status)
        .label(title)
        .child(words)
}

/// A badge: a short count or word on a small accent-washed capsule.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn news(cx: &mut Cx) -> El {
///     row().gap(8.0).children([badge(cx, "New"), badge(cx, "12"), badge(cx, "Nightly")])
/// }
/// ```
pub fn badge(cx: &impl Themed, word: impl Into<String>) -> El {
    let theme = cx.kit_theme();
    let word = word.into();
    row()
        .height(18.0)
        .padding_xy(6.5, 0.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .radius(9.0)
        .fill(Paint::Raw(theme.accent, if theme.dark { 0.30 } else { 0.18 }))
        .hairline(Paint::Raw(theme.accent, 0.35))
        .border_place(BorderPlace::Inside)
        .label(word.clone())
        .child(text(word).font_size(11.0).weight(650.0).ink(Ink::Primary))
}

/// A progress bar, `fraction` (0..1) done: a flat track with a hairline and
/// an accent fill that springs to its new length.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn download(cx: &mut Cx) -> El {
///     let done = cx.state("done", || 0.3f32);
///     let bar = progress(cx, "Download", done.get(cx));
///     column().width(280.0).gap(18.0).align(Align::Center)
///         .child(row().fill_width().child(bar.fill_width()))
///         .child(button(cx, "Get some more").on_press(move |act| done.update(act, |d| {
///             *d = if *d > 0.95 { 0.1 } else { *d + 0.2 };
///         })))
/// }
/// ```
pub fn progress(cx: &impl Themed, label: impl Into<String>, fraction: f32) -> El {
    let w = wash(cx.kit_theme());
    let fraction = fraction.clamp(0.0, 1.0);
    row()
        .fill_width()
        .height(6.0)
        .radius(3.0)
        .fill(w.rest)
        .hairline(w.rim)
        .border_place(BorderPlace::Inside)
        .clip()
        .role(Role::ProgressBar)
        .label(label)
        .range(fraction as f64, 0.0, 1.0)
        .value(format!("{}%", (fraction * 100.0).round()))
        .child(el().key("done").width_pct(fraction * 100.0).fill_height().radius(3.0).fill(Tok::Accent).animate(motion::SMOOTH))
}

/// How long the spinner takes for a turn.
pub const SPINNER_PERIOD: f32 = 0.9;

/// A spinner: eight dots around a circle, one brightest with a fading tail
/// behind it, turning once every [`SPINNER_PERIOD`]. Core turns it from the
/// host clock at paint time (a `Cycle`): the view is not rebuilt for it.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn waiting(cx: &mut Cx) -> El {
///     let words = text("Looking for the other boot").ink(Ink::Quiet);
///     row().gap(12.0).align(Align::Center).child(spinner(cx)).child(words)
/// }
/// ```
pub fn spinner(cx: &impl Themed) -> El {
    spinner_sized(cx.kit_theme().dark, 18.0)
}

/// The spinner at `size` points across (dots scale with it).
pub(crate) fn spinner_sized(dark: bool, size: f32) -> El {
    let dot = (size / 6.0).max(2.0);
    let mut s = stack().size(size, size).role(Role::ProgressBar).label("Loading").cycle(Cycle::Spin { period: SPINNER_PERIOD });
    for i in 0..8 {
        let angle = i as f32 / 8.0 * std::f32::consts::TAU;
        let r = size / 2.0 - dot / 2.0 - 0.5;
        let (x, y) = (size / 2.0 + r * angle.sin() - dot / 2.0, size / 2.0 - r * angle.cos() - dot / 2.0);
        // Dot 0 (at the top) leads; the tail runs counter-clockwise from it.
        let behind = (8 - i) % 8;
        let alpha = 0.18 + 0.82 * (1.0 - behind as f32 / 8.0).powf(2.0);
        let ink = if dark { Paint::white(alpha) } else { Paint::black(alpha * 0.85) };
        s = s.child(el().size(dot, dot).offset(x, y).radius(dot / 2.0).fill(ink));
    }
    s
}

/// A vertical scrollbar for content `visible` (fraction of it on screen)
/// scrolled to `position` (0 top, 1 bottom): a thin thumb in a clear track
/// that widens under the pointer.
pub fn scroll_thumb(cx: &impl Themed, visible: f32, position: f32) -> El {
    let dark = cx.kit_theme().dark;
    let visible = visible.clamp(0.05, 1.0);
    let before = (1.0 - visible) * position.clamp(0.0, 1.0);
    let thumb = if dark { Paint::white(0.32) } else { Paint::black(0.28) };
    let thumb_hover = if dark { Paint::white(0.48) } else { Paint::black(0.42) };
    // The scroll area itself reports its offset and scrolls on request.
    column()
        .decorative()
        .width(11.0)
        .fill_height()
        .padding_xy(2.5, 2.0)
        .align(Align::End)
        .child(el().height_pct(before * 100.0))
        .child(
            el().key("thumb")
                .width(6.0)
                .height_pct(visible * 100.0)
                .radius(3.0)
                .fill(thumb)
                .origin(1.0, 0.5)
                .hover(move |s| s.scale_xy(8.0 / 6.0, 1.0).fill(thumb_hover))
                .animate(motion::SNAPPY)
                .label("Scroll position"),
        )
}
