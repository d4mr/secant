//! The sidebar's rows: tabs, folders, section headers, the New Tab row, the
//! space's name and the space switcher.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::Id;
use secant::prelude::*;
use secant::theme::Theme;

use std::any::Any;

use super::press::{FocusableIf, Press, Slots, press_methods, slots};
use super::spaces::space_icon_el;
use super::{Glaze, Glyph, SpaceIcon, candy_rim, contact_shadow, glaze, identity_mark, loader, mark};
use crate::Themed;

type Handler = Rc<dyn Fn(&mut Act)>;

use super::spacing::{DISCLOSURE, HEADER_HEIGHT, ICON, ICON_GAP, INDENT, ROW_GAP, ROW_HEIGHT, ROW_LEAD, ROW_TRAIL, SECTION_GAP, STEP};

/// A row's corner radius.
const ROW_RADIUS: f32 = 8.5;
/// A row title's size.
pub(crate) const TITLE_SIZE: f32 = 12.0;
/// Over how many points a title too long for its row fades out.
pub(crate) const TITLE_FADE: f32 = 28.0;
/// A tab title's fade at rest, and with its close button showing over it.
const TAB_FADE: f32 = 20.0;
const TAB_FADE_HOVER: f32 = 16.0;
/// How far before its box a tab's title is gone while the close button
/// floats over it: the row's trailing inset and the 20-point button, which
/// leaves the title's fade ending 4 points before the button.
const CLOSE_CLEARANCE: f32 = ROW_TRAIL + 20.0;

/// What a tab is doing with sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Audio {
    #[default]
    Silent,
    Playing,
    Muted,
}

impl Audio {
    fn glyph(self) -> Option<Glyph> {
        match self {
            Audio::Silent => None,
            Audio::Playing => Some(Glyph::Speaker),
            Audio::Muted => Some(Glyph::SpeakerMuted),
        }
    }

    fn says(self) -> Option<&'static str> {
        match self {
            Audio::Silent => None,
            Audio::Playing => Some("Playing audio"),
            Audio::Muted => Some("Muted"),
        }
    }
}

/// A row in the frame: clear at rest, washed under the pointer, a lit card
/// when selected. The hover group `group` lets trailing buttons show on
/// hover.
pub(crate) fn frame_row(theme: &Theme, g: Glaze, selected: bool, group: &str) -> El {
    let base = row()
        .fill_width()
        .height(ROW_HEIGHT)
        .padding_sides([ROW_LEAD, 0.0, ROW_TRAIL, 0.0])
        .gap(ICON_GAP)
        .align(Align::Center)
        .radius(ROW_RADIUS)
        .squircle()
        .border_place(BorderPlace::Inside)
        .group(group)
        .cursor(Cursor::Pointer);
    let base = if selected {
        // Selected: the active plate, with a favorite tile's top-lit
        // rim and contact shadow, so the two read as one family.
        base.fill(g.row_selected).hairline(candy_rim(theme)).shadows([contact_shadow(g)])
    } else {
        let clear = Shadow::drop(1.0, 2.0).paint(Paint::Clear);
        base.fill(Paint::Clear)
            .hairline(Paint::Clear)
            .shadows([clear])
            .hover(move |s| s.fill(g.row_hover))
    };
    // Selecting a live tab rebuilds it on the down. Keep the same press
    // across that change, including when pressing the active tab again.
    base.press_scale(0.98).pressed(move |s| s.fill(g.tile))
}

/// When a row's small button acts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonOn {
    /// On release, like any button.
    Release,
    /// As the button goes down, keeping the press from the row around it
    /// (which selects on the down). The down is taken, the release left to
    /// the host.
    Down,
}

/// A small square button at the end of a row (close, mute), in the Tab
/// walk when its row is.
pub(crate) fn row_button(g: Glaze, which: Glyph, label: String, focusable: bool, on: ButtonOn, on_press: Handler) -> El {
    let el = row()
        .size(20.0, 20.0)
        .radius(5.0)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .fill(Paint::Clear)
        .hover(move |s| s.fill(g.row_hover))
        .pressed(|s| s.fill(Tok::Press))
        .press_scale(0.94)
        .role(Role::Button)
        .label(label)
        .cursor(Cursor::Pointer)
        .child(mark(which, 12.0, Ink::Quiet));
    // From the keyboard or assistive technology it is a press either way;
    // a pointer's press, going down, never reaches `on_press`.
    let el = match on {
        ButtonOn::Down => {
            let down = on_press.clone();
            el.on_press_down(move |act| down(act))
        }
        ButtonOn::Release => el,
    }
    .on_press(move |act| on_press(act));
    el.focusable_if(focusable)
}

/// The hover group a tab row names, for its trailing control.
const TAB_ROW: &str = "kit-tab-row";
/// The hover group a split header's disclosure pill names, for its own plate
/// and ink lift.
const DISCLOSURE_PILL: &str = "kit-disclosure-pill";

/// What the control at the end of a tab row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowEnd {
    /// "Close {name}", an X: an open tab.
    Close,
    /// "Unload {name}", a minus: a saved tab that is loaded.
    Unload,
    /// "Remove {name}", an X: a saved tab that is not loaded.
    Remove,
    /// "Unsplit {name}", a split glyph: a split folder header's hover-only
    /// separate control.
    Unsplit,
}

impl RowEnd {
    fn glyph(self) -> Glyph {
        match self {
            RowEnd::Unload => Glyph::Minus,
            RowEnd::Close | RowEnd::Remove => Glyph::Close,
            RowEnd::Unsplit => Glyph::Split,
        }
    }

    fn verb(self) -> &'static str {
        match self {
            RowEnd::Close => "Close",
            RowEnd::Unload => "Unload",
            RowEnd::Remove => "Remove",
            RowEnd::Unsplit => "Unsplit",
        }
    }
}

/// A tab in the sidebar: its favicon (a spinner while it loads), its title
/// fading out when it is too long, the sound it plays (a button that mutes
/// it), and a control at the end (close, unload or remove) that shows
/// while the pointer is on the row and always on the selected one. A
/// pinned tab has none.
///
/// Its controls are named from the tab's name (its title unless
/// [`TabRow::name`] says otherwise): "Mute {name}", "Unmute {name}",
/// "Close {name}", "Unload {name}", "Remove {name}"; they act as the
/// button goes down, and the row does not hear that press. It is not in the
/// Tab walk unless [`focusable`](TabRow::focusable), but a press on it (a
/// secondary one too) focuses it; presses act on release unless
/// [`press_on`](TabRow::press_on) says [`Down`](super::PressOn::Down).
pub struct TabRow {
    theme: Theme,
    title: String,
    name: Option<String>,
    favicon: Option<Bitmap>,
    icon: Option<SpaceIcon>,
    count: Option<usize>,
    selected: bool,
    multi_selected: bool,
    loading: bool,
    in_other_window: bool,
    pinned: bool,
    renaming: bool,
    folder_look: Option<bool>,
    audio: Audio,
    indent: u8,
    key: Option<Id>,
    end: Option<(RowEnd, Handler)>,
    on_audio: Option<Handler>,
    on_disclose: Option<Handler>,
    on_title_double_click: Option<super::press::PressHandler>,
    press: Press,
    partner: Option<super::drag::GhostPartner>,
}

pub fn tab_row(cx: &impl Themed, title: impl Into<String>) -> TabRow {
    TabRow {
        theme: cx.kit_theme().clone(),
        title: title.into(),
        name: None,
        favicon: None,
        icon: None,
        count: None,
        selected: false,
        multi_selected: false,
        loading: false,
        in_other_window: false,
        pinned: false,
        renaming: false,
        folder_look: None,
        audio: Audio::Silent,
        indent: 0,
        key: None,
        end: None,
        on_audio: None,
        on_disclose: None,
        on_title_double_click: None,
        press: Press { press_focus: true, ..Press::new(false) },
        partner: None,
    }
}

impl TabRow {
    /// This row is one half of a split tile `full_width` wide, its left
    /// edge `offset` from the tile's, the other half showing `title` and
    /// `favicon`: dragged, its ghost is the whole tile (both halves on one
    /// card, the accent rail between them).
    pub fn split_partner(mut self, title: impl Into<String>, favicon: Option<&Bitmap>, full_width: f32, offset: f32) -> Self {
        self.partner = Some(super::drag::GhostPartner { title: title.into(), favicon: favicon.cloned(), full_width, grabbed_offset: offset });
        self
    }

    press_methods!();

    /// Called on primary press, before a drag can arm.
    pub fn on_down(mut self, handler: impl Fn(&mut Act, Modifiers) + 'static) -> Self {
        self.press.down = Some(Rc::new(handler));
        self
    }

