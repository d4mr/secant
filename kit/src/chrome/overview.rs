//! Library · Spaces:
//! every space at once, a row of full-height columns, each in its own
//! space's colours, over an opaque stage in the active space's.
//!
//! * The stage grows out of the sidebar: its right edge travels from the
//!   panel's edge to the window's on the layout spring (response
//!   0.265 s, damping 0.91), fully opaque by a third of the way, and draws
//!   back the same way; opening and closing mid-flight turn it around with
//!   its momentum.
//! * A column shows what that space's sidebar shows: its favourites and
//!   saved rows, a hairline, its open tabs. Pressing a row goes to it;
//!   pressing the header goes to the space.
//! * Rows can carry a move handler to another identified column. The
//!   default open-tab handler stays within a profile. Only a release
//!   without a drag opens a row.
//!   Ordered rows in the full-window overview use the sidebar's drag
//!   rooms and landing ghost. The column catches drops below the list
//!   as an append to the matching section.
//! * Keys: Left and Right pick a column (the slot after the last is New
//!   Space), Up and Down a row in it (the header is the first), Enter goes,
//!   Escape closes. The first arrow lands on the current space's header.
//! * The strip scrolls sideways when the columns outrun it. An arrow brings
//!   the cursor's column into view, and opening or a change of current space
//!   brings that space's column, each by as little as it takes.
//!
//! The app keeps the spaces and their rows; the kit keeps the reveal, the
//! keyboard cursor and the drag's light.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use secant::motion::Spring;
use secant::paint::Gradient;
use secant::prelude::*;
use secant::theme::Theme;
use secant::Ghost;

use super::drag::{Sprung, plate};
use super::rows::{TITLE_FADE, TITLE_SIZE, frame_row};
use super::spacing::{ICON, ROW_HEIGHT, ROW_LEAD};
use super::{Glyph, SpaceIcon, candy_rim, contact_shadow, frame_gradient, glaze, mark};
use crate::{Finish, Kit, Themed, button};

const COLUMN_GAP: f32 = 12.0;
/// The Library rail plate's inset: the strip's leading pad makes the
/// plate-to-column gap one `COLUMN_GAP`.
const RAIL_INSET: f32 = 8.0;
const STRIP_PAD: f32 = COLUMN_GAP - RAIL_INSET;
const COLUMN_RADIUS: f32 = 14.0;
/// Clear of the traffic lights.
const TOP_CLEAR: f32 = 40.0;
/// A sidebar row plus the grid's 8.
const HEADER_H: f32 = 36.0;
/// `reveal` is a 0..1 fraction: it rests much closer in than points do.
const REVEAL_REST: f32 = 0.002;
const PAD: f32 = 4.0;
const GAP: f32 = 8.0;
const ROW_GROUP: &str = "kit-overview-row";

/// A row in a column: a favourite, a saved row or folder, or an open tab.
#[derive(Clone)]
pub struct OverviewRow {
    title: String,
    favicon: Option<Bitmap>,
    folder: bool,
    active: bool,
    move_to: Option<RowMove>,
    anchor: Option<String>,
    favorite: bool,
    place: Option<Place>,
}

pub fn overview_row(title: impl Into<String>) -> OverviewRow {
    OverviewRow { title: title.into(), favicon: None, folder: false, active: false, move_to: None, anchor: None, favorite: false, place: None }
}

impl OverviewRow {
    pub fn favicon(mut self, favicon: &Bitmap) -> Self {
        self.favicon = Some(favicon.clone());
        self
    }

    /// A folder: drawn open, and pressing it goes to the space alone.
    pub fn folder(mut self, folder: bool) -> Self {
        self.folder = folder;
        self
    }

    /// Capture the source identity at drag start. The drop supplies the
    /// destination space ID and profile from the receiving card.
    pub fn on_move_to(mut self, handler: impl Fn(&mut Act, &str, &str) + 'static) -> Self {
        self.move_to = Some(Rc::new(handler));
        self
    }

    /// Stable sibling identity, including for non-draggable folder rows.
    pub fn anchor(mut self, id: impl Into<String>, favorite: bool) -> Self {
        self.anchor = Some(id.into());
        self.favorite = favorite;
        self
    }

    /// An ordered drop supplies the receiving space, profile and the
    /// sibling to insert before (None appends within the row's section).
    pub fn on_place(mut self, handler: impl Fn(&mut Act, &str, &str, Option<&str>) + 'static) -> Self {
        self.place = Some(Rc::new(handler));
        self
    }

    /// The window's active tab.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}

/// One space's column.
pub struct OverviewColumn {
    theme: Theme,
    name: String,
    icon: Option<SpaceIcon>,
    profile_key: String,
    profile_name: String,
    current: bool,
    id: String,
    host_bound: bool,
    saved: Vec<OverviewRow>,
    tabs: Vec<OverviewRow>,
}

/// A column for the space named `name`, in its own theme.
pub fn overview_column(theme: &impl Themed, name: impl Into<String>) -> OverviewColumn {
    OverviewColumn { theme: theme.kit_theme().clone(), name: name.into(), icon: None, profile_key: String::new(), profile_name: String::new(), current: false, id: String::new(), host_bound: true, saved: Vec::new(), tabs: Vec::new() }
}

impl OverviewColumn {
    /// The space's icon as stored ([`SpaceIcon::parse`]): an emoji
    /// or a letter, or `phosphor:<name>`. Empty or another namespace leaves
    /// the globe.
    pub fn icon(mut self, icon: impl AsRef<str>) -> Self {
        self.icon = SpaceIcon::parse(icon.as_ref());
        self
    }

