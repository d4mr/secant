//! The context menu: items with an optional glyph, check and shortcut,
//! separators, and submenus that open beside their item on hover or with
//! the Right arrow.

use std::rc::Rc;

use secant::layer::{Along, Side};
use secant::prelude::*;
use secant::theme::Theme;

use super::{Glyph, mark};
use crate::finish::wash;
use crate::behave::{Popup, Roving};
use crate::{Kit, Material};

type Handler = Rc<dyn Fn(&mut Act)>;

enum Entry {
    Item { title: String, glyph: Option<Glyph>, icon: Option<Bitmap>, shortcut: Option<String>, checked: Option<bool>, enabled: bool, on_press: Option<Handler> },
    Separator,
    Submenu { title: String, glyph: Option<Glyph>, menu: ContextMenu },
}

/// A context menu named `name` in the current scope (which of its
/// submenus is open is kept under that name). Items are added in order;
/// `.glyph`, `.shortcut`, `.checked` and `.enabled` apply to the item just
/// added. Escape, a press outside it and choosing an item (in it or in a
/// submenu, after the item's own handler) call `on_dismiss`, which should
/// close it.
pub struct ContextMenu {
    theme: Theme,
    name: String,
    open: Option<State<Option<usize>>>,
    open_now: Option<usize>,
    entries: Vec<Entry>,
    width: f32,
    track_release: bool,
    tip: Option<f32>,
    at: Option<(f32, f32)>,
    on_dismiss: Option<Handler>,
    /// A submenu's: what choosing an item in it closes (the root menu).
    chosen: Option<Handler>,
}

pub fn context_menu(cx: &mut Cx, name: &str) -> ContextMenu {
    let open = cx.component("context-menu", |cx| cx.state(name, || None::<usize>));
    let open_now = open.get(cx);
    ContextMenu { theme: cx.theme().clone(), name: name.to_string(), open: Some(open), open_now, entries: Vec::new(), width: 240.0, track_release: false, tip: None, at: None, on_dismiss: None, chosen: None }
}

impl ContextMenu {
    pub fn item(mut self, title: impl Into<String>, on_press: impl Fn(&mut Act) + 'static) -> Self {
        self.entries.push(Entry::Item { title: title.into(), glyph: None, icon: None, shortcut: None, checked: None, enabled: true, on_press: Some(Rc::new(on_press)) });
        self
    }

    /// Display a bitmap instead of the last item's fallback glyph.
    pub fn icon(mut self, bitmap: &Bitmap) -> Self {
        if let Some(Entry::Item { icon, .. }) = self.entries.last_mut() {
            *icon = Some(bitmap.clone());
        }
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// A menu opened during a primary press can select on release over
    /// a row, even when the press began on the button that opened it.
    pub fn track_release(mut self) -> Self {
        self.track_release = true;
        self
    }

    pub fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }

    /// A submenu: built with another `context_menu(cx, ..)` (its own name).
    pub fn submenu(mut self, title: impl Into<String>, menu: ContextMenu) -> Self {
        self.entries.push(Entry::Submenu { title: title.into(), glyph: None, menu });
        self
    }

    /// The last item's glyph.
    pub fn glyph(mut self, which: Glyph) -> Self {
        match self.entries.last_mut() {
            Some(Entry::Item { glyph, .. } | Entry::Submenu { glyph, .. }) => *glyph = Some(which),
            _ => {}
        }
        self
    }

    /// The last item's shortcut hint ("⌘C").
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        if let Some(Entry::Item { shortcut, .. }) = self.entries.last_mut() {
            *shortcut = Some(keys.into());
        }
        self
    }

    /// The last item shows a check mark when `on` (and a space for one
    /// when not).
    pub fn checked(mut self, on: bool) -> Self {
        if let Some(Entry::Item { checked, .. }) = self.entries.last_mut() {
            *checked = Some(on);
        }
        self
    }

    /// The last item can be chosen (true by default).
    pub fn enabled(mut self, on: bool) -> Self {
        if let Some(Entry::Item { enabled, .. }) = self.entries.last_mut() {
            *enabled = on;
        }
        self
    }

    pub const TIP_HEIGHT: f32 = super::site::BEAK_H;

    /// Point the menu at a toolbar button, measured from the menu's left.
    pub fn tip(mut self, x: f32) -> Self {
        self.tip = Some(x);
        self
    }

    /// Place the menu on the surface with its top-left here (where the
    /// pointer was): it becomes a menu layer over everything.
    pub fn at(mut self, x: f32, y: f32) -> Self {
        self.at = Some((x, y));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// The key of the row for entry `i`: by place, never by title, so two
    /// items with one title are two stops for the arrows.
    fn key_of(name: &str, i: usize) -> String {
        format!("{name}-item-{i}")
    }

    /// The keys the arrows stop at, in order: enabled items and submenus.
    fn stops(&self) -> Vec<String> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                Entry::Item { enabled: true, .. } | Entry::Submenu { .. } => Some(Self::key_of(&self.name, i)),
                _ => None,
            })
            .collect()
    }
}