    /// What its controls' labels call it, in place of its title.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn favicon(mut self, favicon: &Bitmap) -> Self {
        self.favicon = Some(favicon.clone());
        self
    }

    /// A user-chosen icon (an emoji or a Phosphor name) in the favicon's
    /// place: a row that stands for a group the user named, such as a saved
    /// split.
    pub fn icon(mut self, icon: SpaceIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A quiet count after the title: how many tabs the row stands for (a
    /// saved split's "2"). Part of the row's description, not its name.
    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Highlights membership in a multi-selection independently of the active tab.
    pub fn multi_selected(mut self, selected: bool) -> Self {
        self.multi_selected = selected;
        self
    }

    /// Loading: the favicon turns into a spinner.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Currently active in another window: shows a quiet overlapping-window
    /// indicator at the trailing edge of the row.
    pub fn in_other_window(mut self, in_other_window: bool) -> Self {
        self.in_other_window = in_other_window;
        self
    }

    /// Pinned: no control at the end.
    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Inline rename active: visually hide the static title and trailing
    /// controls so the rename field sits cleanly in their place without
    /// altering accessibility names.
    pub fn renaming(mut self, renaming: bool) -> Self {
        self.renaming = renaming;
        self
    }

    /// Give this row folder-header typography, sky-blue tinted icon, and a
    /// rotating disclosure chevron (`open`). Used for collapsible split-tab
    /// folders so they share the exact visual language of regular folders.
    pub fn folder_look(mut self, open: bool) -> Self {
        self.folder_look = Some(open);
        self
    }

    /// Sound: a speaker button after the title; pressing it calls
    /// [`TabRow::on_audio`].
    pub fn audio(mut self, audio: Audio) -> Self {
        self.audio = audio;
        self
    }

    /// Nesting depth, in a folder (0 at the top).
    pub fn indent(mut self, levels: u8) -> Self {
        self.indent = levels;
        self
    }

    /// Key the row (its tab's id) so it keeps its springs and focus as the
    /// list changes.
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// An X that closes the tab ("Close {name}").
    pub fn on_close(self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.end(RowEnd::Close, handler)
    }

    /// The control at the end: what it does, and the handler.
    pub fn end(mut self, end: RowEnd, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.end = Some((end, Rc::new(handler)));
        self
    }

    /// The speaker button was pressed (mute or unmute).
    pub fn on_audio(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_audio = Some(Rc::new(handler));
        self
    }

    /// Make the trailing count + disclosure chevron a dedicated toggle button
    /// that acts on press-down without activating or dragging the row.
    pub fn on_disclose(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_disclose = Some(Rc::new(handler));
        self
    }

    /// Primary double-click on the title text itself (never the leading icon,
    /// trailing disclosure pill, or empty space after a short title).
    pub fn on_title_double_click(mut self, handler: impl Fn(&mut Act, Modifiers) + 'static) -> Self {
        self.on_title_double_click = Some(Rc::new(handler));
        self
    }
}

impl From<TabRow> for El {
    fn from(mut t: TabRow) -> El {
        let g = glaze(&t.theme);
        let name = t.name.clone().unwrap_or_else(|| t.title.clone());
        let has_disclose_pill = t.folder_look.is_some() && t.on_disclose.is_some();
        let mut el = frame_row(&t.theme, g, t.selected, TAB_ROW)
            .padding_sides([ROW_LEAD + INDENT * t.indent as f32, 0.0, if has_disclose_pill { 0.0 } else { ROW_TRAIL }, 0.0])
            .role(Role::Tab)
            .label(t.title.clone())
            .selected(t.selected || t.multi_selected);
        if t.multi_selected && !t.selected {
            el = el.fill(g.row_press).hairline(g.row_hover);
        }
        let counted = t.count.map(|n| format!("{n} tabs"));
        let says: Vec<&str> = [
            t.pinned.then_some("Pinned"),
            t.loading.then_some("Loading"),
            t.in_other_window.then_some("Active in another window"),
            t.audio.says(),
            counted.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !says.is_empty() {
            el = el.description(says.join(", "));
        }
        if let Some(key) = t.key {
            el = el.key(key);
        }
        let folder_icon_tint: Paint = if t.folder_look.is_some() {
            Paint::Raw(Oklch::new(if t.theme.dark { 0.72 } else { 0.58 }, 0.16, 240.0), 1.0)
        } else {
            Paint::Ink(Ink::Quiet)
        };
        el = el.child(if t.loading {
            row().key("favicon").size(ICON, ICON).align(Align::Center).justify(Justify::Center).child(loader(15.0))
        } else if let Some(icon) = &t.icon {
            row().key("favicon").size(ICON, ICON).align(Align::Center).justify(Justify::Center).child(space_icon_el(icon, ICON, folder_icon_tint))
        } else if let Some(favicon) = &t.favicon {
            image(favicon).key("favicon").size(ICON, ICON).radius(4.0).squircle().decorative()
        } else {
            row().key("favicon").size(ICON, ICON).align(Align::Center).justify(Justify::Center).child(mark(Glyph::Globe, ICON, Ink::Faint))
        });
        // One weight in both states, so selecting a tab never moves its
        // title's letters.
        let (title_weight, title_ink) = match t.folder_look {
            Some(open) => (600.0, if t.selected || open { Ink::Primary } else { Ink::Quiet }),
            None => (500.0, if t.selected { Ink::Primary } else { Ink::Quiet }),
        };
        // A trailing button that floats over the title's end on hover. On split
        // folder headers (`folder_look`) the end control is ALWAYS hover-only
        // (Today and Saved alike), floating immediately left of the disclosure
        // pill without ever hiding the count or chevron.
        let show_other_window = t.in_other_window && !t.renaming;
        let end_hover_only = t.folder_look.is_some() || matches!(t.end, Some((RowEnd::Unsplit, _)));
        let floats = !t.renaming && !t.pinned && t.end.is_some() && t.audio.glyph().is_none() && (!t.selected || end_hover_only);
        let fade_inset = if has_disclose_pill { 22.0 } else { CLOSE_CLEARANCE };
        let mut title = text(t.title.clone()).key("title-text").font_size(TITLE_SIZE).weight(title_weight).ink(title_ink);
        if show_other_window && floats {
            // Reserve room for the resting other-window indicator, which swaps smoothly
            // with the hover close/unload control on pointer hover.
            title = title.fade_end_inset(TAB_FADE_HOVER, fade_inset);
        } else {
            title = title.fade_end(TAB_FADE);
            if !t.renaming && floats {
                title = title.group_hover(TAB_ROW, move |s| s.fade_end_inset(TAB_FADE_HOVER, fade_inset));
            }
        }
        if t.renaming {
            title = title.opacity(0.0);
        }

        // Build the trailing end action holder now so when it floats it can sit
        // right-aligned inside the growing title slot (directly left of any
        // disclosure pill, or at the row's trailing inset when there is none).
        let tiles = !matches!(t.end, Some((RowEnd::Unload | RowEnd::Remove | RowEnd::Unsplit, _)));
        let end_holder = if let (Some((end, handler)), false) = (t.end, t.pinned) {
            let tip_theme = t.theme.clone();
            let (tip_label, tip_keys): (&'static str, &'static [&'static str]) = match end {
                RowEnd::Close => ("Archive this tab", &["⌘", "W"]),
                RowEnd::Unload => ("Unload tab", &["⌘", "W"]),
                RowEnd::Remove => ("Remove pin", &[]),
                RowEnd::Unsplit => ("Separate tabs", &[]),
            };
            let mut button = row_button(g, end.glyph(), format!("{} {name}", end.verb()), false, ButtonOn::Down, handler)
                .tooltip(move || crate::tooltip_with_keys(&tip_theme, tip_label, tip_keys).layer(Place::TOOLTIP));
            if end_hover_only {
                button = button.press_keeps_focus();
                if let Some(menu) = &t.press.menu {
                    let menu = menu.clone();
                    button = button
                        .on_context_menu(move |act, pointer| {
                            act.stop();
                            menu(act, pointer);
                        })
                        .menu_press(secant::MenuPress::TakenDown);
                }
            }
            let steady_shown = t.selected && !end_hover_only && !t.renaming;
            let mut holder = row().key("close").align(Align::Center).opacity(if steady_shown { 1.0 } else { 0.0 }).child(button);
            if t.renaming {
                holder = holder.pass_through();
            } else if !steady_shown {
                holder = holder.group_hover(TAB_ROW, |s| s.opacity(1.0));
                if t.audio.glyph().is_none() {
                    holder = holder.right(0.0).top(0.0).bottom(0.0);
                }
            }
            Some((holder, !steady_shown && t.audio.glyph().is_none() && !t.renaming))
        } else {
            None
        };

        // Wrap the full-width `title` in a clipped growing slot so `fade_end` /
        // `fade_end_inset` always measure from the slot's right edge (never
        // prematurely fading short titles on hover). When `on_title_double_click`
        // is wired, an invisible text-sized overlay strip (`title-hit`, clipped
        // to the slot and placed beneath any floating hover action) scopes
        // double-click rename strictly to the painted text (+ 6pt).
        let mut title_slot = row().key("title-slot").grow().fill_height().clip().align(Align::Center).child(title.grow());
        if let Some(dbl) = t.on_title_double_click {
            let title_hit = row()
                .key("title-hit")
                .left(0.0)
                .top(0.0)
                .bottom(0.0)
                .padding_sides([0.0, 0.0, 6.0, 0.0])
                .align(Align::Center)
                .child(text(t.title.clone()).font_size(TITLE_SIZE).weight(title_weight).opacity(0.0).decorative())
                .on_pointer_down(move |act, p| {
                    if p.button == Button::Primary && !p.modifiers.ctrl && p.clicks == 2 {
                        act.no_drag();
                        act.stop();
                        dbl(act, p.modifiers);
                    }
                });
            title_slot = title_slot.child(title_hit);
        }
        let trailing_end = match end_holder {
            Some((holder, true)) => {
                if show_other_window {
                    let indicator = row()
                        .key("other-window")
                        .right(0.0)
                        .top(0.0)
                        .bottom(0.0)
                        .width(20.0)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .opacity(1.0)
                        .group_hover(TAB_ROW, |s| s.opacity(0.0))
                        .animate_look(motion::SNAPPY)
                        .pass_through()
                        .child(mark(Glyph::OtherWindow, 13.0, Ink::Quiet));
                    title_slot = title_slot.child(indicator);
                }
                title_slot = title_slot.child(holder);
                None
            }
            Some((holder, false)) => Some(holder),
            None => None,
        };
        el = el.child(title_slot);
        if show_other_window && !floats {
            let indicator = row()
                .key("other-window")
                .size(18.0, 18.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .pass_through()
                .child(mark(Glyph::OtherWindow, 13.0, Ink::Quiet));
            el = el.child(indicator);
        }

        if let Some(open) = t.folder_look {
            if let Some(disclose) = t.on_disclose {
                // Dedicated disclosure pill combining count (when collapsed)
                // and chevron into one button. Chevron center lands 12pt from
                // the row's trailing edge (2pt outer + 4pt plate + 6pt half
                // DISCLOSURE), matching `FolderRow`'s column exactly.
                let tip_theme = t.theme.clone();
                let tip = if open { "Hide panes" } else { "Show panes" };
                let mut plate = row()
                    .key("disclosure-plate")
                    .height(22.0)
                    .padding_sides([if t.count.is_some() { 6.0 } else { 4.0 }, 0.0, 4.0, 0.0])
                    .gap(2.0)
                    .radius(6.0)
                    .squircle()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(Paint::Clear)
                    .group_hover(TAB_ROW, move |s| s.fill(g.row_hover))
                    .group_hover(DISCLOSURE_PILL, move |s| s.fill(g.row_press))
                    .animate_look(motion::SNAPPY);
                if let Some(count) = t.count {
                    plate = plate.child(
                        text(count.to_string())
                            .key("count")
                            .font_size(11.0)
                            .weight(600.0)
                            .ink(Ink::Faint)
                            .group_hover(DISCLOSURE_PILL, |s| s.ink(Ink::Primary))
                            .decorative(),
                    );
                }
                plate = plate.child(
                    row()
                        .size(DISCLOSURE, DISCLOSURE)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .child(
                            mark(Glyph::ChevronRight, 10.0, Ink::Faint)
                                .group_hover(DISCLOSURE_PILL, |s| s.ink(Ink::Primary))
                                .rotate(if open { 90.0 } else { 0.0 })
                                .animate_look(motion::SNAPPY),
                        )
                        .decorative(),
                );
                let down = disclose.clone();
                let mut pill = row()
                    .key("disclosure")
                    .height(ROW_HEIGHT)
                    .padding_sides([4.0, 0.0, 2.0, 0.0])
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .group(DISCLOSURE_PILL)
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(format!("{name} panes"))
                    .expanded(open)
                    .press_keeps_focus()
                    .press_scale(0.95).pressed(|s| s.opacity(0.78))
                    .animate_look(motion::SNAPPY)
                    .tooltip(move || crate::tooltip(&tip_theme, tip).layer(Place::TOOLTIP))
                    .on_press_down(move |act| down(act))
                    .on_press(move |act| disclose(act))
                    .child(plate);
                if let Some(menu) = &t.press.menu {
                    let menu = menu.clone();
                    pill = pill
                        .on_context_menu(move |act, pointer| {
                            act.stop();
                            menu(act, pointer);
                        })
                        .menu_press(secant::MenuPress::TakenDown);
                }
                if t.renaming {
                    pill = pill.opacity(0.0).pass_through();
                }
                el = el.child(pill);
            } else {
                if let Some(count) = t.count {
                    let mut badge = row()
                        .key("count")
                        .height(16.0)
                        .min_width(16.0)
                        .padding_sides([5.0, 0.0, 5.0, 0.0])
                        .radius(8.0)
                        .fill(g.row_hover)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .child(text(count.to_string()).font_size(11.0).weight(600.0).ink(Ink::Faint))
                        .decorative();
                    if t.renaming {
                        badge = badge.opacity(0.0);
                    }
                    el = el.child(badge);
                }
                let mut chevron = row()
                    .key("disclosure")
                    .size(DISCLOSURE, DISCLOSURE)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(
                        mark(Glyph::ChevronRight, 10.0, Ink::Faint)
                            .rotate(if open { 90.0 } else { 0.0 })
                            .animate_look(motion::SNAPPY),
                    )
                    .decorative();
                if t.renaming {
                    chevron = chevron.opacity(0.0);
                }
                el = el.child(chevron);
            }
        } else if let Some(count) = t.count {
            let mut badge = row()
                .key("count")
                .height(16.0)
                .min_width(16.0)
                .padding_sides([5.0, 0.0, 5.0, 0.0])
                .radius(8.0)
                .fill(g.row_hover)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(text(count.to_string()).font_size(11.0).weight(600.0).ink(Ink::Faint))
                .decorative();
            if t.renaming {
                badge = badge.opacity(0.0);
            }
            el = el.child(badge);
        }
        if let Some(which) = t.audio.glyph() {
            let toggle = t.on_audio.clone().unwrap_or_else(|| Rc::new(|_| {}));
            let verb = if t.audio == Audio::Muted { "Unmute" } else { "Mute" };
            let tip_theme = t.theme.clone();
            let tip = if t.audio == Audio::Muted { "Unmute tab" } else { "Mute tab" };
            let mut audio_btn = row_button(g, which, format!("{verb} {name}"), false, ButtonOn::Down, toggle)
                .key("audio")
                .tooltip(move || crate::tooltip(&tip_theme, tip).layer(Place::TOOLTIP));
            if t.renaming {
                audio_btn = audio_btn.opacity(0.0).pass_through();
            }
            el = el.child(audio_btn);
        }
        if let Some(holder) = trailing_end {
            el = el.child(holder);
        }
        if t.press.drag.is_some() {
            // A saved row (its end unloads or removes) keeps its row form
            // over the favourites.
            let tiles = tiles && t.partner.is_none();
            let spec = super::drag::GhostSpec { theme: t.theme.clone(), title: t.title.clone(), favicon: t.favicon.clone(), peek: None, selected: t.selected, tiles, from_tile: None, row_dx: 0.0, row_width: 0.0, partner: t.partner.clone() };
            t.press.ghost = Some(Box::new(move |el: El| el.drag_ghost(move |cx| super::drag::ghost(cx, &spec))));
        }
        t.press.apply(el)
    }
}

/// A row that does something rather than showing a tab: New Tab, with a
/// glyph in place of the favicon. In the Tab walk by default.
pub struct ActionRow {
    theme: Theme,
    glyph: Glyph,
    title: String,
    hint: Option<String>,
    press: Press,
}

pub fn action_row(cx: &impl Themed, glyph: Glyph, title: impl Into<String>) -> ActionRow {
    ActionRow { theme: cx.kit_theme().clone(), glyph, title: title.into(), hint: None, press: Press::new(true) }
}

impl ActionRow {
    press_methods!();

    /// A shortcut hint shown at the end while the pointer is on the row
    /// ("⌘T").
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

const ACTION_ROW: &str = "kit-action-row";

impl From<ActionRow> for El {
    fn from(a: ActionRow) -> El {
        let g = glaze(&a.theme);
        let mut el = frame_row(&a.theme, g, false, ACTION_ROW)
            .role(Role::Button)
            .label(a.title.clone())
            .child(row().size(ICON, ICON).align(Align::Center).justify(Justify::Center).child(mark(a.glyph, 14.0, Ink::Quiet)))
            .child(text(a.title).font_size(TITLE_SIZE).weight(500.0).ink(Ink::Quiet).truncate().grow());
        if let Some(hint) = a.hint {
            el = el.description(hint.clone()).child(
                text(hint).font_size(11.0).ink(Ink::Faint).padding_sides([0.0, 0.0, STEP, 0.0]).opacity(0.0).group_hover(ACTION_ROW, |s| s.opacity(1.0)),
            );
        }
        a.press.apply(el)
    }
}

/// A list of rows (tabs and folders) that takes drops: a section of the
/// sidebar (Today, Saved). A drop over a row's top half lands before it,
/// over the rest after it, past the last row at the end; `on_drop::<T>`
/// hears the payload and that slot. The app moves its tabs.
pub struct RowList {
    theme: Theme,
    label: String,
    rows: Vec<El>,
    /// Natural height of each row in `rows` (defaults to [`ROW_HEIGHT`]; multi-row
    /// items like open folders or split tiles pass their full height via [`RowList::child_sized`]).
    row_heights: Vec<f32>,
    drops: Vec<Slots>,
    grow: bool,
    motion: Option<RowMotion>,
    /// A drag is on: an empty list holds room for its drop.
    dragging: bool,
    /// The rows a drop may land onto (not between), and how.
    onto: Option<Onto>,
}

pub fn row_list(cx: &impl Themed, label: impl Into<String>) -> RowList {
    RowList { theme: cx.kit_theme().clone(), label: label.into(), rows: Vec::new(), row_heights: Vec::new(), drops: Vec::new(), grow: false, motion: None, dragging: cx.drag_live(), onto: None }
}

/// Which half of a row a drop onto it gives the dropped row: where the
/// slot it previews opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OntoSide {
    Leading,
    Trailing,
}

/// Drops onto rows ([`RowList::on_drop_onto`]): the rows that take them,
/// the handlers for a row's engaged band, and the row engaged this build.
struct Onto {
    targets: Vec<(usize, OntoSide)>,
    attach: Rc<dyn Fn(El, usize, OntoSide) -> El>,
    engaged: Option<(usize, OntoSide)>,
}

/// An engaged row: stays full width and lights as a split-group drop target
/// (an accent-tinted outline + trailing split badge), the whole row taking
/// the drop onto it across its middle band (above and below it, the list's
/// slots still reorder).
fn onto_preview(target: El, _side: OntoSide, theme: &Theme, band: El) -> El {
    let highlight = el()
        .key("onto-slot")
        .left(0.0)
        .right(0.0)
        .top(0.0)
        .bottom(0.0)
        .radius(ROW_RADIUS)
        .squircle()
        .fill(Paint::Raw(theme.accent, 0.14))
        .border(1.5, Paint::Raw(theme.accent, 0.75))
        .border_place(BorderPlace::Inside)
        .decorative()
        .pass_through()
        .enter(|e| e.opacity(0.0))
        .animate_look(motion::SNAPPY);
    let badge = row()
        .key("onto-badge")
        .right(ROW_TRAIL)
        .top((ROW_HEIGHT - 20.0) / 2.0)
        .size(22.0, 20.0)
        .radius(5.0)
        .squircle()
        .fill(Paint::Raw(theme.accent, 0.22))
        .align(Align::Center)
        .justify(Justify::Center)
        .decorative()
        .pass_through()
        .enter(|e| e.opacity(0.0).scale(0.85))
        .animate_look(motion::SNAPPY)
        .child(mark(Glyph::Split, 12.0, Ink::Accent));
    stack().key("onto").fill_width().height(ROW_HEIGHT).child(target).child(highlight).child(badge).child(band)
}

// --- Arrival and departure

/// A row arriving grows from nothing to its height over this long, on the
/// house ease-out, its ink coming in over the last 60%.
const ARRIVE: f64 = 0.140;
/// A row leaving collapses over this long, easing in, its ink gone by 40%.
const DEPART: f64 = 0.100;
/// More arrivals or departures than this at once (a session restoring, a
/// space switching) land without motion.
const BURST: usize = 8;

/// What a list remembers of its last build.
#[derive(Default)]
struct RowMemory {
    /// The keyed rows last shown, in order, with their natural height.
    known: Vec<(String, El, f32)>,
    born: Vec<(String, f64)>,
    /// A group replaces its members in place. Keep only the key, time and
    /// previous footprint, never a second interactive copy of the members.
    joins: Vec<(String, f64, f32)>,
    /// A row gone: when, where it was, how it looked, and its natural height.
    dying: Vec<(String, f64, usize, El, f32)>,
}

/// This build's motion: each keyed row's arrival progress, and the rows
/// leaving, with their progress, former place, and natural height.
struct RowMotion {
    arriving: Vec<(String, f32)>,
    joined: Vec<(String, f32, f32)>,
    leaving: Vec<(usize, f32, El, f32)>,
    /// A drag's rooms (per slot) and the lifted row's folded seat.
    rooms: Option<super::drag::RoomsNow>,
}

/// A continuity match needs at least two distinct former siblings now
/// inside a single compound item. A routine insert or moving one tab to a
/// folder isn't a match. Limit subtree checks to small list edits.
fn group_members<'a>(group: &El, candidates: &[&'a (String, El, f32)]) -> Vec<&'a (String, El, f32)> {
    if candidates.len() < 2 || candidates.len() > BURST {
        return Vec::new();
    }
    candidates.iter().copied().filter(|(key, _, _)| group.has_descendant_key(key)).collect()
}

impl RowList {
    /// Shared timing for a group's extra space and any accompanying
    /// chrome reflow. The last fraction is reserved for the ink to settle.
    pub fn group_reveal(elapsed: f64) -> f32 {
        let t = (elapsed / 0.24).clamp(0.0, 1.0) as f32;
        t * t * (3.0 - 2.0 * t)
    }

    pub fn child(mut self, row: impl Into<El>) -> Self {
        self.rows.push(row.into());
        self.row_heights.push(ROW_HEIGHT);
        self
    }

    /// Add a multi-row item (such as an open [`FolderRow`] or split folder)
    /// with its natural settled height so arrival/departure/drag animations
    /// interpolate cleanly to its real height without clipping to a single row
    /// and snapping open on settle.
    pub fn child_sized(mut self, row: impl Into<El>, height: f32) -> Self {
        self.rows.push(row.into());
        self.row_heights.push(height.max(ROW_HEIGHT));
        self
    }

    pub fn children<I: IntoIterator<Item = E>, E: Into<El>>(mut self, rows: I) -> Self {
        for row in rows {
            self.rows.push(row.into());
            self.row_heights.push(ROW_HEIGHT);
        }
        self
    }

    /// Take the rest of the sidebar's height, so a drop anywhere below the
    /// last row lands at the end (the last section, Today).
    pub fn grow(mut self, grow: bool) -> Self {
        self.grow = grow;
        self
    }

    /// A `T` dropped on the list: `handler(act, payload, slot)`. Several
    /// types may each have one.
    pub fn on_drop<T: Any + Clone>(mut self, handler: impl Fn(&mut Act, T, usize) + 'static) -> Self {
        self.drops.push(slots::<T>(&self.label, handler));
        self
    }

    /// `el` takes this list's drops (each type given `on_drop`) as slot
    /// `slot`, wherever on it they land: a part beside the list that
    /// belongs to one of its places (a header above it, the controls
    /// below it), so a drag over it aims there instead of at nothing.
    pub fn catch(&self, el: El, slot: usize) -> El {
        self.drops.iter().fold(el, |el, d| d(el, slot, true, None))
    }

    /// A `T` dropped onto one of the rows `targets` (by index, each with
    /// the half its slot opens on until the pointer says otherwise), not
    /// between rows: once the pointer has rested
    /// [`ONTO_DWELL`](super::drag) in the middle band of such a row (28% to
    /// 72% of its height), the row compresses to half width, a recessed
    /// slot opens on the half the pointer is over (following it across the
    /// row), a tap plays, and a drop there calls
    /// `handler(act, payload, row, side)` with the half the slot held.
    /// Above and below the band, and before the dwell, a drop reorders as
    /// on any row. Needs [`RowList::motion`].
    pub fn on_drop_onto<T: Any + Clone>(mut self, targets: impl IntoIterator<Item = (usize, OntoSide)>, handler: impl Fn(&mut Act, T, usize, OntoSide) + 'static) -> Self {
        let handler = Rc::new(handler);
        let label: Rc<str> = self.label.as_str().into();
        let attach: Rc<dyn Fn(El, usize, OntoSide) -> El> = Rc::new(move |el: El, row: usize, side: OntoSide| {
            let handler = handler.clone();
            let (enter, over) = (label.clone(), label.clone());
            el.on_drop::<T>(move |act, payload, _| {
                super::drag::landed(act);
                handler(act, payload, row, side)
            })
            .on_drag_enter::<T>(move |act| {
                // Taking over from the row's own slot target (or the other
                // half): its room stays open, so nothing moves under the
                // pointer.
                super::drag::keep_aim(act);
                super::drag::aim_onto(act, &enter, row, side);
            })
            .on_drag_over::<T>(move |act, _| super::drag::aim_onto(act, &over, row, side))
            .on_drag_leave::<T>(super::drag::leave_aim)
        });
        self.onto = Some(Onto { targets: targets.into_iter().collect(), attach, engaged: None });
        self
    }

    /// Arrivals and departures, for keyed rows (call it last,
    /// once per scope, after the rows): a new row grows in over 140 ms, a
    /// row gone collapses where it was over 100 ms. The list's first build
    /// and bursts of more than 8 land still, and Reduce Motion lands
    /// everything at once. A row a drag's ghost landed as arrives with no
    /// motion (the ghost was its arrival), and the row a drag took away
    /// leaves none. Build the list only while it is steady (not under a
    /// space slide): built afresh, it lands still.
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        let now = super::drag::motion_now(cx);
        let reduced = cx.reduced_motion();
        let rooms = list_rooms(cx, &self.label, &self.rows, now, reduced);
        if let Some(onto) = self.onto.as_mut() {
            let dragging = cx.drag_source().is_some();
            let middle = cx.read::<super::drag::ChromeDrag>().middle.clone();
            let middle = middle.filter(|m| dragging && m.dwelled && m.list == self.label);
            onto.engaged = middle.and_then(|m| onto.targets.iter().find(|(at, _)| *at == m.row).map(|&(at, side)| (at, m.side.unwrap_or(side))));
        }
        // The list's memory of what it last showed: its own, kept across
        // builds and read only by this list.
        let memory = cx.component("row-list", |cx| cx.state("memory", || Rc::new(std::cell::RefCell::new(None::<RowMemory>)))).get(cx);
        let mut slot = memory.borrow_mut();
        let rows: Vec<(String, El, f32)> = self
            .rows
            .iter()
            .zip(self.row_heights.iter().copied())
            .filter_map(|(r, h)| r.key_name().map(|k| (k.to_string(), r.clone(), h)))
            .collect();
        let m = match slot.as_mut() {
            // The first build only learns the rows.
            None => {
                *slot = Some(RowMemory { known: rows, ..RowMemory::default() });
                drop(slot);
                // Held from the first build, so no row changes place later.
                self.motion = Some(RowMotion { arriving: Vec::new(), joined: Vec::new(), leaving: Vec::new(), rooms: Some(rooms) });
                return self;
            }
            Some(m) => m,
        };
        if reduced {
            m.born.clear();
            m.dying.clear();
            m.joins.clear();
        } else {
            // Match membership before drag suppression: the dragged row
            // can be quiet and still be one of the group's children.
            let new: Vec<_> = rows.iter().filter(|(k, _, _)| !m.known.iter().any(|(old, _, _)| old == k)).collect();
            let gone: Vec<_> = m.known.iter().filter(|(k, _, _)| !rows.iter().any(|(cur, _, _)| cur == k)).collect();
            let mut adopted = Vec::new();
            if new.len() <= BURST && gone.len() <= BURST {
                for (key, group, height) in new.iter().copied().filter(|r| r.2 > ROW_HEIGHT) {
                    let members = group_members(group, &gone);
                    if members.len() >= 2 {
                        let from = members.iter().map(|row| row.2 + ROW_GAP).sum::<f32>() - ROW_GAP;
                        adopted.extend(members.iter().map(|row| &row.0));
                        adopted.push(key);
                        m.joins.push((key.clone(), now, from.min(*height)));
                    }
                }
                // Reversing a join, even before it settles, must never
                // leave a copy of the old group behind the restored rows.
                for (key, group, _) in gone.iter().copied().filter(|r| r.2 > ROW_HEIGHT) {
                    let members = group_members(group, &new);
                    if members.len() >= 2 {
                        adopted.extend(members.iter().map(|row| &row.0));
                        adopted.push(key);
                    }
                }
            }
            if new.len() <= BURST {
                m.born.extend(new.iter().filter(|row| !adopted.contains(&&row.0) && !rooms.quiet.contains(&row.0)).map(|row| (row.0.clone(), now)));
            }
            if gone.len() <= BURST {
                for (i, (k, el, h)) in m.known.iter().enumerate() {
                    if gone.iter().any(|row| &row.0 == k) && !adopted.contains(&k)
                        && !rooms.gone_quiet.as_ref().is_some_and(|from| super::drag::is_source(from, k))
                    {
                        m.dying.push((k.clone(), now, i, el.clone(), *h));
                    }
                }
            }
        }
        m.joins.retain(|(k, at, _)| Self::group_reveal(now - at) < 1.0 && rows.iter().any(|(new, _, _)| new == k));
        let joined = m.joins.iter().map(|(k, at, from)| (k.clone(), *from, Self::group_reveal(now - at))).collect();
        m.born.retain(|(k, at)| now - at < ARRIVE && rows.iter().any(|(new, _, _)| new == k));
        m.dying.retain(|(k, at, _, _, _)| now - at < DEPART && !rows.iter().any(|(new, _, _)| new == k));
        m.known = rows;
        let arriving = m.born.iter().map(|(k, at)| (k.clone(), ((now - at) / ARRIVE) as f32)).collect();
        let leaving = m.dying.iter().map(|(_, at, i, el, h)| (*i, ((now - at) / DEPART) as f32, el.clone(), *h)).collect();
        cx.animate_while(!m.born.is_empty() || !m.dying.is_empty() || !m.joins.is_empty());
        self.motion = Some(RowMotion { arriving, joined, leaving, rooms: Some(rooms) });
        self
    }
}