    /// The space's icon, already parsed: the same mark the rail shows.
    pub fn space_icon(mut self, icon: SpaceIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Stable space identity for rows using their own move handlers.
    pub fn space_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// A hostless space can still have a session waiting to be restored.
    pub fn host_bound(mut self, bound: bool) -> Self {
        self.host_bound = bound;
        self
    }

    /// Stable identity for chip selection and drop routing. Never displayed.
    pub fn profile(mut self, key: impl Into<String>) -> Self {
        self.profile_key = key.into();
        self
    }

    /// Current display name for the card, filter chips and text search.
    pub fn profile_name(mut self, name: impl Into<String>) -> Self {
        self.profile_name = name.into();
        self
    }

    /// The window's current space: its column stands a little higher.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// A favourite or saved row (favourites first, then saved, as the
    /// sidebar has them).
    pub fn saved(mut self, row: OverviewRow) -> Self {
        self.saved.push(row);
        self
    }

    /// An open tab: it can be dragged to another space.
    pub fn tab(mut self, row: OverviewRow) -> Self {
        self.tabs.push(row);
        self
    }
}

/// What a press in a column picks: its `n`th saved row or open tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverviewPick {
    Saved(usize),
    Tab(usize),
}

type Place = Rc<dyn Fn(&mut Act, &str, &str, Option<&str>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section { Favorites, Pinned, Open }

#[derive(Clone)]
struct Placement {
    space: String,
    profile: String,
    section: Section,
    anchor: String,
    send: Place,
}

impl Placement {
    fn accepts(&self, section: Section, profile: &str) -> bool {
        self.section == section && (section != Section::Favorites || self.profile == profile)
    }
}

type RowMove = Rc<dyn Fn(&mut Act, &str, &str)>;

#[derive(Clone)]
enum OverviewDrag {
    Tab { from: usize, tab: usize, profile: String },
    Row { source: String, send: RowMove },
}

impl OverviewDrag {
    fn accepts(&self, index: usize, id: &str, profile: &str) -> bool {
        match self {
            Self::Tab { from, profile: origin, .. } => *from != index && origin == profile,
            Self::Row { source, .. } => !id.is_empty() && source != id,
        }
    }

    fn drop_on(&self, act: &mut Act, index: usize, id: &str, profile: &str, take: &Option<Move>) {
        if self.accepts(index, id, profile) {
            match self {
                Self::Tab { from, tab, .. } => {
                    if let Some(take) = take {
                        take(act, *from, *tab, index);
                    }
                }
                Self::Row { send, .. } => send(act, id, profile),
            }
        }
    }
}

/// The press fires on release. A lifted drag consumes it, even when cancelled.
fn row_gesture(
    row: El, entry: OverviewRow, theme: &Theme, space: &str, profile: &str,
    index: usize, pick: OverviewPick, go: Option<Go>,
) -> El {
    let pick = (!entry.folder).then_some(pick);
    let row = row.on_press(move |act| {
        if let Some(go) = &go {
            go(act, index, pick);
        }
    });
    if let (Some(pick), Some(send), Some(anchor)) = (pick, entry.place, entry.anchor.as_ref()) {
        let section = match pick {
            OverviewPick::Tab(_) => Section::Open,
            OverviewPick::Saved(_) if entry.favorite => Section::Favorites,
            OverviewPick::Saved(_) => Section::Pinned,
        };
        let drag = Placement { space: space.into(), profile: profile.into(), section, anchor: anchor.clone(), send };
        let spec = super::drag::GhostSpec {
            theme: theme.clone(), title: entry.title, favicon: entry.favicon, peek: None,
            selected: entry.active, tiles: false, from_tile: None, row_dx: 0.,
            row_width: 0., partner: None,
        };
        return row.draggable(drag).on_lift(super::drag::lifted).drag_ghost(move |cx| {
            // The overview spans the window, beyond the sidebar's drag lane.
            super::drag::ghost_within(cx, None);
            super::drag::ghost(cx, &spec).follow_x(1.)
        });
    }
    if entry.anchor.is_some() && entry.move_to.is_none() {
        return row;
    }
    let drag = match (pick, entry.move_to) {
        (Some(_), Some(send)) if !space.is_empty() => OverviewDrag::Row { source: space.into(), send },
        (Some(OverviewPick::Tab(tab)), None) => OverviewDrag::Tab { from: index, tab, profile: profile.into() },
        _ => return row,
    };
    let theme = theme.clone();
    row.draggable(drag).drag_ghost(move |cx| ghost(cx, &theme, &entry.title, entry.favicon.as_ref()))
}

type Go = Rc<dyn Fn(&mut Act, usize, Option<OverviewPick>)>;
type Move = Rc<dyn Fn(&mut Act, usize, usize, usize)>;
type Handler = Rc<dyn Fn(&mut Act)>;

pub struct SpacesOverview {
    theme: Theme,
    key: String,
    open: bool,
    refined: bool,
    area: (f32, f32),
    from_width: f32,
    columns: Vec<OverviewColumn>,
    on_go: Option<Go>,
    on_move: Option<Move>,
    on_new_space: Option<Handler>,
    on_back: Option<Handler>,
    on_close: Option<Handler>,
}

/// The overview, in the active space's theme (`cx`), keyed `key`.
pub fn spaces_overview(cx: &impl Themed, key: &str) -> SpacesOverview {
    SpacesOverview {
        theme: cx.kit_theme().clone(),
        key: key.to_string(),
        open: false,
        refined: false,
        area: (0.0, 0.0),
        from_width: 0.0,
        columns: Vec::new(),
        on_go: None,
        on_move: None,
        on_new_space: None,
        on_back: None,
        on_close: None,
    }
}

impl SpacesOverview {
    /// Whether it is wanted: it grows in, or draws back.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Opt-in full-height balanced gallery with top Spotlight filter, profile
    /// chips, grouped tab wells, and a `Finish::CANDY` New Space button.
    pub fn refined(mut self, refined: bool) -> Self {
        self.refined = refined;
        self
    }

    /// The area it covers when fully in (from the Library rail's edge to
    /// the window's, the window's height).
    pub fn area(mut self, width: f32, height: f32) -> Self {
        self.area = (width.max(0.0), height.max(0.0));
        self
    }

    /// How wide it is as it starts: out to the panel's edge.
    pub fn from_width(mut self, width: f32) -> Self {
        self.from_width = width.max(0.0);
        self
    }

    pub fn column(mut self, column: OverviewColumn) -> Self {
        self.columns.push(column);
        self
    }

    /// Go to space `n`, and to what was picked in it.
    pub fn on_go(mut self, handler: impl Fn(&mut Act, usize, Option<OverviewPick>) + 'static) -> Self {
        self.on_go = Some(Rc::new(handler));
        self
    }

    /// Move column `from`'s open tab `tab` to space `to`.
    pub fn on_move(mut self, handler: impl Fn(&mut Act, usize, usize, usize) + 'static) -> Self {
        self.on_move = Some(Rc::new(handler));
        self
    }

    pub fn on_new_space(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_new_space = Some(Rc::new(handler));
        self
    }

    /// Back in the full-window layout. Defaults to the close action.
    pub fn on_back(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_back = Some(Rc::new(handler));
        self
    }

    /// Escape.
    pub fn on_close(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    pub fn build(self, cx: &mut Cx) -> El {
        let key = self.key.clone();
        cx.scope(key.as_str(), move |cx| self.build_in(cx))
    }

    fn build_in(self, cx: &mut Cx) -> El {
        let now = cx.now();
        let still = cx.reduced_motion();
        let target = if self.open { 1.0 } else { 0.0 };
        // The spring, the clock it last stepped to, and which visit this is.
        let reveal = cx.state("reveal", || Rc::new(RefCell::new((Sprung::at(0.0), None::<f64>, 0u64)))).get(cx);
        let (p, visit) = {
            let mut r = reveal.borrow_mut();
            let (spring, last, visit) = &mut *r;
            if spring.target() != target {
                // Each visit starts from a fresh cursor.
                if self.open && spring.value <= 0.0 {
                    *visit += 1;
                }
                spring.aim(target);
            }
            let dt = last.map_or(0.0, |t| (now - t) as f32);
            *last = Some(now);
            let moving = spring.step_to_rest(dt, still, REVEAL_REST);
            if !moving {
                *last = None;
            }
            cx.animate_while(moving);
            (spring.value, *visit)
        };
        if p <= 0.0 && !self.open {
            return el().key("overview").decorative();
        }
        let (full_w, win_h) = self.area;
        let visible_w = self.from_width + (full_w - self.from_width) * p.max(0.0);
        let opacity = (p / 0.35).clamp(0.0, 1.0);
        if self.refined {
            return self.build_refined(cx, full_w, visible_w, win_h, opacity, visit);
        }
        // The keyboard cursor, for the visit it was set in.
        let cursor = cx.state("cursor", || (0u64, None::<(usize, usize)>));
        let over = cx.state("over", || None::<usize>);
        let count = self.columns.len();
        let slots = count as f32 + 1.0;
        let column_w = ((full_w - STRIP_PAD - COLUMN_GAP * slots) / slots).clamp(232.0, 288.0);
        let dragging = cx.dragging::<OverviewDrag>();
        let over_now = over.get(cx);
        let cursor_now = Some(cursor.get(cx)).filter(|(v, _)| *v == visit).and_then(|(_, c)| c);
        let go = self.on_go.clone();
        let on_move = self.on_move.clone();
        let mut strip: Vec<El> = Vec::new();
        let rows_in: Vec<usize> = self.columns.iter().map(|c| c.saved.len() + c.tabs.len()).collect();
        let saved_in: Vec<usize> = self.columns.iter().map(|c| c.saved.len()).collect();
        let home = (self.columns.iter().position(|c| c.current).unwrap_or(0), 0usize);
        // Opening, or the app moving to another space, shows that space's
        // column, once: after that the strip is the user's to scroll.
        let shown = cx.state("shown", || Rc::new(Cell::new(None::<(u64, usize)>))).get(cx);
        if self.open && shown.replace(Some((visit, home.0))) != Some((visit, home.0)) {
            cx.scroll_to(&slot_path(home.0, count));
        }
        for (i, spec) in self.columns.into_iter().enumerate() {
            let lit = over_now == Some(i) && dragging.as_ref().is_some_and(|d| d.accepts(i, &spec.id, &spec.profile_key));
            let armed = cursor_now.filter(|(c, _)| *c == i).map(|(_, r)| r);
            let id = spec.id.clone();
            let profile = spec.profile_key.clone();
            let card = column_card(i, spec, column_w, win_h, lit, armed, go.clone());
            let take = on_move.clone();
            let take_profile = profile.clone();
            // The whole height across the column takes the drop: only the
            // pointer's x is read.
            let slot = column()
                .key(format!("column-{i}"))
                .width(column_w)
                .fill_height()
                .child(card)
                .on_drag_over::<OverviewDrag>(move |act: &mut Act, _| {
                    if over.get(&*act) != Some(i) {
                        over.set(act, Some(i));
                    }
                })
                .on_drag_leave::<OverviewDrag>(move |act: &mut Act| {
                    if over.get(&*act) == Some(i) {
                        over.set(act, None);
                    }
                })
                .on_drop::<OverviewDrag>(move |act, drag, _| {
                    over.set(act, None);
                    drag.drop_on(act, i, &id, &take_profile, &take);
                });
            strip.push(slot);
        }
        strip.push(new_space(&self.theme, column_w, cursor_now == Some((count, 0)), self.on_new_space.clone()));
        let t = self.theme.clone();
        let stage = el().key("stage").left(0.0).top(0.0).width(full_w.max(visible_w)).height(win_h).fill(frame_gradient(&t, 1.0)).decorative();
        // As wide as the stage, whatever the reveal: the overview clips it,
        // so what scrolling a column into view aims at is the resting width.
        let strip = row()
            .key("strip")
            .left(0.0)
            .top(0.0)
            .width(full_w.max(visible_w))
            .height(win_h)
            .padding_sides([STRIP_PAD, TOP_CLEAR, COLUMN_GAP, COLUMN_GAP])
            .gap(COLUMN_GAP)
            .align(Align::Start)
            .scroll()
            .children(strip);
        let go_keys = go.clone();
        let new_keys = self.on_new_space.clone();
        let close = self.on_close.clone();
        stack()
            .key("overview")
            .width(visible_w)
            .height(win_h)
            .clip()
            .opacity(opacity)
            .role(Role::Group)
            .label("Spaces")
            .focus_on_press()
            .on_key(move |act: &mut Act, press| {
                let now = Some(cursor.get(&*act)).filter(|(v, _)| *v == visit).and_then(|(_, c)| c);
                let (col, row) = now.unwrap_or(home);
                let rows = |c: usize| rows_in.get(c).copied().unwrap_or(0);
                let next = match (now, press.key) {
                    (_, Key::Escape) => {
                        if let Some(close) = &close {
                            close(act);
                        }
                        return Handled::Yes;
                    }
                    (_, Key::Enter) => {
                        if col < count {
                            let saved = saved_in.get(col).copied().unwrap_or(0);
                            let pick = row.checked_sub(1).map(|r| if r < saved { OverviewPick::Saved(r) } else { OverviewPick::Tab(r - saved) });
                            if let Some(go) = &go_keys {
                                go(act, col, pick);
                            }
                        } else if let Some(new) = &new_keys {
                            new(act);
                        }
                        return Handled::Yes;
                    }
                    (None, Key::Left | Key::Right | Key::Up | Key::Down) => home,
                    (Some(_), Key::Right) => {
                        let c = (col + 1).min(count);
                        (c, row.min(rows(c)))
                    }
                    (Some(_), Key::Left) => {
                        let c = col.saturating_sub(1);
                        (c, row.min(rows(c)))
                    }
                    (Some(_), Key::Down) => (col, (row + 1).min(rows(col))),
                    (Some(_), Key::Up) => (col, row.saturating_sub(1)),
                    _ => return Handled::No,
                };
                cursor.set(act, (visit, Some(next)));
                if next.0 < count && next.1 > 0 {
                    act.scroll_to(&row_path(next.0, next.1 - 1));
                }
                act.scroll_to(&slot_path(next.0, count));
                Handled::Yes
            })
            .child(stage)
            .child(strip)
    }

    fn build_refined(self, cx: &mut Cx, full_w: f32, visible_w: f32, win_h: f32, opacity: f32, visit: u64) -> El {
        let t = self.theme.clone();
        let g = glaze(&t);
        let query_state = cx.state(&format!("query-{visit}"), String::new);
        let profile_state = cx.state(&format!("profile-{visit}"), || None::<String>);
        let over = cx.state("over", || None::<usize>);

        let query_raw = query_state.get(cx);
        let q = query_raw.trim().to_lowercase();
        let active_profile = profile_state.get(cx);

        // Two profiles can share a name. A rename must keep the same chip selected.
        let mut profiles: Vec<(String, String)> = Vec::new();
        for c in &self.columns {
            if !c.profile_key.is_empty() && !c.profile_name.is_empty() && !profiles.iter().any(|(key, _)| *key == c.profile_key) {
                profiles.push((c.profile_key.clone(), c.profile_name.clone()));
            }
        }
        let effective_profile = active_profile.filter(|p| profiles.iter().any(|(key, _)| key == p));

        let dragging = cx.dragging::<OverviewDrag>();
        let over_now = over.get(cx);

        let go = self.on_go.clone();
        let on_move = self.on_move.clone();
        let close_btn = self.on_back.or_else(|| self.on_close.clone());
        let new_btn_handler = self.on_new_space.clone();

        // Navigation and drawing use exactly the same rows. Retain their original
        // indices for callbacks even when a filter hides earlier siblings.
        let mut visible = Vec::new();
        for (i, mut spec) in self.columns.into_iter().enumerate() {
            if let Some(ref prof) = effective_profile {
                if &spec.profile_key != prof {
                    continue;
                }
            }
            let space_matches = q.is_empty() || spec.name.to_lowercase().contains(&q) || spec.profile_name.to_lowercase().contains(&q);
            let matching_saved: Vec<(usize, OverviewRow)> = spec
                .saved
                .drain(..)
                .enumerate()
                .filter(|(_, r)| space_matches || r.title.to_lowercase().contains(&q))
                .collect();
            let matching_tabs: Vec<(usize, OverviewRow)> = spec
                .tabs
                .drain(..)
                .enumerate()
                .filter(|(_, r)| space_matches || r.title.to_lowercase().contains(&q))
                .collect();
            if !space_matches && matching_saved.is_empty() && matching_tabs.is_empty() {
                continue;
            }

            visible.push((i, spec, matching_saved, matching_tabs));
        }
        let home_slot = visible.iter().position(|(_, spec, _, _)| spec.current).unwrap_or(0);
        let mut stops = Vec::new();
        for (i, _, saved, tabs) in &visible {
            stops.push((0..=saved.len() + tabs.len()).map(|r| cx.target(&format!("overview-{i}-{r}"))).collect());
        }
        if self.on_new_space.is_some() {
            stops.push(vec![cx.target("overview-new")]);
        }
        let back_target = cx.target("overview-back");
        let grid = OverviewGrid(Rc::new(stops));
        let home = grid.0.get(home_slot).map_or(back_target, |col| col[0]);
        let home_index = visible.get(home_slot).map(|(i, _, _, _)| *i);
        let first_result = visible.first().map(|_| grid.0[0][0]);

        // Top bar: Back pill, Spotlight filter field, Profile chips, CANDY + New Space.
        let back_pill = row()
            .key("back")
            .height(33.0)
            .padding_xy(12.0, 0.0)
            .gap(6.0)
            .radius(16.5)
            .fill(g.tile)
            .hairline(candy_rim(&t))
            .shadow(contact_shadow(g))
            .align(Align::Center)
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label("Back")
            .target(back_target)
            .focusable()
            .hover({
                let hv = g.tile_hover;
                move |s| s.fill(hv.clone())
            })
            .press_scale(0.96)
            .pressed(|s| s.opacity(0.76))
            .on_press(move |act| {
                if let Some(h) = &close_btn {
                    h(act);
                }
            })
            .child(mark(Glyph::Back, 13.0, Ink::Primary))
            .child(text("Back").font_size(12.5).weight(500.0).ink(Ink::Primary).decorative());

        let search_w = (full_w - 520.0).clamp(210.0, 348.0);
        let spotlight = row()
            .key("search")
            .width(search_w)
            .height(35.0)
            .padding_xy(13.0, 0.0)
            .gap(8.0)
            .radius(17.5)
            .fill(g.well)
            .hairline(g.rule)
            .align(Align::Center)
            .child(mark(Glyph::Search, 13.5, Ink::Quiet))
            .child(
                field(query_state)
                    .key("search-field")
                    .grow()
                    .font_size(12.5)
                    .label("Filter spaces and tabs")
                    .on_submit(move |act| {
                        if let Some(result) = first_result {
                            result.focus(act);
                        }
                    })
                    .placeholder("Filter spaces and tabs…"),
            );

        let mut top_strip = row()
            .key("top-strip")
            .fill_width()
            .padding_sides([22.0, TOP_CLEAR + 10.0, 22.0, 0.0])
            .gap(10.0)
            .align(Align::Center)
            .child(back_pill)
            .child(el().grow())
            .child(spotlight)
            .child(el().grow());

        let stacked = profiles.len() > 1 && full_w < 900.;
        let mut second_line = None;
        if profiles.len() > 1 {
            let mut profile_bar = row()
                .key("profiles")
                .max_width(if stacked { full_w - 44. } else { full_w - search_w - 290. })
                .scroll()
                .padding(3.0)
                .gap(2.0)
                .radius(16.0)
                .fill(g.track);

            let sliding_plate = || {
                el()
                    .key("profile-active-plate")
                    .shared("kit-overview-profile-pill")
                    .inset(0.0)
                    .radius(13.0)
                    .fill(g.row_selected)
                    .hairline(candy_rim(&t))
                    .shadow(contact_shadow(g))
                    .animate(Spring::new(0.22, 0.04))
                    .decorative()
            };

            let chip_width = |label: &str| (label.chars().count() as f32 * 7.0 + 22.0).clamp(40.0, 128.0);

            let all_active = effective_profile.is_none();
            let all_chip = stack()
                .size(chip_width("All"), 26.0)
                .radius(13.0)
                .cursor(Cursor::Pointer)
                .role(Role::Button)
                .key("all-profiles")
                .label("All profiles")
                .selected(all_active)
                .focusable()
                .hover(move |s| s.fill(g.row_hover).opacity(0.86))
                .pressed(|s| s.opacity(0.72))
                .on_press(move |act| profile_state.set(act, None))
                .children(all_active.then(sliding_plate))
                .child(
                    row()
                        .inset(0.0)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .child(
                            text("All")
                                .font_size(11.5)
                                .weight(if all_active { 600.0 } else { 500.0 })
                                .ink(if all_active { Ink::Primary } else { Ink::Quiet })
                                .decorative(),
                        ),
                );
            profile_bar = profile_bar.child(all_chip);

            for (key, name) in profiles {
                let is_active = effective_profile.as_ref() == Some(&key);
                let chip = stack()
                    .key(format!("profile-{key}"))
                    .size(chip_width(&name), 26.0)
                    .radius(13.0)
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(name.clone())
                    .selected(is_active)
                    .focusable()
                    .hover(move |s| s.fill(g.row_hover).opacity(0.86))
                    .pressed(|s| s.opacity(0.72))
                    .on_press(move |act| profile_state.set(act, Some(key.clone())))
                    .children(is_active.then(sliding_plate))
                    .child(
                        row()
                            .inset(0.0)
                            .padding_xy(8.0, 0.0)
                            .align(Align::Center)
                            .justify(Justify::Center)
                            .child(
                                text(name)
                                    .font_size(11.5)
                                    .weight(if is_active { 600.0 } else { 500.0 })
                                    .ink(if is_active { Ink::Primary } else { Ink::Quiet })
                                    .truncate()
                                    .decorative(),
                            ),
                    );
                profile_bar = profile_bar.child(chip);
            }
            if stacked {
                second_line = Some(row().fill_width().height(38.).padding_xy(22., 0.).align(Align::Center).child(profile_bar));
            } else {
                top_strip = top_strip.child(profile_bar);
            }
        }

        let add_btn = button(&t, "+ New Space")
            .disabled(new_btn_handler.is_none())
            .primary()
            .finish(Finish::CANDY)
            .elevation(2)
            .on_press(move |act| {
                if let Some(h) = &new_btn_handler {
                    h(act);
                }
            });
        top_strip = top_strip.child(add_btn);

        let shown = cx.state("shown", || Rc::new(Cell::new(None))).get(cx);
        if self.open && first_result.is_some() && shown.replace(Some((visit, home))) != Some((visit, home)) {
            cx.scroll_to_target(home);
        }

        let strip_h = win_h - (TOP_CLEAR + 10.0 + 35.0) - if stacked { 38. } else { 0. };
        let card_h = (strip_h - 40.0).max(200.0);
        let count = visible.len() as f32;
        let col_w = ((full_w - 44.0 - 14.0 * count - 188.0) / count.max(1.)).clamp(256.0, 292.0);

        let mut strip_children: Vec<El> = Vec::new();
        if visible.is_empty() && !q.is_empty() {
            strip_children.push(text("No matching spaces or tabs").ink(Ink::Quiet).font_size(13.).into());
        }
        for (slot, (i, spec, matching_saved, matching_tabs)) in visible.into_iter().enumerate() {
            let lit = over_now == Some(i) && dragging.as_ref().is_some_and(|d| d.accepts(i, &spec.id, &spec.profile_key));
            let id = spec.id.clone();
            let profile = spec.profile_key.clone();
            let card = refined_column_card(
                cx,
                spec.host_bound,
                i,
                spec.theme,
                spec.name,
                spec.icon,
                spec.id,
                spec.profile_key,
                spec.profile_name,
                spec.current,
                matching_saved,
                matching_tabs,
                col_w,
                card_h,
                lit,
                &grid,
                slot,
                go.clone(),
            );
            let take = on_move.clone();
            let take_profile = profile;
            let slot = column()
                .key(format!("column-{i}"))
                .width(col_w)
                .height(card_h)
                .child(card)
                .on_drag_over::<OverviewDrag>(move |act: &mut Act, _| {
                    if over.get(&*act) != Some(i) {
                        over.set(act, Some(i));
                    }
                })
                .on_drag_leave::<OverviewDrag>(move |act: &mut Act| {
                    if over.get(&*act) == Some(i) {
                        over.set(act, None);
                    }
                })
                .on_drop::<OverviewDrag>(move |act, drag, _| {
                    over.set(act, None);
                    drag.drop_on(act, i, &id, &take_profile, &take);
                });
            strip_children.push(slot);
        }

        if let Some(new) = self.on_new_space {
            let new_card = refined_new_space(&t, 184.0, card_h, new);
            strip_children.push(grid.stop(new_card, grid.0.len() - 1, 0));
        }

        let stage = el().key("stage").left(0.0).top(0.0).width(full_w.max(visible_w)).height(win_h).fill(frame_gradient(&t, 1.0)).decorative();

        let strip = row()
            .key("strip")
            .fill_width()
            .height(strip_h)
            .padding_sides([22.0, 18.0, 22.0, 22.0])
            .gap(14.0)
            .align(Align::Start)
            .scroll()
            .children(strip_children);

        let body = column().left(0.0).top(0.0).width(full_w.max(visible_w)).height(win_h).child(top_strip).children(second_line).child(strip);

        let close = self.on_close;
        let stage_root = stack()
            .key("overview")
            .width(visible_w)
            .height(win_h)
            .clip()
            .opacity(opacity)
            .role(Role::Group)
            .label("Spaces");
        if !self.open {
            return stage_root.child(stage).child(body).disabled(true).pass_through();
        }
        stage_root
            .focus_scope()
            .focus_on_press()
            .shortcut("left", move |act| home.focus(act))
            .shortcut("right", move |act| home.focus(act))
            .shortcut("up", move |act| home.focus(act))
            .shortcut("down", move |act| home.focus(act))
            .on_press(move |act| {
                if !act.by_pointer() && let (Some(i), Some(go)) = (home_index, &go) {
                    go(act, i, None);
                }
            })
            .on_key(move |act, press| {
                if press.key == Key::Escape && let Some(close) = &close {
                    close(act);
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(stage)
            .child(body)
    }
}

/// Each arrow moves actual keyboard focus, so Return and Space always use
/// the same callback as a click. The last column is the New Space tile.
struct OverviewGrid(Rc<Vec<Vec<secant::Target>>>);

impl OverviewGrid {
    fn stop(&self, el: El, col: usize, row: usize) -> El {
        let stops = self.0.clone();
        el.focusable().target(stops[col][row]).on_key(move |act, press| {
            if press.modifiers != Modifiers::NONE {
                return Handled::No;
            }
            let (c, r) = match press.key {
                Key::Left => (col.saturating_sub(1), row),
                Key::Right => ((col + 1).min(stops.len() - 1), row),
                Key::Up => (col, row.saturating_sub(1)),
                Key::Down => (col, row + 1),
                _ => return Handled::No,
            };
            stops[c][r.min(stops[c].len() - 1)].focus(act);
            Handled::Yes
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn refined_column_card(
    cx: &mut Cx,
    host_bound: bool,
    i: usize,
    t: Theme,
    name: String,
    icon_opt: Option<SpaceIcon>,
    space: String,
    profile_key: String,
    profile_name: String,
    current: bool,
    saved: Vec<(usize, OverviewRow)>,
    tabs: Vec<(usize, OverviewRow)>,
    width: f32,
    height: f32,
    lit: bool,
    grid: &OverviewGrid,
    slot: usize,
    go: Option<Go>,
) -> El {
    let g = glaze(&t);
    let dark = t.dark;
    let total_count = saved.len() + tabs.len();
    let sub_label = if profile_name.is_empty() {
        format!("{total_count} {}", if total_count == 1 { "tab" } else { "tabs" })
    } else {
        format!("{profile_name} · {total_count} {}", if total_count == 1 { "tab" } else { "tabs" })
    };

    let go_head = go.clone();
    let mut header = row()
        .key("header")
        .fill_width()
        .gap(10.0)
        .padding(4.0)
        .radius(11.0)
        .squircle()
        .align(Align::Center)
        .cursor(Cursor::Pointer)
        .role(Role::Button)
        .label(name.clone())
        .description(sub_label.clone())
        .hover({
            let hv = g.row_hover;
            move |s| s.fill(hv.clone())
        })
        .pressed(|s| s.opacity(0.72))
        .on_press(move |act| {
            if let Some(go) = &go_head {
                go(act, i, None);
            }
        })
        .child(
            column()
                .size(32.0, 32.0)
                .radius(9.5)
                .squircle()
                .fill(g.tile_selected)
                .hairline(candy_rim(&t))
                .align(Align::Center)
                .justify(Justify::Center)
                .child(header_mark(icon_opt.as_ref())),
        )
        .child(
            column()
                .grow()
                .gap(1.0)
                .child(text(name.clone()).font_size(14.0).weight(600.0).ink(Ink::Primary).truncate())
                .child(text(sub_label).font_size(11.0).ink(Ink::Quiet).truncate()),
        );

    header = grid.stop(header, slot, 0);

    if current {
        header = header.child(
            row()
                .height(21.0)
                .padding_xy(8.0, 0.0)
                .radius(10.5)
                .fill(g.row_selected)
                .hairline(candy_rim(&t))
                .align(Align::Center)
                .child(text("Active").font_size(10.5).weight(600.0).ink(Ink::Primary).decorative()),
        );
    }

    let dragging = cx.dragging::<Placement>();
    let mut wrapper = column().size(width, height);
    let mut rows_col = column().key("rows").fill_width().grow().min_height(0.0).gap(12.0).scroll();
    let favorite_count = saved.iter().take_while(|(_, row)| row.favorite).count();
    let mut favorites = saved;
    let pins = favorites.split_off(favorite_count);
    let mut row_offset = 0;
    let mut showing = false;
    for (section, entries) in [(Section::Favorites, favorites), (Section::Pinned, pins), (Section::Open, tabs)] {
        let label = format!("overview-{space}-{i}-{section:?}");
        // Favorites in sibling columns represent the same profile list.
        // Fold the existing copy there too, so a move never previews a duplicate.
        let key_prefix = if section == Section::Favorites {
            format!("overview-favorites-{profile_key}")
        } else {
            label.clone()
        };
        let accepts = dragging.as_ref().is_some_and(|d| d.accepts(section, &profile_key));
        let mut list = super::row_list(&t, &label);
        let anchors: Vec<_> = entries.iter().map(|(_, row)| row.anchor.clone()).collect();
        let count = entries.len();
        if accepts || dragging.is_none() {
            let (id, profile_key) = (space.clone(), profile_key.clone());
            list = list.on_drop::<Placement>(move |act, drag, slot| {
                if !drag.accepts(section, &profile_key) || slot > anchors.len() {
                    return;
                }
                if (drag.space == id || section == Section::Favorites)
                    && anchors.iter().position(|a| a.as_ref() == Some(&drag.anchor))
                        .is_some_and(|home| slot == home || slot == home + 1)
                {
                    return;
                }
                (drag.send)(act, &id, &profile_key, anchors.get(slot).and_then(|a| a.as_deref()));
            });
        }
        let live = section == Section::Open;
        for (idx_in_well, (orig_idx, entry)) in entries.into_iter().enumerate() {
            let selected = entry.active;
            let icon_el = if entry.folder {
                let sky = Paint::Raw(Oklch::new(if dark { 0.72 } else { 0.58 }, 0.16, 240.0), 1.0);
                icon(&super::glyph(Glyph::FolderOpen)).size(15.0, 15.0).ink(sky).decorative()
            } else {
                match &entry.favicon {
                    Some(bitmap) => image(bitmap).size(ICON, ICON).radius(4.0).squircle().decorative(),
                    None => mark(Glyph::Globe, ICON - 1.0, Ink::Faint),
                }
            };
            let hv = g.row_hover;
            let mut r = row()
                .key(match &entry.anchor {
                    Some(anchor) => format!("{key_prefix}-{anchor}"),
                    None => format!("row-{}", row_offset + idx_in_well),
                })
                .fill_width()
                .height(ROW_HEIGHT)
                .radius(8.)
                .padding_xy(10.0, 0.0)
                .gap(9.0)
                .align(Align::Center)
                .cursor(Cursor::Pointer)
                .role(Role::Button)
                .label(entry.title.clone())
                .pressed(|s| s.opacity(0.72))
                .hover(move |s| s.fill(hv.clone()))
                .child(icon_el)
                .child(
                    text(entry.title.clone())
                        .key(format!("overview-cursor-{i}-{}", row_offset + idx_in_well))
                        .font_size(TITLE_SIZE)
                        .weight(if entry.folder || selected { 600.0 } else { 500.0 })
                        .ink(Ink::Primary)
                        .fade_end(TITLE_FADE)
                        .grow(),
                );
            if selected {
                r = r.fill(g.row_selected);
            }
            let pick = if live { OverviewPick::Tab(orig_idx) } else { OverviewPick::Saved(orig_idx) };
            let r = grid.stop(r, slot, row_offset + idx_in_well + 1);
            list = list.child(row_gesture(r, entry, &t, &space, &profile_key, i, pick, go.clone()));
        }
        row_offset += count;
        let list = cx.component(&label, |cx| list.motion(cx));
        let title = match section {
            Section::Favorites => "Favorites",
            Section::Pinned => "Pinned",
            Section::Open => "Open",
        };
        let mut heading = text(title).font_size(11.0).weight(600.0).ink(Ink::Quiet).padding_sides([4., 0., 0., 0.]);
        if accepts {
            heading = list.catch(heading, 0);
            header = list.catch(header, 0);
            wrapper = list.catch(wrapper, count);
        }
        let aimed = cx.read::<super::drag::ChromeDrag>().room().is_some_and(|(name, _)| name == label);
        let well: El = list.into();
        if count > 0 || aimed || well.has_descendant_key("room-0") {
            showing = true;
            rows_col = rows_col.child(
                column().key(&*label).fill_width().gap(5.)
                    .child(heading)
                    .child(well.radius(12.).squircle().fill(g.well).hairline(candy_rim(&t)).clip()),
            );
        }
    }
    if !showing {
        rows_col = rows_col.child(
            column()
                .fill_width()
                .padding_xy(12.0, 18.0)
                .radius(12.0)
                .squircle()
                .fill(g.well)
                .align(Align::Center)
                .child(text(if host_bound { "No open tabs" } else { "Loading tabs…" }).font_size(TITLE_SIZE).ink(Ink::Faint)),
        );
    }

    let mut card = column()
        .key("card")
        .width(width)
        .height(height)
        .theme(&t)
        .padding(14.0)
        .gap(12.0)
        .radius(18.0)
        .squircle()
        .fill(frame_gradient(&t, if dark { 0.88 } else { 0.94 }))
        .grain(if dark { 0.035 } else { 0.012 })
        .hairline(candy_rim(&t))
        .elevation(&t, if current { 4 } else { 2 })
        .role(Role::Group)
        .label(name)
        .child(
            column()
                .key("content")
                .fill_width()
                .grow()
                .min_height(0.0)
                .gap(12.0)
                .child(header)
                .child(rows_col),
        );

    if lit {
        card = card.child(el().key("lit").inset(0.0).radius(18.0).squircle().fill(g.row_hover).decorative());
    }
    wrapper.child(card)
}

fn refined_new_space(t: &Theme, width: f32, height: f32, handler: Handler) -> El {
    let g = glaze(t);
    let hv = g.tile_hover;
    let card = column()
        .key("new-space")
        .width(width)
        .height(height)
        .radius(18.0)
        .squircle()
        .fill(g.well)
        .hairline(candy_rim(t))
        .align(Align::Center)
        .justify(Justify::Center)
        .gap(9.0)
        .padding(14.0)
        .cursor(Cursor::Pointer)
        .role(Role::Button)
        .label("New Space")
        .hover(move |s| s.fill(hv.clone()))
        .press_scale(0.985)
        .pressed(|s| s.opacity(0.72))
        .on_press(move |act| handler(act))
        .child(
            column()
                .size(40.0, 40.0)
                .radius(20.0)
                .fill(g.tile)
                .hairline(candy_rim(t))
                .shadow(contact_shadow(g))
                .align(Align::Center)
                .justify(Justify::Center)
                .child(mark(Glyph::Plus, 16.0, Ink::Primary)),
        )
        .child(text("New Space").font_size(12.5).weight(600.0).ink(Ink::Quiet).decorative());
    card.into()
}

/// The end of strip slot `slot`'s key path (where the overview sits above
/// it is the app's): a space's column, or New Space after the last of
/// `count`.
fn slot_path(slot: usize, count: usize) -> String {
    if slot < count { format!("strip/column-{slot}") } else { "strip/new-space".to_string() }
}

/// The end of row `row`'s key path inside column `col`.
fn row_path(col: usize, row: usize) -> String {
    format!("strip/column-{col}/card/content/rows/row-{row}")
}

/// A header's mark: the space's icon, or the globe when it has none. A name
/// Phosphor lacks keeps the slot and shows nothing, as on the rail.
fn header_mark(icon: Option<&SpaceIcon>) -> El {
    match icon {
        Some(SpaceIcon::Emoji(emoji)) => text(emoji.clone()).font_size(14.0).ink(Ink::Primary).decorative(),
        Some(SpaceIcon::Glyph(which)) => mark(*which, ICON, Ink::Primary),
        Some(SpaceIcon::Phosphor(name)) => match super::phosphor(name) {
            Some(shape) => secant::icon(&shape).size(ICON, ICON).ink(Ink::Primary).decorative(),
            None => el().size(ICON, ICON).decorative(),
        },
        None => mark(Glyph::Globe, ICON, Ink::Primary),
    }
    .key("mark")
}

/// One space's column: its slice of the space's frame gradient, lit from
/// above, then the header, saved rows, a hairline, open tabs. The current
/// space stands higher; a column that would take the dragged tab lights.
fn column_card(i: usize, spec: OverviewColumn, width: f32, win_h: f32, lit: bool, armed: Option<usize>, go: Option<Go>) -> El {
    let t = spec.theme.clone();
    let g = glaze(&t);
    let dark = t.dark;
    let edge = if dark { Paint::white(0.08) } else { Paint::black(0.08) };
    let lift = if spec.current { 1.6 } else { 1.0 };
    let glow = Paint::Raw(t.surface, 0.35);
    let shadows = [
        Shadow::drop(1.0, 2.0).paint(Paint::black(0.16)),
        Shadow::drop(12.0 * lift, 32.0 * lift).spread(-8.0).paint(Paint::black(0.20 * lift)),
        Shadow::inner(1.0, 0.0).paint(Paint::white(if spec.current { 0.16 } else { 0.07 })),
        Shadow::drop(12.0, 36.0).spread(-6.0).paint(glow),
    ];
    let go_head = go.clone();
    let go_keys = go.clone();
    let header = frame_row(&t, g, armed == Some(0), ROW_GROUP)
        .key("header")
        .height(HEADER_H)
        .gap(GAP)
        .role(Role::Button)
        .label(spec.name.clone())
        .description("Space")
        .on_pointer_down(move |act, p| {
            if p.button == Button::Primary {
                act.stop();
                if let Some(go) = &go_head {
                    go(act, i, None);
                }
            }
        })
        // Pressable itself (assistive technology's press goes too), so its
        // hover and press are its own, not the stage's.
        .on_press(move |act| {
            if !act.by_pointer() {
                if let Some(go) = &go_keys {
                    go(act, i, None);
                }
            }
        })
        .child(header_mark(spec.icon.as_ref()))
        .child(text(spec.name.clone()).font_size(13.0).weight(600.0).ink(Ink::Primary).truncate().grow());
    let saved_count = spec.saved.len();
    let tab_count = spec.tabs.len();
    let mut list: Vec<El> = Vec::new();
    let entries = spec.saved.into_iter().map(|r| (r, false)).chain(spec.tabs.into_iter().map(|r| (r, true)));
    for (ri, (entry, live)) in entries.enumerate() {
        let selected = entry.active || armed == Some(ri + 1);
        let icon = if entry.folder {
            mark(Glyph::FolderOpen, ICON, Ink::Quiet)
        } else {
            match &entry.favicon {
                Some(bitmap) => image(bitmap).size(ICON, ICON).radius(4.0).squircle().decorative(),
                None => mark(Glyph::Globe, ICON - 1.0, Ink::Faint),
            }
        };
        let row_el = frame_row(&t, g, selected, ROW_GROUP)
            .key(format!("row-{ri}"))
            .gap(GAP)
            .role(Role::Button)
            .label(entry.title.clone())
            .child(icon)
            .child(text(entry.title.clone()).font_size(TITLE_SIZE).weight(500.0).ink(Ink::Primary).fade_end(TITLE_FADE).grow());
        let pick = if live { OverviewPick::Tab(ri - saved_count) } else { OverviewPick::Saved(ri) };
        list.push(row_gesture(row_el, entry, &t, &spec.id, &spec.profile_key, i, pick, go.clone()));
    }
    if saved_count > 0 && tab_count > 0 {
        list.insert(saved_count, el().key("rule").fill_width().height(1.0).margin_sides([GAP, PAD, GAP, PAD]).fill(g.rule).decorative());
    }
    if list.is_empty() {
        list.push(row().key("empty").height(ROW_HEIGHT).padding_sides([ROW_LEAD, 0.0, ROW_LEAD, 0.0]).align(Align::Center).child(text(if spec.host_bound { "No open tabs" } else { "Loading tabs…" }).font_size(TITLE_SIZE).ink(Ink::Faint)));
    }
    let light = Gradient::vertical().stop(0.0, Paint::white(if dark { 0.09 } else { 0.28 })).stop(1.0, Paint::black(if dark { 0.28 } else { 0.04 }));
    // A column: its fills and light are pinned over it (out of the flow),
    // its content sizes it.
    let max_card_h = (win_h - TOP_CLEAR - COLUMN_GAP).max(0.0);
    let max_rows_h = (max_card_h - PAD - HEADER_H).max(0.0);
    let mut card = column()
        .key("card")
        .width(width)
        .max_height(max_card_h)
        .radius(COLUMN_RADIUS)
        .squircle()
        .clip()
        .border(1.0, edge)
        .shadows(shadows)
        .role(Role::Group)
        .label(spec.name.clone())
        // Its slice of the space's own frame: a little of the stage shows
        // through, so neighbours share one ground.
        .child(el().key("fill").inset(0.0).fill(frame_gradient(&t, if dark { 0.84 } else { 0.92 })).decorative())
        // Light from above, falling off toward the foot: a slab, not a swatch.
        .child(el().key("light").inset(0.0).fill(light).decorative())
        .child(
            column()
                .key("content")
                .fill_width()
                .min_height(0.0)
                .shrink(1.0)
                .padding_sides([PAD, PAD, PAD, 0.0])
                .child(header)
                .child(
                    column()
                        .key("rows")
                        .fill_width()
                        .max_height(max_rows_h)
                        .min_height(0.0)
                        .shrink(1.0)
                        .gap(1.0)
                        .padding_sides([0.0, 0.0, 0.0, GAP])
                        .scroll()
                        .children(list),
                ),
        );
    if lit {
        card = card.child(el().key("lit").inset(0.0).radius(COLUMN_RADIUS).squircle().fill(g.row_hover).decorative());
    }
    card.into()
}

/// The slot after the last column: a ghost a header tall that starts a new
/// space.
fn new_space(t: &Theme, width: f32, armed: bool, handler: Option<Handler>) -> El {
    let g = glaze(t);
    let down = handler.clone();
    column()
        .key("new-space")
        .width(width)
        .padding(PAD)
        .radius(COLUMN_RADIUS)
        .squircle()
        .border(1.0, g.rule)
        .child(
            frame_row(t, g, armed, ROW_GROUP)
                .height(HEADER_H)
                .gap(GAP)
                .role(Role::Button)
                .label("New Space")
                .on_pointer_down(move |act, p| {
                    if p.button == Button::Primary {
                        act.stop();
                        if let Some(h) = &down {
                            h(act);
                        }
                    }
                })
                .on_press(move |act| {
                    if !act.by_pointer() {
                        if let Some(h) = &handler {
                            h(act);
                        }
                    }
                })
                .child(mark(Glyph::Plus, ICON, Ink::Quiet))
                .child(text("New Space").font_size(13.0).ink(Ink::Quiet).decorative()),
        )
        .into()
}

/// The drag's ghost: a card down and right of the pointer (10 across, 8
/// down), the tab's favicon and title on the panels' plate.
fn ghost(cx: &mut Cx, t: &Theme, title: &str, favicon: Option<&Bitmap>) -> Ghost {
    let Some(source) = cx.drag_source() else { return Ghost::new(el()) };
    let (gx, gy) = source.grab;
    let icon = match favicon {
        Some(bitmap) => image(bitmap).size(15.0, 15.0).radius(4.0).squircle().decorative(),
        None => mark(Glyph::Globe, 14.0, Ink::Faint),
    };
    let border = if t.dark { Paint::white(0.10) } else { Paint::black(0.08) };
    let card = row()
        .translate(gx + 10.0, gy + 8.0)
        .height(ROW_HEIGHT)
        .max_width(240.0)
        .padding_sides([10.0, 0.0, 10.0, 0.0])
        .gap(GAP)
        .align(Align::Center)
        .radius(8.5)
        .squircle()
        .fill(Paint::Raw(plate(t), 1.0))
        .border(1.0, border)
        .shadows([Shadow::drop(1.0, 3.0).paint(Paint::black(0.25))])
        .decorative()
        .child(icon)
        .child(text(title.to_string()).font_size(TITLE_SIZE).weight(500.0).ink(Ink::Primary).truncate());
    // Laid at the source's place: the card itself sits from the grab point.
    Ghost::new(stack().size(source.rect[2], source.rect[3]).child(card))
}