impl From<ContextMenu> for El {
    fn from(m: ContextMenu) -> El {
        let t = m.theme.clone();
        let w = wash(&t);
        let rule = if t.dark { Paint::white(0.10) } else { Paint::black(0.10) };
        let stops = Rc::new(m.stops());
        let name = m.name.clone();
        let open = m.open.expect("made by context_menu");
        let open_now = m.open_now;
        // Choosing an item closes the whole menu, as a menu does.
        let done = m.chosen.clone().or_else(|| m.on_dismiss.clone());
        let checks = m.entries.iter().any(|e| matches!(e, Entry::Item { checked: Some(_), .. }));
        let glyphs = m.entries.iter().any(|e| matches!(e, Entry::Item { icon: Some(_), .. } | Entry::Item { glyph: Some(_), .. } | Entry::Submenu { glyph: Some(_), .. }));
        let mut rows = Vec::new();
        for (i, entry) in m.entries.into_iter().enumerate() {
            match entry {
                Entry::Separator => rows.push(
                    row().fill_width().padding_xy(9.0, 4.0).child(el().fill_width().height(1.0).role(Role::Separator).hairline_sides([true, false, false, false], rule)),
                ),
                Entry::Item { title, glyph, icon, shortcut, checked, enabled, on_press } => {
                    let me = ContextMenu::key_of(&name, i);
                    let mut line = item_row(w.press, &me, &title, (glyph, icon), glyphs, checks, checked == Some(true))
                        .on_hover(move |act, inside| {
                            if inside {
                                open.set(act, None);
                            }
                        });
                    if let Some(keys) = shortcut {
                        line = line.description(keys.clone()).child(text(keys).font_size(12.0).ink(Ink::Faint));
                    }
                    if let Some(on) = checked {
                        line = line.selected(on);
                    }
                    if enabled {
                        let done = done.clone();
                        let choose = move |act: &mut Act| {
                            if let Some(press) = &on_press {
                                press(act);
                            }
                            if let Some(done) = &done {
                                done(act);
                            }
                        };
                        if m.track_release {
                            let choose = Rc::new(choose);
                            let release = choose.clone();
                            line = line
                                .on_pointer_up(move |act, p| {
                                    if p.button == Button::Primary {
                                        release(act);
                                    }
                                })
                                .on_press(move |act| {
                                    if !act.by_pointer() {
                                        choose(act);
                                    }
                                });
                        } else {
                            line = line.on_press(choose);
                        }
                        let stops = stops.clone();
                        line = line.on_key(move |act, press| Roving::MENU.focus(act, &press, &stops, &me, |_, _| {}));
                    } else {
                        line = line.disabled(true).opacity(0.45);
                    }
                    rows.push(line);
                }
                Entry::Submenu { title, glyph, mut menu } => {
                    menu.chosen = menu.chosen.or_else(|| done.clone());
                    let first = menu.stops().first().cloned();
                    let is_open = open_now == Some(i);
                    let me = ContextMenu::key_of(&name, i);
                    let mut line = item_row(w.press, &me, &title, (glyph, None), glyphs, checks, false)
                        .expanded(is_open)
                        .on_hover(move |act, inside| {
                            if inside {
                                open.set(act, Some(i));
                            }
                        })
                        .on_press(move |act| open.set(act, Some(i)))
                        .on_key({
                            let (stops, me) = (stops.clone(), me.clone());
                            move |act, press| {
                                if press.key == Key::Right && press.modifiers.is_empty() {
                                    act.at_once();
                                    open.set(act, Some(i));
                                    if let Some(first) = &first {
                                        act.focus_key(first);
                                    }
                                    return Handled::Yes;
                                }
                                // Walking off it closes its submenu.
                                Roving::MENU.focus(act, &press, &stops, &me, |act, _| open.set(act, None))
                            }
                        })
                        .child(mark(Glyph::ChevronRight, 11.0, Ink::Faint));
                    if is_open {
                        let parent = me.clone();
                        let side = El::from(menu)
                            .layer(Place::Anchored { side: Side::Right, along: Along::Start, gap: 4.0 })
                            .offset(0.0, -5.0)
                            .on_key(move |act, press| {
                                if press.key == Key::Left && press.modifiers.is_empty() {
                                    act.at_once();
                                    open.set(act, None);
                                    act.focus_key(&parent);
                                    Handled::Yes
                                } else {
                                    Handled::No
                                }
                            });
                        line = line.child(side);
                    }
                    rows.push(line);
                }
            }
        }
        let panel = column().width(m.width).padding(5.0).children(rows);
        let mut el = if m.tip.is_some() {
            super::site::pointed_panel(&t, m.width, m.tip, false, panel)
        } else {
            panel.radius(11.0).squircle().material(&t, Material::Thick).floating(&t, 3)
        }.key(name).role(Role::Menu);
        if let Some((x, y)) = m.at {
            el = el.layer(Place::Surface).left(x).top(y);
        }
        Popup::MENU.wrap(el, m.on_dismiss)
    }
}

/// An item's row: a check column (when any item has one), a glyph column
/// (when any has one), the title, then what the caller adds.
fn item_row(highlight: Paint, key: &str, title: &str, (glyph, icon): (Option<Glyph>, Option<Bitmap>), glyphs: bool, checks: bool, checked: bool) -> El {
    let mut line = row()
        .key(key.to_string())
        .fill_width()
        .height(28.0)
        .padding_xy(8.0, 0.0)
        .gap(8.0)
        .align(Align::Center)
        .radius(6.0)
        .hover(move |s| s.fill(highlight))
        .focused(move |s| s.fill(highlight))
        .pressed(move |s| s.fill(highlight).opacity(0.85))
        .animate(motion::SNAPPY)
        .role(Role::MenuItem)
        .label(title.to_string())
        .focusable()
        .focus_ring(false);
    if checks {
        line = line.child(row().size(14.0, 14.0).child(if checked { mark(Glyph::Check, 14.0, Ink::Primary) } else { el().decorative() }));
    }
    if glyphs {
        let visual = icon.map(|bitmap| image(&bitmap).size(16.0, 16.0).fit(Fit::Contain).radius(3.0).decorative())
            .or_else(|| glyph.map(|g| mark(g, 16.0, Ink::Quiet)));
        line = line.child(row().size(16.0, 16.0).children(visual));
    }
    line.child(text(title.to_string()).font_size(13.0).weight(500.0).truncate().grow())
}