/// The rooms of the list (or folder) labelled `label` over `rows`, and its
/// lifted row's seat, stepped to `now`: the room open where the drag aims,
/// the lifted row's seat folding shut and the row itself gone from the
/// moment it lifts (its ghost is it now). After a drop here, the room
/// stays open for the ghost to land in until the list shows the row
/// there (at most [`LAND_TIMEOUT`](super::drag)), and that row stays
/// hidden until the ghost has landed on it: one frame swaps them.
fn list_rooms(cx: &mut Cx, label: &str, rows: &[El], now: f64, still: bool) -> super::drag::RoomsNow {
    use super::drag::{Mark, is_source};
    let drag = cx.read::<super::drag::ChromeDrag>();
    let source = cx.drag_source();
    let ghost = cx.drag_landing();
    let keys: Vec<String> = rows.iter().filter_map(|r| r.key_name().map(str::to_string)).collect();
    let find = |of: &secant::DragSource| keys.iter().find(|k| is_source(of, k)).cloned();
    let lifted = source.as_ref().and_then(find);
    let state = cx.component("row-rooms", |cx| cx.state(label, || Rc::new(std::cell::RefCell::new(super::drag::Rooms::default())))).get(cx);
    let mut r = state.borrow_mut();
    // The last drop's landing, if it is this list's.
    let record = drag.landing.as_ref().filter(|l| source.is_none() && (ghost.is_some() || now - l.at < super::drag::LANDED));
    let here = record.filter(|l| l.place().is_some_and(|(list, _)| list == Some(label)));
    let mut arrived = None;
    match here {
        Some(l) => {
            // Its rows as they were before the drop, against what they are.
            if r.landing.as_ref().is_none_or(|(serial, _)| *serial != l.serial) {
                let before = r.landing.take().map(|(_, keys)| keys).unwrap_or_else(|| keys.clone());
                r.landing = Some((l.serial, before));
            }
            let before = r.landing.as_ref().map(|(_, keys)| keys.clone()).unwrap_or_default();
            if keys != before {
                l.reflected.set(true);
            }
            arrived = keys.iter().find(|k| !before.contains(k)).cloned().or_else(|| l.from.as_ref().and_then(find));
        }
        // What it shows before a drop, to tell when one shows up.
        None => r.landing = Some((0, keys.clone())),
    }
    let pending = here.filter(|l| !l.reflected.get() && now - l.at < super::drag::LAND_TIMEOUT);
    let shown = here.is_some_and(|l| l.reflected.get());
    // Keep the lifted tab's own slot open while previewing a page split.
    // Returning directly to its origin must not hit the row below it.
    let home = lifted.as_ref().and_then(|key| keys.iter().position(|k| k == key));
    let slot = match (&source, pending) {
        (Some(_), _) if matches!(drag.target, Some(super::drag::DropAim::Page { .. })) => home,
        (Some(_), _) => drag.room().filter(|(list, _)| *list == label).map(|(_, slot)| slot),
        (None, Some(l)) => l.place().map(|(_, hole)| hole),
        (None, None) => None,
    };
    // The seat stays folded while its row is dragged, and while it is on
    // its way elsewhere.
    let leaving = record.filter(|l| now - l.at < super::drag::LAND_TIMEOUT && !l.reflected.get()).and_then(|l| l.from.as_ref()).and_then(find);
    let folded = lifted.clone().or(leaving);
    let timed_out = here.is_some() && pending.is_none() && !shown;
    let jump = shown || timed_out || (source.is_none() && ghost.is_none()) || (drag.landed && record.is_none());
    let (rooms, seat, moving) = r.step(now, rows.len() + 1, slot, folded.as_deref(), jump, still);
    drop(r);
    cx.animate_while(moving || pending.is_some());
    let mut hidden: Vec<String> = lifted.iter().cloned().collect();
    if let Some(ghost) = &ghost {
        hidden.extend(find(ghost));
        if shown {
            hidden.extend(arrived.clone());
        }
    }
    let mark = if ghost.is_none() {
        None
    } else if let Some(l) = pending {
        l.place().map(|(_, hole)| Mark::Room(hole))
    } else if shown {
        arrived.clone().map(Mark::Row)
    } else {
        // Cancelled: its ghost goes home on its own.
        None
    };
    let gone_quiet = record.and_then(|l| l.from.clone());
    super::drag::RoomsNow {
        rooms,
        seat,
        dragging: source.is_some(),
        hidden,
        home,
        quiet: if here.is_some() { arrived.into_iter().collect() } else { Vec::new() },
        gone_quiet,
        mark,
    }
}

/// A row as a list shows it while a drag goes on: its seat folding shut
/// (the row itself already gone: the ghost is it), hidden while a ghost
/// stands for it, and marked where a landing ghost goes.
fn seated(row: El, key: &str, rooms: &super::drag::RoomsNow) -> El {
    let pitch = super::drag::PITCH;
    let hidden = rooms.hidden.iter().any(|k| k == key);
    let marked = rooms.mark.as_ref() == Some(&super::drag::Mark::Row(key.to_string()));
    let folded = rooms.seat.as_ref().filter(|(k, _)| k == key).map(|(_, fold)| fold / pitch);
    // Hidden on a holder, which has no spring: the row's own look eases
    // (its hover wash), and the swap with its ghost is one frame.
    let holder = || column().key(format!("holding-{key}")).fill_width();
    let row = match (folded, hidden) {
        (Some(k), _) => holder().height(ROW_HEIGHT * (1.0 - k)).margin_sides([0.0, -k * ROW_GAP, 0.0, 0.0]).clip().opacity(if hidden { 0.0 } else { 1.0 }).child(row),
        (None, true) => holder().opacity(0.0).child(row),
        (None, false) => row,
    };
    if marked { row.ghost_lands_here() } else { row }
}

/// The room open at `slot` (a drop target for it), if any: one row pitch
/// tall at most, taking back one list gap (the list's gap already sits on
/// either side, so a room adds exactly its height).
fn open_room(rooms: &super::drag::RoomsNow, slot: usize, drops: &[Slots]) -> Option<El> {
    let h = rooms.rooms.get(slot).copied().unwrap_or(0.0);
    (h > 0.0).then(|| {
        let mut room = el().key(format!("room-{slot}")).fill_width().height(h).margin_sides([0.0, -ROW_GAP, 0.0, 0.0]);
        if rooms.mark == Some(super::drag::Mark::Room(slot)) {
            room = room.ghost_lands_here();
        }
        drops.iter().fold(room, |room, d| d(room, slot, true, rooms.home))
    })
}

/// `rows` with their rooms open above the slots a drag aims at (past the
/// last, at the end), each room a drop target for its slot, and the
/// lifted row's seat folding shut.
fn with_rooms(rows: Vec<El>, rooms: &super::drag::RoomsNow, drops: &[Slots]) -> Vec<El> {
    let count = rows.len();
    let mut out = Vec::with_capacity(count + 1);
    for (i, row) in rows.into_iter().enumerate() {
        out.extend(open_room(rooms, i, drops));
        let row = drops.iter().fold(row, |row, d| d(row, i, false, rooms.home));
        out.push(match row.key_name().map(str::to_string) {
            Some(key) => seated(row, &key, rooms),
            None => row,
        });
    }
    out.extend(open_room(rooms, count, drops));
    out
}

/// `rows` as `parts` puts them together, with their rooms and drops as
/// [`with_rooms`] gives them. Rows on their way out take nothing.
fn part_rows(parts: Vec<Part>, rows: Vec<El>, rooms: &super::drag::RoomsNow, drops: &[Slots]) -> Vec<El> {
    let count = rows.len();
    let mut rows: Vec<Option<El>> = rows.into_iter().map(Some).collect();
    let mut row = |i: usize| {
        let row = drops.iter().fold(rows.get_mut(i)?.take()?, |row, d| d(row, i, false, rooms.home));
        Some(match row.key_name().map(str::to_string) {
            Some(key) => seated(row, &key, rooms),
            None => row,
        })
    };
    let mut out = Vec::with_capacity(count + 2);
    for (n, part) in parts.into_iter().enumerate() {
        match part {
            Part::Row(i) => {
                out.extend(open_room(rooms, i, drops));
                out.extend(row(i));
            }
            Part::Fold { rows: folded, height, open, ink } => {
                let mut fold = column()
                    .key(format!("fold-{n}"))
                    .fill_width()
                    .gap(ROW_GAP)
                    .height(height * open)
                    .margin_sides([0.0, (open - 1.0) * ROW_GAP, 0.0, 0.0])
                    .clip()
                    .opacity(ink);
                for part in folded {
                    fold = match part {
                        FoldedRow::Here(i) => fold.children(row(i)),
                        FoldedRow::Gone(el) => fold.child(el.pass_through().decorative()),
                    };
                }
                out.push(fold);
            }
        }
    }
    out.extend(open_room(rooms, count, drops));
    out
}

/// Rows, each taking `drops` at its slot, in a column that takes them at
/// the end.
fn dropping(column: El, rows: Vec<El>, drops: &[Slots]) -> El {
    let count = rows.len();
    let rows = rows.into_iter().enumerate().map(|(i, row)| drops.iter().fold(row, |row, d| d(row, i, false, None)));
    let column = column.children(rows);
    drops.iter().fold(column, |column, d| d(column, count, true, None))
}

/// An empty list's drop catch while a drag is on: half a row over what
/// is below it, taking no room of its own (so nothing moves as the drag
/// starts); the room it opens is a whole row.
fn empty_catch(drops: &[Slots]) -> El {
    let catch = el().key("empty-drop").left(0.0).right(0.0).top(0.0).height(ROW_HEIGHT / 2.0);
    drops.iter().fold(catch, |catch, d| d(catch, 0, true, None))
}

impl From<RowList> for El {
    fn from(l: RowList) -> El {
        // No named group of its own: its section's header names the
        // rows. The label keys drops.
        let mut list = column().fill_width().gap(ROW_GAP);
        let _ = &l.label;
        let dragging = l.dragging || l.motion.as_ref().and_then(|m| m.rooms.as_ref()).is_some_and(|rooms| rooms.dragging);
        if l.grow {
            // Fills the space below, never less than its rows.
            list = list.grow().shrink(0.0);
        }
        // Room to drop into when empty, only while a drag is on, laid over
        // what follows: at rest and as the drag starts an empty list takes
        // no height, so it leaves no hole in the sidebar.
        let catch = (l.rows.is_empty() && dragging).then(|| empty_catch(&l.drops));
        let Some(motion) = l.motion else { return dropping(list.children(catch), l.rows, &l.drops) };
        let rooms = motion.rooms.unwrap_or_else(super::drag::RoomsNow::none);
        // Each keyed row in a holder of its own key (so it keeps its
        // identity when its arrival ends), sized while it grows in.
        let onto = l.onto.as_ref().and_then(|o| o.engaged.map(|engaged| (engaged, o.attach.clone())));
        let theme = l.theme.clone();
        let rows: Vec<El> = l
            .rows
            .into_iter()
            .zip(l.row_heights)
            .enumerate()
            .map(|(i, (row, row_h))| {
                let Some(key) = row.key_name().map(str::to_string) else { return row };
                let row = match &onto {
                    Some(((at, side), attach)) if *at == i => {
                        // The band's two halves each take the drop for their
                        // side, so the slot follows the pointer across the row.
                        let half = |key: &str, side: OntoSide| attach(el().key(key).grow().basis(0.0).fill_height(), i, side);
                        let band = secant::row()
                            .key("onto-band")
                            .left(0.0)
                            .right(0.0)
                            .top(ROW_HEIGHT * super::drag::ONTO_BAND.0)
                            .height(ROW_HEIGHT * (super::drag::ONTO_BAND.1 - super::drag::ONTO_BAND.0))
                            .child(half("onto-band-leading", OntoSide::Leading))
                            .child(half("onto-band-trailing", OntoSide::Trailing));
                        onto_preview(row, *side, &theme, band)
                    }
                    _ => row,
                };
                let holder = column().key(format!("holding-{key}")).fill_width();
                let pitch = super::drag::PITCH;
                let folded = rooms.seat.as_ref().filter(|(k, _)| *k == key).map(|(_, fold)| fold / pitch);
                // Gone while a ghost stands for it: from the lift (no
                // double image as the seat folds) until a landing ghost
                // has come to rest on it.
                // On the holder, which has no spring: the row's own look
                // eases (its hover wash), and the swap is one frame.
                let holder = if rooms.hidden.contains(&key) { holder.opacity(0.0) } else { holder };
                let holder = if rooms.mark.as_ref() == Some(&super::drag::Mark::Row(key.clone())) { holder.ghost_lands_here() } else { holder };
                match motion.arriving.iter().find(|(k, _)| *k == key) {
                    // The lifted row's seat folds shut as it rises into the
                    // ghost, taking the list's gap with it.
                    _ if folded.is_some() => {
                        let k = folded.unwrap_or(0.0);
                        holder.height(row_h * (1.0 - k)).margin_sides([0.0, -k * ROW_GAP, 0.0, 0.0]).clip().child(row)
                    }
                    Some(&(_, t)) => {
                        let e = super::ease_out_cubic(t);
                        holder.height(row_h * e).clip().child(row.opacity(((e - 0.4) / 0.6).clamp(0.0, 1.0)))
                    }
                    None => match motion.joined.iter().find(|(k, _, _)| *k == key) {
                        Some(&(_, from, t)) => holder.height(from + (row_h - from) * t).clip().child(row),
                        None => holder.child(row),
                    },
                }
            })
            .collect();
        let count = rows.len();
        // Each row with its former index (a leaving ghost has none), so the
        // rooms go in before the rows they open above.
        let mut rows: Vec<(Option<usize>, El)> = rows.into_iter().enumerate().map(|(i, row)| (Some(i), l.drops.iter().fold(row, |row, d| d(row, i, false, rooms.home)))).collect();
        // The rows gone, collapsing where they were (inert, out of the
        // drop slots' count).
        let mut leaving = motion.leaving;
        leaving.sort_by_key(|(i, _, _, _)| *i);
        for (n, (i, t, el, row_h)) in leaving.into_iter().enumerate() {
            let e = t.clamp(0.0, 1.0).powi(3);
            let ghost = column()
                .key(format!("leaving-{n}"))
                .fill_width()
                .height(row_h * (1.0 - e))
                .clip()
                .pass_through()
                .decorative()
                .child(el.opacity((1.0 - t / 0.4).clamp(0.0, 1.0)));
            // Former places count the other rows leaving too, so in order
            // each goes back where it was.
            rows.insert(i.min(rows.len()), (None, ghost));
        }
        let mut out = Vec::with_capacity(rows.len() + 2);
        out.extend(catch);
        // While a drag is on, the gap above each row (the first's too, under
        // an open room) takes drops for the slot before it (rooms are aimed
        // from the pointer against the rows' middles, so the gap between two
        // rows is the slot between them, not the list's end).
        let catch_gap = |row: El, slot: usize| {
            let gap = el().key("gap").left(0.0).right(0.0).top(-ROW_GAP).height(ROW_GAP);
            row.child(l.drops.iter().fold(gap, |gap, d| d(gap, slot, true, rooms.home)))
        };
        for (i, row) in rows {
            if let Some(i) = i {
                out.extend(open_room(&rooms, i, &l.drops));
            }
            out.push(match i {
                Some(i) if rooms.dragging => catch_gap(row, i),
                _ => row,
            });
        }
        out.extend(open_room(&rooms, count, &l.drops));
        let list = list.children(out);
        l.drops.iter().fold(list, |list, d| d(list, count, true, rooms.home))
    }
}

/// A folder of tabs: a row with a disclosure chevron and a folder glyph,
/// and, while it is open, its rows under it, indented a level. Closed, it
/// can keep some of them in sight ([`FolderRow::keep_rows`]). Pressing
/// the row (or the arrows on it, when it is focusable) calls `on_toggle`;
/// the app keeps whether it is open. A drop on the row goes into the
/// folder at its end; on its rows, between them.
pub struct FolderRow {
    theme: Theme,
    title: String,
    open: bool,
    indent: u8,
    key: Option<Id>,
    rows: Vec<El>,
    /// Natural height of each child row in `rows` (defaults to [`ROW_HEIGHT`]).
    row_heights: Vec<f32>,
    drops: Vec<Slots>,
    /// Per payload type: its slots, and whether it may go into the folder
    /// from the folder's own row.
    bands: Vec<FolderBand>,
    header_hover: Option<Rc<dyn Fn(&mut Act, bool)>>,
    press: Press,
    /// A drag over its middle would drop it in: it lights.
    lit: bool,
    /// A drag is aiming at a slot inside this open folder's rows.
    in_drop: bool,
    /// Spring-driven drawer & drop-absorption motion (populated by `motion`).
    drawer: Option<FolderMotion>,
    renaming: bool,
    /// Opt-in macOS-tinted folder icon and slightly stronger title hierarchy.
    tinted_folder: bool,
    /// Visual presentation variant for open folder grouping.
    folder_style: FolderStyle,
    /// Its rooms while a drag aims between its rows (from `motion`).
    rooms: Option<super::drag::RoomsNow>,
    /// The stretch of a long list `rows` was cut to.
    window: Option<(f32, f32)>,
    /// Closed, it shows the rows it has.
    keeps: bool,
}

/// Visual treatment for an open sidebar folder and its nested children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderStyle {
    /// A line folder glyph, a wash behind the folder on hover, and a guide rail.
    #[default]
    Classic,
    /// A plain indent: a filled sky-blue folder, no box and no line.
    Clean,
    /// The open folder and its children sit inside one steady frosted tray.
    Card,
    /// The header sits flush; open children sit in a sunken pocket under it.
    Pocket,
    /// No box: a 1-point vertical thread beside the children, fading at both ends.
    Thread,
}

/// Open/close drawer progress and drop-absorption pulse for a [`FolderRow`].
struct FolderMotion {
    /// Spring progress in `0.0..=1.0` (`0` closed, `1` open).
    progress: f32,
    /// True while `progress` is transitioning toward `open`.
    animating: bool,
    /// True while animating open (vs closing), for asymmetric opacity curves.
    opening: bool,
    /// Reduce Motion active: crossfade in place with zero spatial travel.
    reduced: bool,
    /// Cached child rows retained while closing (when the host elides them).
    closing_rows: Vec<El>,
    /// Total settled height of the active drawer children (rows + inner gaps).
    drawer_height: f32,
    /// How far open the folder's glyph is drawn (0 shut, 1 open), on its
    /// own spring: it also opens for a drop about to land in the folder.
    glyph_open: f32,
    /// Rows stay in sight while the folder is closed: how each part folds.
    /// `None` folds the whole drawer as one.
    parts: Option<Vec<Part>>,
    /// Elapsed seconds (`0.0..FOLDER_ABSORB_DURATION`) since an item was
    /// dropped directly into this folder.
    absorb_age: Option<f32>,
}

/// One stretch of a folder that keeps rows in sight while closed.
enum Part {
    /// Row `0` of the folder, as it stands.
    Row(usize),
    /// Neighbouring rows sharing one clipped height: what they are, their
    /// full height, how much of it they have, and their ink.
    Fold { rows: Vec<FoldedRow>, height: f32, open: f32, ink: f32 },
}

enum FoldedRow {
    /// Row `0` of the folder, on its way in.
    Here(usize),
    /// A row the folder no longer has, on its way out.
    Gone(El),
}

/// A row as a folder last showed it: its key (a stretch cut from a long list
/// has none), look and natural height.
type ShownRow = (Option<String>, El, f32);

/// Persistent per-folder drawer spring state stored in `Cx`.
#[derive(Clone, Default)]
struct FolderDrawerState {
    /// Closed: the rows still in sight, when each came in, and those that
    /// left: when, and what they stood in front of.
    kept: Vec<ShownRow>,
    born: Vec<(String, f64)>,
    dying: Vec<(f64, Option<String>, ShownRow)>,
    window: Option<(f32, f32)>,
    /// Built before: the first build only learns the rows.
    seen: bool,
    last_open: bool,
    spring: secant::motion::Sprung,
    glyph: secant::motion::Sprung,
    last_time: f64,
    /// Open: its rows, which fold away once it closes.
    cached_rows: Vec<ShownRow>,
    cached_height: f32,
}

/// Opening spring: crisp, tactile, subtly organic (~260ms perceptual settle).
const FOLDER_OPEN_SPRING: secant::motion::Spring = secant::motion::Spring::new(0.26, 0.04);
/// Closing spring: brisker and critically damped (~210ms perceptual settle).
const FOLDER_CLOSE_SPRING: secant::motion::Spring = secant::motion::Spring::new(0.21, 0.0);
/// The glyph's own spring: its flap overshoots a touch, both ways.
const FOLDER_GLYPH_SPRING: secant::motion::Spring = secant::motion::Spring::new(0.30, 0.30);
/// How long the glyph stays open as the folder swallows a drop.
const FOLDER_GULP: f32 = 0.19;
/// Reduce Motion crossfade duration (seconds).
const FOLDER_REDUCED_FADE: f32 = 0.14;
/// Duration of the closed-folder drop-absorption confirmation pulse (seconds).
const FOLDER_ABSORB_DURATION: f32 = 0.42;

/// How a payload type lands on a folder's own row: its generous middle band
/// (20% to 80%) puts it into the folder when the app takes that; above it
/// lands before the folder, below it at the top of the open folder (after it,
/// closed).
struct FolderBand {
    ty: std::any::TypeId,
    slots: Slots,
    into: Option<Rc<dyn Fn(El) -> El>>,
}

/// Its menu press takes the down and leaves the release, however it
/// presses (`.menu_press(..)` changes that).
pub fn folder_row(cx: &impl Themed, title: impl Into<String>, open: bool) -> FolderRow {
    FolderRow { theme: cx.kit_theme().clone(), title: title.into(), open, indent: 0, key: None, rows: Vec::new(), row_heights: Vec::new(), drops: Vec::new(), bands: Vec::new(), header_hover: None, press: Press { menu_press: Some(MenuPress::TakenDown), ..Press::new(false) }, lit: false, in_drop: false, drawer: None, renaming: false, tinted_folder: false, folder_style: FolderStyle::Classic, rooms: None, window: None, keeps: false }
}

/// What a drag over a folder's middle band aims at.
fn into_aim(title: &str) -> super::drag::DropAim {
    super::drag::DropAim::Into { folder: title.to_string() }
}

impl FolderRow {
    /// Observe just the disclosure row. Entering a child leaves this header.
    pub fn on_header_hover(mut self, handler: impl Fn(&mut Act, bool) + 'static) -> Self {
        self.header_hover = Some(Rc::new(handler));
        self
    }

    press_methods!();

    pub fn indent(mut self, levels: u8) -> Self {
        self.indent = levels;
        self
    }

    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Inline rename active: visually hide the static title while keeping
    /// accessibility names intact.
    pub fn renaming(mut self, renaming: bool) -> Self {
        self.renaming = renaming;
        self
    }

    /// Whether the folder icon uses a crisp macOS sky-blue tint and medium-bold title.
    pub fn tinted_folder(mut self, tinted: bool) -> Self {
        self.tinted_folder = tinted;
        self
    }

    /// Select the visual treatment for the open folder and its children.
    pub fn folder_style(mut self, style: FolderStyle) -> Self {
        self.folder_style = style;
        if style != FolderStyle::Classic {
            self.tinted_folder = true;
        }
        self
    }

    /// A row inside the folder (a [`tab_row`] with `.indent(level + 1)`,
    /// or a nested [`folder_row`]). Shown only while it is open, or kept.
    pub fn child(mut self, row: impl Into<El>) -> Self {
        self.rows.push(row.into());
        self.row_heights.push(ROW_HEIGHT);
        self
    }

    /// A multi-row child inside the folder (such as an open split folder or
    /// nested folder) with its natural settled height.
    pub fn child_sized(mut self, row: impl Into<El>, height: f32) -> Self {
        self.rows.push(row.into());
        self.row_heights.push(height.max(ROW_HEIGHT));
        self
    }

    pub fn children<I: IntoIterator<Item = E>, E: Into<El>>(mut self, rows: I) -> Self {
        for row in rows {
            self.rows.push(row.into());
            self.row_heights.push(ROW_HEIGHT);
        }
        self
    }

    fn children_height(heights: &[f32]) -> f32 {
        if heights.is_empty() {
            return 0.0;
        }
        heights.iter().sum::<f32>() + heights.len().saturating_sub(1) as f32 * ROW_GAP
    }

    /// Natural settled height of this folder (header alone when empty;
    /// header + gap + children with rows, + style padding when open). Pass to
    /// [`RowList::child_sized`] so arriving/leaving folders never clip to a
    /// single row height and snap open on settle.
    pub fn rest_height(&self) -> f32 {
        if self.rows.is_empty() || !(self.open || self.keeps) {
            return ROW_HEIGHT;
        }
        let style_pad = match self.folder_style {
            FolderStyle::Clean => 5.0,
            _ if !self.open => 0.0,
            FolderStyle::Card => 3.0,
            FolderStyle::Pocket => 6.0,
            FolderStyle::Classic | FolderStyle::Thread => 0.0,
        };
        ROW_HEIGHT + ROW_GAP + Self::children_height(&self.row_heights) + style_pad
    }

    /// Closed, it goes on showing the rows it is given (the app gives it only
    /// those to keep in sight, such as an open tab) and reads closed all the
    /// same. Call it before [`FolderRow::motion`] and `rest_height`.
    pub fn keep_rows(mut self) -> Self {
        self.keeps = true;
        self
    }

    /// The stretch of a long list its rows were cut to. When it moves, rows
    /// that enter and leave the cut are no arrivals.
    pub fn window(mut self, window: Option<(f32, f32)>) -> Self {
        self.window = window;
        self
    }

    /// Pressing the row: open or close it. The same as `on_press`, without
    /// the modifiers.
    pub fn on_toggle(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.press.handler = Some(Rc::new(move |act, _| handler(act)));
        self
    }

    /// A `T` dropped into the folder, at `slot` among its rows (over the
    /// folder's own row, below its middle: at the top of the open folder).
    pub fn on_drop<T: Any + Clone>(mut self, handler: impl Fn(&mut Act, T, usize) + 'static) -> Self {
        let slots = slots::<T>(&self.title, handler);
        self.drops.push(slots.clone());
        match self.bands.iter_mut().find(|b| b.ty == std::any::TypeId::of::<T>()) {
            Some(band) => band.slots = slots,
            None => self.bands.push(FolderBand { ty: std::any::TypeId::of::<T>(), slots, into: None }),
        }
        self
    }

    /// A `T` dropped on the middle of the folder's own row: into it (at its
    /// end). Without this, a `T` there lands before or after the row, as
    /// for a tab that is not saved (only saved rows go in that way).
    /// Give `on_drop::<T>` too.
    pub fn on_drop_into<T: Any + Clone>(mut self, handler: impl Fn(&mut Act, T) + 'static) -> Self {
        let handler = Rc::new(handler);
        let aim = into_aim(&self.title);
        let folder_name = self.title.clone();
        let into: Rc<dyn Fn(El) -> El> = Rc::new(move |el: El| {
            let handler = handler.clone();
            let aim = aim.clone();
            let folder_name = folder_name.clone();
            el.on_drop::<T>(move |act, payload, _| {
                super::drag::landed(act);
                super::drag::folder_absorbed(act, &folder_name);
                handler(act, payload)
            })
            .on_drag_over::<T>(move |act, _| {
                super::drag::clear_middle(act);
                // Into the folder is a place of its own (one tap as the
                // pointer reaches it, none as it moves on it).
                super::drag::retarget(act, Some(aim.clone()));
            })
            .on_drag_enter::<T>(super::drag::keep_aim)
            .on_drag_leave::<T>(super::drag::leave_aim)
        });
        match self.bands.iter_mut().find(|b| b.ty == std::any::TypeId::of::<T>()) {
            Some(band) => band.into = Some(into),
            None => self.bands.push(FolderBand { ty: std::any::TypeId::of::<T>(), slots: Rc::new(|el: El, _, _, _| el), into: Some(into) }),
        }
        self
    }

    /// Read the drag (call last): while a drop on its middle would put a
    /// row into it, it lights with the selected plate.
    /// Between its rows (open), a room opens where a drop would land, as
    /// the list's do.
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        self.drop_hidden_rows();
        let now = super::drag::motion_now(cx);
        let still = cx.reduced_motion();
        let drag = cx.read::<super::drag::ChromeDrag>();
        let target = drag.target.clone();
        let absorbed = drag.absorbed.clone();
        self.lit = target == Some(into_aim(&self.title));
        self.in_drop = matches!(&target, Some(super::drag::DropAim::Slot { list, .. }) if list == &self.title);

        let absorb_age = absorbed.and_then(|(name, at)| {
            if name != self.title {
                return None;
            }
            let age = (now - at).max(0.0) as f32;
            (age < FOLDER_ABSORB_DURATION).then_some(age)
        });

        let open_target = if self.open { 1.0 } else { 0.0 };
        let initial_open = self.open;
        let state = cx
            .component("folder-drawer", |cx| {
                cx.state(&self.title, move || {
                    Rc::new(std::cell::RefCell::new(FolderDrawerState {
                        last_open: initial_open,
                        spring: secant::motion::Sprung::at(if initial_open { 1.0 } else { 0.0 }),
                        glyph: secant::motion::Sprung::at(if initial_open { 1.0 } else { 0.0 }),
                        last_time: now,
                        ..FolderDrawerState::default()
                    }))
                })
            })
            .get(cx);
        let mut s = state.borrow_mut();
        let rooms = (self.open || !self.rows.is_empty()).then(|| list_rooms(cx, &self.title, &self.rows, now, still));
        let current_drawer_h = Self::children_height(&self.row_heights);
        if self.open && !self.rows.is_empty() {
            s.cached_rows = self.shown_rows();
            s.cached_height = current_drawer_h;
        }
        let toggled = s.last_open != self.open;
        s.last_open = self.open;
        // Clamp dt so an idle pause before clicking never skips the animation;
        // on the toggle frame itself, advance by at most one 60Hz tick for
        // immediate frame-1 visual response.
        let raw_dt = (now - s.last_time).max(0.0) as f32;
        let dt = if toggled { raw_dt.min(1.0 / 60.0) } else { raw_dt.min(0.05) };
        s.last_time = now;

        let moving = if still {
            let step = dt / FOLDER_REDUCED_FADE;
            if (s.spring.value - open_target).abs() <= step.max(0.002) {
                s.spring = secant::motion::Sprung::at(open_target);
                false
            } else {
                s.spring.value += (open_target - s.spring.value).signum() * step;
                s.spring.velocity = 0.0;
                true
            }
        } else {
            let spring = if self.open { FOLDER_OPEN_SPRING } else { FOLDER_CLOSE_SPRING };
            s.spring.step(open_target, spring, dt, 0.002)
        };
        let progress = s.spring.value.clamp(0.0, 1.0);
        // The glyph opens with the folder, for a drop aimed into it, and
        // for the first beat of swallowing one.
        let glyph_target = if self.open || self.lit || absorb_age.is_some_and(|age| age < FOLDER_GULP) { 1.0 } else { 0.0 };
        let glyph_moving = if still {
            s.glyph = secant::motion::Sprung::at(glyph_target);
            false
        } else {
            s.glyph.step(glyph_target, FOLDER_GLYPH_SPRING, dt, 0.002)
        };
        let glyph_open = s.glyph.value;
        let (parts, coming_or_going) = self.parts(&mut s, now, moving.then_some(progress), still, toggled, rooms.as_ref());
        let (closing_rows, drawer_height) = if parts.is_some() {
            if !self.open && !moving {
                s.cached_rows.clear();
                s.cached_height = 0.0;
            }
            (Vec::new(), current_drawer_h)
        } else if !self.open && progress > 0.002 {
            (s.cached_rows.iter().map(|row| row.1.clone()).collect(), s.cached_height)
        } else {
            if !self.open && !moving {
                s.cached_rows.clear();
                s.cached_height = 0.0;
            }
            (Vec::new(), current_drawer_h)
        };
        drop(s);

        cx.animate_while(moving || glyph_moving || absorb_age.is_some() || coming_or_going);
        self.drawer = Some(FolderMotion {
            progress,
            animating: moving || (progress > 0.002 && progress < 0.998),
            opening: self.open,
            reduced: still,
            closing_rows,
            drawer_height,
            absorb_age,
            glyph_open,
            parts,
        });
        self.rooms = rooms;
        self
    }

    fn drop_hidden_rows(&mut self) {
        if !self.open && !self.keeps {
            self.rows.clear();
            self.row_heights.clear();
        }
    }

    fn shown_rows(&self) -> Vec<ShownRow> {
        self.rows.iter().zip(&self.row_heights).map(|(row, h)| (row.key_name().map(str::to_string), row.clone(), *h)).collect()
    }

    /// How a folder that keeps rows in sight while closed is put together
    /// now, and whether a row of it is still coming or going. The kept rows
    /// stand still as the others fold around them with the drawer's spring;
    /// while it is closed, rows come and go as a [`RowList`]'s do. `None`
    /// when it keeps none: its drawer folds as one.
    fn parts(&self, s: &mut FolderDrawerState, now: f64, moving: Option<f32>, still: bool, toggled: bool, rooms: Option<&super::drag::RoomsNow>) -> (Option<Vec<Part>>, bool) {
        if !self.open {
            let rows = self.shown_rows();
            let same = |a: &ShownRow, key: &str| a.0.as_deref() == Some(key);
            if still || toggled || !s.seen || s.window != self.window {
                s.born.clear();
                s.dying.clear();
            } else {
                let new: Vec<&String> = rows.iter().filter_map(|row| row.0.as_ref()).filter(|key| !s.kept.iter().any(|old| same(old, key))).collect();
                let gone: Vec<usize> = (0..s.kept.len()).filter(|&i| s.kept[i].0.as_ref().is_some_and(|key| !rows.iter().any(|row| same(row, key)))).collect();
                if new.len() <= BURST {
                    let quiet = |key: &String| rooms.is_some_and(|rooms| rooms.quiet.contains(key));
                    s.born.extend(new.into_iter().filter(|key| !quiet(key)).map(|key| (key.clone(), now)));
                }
                if gone.len() <= BURST {
                    for i in gone {
                        let lifted = rooms.and_then(|rooms| rooms.gone_quiet.as_ref());
                        if s.kept[i].0.as_ref().is_some_and(|key| lifted.is_some_and(|from| super::drag::is_source(from, key))) {
                            continue;
                        }
                        // Before the next row that stays.
                        let next = s.kept[i + 1..].iter().filter_map(|row| row.0.clone()).find(|key| rows.iter().any(|row| same(row, key)));
                        s.dying.push((now, next, s.kept[i].clone()));
                    }
                }
            }
            s.born.retain(|(key, at)| now - at < ARRIVE && rows.iter().any(|row| same(row, key)));
            s.dying.retain(|(at, _, gone)| now - at < DEPART && !rows.iter().any(|row| row.0 == gone.0));
            s.kept = rows;
        }
        s.window = self.window;
        s.seen = true;
        // How far open the drawer is, while it moves.
        let progress = moving.unwrap_or(if self.open { 1.0 } else { 0.0 });
        let coming_or_going = !self.open && !(s.born.is_empty() && s.dying.is_empty());
        if s.kept.is_empty() && s.dying.is_empty() || self.open && moving.is_none() {
            return (None, false);
        }
        // Each row in its place, with the height and ink it has now.
        // Under Reduce Motion the others fade in place, as a drawer does.
        let (room, ink) = match (still, self.open) {
            (true, _) => (1.0, progress),
            (false, true) => (progress, (progress * 1.5).min(1.0)),
            (false, false) => (progress, progress * progress),
        };
        let mut parts: Vec<Part> = Vec::new();
        let mut fold = |row: FoldedRow, h: f32, open: f32, ink: f32| match parts.last_mut() {
            Some(Part::Fold { rows, height, open: o, ink: k }) if *o == open && *k == ink && matches!(rows.last(), Some(FoldedRow::Here(_))) == matches!(row, FoldedRow::Here(_)) => {
                rows.push(row);
                *height += ROW_GAP + h;
            }
            _ => parts.push(Part::Fold { rows: vec![row], height: h, open, ink }),
        };
        if self.open {
            let quiet = |key: &String| rooms.is_some_and(|rooms| rooms.quiet.contains(key));
            for (i, (row, h)) in self.rows.iter().zip(&self.row_heights).enumerate() {
                let key = row.key_name().map(str::to_string);
                if key.as_ref().is_some_and(|key| quiet(key) || s.kept.iter().any(|kept| kept.0.as_ref() == Some(key))) {
                    fold(FoldedRow::Here(i), *h, 1.0, 1.0);
                } else {
                    fold(FoldedRow::Here(i), *h, room, ink);
                }
            }
        } else {
            // What stood open folds away between the rows that stay.
            let mut leaving = if moving.is_some() { s.cached_rows.as_slice() } else { &[] };
            // Rows that left, in front of `next`; without it, those with
            // nothing left behind them.
            let stays = |key: &String| s.kept.iter().any(|row| row.0.as_ref() == Some(key));
            let dying = |fold: &mut dyn FnMut(FoldedRow, f32, f32, f32), next: Option<&String>| {
                for (at, _, gone) in s.dying.iter().filter(|(_, before, _)| before.as_ref().filter(|key| stays(key)) == next) {
                    let t = ((now - at) / DEPART).clamp(0.0, 1.0) as f32;
                    fold(FoldedRow::Gone(gone.1.clone()), gone.2, 1.0 - t.powi(3), (1.0 - t / 0.4).max(0.0));
                }
            };
            for (i, (key, _, h)) in s.kept.iter().enumerate() {
                if let Some(at) = key.as_ref().and_then(|key| leaving.iter().position(|row| row.0.as_ref() == Some(key))) {
                    for gone in &leaving[..at] {
                        fold(FoldedRow::Gone(gone.1.clone()), gone.2, room, ink);
                    }
                    leaving = &leaving[at + 1..];
                }
                if key.is_some() {
                    dying(&mut fold, key.as_ref());
                }
                match key.as_ref().and_then(|key| s.born.iter().find(|(born, _)| born == key)) {
                    Some((_, at)) => {
                        let e = super::ease_out_cubic(((now - at) / ARRIVE) as f32);
                        fold(FoldedRow::Here(i), *h, e, ((e - 0.4) / 0.6).clamp(0.0, 1.0));
                    }
                    None => fold(FoldedRow::Here(i), *h, 1.0, 1.0),
                }
            }
            for gone in leaving {
                fold(FoldedRow::Gone(gone.1.clone()), gone.2, room, ink);
            }
            dying(&mut fold, None);
        }
        // A row at its full height stands on its own, out of any clip.
        let parts = parts
            .into_iter()
            .flat_map(|part| match part {
                Part::Fold { rows, open: 1.0, ink: 1.0, .. } if rows.iter().all(|row| matches!(row, FoldedRow::Here(_))) => rows
                    .into_iter()
                    .filter_map(|row| match row {
                        FoldedRow::Here(i) => Some(Part::Row(i)),
                        FoldedRow::Gone(_) => None,
                    })
                    .collect(),
                part => vec![part],
            })
            .collect();
        (Some(parts), coming_or_going)
    }
}

const FOLDER_ROW: &str = "kit-folder-row";
/// The key of the column a folder's rows stand in.
pub(super) const FOLDER_ROWS: &str = "rows";
const FOLDER_GROUP: &str = "kit-folder-group";

impl From<FolderRow> for El {
    fn from(mut f: FolderRow) -> El {
        f.drop_hidden_rows();
        let g = glaze(&f.theme);
        let open = f.open;
        let lit = f.lit;
        let drop_active = lit || f.in_drop;

        let (progress, animating, opening, reduced, closing_rows, drawer_full_height, absorb_age, glyph_sprung, parts) = match f.drawer {
            Some(m) => (m.progress, m.animating, m.opening, m.reduced, m.closing_rows, m.drawer_height, m.absorb_age, Some(m.glyph_open), m.parts),
            None => (if open { 1.0 } else { 0.0 }, false, open, false, Vec::new(), FolderRow::children_height(&f.row_heights), None, None, None),
        };
        // Its rows take presses and drops while it is open, and those a
        // closed folder keeps.
        let live = open || !f.rows.is_empty();
        let active_rows = if live { f.rows } else { closing_rows };
        // Kept rows never fold with a drawer.
        let animating = animating && parts.is_none() && (open || !live);
        let show_rows = !active_rows.is_empty() || parts.as_ref().is_some_and(|parts| !parts.is_empty());
        // How much of the card around the folder there is: all of it around
        // rows in sight, closed or not. It comes and goes with the rows.
        let framed = match &parts {
            Some(parts) => parts.iter().map(|part| if let Part::Fold { ink, .. } = part { *ink } else { 1.0 }).fold(0.0, f32::max),
            None if live && !open => 1.0,
            None => progress,
        };

        // Drop-into-folder catch-pulse choreography (0..FOLDER_ABSORB_DURATION):
        // brief open-and-snap-shut glyph gulp + subtle row catch scale + luminous
        // focus rim fade + rising `+1` badge beside the chevron.
        let (row_scale, glyph_open_gulp, glyph_scale, glyph_tilt, absorb_glow, plus_one_opacity, plus_one_dy) = match absorb_age {
            Some(age) => {
                let u = (age / FOLDER_ABSORB_DURATION).clamp(0.0, 1.0);
                let glow = (1.0 - u).powi(2);
                let badge_in = ((age + 0.015) / 0.06).clamp(0.0, 1.0);
                let badge_out = (1.0 - ((age - 0.24).max(0.0) / 0.18)).clamp(0.0, 1.0);
                let badge_alpha = badge_in * badge_out;
                if reduced {
                    (1.0, age < FOLDER_GULP, 1.0, 0.0, glow, badge_alpha, 0.0)
                } else {
                    let row_t = (age / 0.20).min(1.0);
                    let row_s = 1.0 + 0.028 * (std::f32::consts::PI * row_t).sin() * (-3.2 * age).exp();
                    let (g_open, g_scale, g_tilt) = if age < FOLDER_GULP {
                        let k = (std::f32::consts::PI * (age / FOLDER_GULP)).sin();
                        (true, 1.0 + 0.26 * k, -6.0 * k)
                    } else if age < 0.36 {
                        let k = (std::f32::consts::PI * ((age - FOLDER_GULP) / 0.17)).sin();
                        (false, 1.0 + 0.12 * k, 0.0)
                    } else {
                        (false, 1.0, 0.0)
                    };
                    let lift_t = (age / 0.14).clamp(0.0, 1.0);
                    let lift_ease = 1.0 - (1.0 - lift_t).powi(3);
                    (row_s, g_open, g_scale, g_tilt, glow, badge_alpha, 4.0 * (1.0 - lift_ease))
                }
            }
            None => (1.0, false, 1.0, 0.0, 0.0, 0.0, 0.0),
        };

        let glyph_is_open = open || lit || glyph_open_gulp;
        let glyph_ink: Paint = if lit || absorb_glow > 0.15 {
            Ink::Focus.into()
        } else if f.tinted_folder {
            Paint::Raw(Oklch::new(if f.theme.dark { 0.72 } else { 0.58 }, 0.16, 240.0), 1.0)
        } else {
            Ink::Quiet.into()
        };
        let drop_wash = if f.theme.dark {
            Paint::white(0.07)
        } else {
            Paint::white(super::frame::lift_alpha(0.045, super::frame::effective_surface_l(&f.theme)))
        };

        // Without `motion` the glyph is simply open or shut.
        let glyph_open = glyph_sprung.unwrap_or(if glyph_is_open { 1.0 } else { 0.0 });
        let folder_icon = icon(&super::folder_glyph(glyph_open)).size(16.0, 16.0).ink(glyph_ink).decorative();

        let mut glyph_box = row()
            .key("glyph")
            .size(ICON, ICON)
            .align(Align::Center)
            .justify(Justify::Center)
            .child(folder_icon);
        if (glyph_scale - 1.0).abs() > 0.001 {
            glyph_box = glyph_box.scale(glyph_scale);
        }
        if glyph_tilt.abs() > 0.01 {
            glyph_box = glyph_box.rotate(glyph_tilt);
        }

        let mut head = frame_row(&f.theme, g, lit, FOLDER_ROW)
            .key("folder")
            .padding_sides([ROW_LEAD + INDENT * f.indent as f32, 0.0, ROW_TRAIL + 2.0, 0.0])
            .gap(ICON_GAP)
            .role(Role::Button)
            .label(f.title.clone())
            .expanded(open)
            .child(glyph_box)
            .child({
                let weight = if lit || f.tinted_folder { 600.0 } else { 500.0 };
                let label_ink = if lit || absorb_glow > 0.2 || (f.tinted_folder && open) { Ink::Primary } else { Ink::Quiet };
                let mut label = text(f.title).font_size(TITLE_SIZE).weight(weight).ink(label_ink).fade_end(TITLE_FADE).grow();
                if f.renaming {
                    label = label.opacity(0.0);
                }
                label
            });
        if let Some(handler) = f.header_hover {
            head = head.on_hover(move |act, over| handler(act, over));
        }
        if plus_one_opacity > 0.01 {
            head = head.child(
                text("+1")
                    .key("absorb-badge")
                    .font_size(10.5)
                    .weight(600.0)
                    .ink(Ink::Focus)
                    .opacity(plus_one_opacity)
                    .translate(0.0, plus_one_dy)
                    .decorative(),
            );
        }
        head = head.child(
            row()
                .key("disclosure")
                .size(DISCLOSURE, DISCLOSURE)
                .align(Align::Center)
                .justify(Justify::Center)
                .rotate(if open { 90.0 } else { 0.0 })
                .animate_look(motion::SNAPPY)
                .child(mark(Glyph::ChevronRight, 10.0, if lit { Ink::Primary } else { Ink::Faint })),
        );
        if absorb_glow > 0.01 {
            head = head.child(
                el()
                    .key("absorb-glow")
                    .left(0.0)
                    .right(0.0)
                    .top(0.0)
                    .bottom(0.0)
                    .radius(ROW_RADIUS)
                    .squircle()
                    .border_place(BorderPlace::Inside)
                    .fill(drop_wash)
                    .hairline(Ink::Focus)
                    .opacity(absorb_glow)
                    .pass_through()
                    .decorative(),
            );
        }
        if (row_scale - 1.0).abs() > 0.0005 {
            head = head.scale(row_scale);
        }
        if lit {
            head = head.hairline(Ink::Focus);
        }
        if let Some(toggle) = f.press.handler.clone() {
            head = head.on_key(move |act, press| {
                let wants = match press.key {
                    Key::Right => !open,
                    Key::Left => open,
                    _ => false,
                };
                if wants && press.modifiers.is_empty() {
                    act.at_once();
                    toggle(act, Modifiers::NONE);
                    Handled::Yes
                } else {
                    Handled::No
                }
            });
        }
        // Dropped on the row itself, by band: its top (and, for what does
        // not go into folders, down to its middle) is left to the list
        // around it, before the folder; its generous middle (20%..80%) goes
        // in; below, the first of the rows under it (with none, the list's
        // after it).
        for (n, band) in f.bands.iter().enumerate() {
            let from_into = match &band.into {
                Some(into) => {
                    let middle = el().key(format!("into-{n}")).left(0.0).right(0.0).top(ROW_HEIGHT * 0.2).height(ROW_HEIGHT * 0.6);
                    head = head.child(into(middle));
                    0.8
                }
                None => 0.5,
            };
            if live {
                let below = el().key(format!("below-{n}")).left(0.0).right(0.0).top(ROW_HEIGHT * from_into).bottom(0.0);
                head = head.child((band.slots)(below, 0, true, f.rooms.as_ref().and_then(|r| r.home)));
            }
        }
        let head = f.press.apply(head);
        let style = f.folder_style;
        let dark = f.theme.dark;
        let lineage_hover = if dark {
            Paint::white(0.045)
        } else {
            Paint::white(super::frame::lift_alpha(0.025, super::frame::effective_surface_l(&f.theme)))
        };
        let mut container = column()
            .fill_width()
            .radius(ROW_RADIUS + 2.5)
            .squircle()
            .border_place(BorderPlace::Inside)
            .group(FOLDER_GROUP);
        let hover_card: Option<El> = if !drop_active && show_rows && style == FolderStyle::Clean {
            let card_fill = if dark { Paint::white(0.05 * framed) } else { Paint::white(0.34 * framed) };
            let card_rim = if dark { Paint::white(0.10 * framed) } else { Paint::black(0.07 * framed) };
            Some(
                el()
                    .key("folder-hover-card")
                    .left(-2.5)
                    .right(-2.5)
                    .top(0.0)
                    .bottom(0.0)
                    .radius(ROW_RADIUS + 2.5)
                    .squircle()
                    .border_place(BorderPlace::Inside)
                    .fill(Paint::Clear)
                    .hairline(Paint::Clear)
                    .group_hover(FOLDER_GROUP, move |s| s.fill(card_fill.clone()).hairline(card_rim.clone()))
                    .pass_through()
                    .decorative(),
            )
        } else {
            None
        };
        if show_rows && style == FolderStyle::Clean {
            container = container.padding_sides([0.0, 2.5 * framed, 0.0, 2.5 * framed]);
        }
        container = if drop_active {
            container.fill(drop_wash).hairline(Ink::Focus).animate_look(motion::SNAPPY)
        } else if show_rows && style == FolderStyle::Clean {
            // Clear at rest, a frosted card while the pointer is in the group.
            container.fill(Paint::Clear).hairline(Paint::Clear)
        } else if show_rows && open {
            match style {
                FolderStyle::Classic => container
                    .fill(Paint::Clear)
                    .hairline(Paint::Clear)
                    .hover(move |s| s.fill(lineage_hover).hairline(g.rule)),
                // Steady frosted tray when open — zero hover flicker, zero line.
                FolderStyle::Card => {
                    let card_fill = if dark { Paint::white(0.045) } else { Paint::white(0.32) };
                    let card_rim = if dark { Paint::white(0.09) } else { Paint::black(0.07) };
                    container
                        .padding_sides([0.0, 0.0, 0.0, 3.0])
                        .fill(card_fill)
                        .hairline(card_rim)
                }
                FolderStyle::Clean => container
                    .padding_sides([0.0, 0.0, 0.0, 2.0 * progress])
                    .fill(Paint::Clear)
                    .hairline(Paint::Clear),
                // Pocket and Thread never flash a container box on hover.
                FolderStyle::Pocket | FolderStyle::Thread => {
                    container.fill(Paint::Clear).hairline(Paint::Clear)
                }
            }
        } else {
            container.fill(Paint::Clear).hairline(Paint::Clear)
        };
        container = container.children(hover_card).child(head);
        if let Some(key) = f.key {
            container = container.key(key);
        }
        if show_rows {
            let rail_x = ROW_LEAD + INDENT * f.indent as f32 + ICON * 0.5 - 0.5;
            let guide: Option<El> = match style {
                FolderStyle::Classic => Some(
                    el()
                        .key("guide")
                        .left(rail_x - 0.25)
                        .top(2.0)
                        .bottom(6.0)
                        .width(1.5)
                        .radius(0.75)
                        .fill(if drop_active { Paint::Ink(Ink::Focus) } else { Paint::Ink(Ink::Faint) })
                        .opacity(if drop_active { 0.85 } else { 0.24 })
                        .group_hover(FOLDER_GROUP, move |s| s.opacity(if drop_active { 0.85 } else { 0.45 }))
                        .pass_through()
                        .decorative(),
                ),
                FolderStyle::Thread => {
                    let mid = if drop_active {
                        Paint::Ink(Ink::Focus)
                    } else if dark {
                        Paint::white(0.18)
                    } else {
                        Paint::black(0.13)
                    };
                    let thread = secant::paint::Gradient::vertical()
                        .stop(0.0, Paint::Clear)
                        .stop(0.18, mid.clone())
                        .stop(0.82, mid)
                        .stop(1.0, Paint::Clear);
                    Some(
                        el()
                            .key("guide")
                            .left(rail_x)
                            .top(4.0)
                            .bottom(6.0)
                            .width(1.0)
                            .fill(thread)
                            .pass_through()
                            .decorative(),
                    )
                }
                FolderStyle::Clean | FolderStyle::Card | FolderStyle::Pocket => None,
            };

            // Origin-anchored micro-fan during open/close: items subtly fan out
            // from the folder mouth as it opens and tuck cleanly back in on close.
            let styled_rows: Vec<El> = if parts.is_some() {
                active_rows
            } else if animating && !reduced {
                let tuck = 1.0 - progress;
                active_rows
                    .into_iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let dy = -tuck * (i.min(6) as f32) * 3.5;
                        let r = if dy.abs() > 0.05 { r.translate(0.0, dy) } else { r };
                        if !open { r.pass_through() } else { r }
                    })
                    .collect()
            } else if !live {
                active_rows.into_iter().map(|r| r.pass_through()).collect()
            } else {
                active_rows
            };

            let mut rows = column().key(FOLDER_ROWS).fill_width().gap(ROW_GAP).role(Role::Group).children(guide);
            if style == FolderStyle::Pocket {
                let pocket_fill = if dark { Paint::black(0.18) } else { Paint::black(0.038) };
                let pocket_rim = if dark { Paint::white(0.07) } else { Paint::black(0.06) };
                rows = rows
                    .padding_sides([2.0, 3.0, 2.0, 3.0])
                    .radius(ROW_RADIUS)
                    .squircle()
                    .fill(pocket_fill)
                    .hairline(pocket_rim);
                if dark {
                    rows = rows.shadow(Shadow::inner(1.0, 2.0).paint(Paint::black(0.28)));
                }
            }
            rows = if let Some(parts) = parts {
                let rooms = f.rooms.unwrap_or_else(super::drag::RoomsNow::none);
                let count = styled_rows.len();
                let rows = rows.children(part_rows(parts, styled_rows, &rooms, &f.drops));
                f.drops.iter().fold(rows, |rows, d| d(rows, count, true, rooms.home))
            } else if live {
                match &f.rooms {
                    Some(rooms) => {
                        let count = styled_rows.len();
                        let rows = rows.children(with_rooms(styled_rows, rooms, &f.drops));
                        f.drops.iter().fold(rows, |rows, d| d(rows, count, true, rooms.home))
                    }
                    None => dropping(rows, styled_rows, &f.drops),
                }
            } else {
                rows.children(styled_rows).pass_through()
            };

            if animating {
                let rows_opacity = if reduced {
                    progress
                } else if opening {
                    (progress * 1.5).clamp(0.0, 1.0)
                } else {
                    (progress * progress).clamp(0.0, 1.0)
                };
                if reduced {
                    // Reduce Motion: crossfade in place with zero vertical travel.
                    rows = rows.opacity(rows_opacity).margin_sides([0.0, ROW_GAP, 0.0, 0.0]);
                    container = container.child(rows);
                } else {
                    // Clipped spring height drawer: items below glide in exact
                    // lockstep with the drawer bottom — zero overlap, ever.
                    let drawer_h = (drawer_full_height * progress).max(0.0);
                    rows = rows.opacity(rows_opacity).translate(0.0, (1.0 - progress) * -8.0);
                    let drawer = column()
                        .key("drawer")
                        .fill_width()
                        .height(drawer_h)
                        .margin_sides([0.0, ROW_GAP * progress, 0.0, 0.0])
                        .clip()
                        .child(rows);
                    container = container.child(drawer);
                }
            } else {
                // Settled open: unconstrained natural height so drag rooms and
                // nested items size freely without clipping.
                rows = rows.margin_sides([0.0, ROW_GAP, 0.0, 0.0]);
                container = container.child(rows);
            }
        }
        container
    }
}

/// A section's header: its name, quiet and small, and optionally an action
/// shown while the pointer is on it ("Clear") and a collapse toggle.
pub struct SectionHeader {
    theme: Theme,
    title: String,
    action: Option<(String, Handler)>,
    collapse: Option<(bool, Handler)>,
    focusable: bool,
}

pub fn section_header(cx: &impl Themed, title: impl Into<String>) -> SectionHeader {
    SectionHeader { theme: cx.kit_theme().clone(), title: title.into(), action: None, collapse: None, focusable: false }
}

impl SectionHeader {
    /// A text button at the end, shown while the pointer is on the header.
    pub fn action(mut self, label: impl Into<String>, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.action = Some((label.into(), Rc::new(handler)));
        self
    }

    /// Whether Tab reaches its toggle and action (not by default).
    pub fn focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    /// Make the header a toggle for its section, `collapsed` or not.
    pub fn collapsible(mut self, collapsed: bool, on_toggle: impl Fn(&mut Act) + 'static) -> Self {
        self.collapse = Some((collapsed, Rc::new(on_toggle)));
        self
    }
}

const SECTION: &str = "kit-section";

impl From<SectionHeader> for El {
    fn from(h: SectionHeader) -> El {
        let g = glaze(&h.theme);
        let mut el = row()
            .fill_width()
            .height(HEADER_HEIGHT)
            .margin_sides([0.0, SECTION_GAP, 0.0, 0.0])
            .padding_sides([ROW_LEAD, 0.0, ROW_TRAIL, 0.0])
            .gap(STEP)
            .align(Align::Center)
            .group(SECTION)
            .child(text(h.title.clone()).font_size(11.0).weight(600.0).ink(Ink::Faint).truncate().grow());
        if let Some((collapsed, toggle)) = h.collapse {
            el = el
                .radius(ROW_RADIUS)
                .role(Role::Button)
                .label(h.title.clone())
                .expanded(!collapsed)
                .focusable_if(h.focusable)
                .cursor(Cursor::Pointer)
                .hover(move |s| s.fill(g.row_hover))
                .on_press(move |act| toggle(act))
                .child(
                    row()
                        .key("disclosure")
                        .rotate(if collapsed { 0.0 } else { 90.0 })
                        .opacity(0.0)
                        .group_hover(SECTION, |s| s.opacity(1.0))
                        .child(mark(Glyph::ChevronRight, 10.0, Ink::Faint)),
                );
        } else {
            el = el.role(Role::Group).label(h.title.clone());
        }
        if let Some((label, act_on)) = h.action {
            el = el.child(
                row()
                    .key("action")
                    .height(HEADER_HEIGHT - STEP)
                    .padding_xy(2.0 * STEP, 0.0)
                    .radius(5.0)
                    .align(Align::Center)
                    .opacity(0.0)
                    .group_hover(SECTION, move |s| s.opacity(1.0).fill(g.row_hover))
                    .focused(|s| s.opacity(1.0))
                    .role(Role::Button)
                    .label(format!("{label} {}", h.title))
                    .focusable_if(h.focusable)
                    .cursor(Cursor::Pointer)
                    .on_press(move |act| act_on(act))
                    .child(text(label).font_size(10.5).weight(600.0).ink(Ink::Quiet)),
            );
        }
        el
    }
}

/// The space's header at the top of its tabs:
/// the space's icon, in its identity hue on the
/// rows' favicon column, and its name, one row high. A press
/// going down folds or unfolds the space's saved rows; a secondary press
/// anywhere on it, or the "…" that shows while the pointer is on it,
/// opens the space's menu (at the pointer). Under the pointer the icon
/// becomes a chevron; folded with saved rows in it, the chevron stays.
/// A tab dragged over it lights it: dropped, it is saved at the top.
pub struct SpacePill {
    theme: Theme,
    name: String,
    icon: Option<SpaceIcon>,
    seed: Option<Seed>,
    collapsed: bool,
    has_saved: bool,
    toggle: Option<Handler>,
    menu: Option<Rc<dyn Fn(&mut Act, Pointer)>>,
    lit: bool,
    /// The list a drop on it lands at the top of.
    list: Option<String>,
    drops: Vec<Box<dyn FnOnce(El) -> El>>,
    menu_press: MenuPress,
}

pub fn space_pill(cx: &impl Themed, name: impl Into<String>) -> SpacePill {
    SpacePill { theme: cx.kit_theme().clone(), name: name.into(), icon: None, seed: None, collapsed: false, has_saved: true, toggle: None, menu: None, lit: false, list: None, drops: Vec::new(), menu_press: MenuPress::Through }
}


/// Space header plate inset: flush with the sidebar rows below it so an
/// active saved row never sticks out past the header.
const SPACE_PLATE_INSET: f32 = 0.0;
const SPACE_HEADER_GROUP: &str = "kit-space-header";

impl SpacePill {
    /// The space's icon: a Phosphor icon, an emoji or a glyph. Without one,
    /// a dot in the space's identity hue.
    pub fn icon(mut self, icon: SpaceIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The space's icon as stored (`phosphor:<name>`, an emoji or
    /// a letter; see [`SpaceIcon::parse`]).
    pub fn mark(mut self, mark: impl Into<String>) -> Self {
        self.icon = SpaceIcon::parse(&mark.into());
        self
    }

    /// The seed its icon takes its identity hue from: by default the
    /// theme's, which is the space's when the pill is built in it.
    pub fn seed(mut self, seed: Seed) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Whether the saved rows are folded, and whether there are any.
    pub fn collapsed(mut self, collapsed: bool, has_saved: bool) -> Self {
        self.collapsed = collapsed;
        self.has_saved = has_saved;
        self
    }

    /// A press going down on it: fold or unfold the saved rows.
    pub fn on_toggle(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.toggle = Some(Rc::new(handler));
        self
    }

    /// Its menu: a secondary press anywhere on it, or a press on its "…",
    /// at the pointer.
    pub fn on_menu(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.menu = Some(Rc::new(handler));
        self
    }

    /// How its menu press answers the host: by default it is left to
    /// the host.
    pub fn menu_press(mut self, answer: MenuPress) -> Self {
        self.menu_press = answer;
        self
    }

    /// A `T` dropped on the space's header goes to the top of its saved
    /// rows: while one is over it, it lights and the
    /// room opens at the top of the row list labelled `list` (its Saved).
    ///
    /// The header is that list's first hole, the very place its top room
    /// is: over it, the pointer aims there, one tap as it arrives and none
    /// as it moves on it or on into the room.
    pub fn on_drop<T: Any + Clone>(mut self, list: &str, handler: impl Fn(&mut Act, T) + 'static) -> Self {
        self.list = Some(list.to_string());
        self.drops.push(Box::new(header_drop(list.to_string(), handler)));
        self
    }

    /// Read the drag (call last): lit while a drop on it would land.
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        let top = self.list.clone().map(|list| super::drag::DropAim::Slot { list, hole: 0 });
        self.lit = top.is_some() && cx.read::<super::drag::ChromeDrag>().target == top;
        self
    }
}

/// What a drop of `T` on a space's header does: lands at the top of the
/// row list `list`. Also for a stand-in over the header's rest place (a
/// sidebar's catch that holds still while the header moves).
pub fn header_drop<T: Any + Clone>(list: String, handler: impl Fn(&mut Act, T) + 'static) -> impl FnOnce(El) -> El {
    move |el: El| {
        let top = super::drag::DropAim::Slot { list: list.clone(), hole: 0 };
        let over = top.clone();
        el.on_drop::<T>(move |act, payload, _| {
            super::drag::landed_on(act, Some(top.clone()));
            handler(act, payload)
        })
        .on_drag_over::<T>(move |act, _| {
            super::drag::clear_middle(act);
            super::drag::retarget(act, Some(over.clone()));
        })
        .on_drag_enter::<T>(super::drag::keep_aim)
        .on_drag_leave::<T>(super::drag::leave_aim)
    }
}

impl From<SpacePill> for El {
    fn from(p: SpacePill) -> El {
        let g = glaze(&p.theme);
        let collapsed = p.collapsed;
        // Keep the fixed header quieter than tabs scrolling immediately below it.
        let name_ink = if p.lit { Ink::Primary } else { Ink::Faint };
        let mark_opacity = if p.lit { 1.0 } else if p.theme.dark { 0.68 } else { 0.52 };
        // Folded with saved rows in it, the chevron stays: there is more.
        let identity = !collapsed || !p.has_saved;
        let chevron = || mark(if collapsed { Glyph::ChevronRight } else { Glyph::ChevronDown }, 13.0, Ink::Faint);
        let slot = row().key("icon").size(ICON, ICON).align(Align::Center).justify(Justify::Center);
        let slot = if identity {
            let hue = Paint::Raw(identity_mark(p.seed.unwrap_or_else(|| p.theme.seed()), p.theme.surface.l, 1.0), 1.0);
            let icon = match &p.icon {
                Some(icon) => space_icon_el(icon, ICON, hue),
                None => el_dot(hue, 7.0),
            };
            stack()
                .size(ICON, ICON)
                .child(
                    row().key("at-rest").size(ICON, ICON)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .opacity(mark_opacity)
                        .group_hover(SPACE_HEADER_GROUP, |s| s.opacity(0.0))
                        .child(icon),
                )
                .child(row().key("chevron").size(ICON, ICON).align(Align::Center).justify(Justify::Center).opacity(0.0).group_hover(SPACE_HEADER_GROUP, |s| s.opacity(1.0)).child(chevron()))
                .into()
        } else {
            slot.child(chevron())
        };
        let mut el = row()
            .key("space-header")
            .fill_width()
            .height(ROW_HEIGHT)
            .padding_sides([ROW_LEAD, 0.0, ROW_LEAD, 0.0])
            .gap(ICON_GAP)
            .align(Align::Center)
            .group(SPACE_HEADER_GROUP)
            .radius(ROW_RADIUS)
            .squircle()
            // A tab over it that would be saved lights the whole row.
            .fill(if p.lit { g.row_press } else { Paint::Clear })
            .role(Role::Button)
            .label(p.name.clone())
            .description("Space")
            .expanded(!collapsed)
            .cursor(Cursor::Pointer)
            // The hover plate, inset to the sidebar's gutter line.
            .child(
                el().key("plate")
                    .left(SPACE_PLATE_INSET)
                    .right(SPACE_PLATE_INSET)
                    .top(0.0)
                    .bottom(0.0)
                    .radius(ROW_RADIUS)
                    .squircle()
                    .fill(g.row_hover)
                    .opacity(0.0)
                    .group_hover(SPACE_HEADER_GROUP, |s| s.opacity(1.0))
                    .decorative(),
            )
            .child(slot)
            .child(
                text(p.name)
                    .font_size(13.0)
                    .weight(600.0)
                    .ink(name_ink)
                    .group_hover(SPACE_HEADER_GROUP, |s| s.ink(Ink::Primary))
                    .truncate()
                    .grow(),
            );
        if let Some(menu) = p.menu.clone() {
            // The "…": shown while the pointer is on the header; its press
            // opens the menu and does not fold the rows.
            let dots = menu.clone();
            // Distinct pill wash over the already-hovered header plate: at rest
            // transparent, on hover a crisp squircle highlight, on press a
            // deeper wash + tactile scale detent.
            let dots_hover = if p.theme.dark { Paint::white(0.14) } else { Paint::black(0.09) };
            let dots_press = if p.theme.dark { Paint::white(0.22) } else { Paint::black(0.15) };
            // (Its holder shows with the header's hover; the button itself
            // takes its own.)
            el = el.child(
                row()
                    .key("space-menu")
                    .margin_sides([STEP, 0.0, 0.0, 0.0])
                    .opacity(0.0)
                    .group_hover(SPACE_HEADER_GROUP, |s| s.opacity(1.0))
                    .child(
                        row()
                            .key("space-menu-dots")
                            .size(24.0, 24.0)
                            .radius(6.0)
                            .squircle()
                            .align(Align::Center)
                            .justify(Justify::Center)
                            .fill(Paint::Clear)
                            .hover(move |s| s.fill(dots_hover))
                            .pressed(move |s| s.fill(dots_press).scale(0.94))
                            .animate_look(motion::SNAPPY)
                            .cursor(Cursor::Pointer)
                            .role(Role::Button)
                            .label("Space menu")
                            // Own the primary press separately from the header.
                            // The pointer callback supplies the original menu anchor.
                            .on_press_down(|_| {})
                            .on_pointer_down(move |act, p| {
                                if p.button == Button::Primary && !p.modifiers.ctrl {
                                    dots(act, p);
                                }
                            })
                            .child(mark(Glyph::More, 15.0, Ink::Quiet).hover(|s| s.ink(Ink::Primary)).animate_look(motion::SNAPPY)),
                    ),
            );
            el = el.on_context_menu(move |act, p| menu(act, p)).menu_press(p.menu_press);
        }
        if let Some(toggle) = p.toggle {
            let keys = toggle.clone();
            el = el
                .on_pointer_down(move |act, p| {
                    if p.button == Button::Primary && !p.modifiers.ctrl {
                        toggle(act);
                    }
                })
                // Assistive technology's press folds it too.
                .on_press(move |act| {
                    if !act.by_pointer() {
                        keys(act);
                    }
                });
        }
        for drop in p.drops {
            el = drop(el);
        }
        el
    }
}

fn el_dot(paint: Paint, size: f32) -> El {
    el().size(size, size).radius(size / 2.0).fill(paint).decorative()
}

/// The space switcher: a dot per space, the active one larger and
/// brighter, each a tab named for its space (with its name as a tooltip)
/// that a secondary click can open a menu on, and a "New Space" button.
/// When focusable, Left and Right move between spaces.
pub struct SpaceDots {
    theme: Theme,
    names: Vec<String>,
    active: usize,
    focusable: bool,
    on_pick: Option<Rc<dyn Fn(&mut Act, usize)>>,
    on_context_menu: Option<Rc<dyn Fn(&mut Act, usize, Pointer)>>,
    on_add: Option<Handler>,
    menu_press: MenuPress,
}

pub fn space_dots(cx: &impl Themed) -> SpaceDots {
    SpaceDots { theme: cx.kit_theme().clone(), names: Vec::new(), active: 0, focusable: false, on_pick: None, on_context_menu: None, on_add: None, menu_press: MenuPress::Through }
}

impl SpaceDots {
    pub fn space(mut self, name: impl Into<String>) -> Self {
        self.names.push(name.into());
        self
    }

    pub fn spaces<I: IntoIterator<Item = S>, S: Into<String>>(mut self, names: I) -> Self {
        self.names.extend(names.into_iter().map(Into::into));
        self
    }

    pub fn active(mut self, index: usize) -> Self {
        self.active = index;
        self
    }

    /// Whether Tab reaches the spaces and the New Space button (not by
    /// default).
    pub fn focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    pub fn on_pick(mut self, handler: impl Fn(&mut Act, usize) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// A secondary click on space `index`.
    pub fn on_context_menu(mut self, handler: impl Fn(&mut Act, usize, Pointer) + 'static) -> Self {
        self.on_context_menu = Some(Rc::new(handler));
        self
    }

    /// How a menu press on a space answers the host: by default it is
    /// left to the host.
    pub fn menu_press(mut self, answer: MenuPress) -> Self {
        self.menu_press = answer;
        self
    }

    /// The "New Space" button.
    pub fn on_add(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_add = Some(Rc::new(handler));
        self
    }
}

impl From<SpaceDots> for El {
    fn from(d: SpaceDots) -> El {
        let g = glaze(&d.theme);
        let count = d.names.len();
        let active = d.active.min(count.saturating_sub(1));
        let pick = d.on_pick.clone();
        let mut dots = row().gap(2.0).align(Align::Center).role(Role::TabList).label("Spaces");
        if let Some(pick) = pick.clone() {
            let stops: Rc<Vec<String>> = Rc::new((0..count).map(|i| format!("space-dot-{i}")).collect());
            dots = dots.on_key(move |act, press| {
                let me = format!("space-dot-{active}");
                crate::behave::Roving::TABS.focus(act, &press, &stops, &me, |act, to| pick(act, to))
            });
        }
        for (i, name) in d.names.iter().enumerate() {
            let on = i == active;
            let theme = d.theme.clone();
            let tip = name.clone();
            let mut dot = row()
                .key(format!("space-dot-{i}"))
                .size(20.0, 20.0)
                .radius(10.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .hover(move |s| s.fill(g.row_hover))
                .role(Role::Tab)
                .label(name.clone())
                .selected(on)
                .focusable_if(d.focusable)
                .cursor(Cursor::Pointer)
                .tooltip(move || crate::tooltip(&theme, tip.clone()).layer(Place::TOOLTIP))
                .child(
                    el().key("dot")
                        .size(7.0, 7.0)
                        .radius(3.5)
                        .fill(Paint::Ink(if on { Ink::Primary } else { Ink::Faint }))
                        .opacity(if on { 1.0 } else { 0.55 })
                        .scale(if on { 1.15 } else { 0.85 })
                        .animate_look(motion::SNAPPY)
                        .decorative(),
                );
            if let Some(pick) = pick.clone() {
                dot = dot.press_scale(0.94).pressed(move |s| s.fill(g.row_press)).on_press(move |act| pick(act, i));
            }
            if let Some(menu) = d.on_context_menu.clone() {
                dot = dot.on_context_menu(move |act, p| menu(act, i, p)).menu_press(d.menu_press);
            }
            dots = dots.child(dot);
        }
        let mut el = row().fill_width().height(ROW_HEIGHT).padding_xy(4.0, 0.0).align(Align::Center).justify(Justify::Center).gap(4.0).child(dots);
        if let Some(add) = d.on_add {
            el = el.child(row_button(g, Glyph::Plus, "New Space".into(), d.focusable, ButtonOn::Release, add).key("add-space"));
        }
        el
    }
}
