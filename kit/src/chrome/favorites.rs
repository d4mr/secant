//! Favorites: the grid of icon tiles at the top of the sidebar, white at
//! 10% on the deep frame and on the sidebar's spacing scale (44 points
//! high, 8 apart, at least 54 wide, every row stretched to the grid's full
//! width), with the icon's own colors on the selected one: a
//! faint wash of the icon's main color and a 1.25-point stroke running
//! through its colors left to right (see [`favicon_palette`]).

use std::any::Any;
use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::Id;
use secant::prelude::*;
use secant::theme::Theme;

use super::favicon::{STROKE, bitmap_palette, diffraction, stroke_fill};
use super::press::{Press, press_methods};
use super::spaces::{SpaceIcon, space_icon_el};
use super::{Audio, Glyph, candy_rim, contact_shadow, effective_surface_l, glaze, loader, mark};
use crate::Themed;


use super::spacing::{TILE_GAP as GAP, TILE_HEIGHT};
/// The narrowest a tile gets before the grid drops a column.
const TILE_MIN: f32 = 54.0;
/// A tile's corner radius.
const TILE_RADIUS: f32 = 11.0;

/// What a tile shows of the Peek open over its page: the peeked page's icon,
/// or what stands in while there is none.
#[derive(Clone)]
pub enum PeekBadge {
    Icon(Bitmap),
    Loading,
    Blank,
}

/// The badge's plate and the icon on it.
const BADGE: f32 = 16.0;
const BADGE_ICON: f32 = 12.0;
/// The tile's own icon, and how far the badge stands off its top right corner.
const FACE: f32 = 16.0;
const BADGE_OUT: f32 = 9.0;
/// Under this width the badge and the corner speaker would meet, and the
/// speaker takes the other corner.
const BADGE_CROWDS: f32 = 72.0;

impl PeekBadge {
    /// The peeked page's icon on an opaque plate of the panels' own color, so
    /// it reads on a plain, lit, tinted or selected tile alike. Placed by its
    /// caller; it takes no press.
    pub(crate) fn build(&self, theme: &Theme) -> El {
        let face = match self {
            PeekBadge::Icon(icon) => image(icon).size(BADGE_ICON, BADGE_ICON).radius(3.0).squircle().decorative(),
            PeekBadge::Loading => loader(11.0).decorative(),
            PeekBadge::Blank => mark(Glyph::Globe, BADGE_ICON, Ink::Quiet),
        };
        row()
            .key("peek")
            .size(BADGE, BADGE)
            .radius(5.0)
            .squircle()
            .align(Align::Center)
            .justify(Justify::Center)
            .fill(Paint::Raw(super::drag::plate(theme), 1.0))
            .border_place(BorderPlace::Outside)
            .border(0.5, if theme.dark { Paint::white(0.16) } else { Paint::black(0.12) })
            .shadows([Shadow::drop(1.0, 3.0).paint(Paint::black(if theme.dark { 0.45 } else { 0.18 }))])
            .decorative()
            .pass_through()
            .child(face)
    }

    /// Its top left corner over an icon whose top left is at `x`, `y`.
    pub(crate) fn at(x: f32, y: f32) -> (f32, f32) {
        ((x + FACE + BADGE_OUT - BADGE).floor(), (y - BADGE_OUT).floor())
    }
}

/// One favorite: an icon tile. Its label is what assistive technology reads
/// and what its tooltip says. It acts on release, is not in the Tab walk
/// unless made [`focusable`](FavoriteTile::focusable), and is a drag source
/// once given a [`drag`](FavoriteTile::drag) payload. Its
/// [`on_down`](FavoriteTile::on_down) decides as the button goes down
/// whether that press may drag: a ⌘-press that demotes a tile bound to a
/// live tab never arms, while an unbound tile's ⌘-press still drags.
pub struct FavoriteTile {
    label: String,
    icon: Option<Bitmap>,
    custom_icon: Option<SpaceIcon>,
    palette: Option<Rc<[Oklch]>>,
    selected: bool,
    loading: bool,
    in_other_window: bool,
    peek: Option<PeekBadge>,
    audio: Audio,
    on_audio: Option<Rc<dyn Fn(&mut Act)>>,
    key: Option<Id>,
    press: Press,
}

pub fn favorite(_cx: &impl Themed, label: impl Into<String>) -> FavoriteTile {
    FavoriteTile {
        label: label.into(),
        icon: None,
        custom_icon: None,
        palette: None,
        selected: false,
        loading: false,
        in_other_window: false,
        peek: None,
        audio: Audio::Silent,
        on_audio: None,
        key: None,
        press: Press::new(false),
    }
}

impl FavoriteTile {
    press_methods!();

    /// Told the primary button going down, with the keys held, before the
    /// drag can arm: call `act.no_drag()` to keep that press from
    /// dragging (a ⌘-press that demotes a bound tile).
    pub fn on_down(mut self, handler: impl Fn(&mut Act, Modifiers) + 'static) -> Self {
        self.press.down = Some(Rc::new(handler));
        self
    }

    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// Show the user's choice in place of the site bitmap.
    pub fn custom_icon(mut self, icon: SpaceIcon) -> Self {
        self.custom_icon = Some(icon);
        self
    }

    /// The icon's colors, when the app has them already (from
    /// [`favicon_palette`](super::favicon_palette), say). Otherwise they
    /// come from the [`icon`](FavoriteTile::icon), read once per bitmap.
    pub fn palette(mut self, palette: &[Oklch]) -> Self {
        self.palette = Some(palette.into());
        self
    }

    /// Selected: the tile wears its icon's colors (a wash and a stroke).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Currently active in another window: shows a small overlapping-window
    /// badge in the corner of the tile.
    pub fn in_other_window(mut self, in_other_window: bool) -> Self {
        self.in_other_window = in_other_window;
        self
    }

    /// A Peek is open over this favorite's page: its page's icon sits on the
    /// tile's own. It never colors the tile.
    pub fn peek(mut self, badge: Option<PeekBadge>) -> Self {
        self.peek = badge;
        self
    }

    /// Sound: a small speaker in the tile's corner.
    pub fn audio(mut self, audio: Audio) -> Self {
        self.audio = audio;
        self
    }

    /// Pressing the corner speaker icon toggles mute without activating or
    /// dragging the tile.
    pub fn on_audio(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_audio = Some(Rc::new(handler));
        self
    }

    /// Key the tile (its favorite's id; the label by default) so it keeps
    /// its springs as the grid reorders.
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// The key it is laid out by.
    fn key_name(&self) -> String {
        match &self.key {
            Some(key) => el().key(key.clone()).key_name().unwrap_or_default().to_string(),
            None => self.label.clone(),
        }
    }

    /// The tile in `cell` of a grid `grid` wide (its ghost's row form lies
    /// across the grid).
    fn build(mut self, theme: &Theme, cell: Cell, grid: f32) -> El {
        let Cell { x, y, width } = cell;
        let g = glaze(theme);
        let dark = theme.dark;
        let contact = contact_shadow(g);
        let glow = move |alpha: f32| Shadow::drop(0.0, 16.0).spread(1.0).paint(if dark { Paint::white(alpha) } else { Paint::black(alpha * 0.5) });
        let key = self.key.clone().unwrap_or_else(|| Id::from(self.label.clone()));
        let tip_theme = theme.clone();
        let tip = if self.in_other_window {
            format!("{} — Active in another window", self.label)
        } else {
            self.label.clone()
        };
        let mut el = stack()
            .key(key)
            .size(width, TILE_HEIGHT)
            .offset(x, y)
            .radius(TILE_RADIUS)
            .squircle()
            .border_place(BorderPlace::Inside)
            // A tab: selected when its
            // page is the one showing.
            .role(Role::Tab)
            .label(self.label.clone())
            .selected(self.selected)
            .cursor(Cursor::Pointer)
            .tooltip(move || crate::tooltip(&tip_theme, tip.clone()).layer(Place::TOOLTIP));
        el = if self.selected {
            // The wash and the stroke, no glow.
            let palette = self.palette.clone().or_else(|| self.icon.as_ref().map(bitmap_palette)).unwrap_or_else(|| Rc::from([]));
            let colors = diffraction(&palette, dark, theme.accent, effective_surface_l(theme));
            el.fill(colors.wash.unwrap_or(g.tile_selected))
                .border(STROKE, stroke_fill(&colors.stroke))
                .shadows([contact, glow(0.0)])
                .pressed(|s| s.opacity(0.82))
        } else {
            el.fill(g.tile)
                .hairline(candy_rim(theme))
                .shadows([contact, glow(0.0)])
                .hover(move |s| s.fill(g.tile_hover))
                .pressed(move |s| s.fill(g.tile_press))
        };
        let mut says = Vec::new();
        if self.peek.is_some() {
            says.push("Peek open");
        }
        if self.in_other_window {
            says.push("Active in another window");
        }
        if let Some(audio_says) = match self.audio {
            Audio::Playing => Some("Playing audio"),
            Audio::Muted => Some("Muted"),
            Audio::Silent => None,
        } {
            says.push(audio_says);
        }
        if !says.is_empty() {
            el = el.description(says.join(", "));
        }
        let face = if self.loading {
            loader(15.0).decorative()
        } else if let Some(icon) = &self.custom_icon {
            space_icon_el(icon, 16.0, Paint::Ink(Ink::Primary))
        } else if let Some(icon) = &self.icon {
            image(icon).size(16.0, 16.0).radius(4.0).squircle().decorative()
        } else {
            mark(Glyph::Globe, 16.0, Ink::Quiet)
        };
        el = el.child(row().key("face").fill_width().fill_height().align(Align::Center).justify(Justify::Center).pass_through().child(face));
        if let Some(badge) = &self.peek {
            let (x, y) = PeekBadge::at((width - FACE) / 2.0, (TILE_HEIGHT - FACE) / 2.0);
            el = el.child(badge.build(theme).offset(x, y));
        }
        // The sound's corner, unless a badge on a narrow tile reaches it.
        let crowded = self.peek.is_some() && width < BADGE_CROWDS;
        if let Some(which) = match self.audio {
            Audio::Playing => Some(Glyph::Speaker),
            Audio::Muted => Some(Glyph::SpeakerMuted),
            Audio::Silent => None,
        } {
            let ink = if self.audio == Audio::Muted { Ink::Primary } else { Ink::Quiet };
            if let Some(handler) = self.on_audio.clone() {
                let tip_theme = theme.clone();
                let verb = if self.audio == Audio::Muted { "Unmute" } else { "Mute" };
                let tip = if self.audio == Audio::Muted { "Unmute tab" } else { "Mute tab" };
                let name = self.label.clone();
                let badge = row()
                    .key("audio")
                    .offset(if crowded { 2.0 } else { width - 20.0 }, 2.0)
                    .size(18.0, 18.0)
                    .radius(4.0)
                    .squircle()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(if self.audio == Audio::Muted { g.row_hover } else { Paint::Clear })
                    .hover(move |s| s.fill(g.row_hover))
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(format!("{verb} {name}"))
                    .tooltip(move || crate::tooltip(&tip_theme, tip).layer(Place::TOOLTIP))
                    .press_keeps_focus()
                    .on_pointer_down(move |act, p| {
                        if p.button == Button::Primary && !p.modifiers.ctrl {
                            act.stop();
                            handler(act);
                        }
                    })
                    .child(mark(which, 11.0, ink));
                el = el.child(badge);
            } else {
                el = el.child(row().key("audio").offset(if crowded { 5.0 } else { width - 17.0 }, 4.0).pass_through().child(mark(which, 11.0, ink)));
            }
        }
        if self.in_other_window {
            let badge_x = if crowded || self.audio != Audio::Silent { 4.0 } else { width - 16.0 };
            // A crowded tile that plays has the speaker up there already.
            let badge_y = if crowded && self.audio != Audio::Silent { TILE_HEIGHT - 16.0 } else { 4.0 };
            el = el.child(
                row()
                    .key("other-window")
                    .offset(badge_x, badge_y)
                    .size(12.0, 12.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .pass_through()
                    .child(mark(Glyph::OtherWindow, 11.0, Ink::Quiet)),
            );
        }
        if self.press.drag.is_some() {
            let spec = super::drag::GhostSpec {
                theme: theme.clone(),
                title: self.label.clone(),
                favicon: self.icon.clone(),
                peek: self.peek.clone(),
                selected: self.selected,
                tiles: true,
                from_tile: Some(width),
                row_dx: -x,
                row_width: grid,
                partner: None,
            };
            self.press.ghost = Some(Box::new(move |el: El| el.drag_ghost(move |cx| super::drag::ghost(cx, &spec))));
        }
        self.press.apply(el.press_scale(0.96).animate(motion::SNAPPY))
    }
}

/// Where a tile sits in the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    x: f32,
    y: f32,
    width: f32,
}

/// `count` tiles in rows of at most `columns`, as even as they go, the
/// longer rows first: 5 in threes is 3 + 2, 7 is 3 + 2 + 2.
fn balanced_rows(count: usize, columns: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    let rows = count.div_ceil(columns.clamp(1, count));
    let (base, extra) = (count / rows, count % rows);
    (0..rows).map(|r| base + usize::from(r < extra)).collect()
}

/// A row of `n` tiles across exactly `width`, `GAP` apart: `(x, width)` of
/// each, on whole points, the first ones a point wider when it does not
/// divide evenly and the last one ending on the grid's edge.
fn row_cells(width: f32, n: usize) -> Vec<(f32, f32)> {
    let k = n as f32;
    let room = (width - GAP * (k - 1.0)).max(0.0);
    let base = (room / k).floor();
    let extra = (room - base * k).floor() as usize;
    let mut x = 0.0;
    (0..n)
        .map(|i| {
            let w = if i + 1 == n { (width - x).max(0.0) } else { base + f32::from(u8::from(i < extra)) };
            let cell = (x, w);
            x += w + GAP;
            cell
        })
        .collect()
}

/// Every cell of a grid `width` wide with these rows, in order.
fn grid_cells(rows: &[usize], width: f32) -> Vec<Cell> {
    rows.iter()
        .enumerate()
        .flat_map(|(line, &n)| {
            let y = line as f32 * (TILE_HEIGHT + GAP);
            row_cells(width, n).into_iter().map(move |(x, width)| Cell { x, y, width })
        })
        .collect()
}

/// The slot at `(x, y)` in the grid: the cell there, each gap split between
/// the cells on either side. Rows fill the grid, so "past the end" (a drop
/// that appends) is the far half of the last cell, or below the last row.
fn slot_in(rows: &[usize], width: f32, x: f32, y: f32) -> usize {
    let slots: usize = rows.iter().sum();
    if rows.is_empty() {
        return 0;
    }
    let line = ((y + GAP / 2.0) / (TILE_HEIGHT + GAP)).floor().max(0.0) as usize;
    if line >= rows.len() {
        return slots;
    }
    let before: usize = rows[..line].iter().sum();
    let cells = row_cells(width, rows[line]);
    let col = cells.iter().position(|&(cx, w)| x < cx + w + GAP / 2.0).unwrap_or(cells.len() - 1);
    let (cx, w) = cells[col];
    if line + 1 == rows.len() && col + 1 == cells.len() && x >= cx + w / 2.0 {
        return slots;
    }
    before + col
}

/// The favorites grid: tiles in rows (as many as fit, 2 to 5) that always
/// fill the sidebar's width, a short row's tiles wider. `slots` pads the grid with empty slots. A tile is moved
/// by dragging it (give each a [`drag`](FavoriteTile::drag) payload):
/// `on_drop::<T>` hears a `T` dropped on the grid with the slot it landed
/// on, whether it came from the grid or from elsewhere (a tab), and the app
/// moves its favorites.
pub struct Favorites {
    theme: Theme,
    tiles: Vec<FavoriteTile>,
    columns: usize,
    width: f32,
    slots: usize,
    drops: Vec<FavoriteDrop>,
    /// The room it keeps below itself while it has cells.
    trailing: f32,
    /// A drop zone stands in for the grid ([`Favorites::drop_zone`]).
    zoned: bool,
    motion: Option<FavoritesMotion>,
}

/// A drop handler for the grid: given the element taking drops, the slot
/// under a point of it, and the lifted tile's own slot.
type FavoriteDrop = Rc<dyn Fn(El, Rc<dyn Fn(f32, f32) -> usize>, Option<usize>) -> El>;

/// The grid as a drag shows it (from [`Favorites::motion`]).
struct FavoritesMotion {
    /// An external drag will add a cell as soon as it enters the grid.
    incoming: bool,
    /// The tile lifted off it (its index): not shown while it is dragged.
    lifted: Option<usize>,
    /// The landing well's slot, while a drop would land in it (or a
    /// ghost is landing there).
    well: Option<usize>,
    /// Tiles shown as nothing while a landing ghost stands for them.
    hidden: Vec<String>,
    /// The tile a landing ghost lands on, or the well (`None`).
    mark: Option<Option<String>>,
    /// The holder's height this frame.
    height: f32,
}

pub fn favorites(cx: &impl Themed) -> Favorites {
    Favorites { theme: cx.kit_theme().clone(), tiles: Vec::new(), columns: 0, width: 186.0, slots: 0, drops: Vec::new(), trailing: 0.0, zoned: false, motion: None }
}

impl Favorites {
    pub fn tile(mut self, tile: FavoriteTile) -> Self {
        self.tiles.push(tile);
        self
    }

    pub fn tiles(mut self, tiles: impl IntoIterator<Item = FavoriteTile>) -> Self {
        self.tiles.extend(tiles);
        self
    }

    /// The most tiles in a row; by default as many as fit (3 in a default
    /// sidebar). Rows stay even and fill the width whatever this is.
    pub fn columns(mut self, columns: usize) -> Self {
        self.columns = columns.max(1);
        self
    }

    /// The most tiles a row holds: as many 54-point tiles as fit, 2 to 5
    /// unless set.
    fn column_count(&self) -> usize {
        if self.columns > 0 {
            return self.columns;
        }
        (((self.width + GAP) / (TILE_MIN + GAP)).floor() as usize).clamp(2, 5)
    }

    /// The grid's width (186: a default [`sidebar`](super::sidebar)'s
    /// inside).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(40.0);
        self
    }

    /// Show at least this many slots: the ones past the last tile are
    /// empty, a faint outline each.
    pub fn slots(mut self, slots: usize) -> Self {
        self.slots = slots;
        self
    }

    /// A `T` was dropped on the grid at `slot` (a tile's or an empty
    /// slot's index; past the end, one after the last).
    pub fn on_drop<T: Any + Clone>(mut self, handler: impl Fn(&mut Act, T, usize) + 'static) -> Self {
        use super::drag::DropAim;
        let handler = Rc::new(handler);
        self.drops.push(Rc::new(move |el: El, slot_at: Rc<dyn Fn(f32, f32) -> usize>, home: Option<usize>| {
            let (handler, over_at) = (handler.clone(), slot_at.clone());
            let home_aim = home.map(|slot| DropAim::Favorite { slot });
            el.on_drop::<T>(move |act, payload, p| {
                let slot = slot_at(p.local.0, p.local.1);
                super::drag::landed_on(act, Some(DropAim::Favorite { slot }));
                if home == Some(slot)
                    && let Some(landing) = &act.read::<super::drag::ChromeDrag>().landing
                {
                    // Back on its own cell: it lands on its own tile.
                    landing.reflected.set(true);
                }
                handler(act, payload, slot)
            })
            // Each slot the pointer reaches taps;
            // over the favourites a tab's ghost becomes a tile.
            .on_drag_over::<T>(move |act, p| {
                super::drag::clear_middle(act);
                super::drag::retarget_from(act, Some(DropAim::Favorite { slot: over_at(p.local.0, p.local.1) }), home_aim.clone());
            })
            .on_drag_enter::<T>(super::drag::keep_aim)
            .on_drag_leave::<T>(super::drag::leave_aim)
        }));
        self
    }

    /// While it has cells, keep `gap` below them (the room between the
    /// favourites and what follows): an empty grid then takes no room at
    /// all, and a drag that opens its first cell opens the gap with it.
    pub fn trailing_gap(mut self, gap: f32) -> Self {
        self.trailing = gap.max(0.0);
        self
    }

    /// The grid's height at rest: its rows, and its trailing gap when it
    /// has any.
    pub fn rest_height(&self) -> f32 {
        let cells = self.tiles.len().max(self.slots);
        let rows = balanced_rows(cells, self.column_count());
        grid_height(&rows) + if cells > 0 { self.trailing } else { 0.0 }
    }

    // Aim at the destination layout from the first hit. A lifted tile
    // already owns a cell, whereas an incoming row needs one more. The
    // well's index and the holder's animated height never affect this map.
    fn drop_rows(&self) -> Vec<usize> {
        let incoming = self.motion.as_ref().is_some_and(|m| m.incoming);
        balanced_rows((self.tiles.len() + usize::from(incoming)).max(self.slots), self.column_count())
    }

    /// The bottom of the drop target, including the trailing gap. Keep
    /// the original reach for an empty grid so it can share a header.
    pub fn drop_height(&self) -> f32 {
        if self.tiles.is_empty() || self.motion.as_ref().is_none_or(|m| m.well.is_none()) {
            return self.rest_height();
        }
        grid_height(&self.drop_rows()) + self.trailing
    }

    fn slot_map(&self, lead: f32) -> Rc<dyn Fn(f32, f32) -> usize> {
        let rows = self.drop_rows();
        let width = self.width;
        let bottom = (grid_height(&rows) - 1.0).max(0.0);
        let end = self.tiles.len().max(self.slots);
        Rc::new(move |x, y| slot_in(&rows, width, x, (y - lead).clamp(0.0, bottom)).min(end))
    }

    /// A drop zone standing in for the grid. Place the grid's top `lead`
    /// points down the zone and size the zone with [`Self::drop_height`].
    /// Drops above the grid land in the first row.
    pub fn drop_zone(&mut self, lead: f32, height: f32) -> El {
        self.zoned = true;
        let slot_at = self.slot_map(lead);
        let home = self.motion.as_ref().and_then(|m| m.lifted);
        let zone = el().key("favorites-drop-zone").width(self.width).height(height.max(0.0));
        self.drops.iter().fold(zone, |zone, attach| attach(zone, slot_at.clone(), home))
    }

    /// Read the drag (call before [`drop_zone`](Favorites::drop_zone), and
    /// last among the tiles): a tile lifted off the grid leaves it (the
    /// rest close up), a drag aimed into it opens a recessed landing well
    /// at its slot (the grid laying out one more cell, springing taller if
    /// that takes a new row), and a drop there keeps the well until the
    /// grid shows the tile, its ghost landing in it.
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        use super::drag::{DropAim, is_source};
        let now = super::drag::motion_now(cx);
        let still = cx.reduced_motion() || cx.instant();
        let drag = cx.read::<super::drag::ChromeDrag>();
        let source = cx.drag_source();
        let ghost = cx.drag_landing();
        let keys: Vec<String> = self.tiles.iter().map(FavoriteTile::key_name).collect();
        let find = |of: &secant::DragSource| keys.iter().position(|k| is_source(of, k));
        let lifted = source.as_ref().and_then(find);
        let record = drag.landing.as_ref().filter(|l| source.is_none() && (ghost.is_some() || now - l.at < super::drag::LANDED));
        let here = record.filter(|l| matches!(l.to, DropAim::Favorite { .. }));
        let memory = cx.component("favorites", |cx| cx.state("landing", || Rc::new(std::cell::RefCell::new((0u64, Vec::<String>::new()))))).get(cx);
        let mut arrived = None;
        {
            let mut m = memory.borrow_mut();
            match here {
                Some(l) => {
                    if m.0 != l.serial {
                        m.0 = l.serial;
                    }
                    if keys != m.1 {
                        l.reflected.set(true);
                    }
                    arrived = keys.iter().find(|k| !m.1.contains(k)).cloned().or_else(|| l.from.as_ref().and_then(find).map(|i| keys[i].clone()));
                }
                None => *m = (0, keys.clone()),
            }
        }
        let pending = here.filter(|l| !l.reflected.get() && now - l.at < super::drag::LAND_TIMEOUT);
        let shown = here.is_some_and(|l| l.reflected.get());
        // While its drop lands, the lifted tile stays out of the grid.
        let leaving = record.filter(|l| !l.reflected.get() && now - l.at < super::drag::LAND_TIMEOUT).and_then(|l| l.from.as_ref()).and_then(find);
        let out = lifted.or(leaving);
        let well = match (&source, pending) {
            (Some(_), _) => match drag.target {
                Some(DropAim::Favorite { slot }) => Some(slot),
                _ => None,
            },
            (None, Some(l)) => match l.to {
                DropAim::Favorite { slot } => Some(slot),
                _ => None,
            },
            (None, None) => None,
        };
        let mut hidden = Vec::new();
        if let Some(ghost) = &ghost {
            hidden.extend(find(ghost).map(|i| keys[i].clone()));
            if shown {
                hidden.extend(arrived.clone());
            }
        }
        let mark = if ghost.is_none() {
            None
        } else if pending.is_some() {
            Some(None)
        } else if shown {
            arrived.clone().map(Some)
        } else {
            None
        };
        // The holder springs to the grid it shows for drag-well opens/closes,
        // but snaps immediately on column reflow (sidebar resize) or `instant`
        // frames so newly reflowed rows never overflow onto the section below.
        let cells = (self.tiles.len() - usize::from(out.is_some()) + usize::from(well.is_some())).max(self.slots);
        let columns = self.column_count();
        let rows = balanced_rows(cells, columns);
        let target = grid_height(&rows) + if cells > 0 { self.trailing } else { 0.0 };
        let spring = cx.component("favorites", |cx| cx.state("height", || Rc::new(std::cell::Cell::new(None::<(super::drag::Sprung, f64, usize)>)))).get(cx);
        let (mut sprung, last, prev_columns) = spring.get().unwrap_or((super::drag::Sprung::at(target), now, columns));
        sprung.aim(target);
        let moving = sprung.step((now - last) as f32, still || columns != prev_columns);
        spring.set(Some((sprung, now, columns)));
        cx.animate_while(moving || pending.is_some());
        // The ghost's tile form is the well's cell.
        if let Some(slot) = well {
            let at = slot.min(cells.saturating_sub(1));
            let cell = grid_cells(&rows, self.width).get(at).copied();
            drag.live.well_width.set(cell.map_or(0.0, |c| c.width));
        } else if source.is_some() {
            drag.live.well_width.set(0.0);
        }
        self.motion = Some(FavoritesMotion {
            incoming: source.is_some() && lifted.is_none(),
            lifted: out,
            well,
            hidden,
            mark,
            height: sprung.value,
        });
        self
    }
}

/// The height of a grid with these rows.
fn grid_height(rows: &[usize]) -> f32 {
    rows.len() as f32 * (TILE_HEIGHT + GAP) - if rows.is_empty() { 0.0 } else { GAP }
}

impl From<Favorites> for El {
    fn from(f: Favorites) -> El {
        let theme = f.theme.clone();
        let grid_width = f.width;
        let columns = f.column_count();
        let slots_wanted = f.tiles.len().max(f.slots);
        // At rest, every tile; while a drag goes on, without the one lifted
        // off it and with the well open where a drop would land.
        let (lifted, well, hidden, mark, holder) = match &f.motion {
            Some(m) => (m.lifted, m.well, m.hidden.clone(), m.mark.clone(), Some(m.height)),
            None => (None, None, Vec::new(), None, None),
        };
        let rest_rows = balanced_rows(slots_wanted, columns);
        let slot_at = (!f.zoned && !f.drops.is_empty()).then(|| f.slot_map(0.0));
        let mut tiles: Vec<Option<FavoriteTile>> = f.tiles.into_iter().map(Some).collect();
        // The lifted tile stays where it was at rest, unseen and out of the
        // grid's count: the drag goes on from it, and a cancelled drag's
        // ghost flies back onto it.
        let lifted_tile = lifted.and_then(|i| Some((i, tiles.get_mut(i)?.take()?)));
        let mut shown: Vec<Option<FavoriteTile>> = tiles.into_iter().filter(Option::is_some).collect();
        if let Some(slot) = well {
            shown.insert(slot.min(shown.len()), None);
        }
        let count = shown.len();
        let slots = count.max(f.slots);
        let rows = balanced_rows(slots, columns);
        let cells = grid_cells(&rows, grid_width);
        let height = grid_height(&rows);
        let rim = if theme.dark { Paint::white(0.16) } else { Paint::black(0.16) };
        let well_fill = glaze(&theme).row_hover;
        let mut children: Vec<El> = Vec::with_capacity(cells.len());
        for (tile, &cell) in shown.into_iter().zip(&cells) {
            children.push(match tile {
                Some(tile) => {
                    let key = tile.key_name();
                    let el = tile.build(&theme, cell, grid_width);
                    let el = if hidden.contains(&key) { el.opacity(0.0) } else { el };
                    if mark.as_ref() == Some(&Some(key)) { el.ghost_lands_here() } else { el }
                }
                None => {
                    // The landing well: recessed, in the accent, where the
                    // tile would land.
                    let mut el = el()
                        .key("favorites-well")
                        .size(cell.width, TILE_HEIGHT)
                        .offset(cell.x, cell.y)
                        .radius(TILE_RADIUS)
                        .squircle()
                        .fill(Paint::Raw(theme.accent, 0.14))
                        .border(1.0, Paint::Raw(theme.accent, 0.6))
                        .border_place(BorderPlace::Inside)
                        .decorative()
                        .pass_through()
                        .enter(|e| e.opacity(0.0))
                        .animate(motion::SNAPPY);
                    if mark == Some(None) {
                        el = el.ghost_lands_here();
                    }
                    el
                }
            });
        }
        if let Some((i, tile)) = lifted_tile
            && let Some(&cell) = grid_cells(&rest_rows, grid_width).get(i)
        {
            children.push(tile.build(&theme, cell, grid_width).opacity(0.0).pass_through());
        }
        // Empty slots follow the tiles in the same grid; the pointer passes
        // through them to the grid, which takes the drop.
        let well = well_fill;
        children.extend(cells.iter().enumerate().skip(count).map(|(i, cell)| {
            el().key(format!("empty-{i}"))
                .size(cell.width, TILE_HEIGHT)
                .offset(cell.x, cell.y)
                .radius(TILE_RADIUS)
                .squircle()
                .fill(well)
                .border(1.0, rim)
                .border_place(BorderPlace::Inside)
                .decorative()
                .pass_through()
        }));
        // One flat parent, placed by hand: a tile keeps its identity (and
        // its spring) when a reorder moves it to another row.
        let mut grid = stack().size(grid_width, height).role(Role::Group).label("Favorites").children(children);
        if let Some(slot_at) = slot_at {
            for attach in &f.drops {
                grid = attach(grid, slot_at.clone(), lifted);
            }
        }
        match holder {
            // In its holder: as tall as the grid it shows (and its trailing
            // gap while it has cells), on the layout spring.
            Some(h) => column().key("favorites-holder").width(grid_width).height(h).child(grid),
            None if f.trailing > 0.0 && slots_wanted > 0 => column().width(grid_width).child(grid).padding_sides([0.0, 0.0, 0.0, f.trailing]),
            None => grid,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_even_and_the_longer_ones_come_first() {
        assert_eq!(balanced_rows(0, 3), Vec::<usize>::new());
        assert_eq!(balanced_rows(1, 3), [1]);
        assert_eq!(balanced_rows(2, 3), [2]);
        assert_eq!(balanced_rows(3, 3), [3]);
        assert_eq!(balanced_rows(4, 3), [2, 2]);
        assert_eq!(balanced_rows(5, 3), [3, 2]);
        assert_eq!(balanced_rows(7, 3), [3, 2, 2]);
        assert_eq!(balanced_rows(5, 5), [5]);
        assert_eq!(balanced_rows(3, 1), [1, 1, 1]);
    }

    /// Every row of 1 to 5, at widths that do and do not divide evenly,
    /// runs edge to edge with exact gaps and tiles a point apart at most.
    #[test]
    fn every_row_fills_the_grid_exactly() {
        for width in [150.0, 184.0, 186.0, 187.5, 200.0, 404.0] {
            for n in 1..=5 {
                let cells = row_cells(width, n);
                assert_eq!(cells.len(), n);
                assert_eq!(cells[0].0, 0.0);
                let (last_x, last_w) = cells[n - 1];
                assert!((last_x + last_w - width).abs() < 1e-3, "{n} across {width}: {cells:?}");
                for pair in cells.windows(2) {
                    assert!((pair[1].0 - (pair[0].0 + pair[0].1 + GAP)).abs() < 1e-3, "the gap, {n} across {width}: {cells:?}");
                }
                let (lo, hi) = cells.iter().fold((f32::MAX, 0.0f32), |(lo, hi), c| (lo.min(c.1), hi.max(c.1)));
                assert!(hi - lo <= 1.0 + 1e-3, "even, {n} across {width}: {cells:?}");
            }
        }
    }

    #[test]
    fn a_slot_is_the_cell_under_the_pointer_in_its_own_row() {
        let width = 186.0;
        let rows = balanced_rows(5, 3);
        let cells = grid_cells(&rows, width);
        for (i, c) in cells.iter().enumerate().take(4) {
            assert_eq!(slot_in(&rows, width, c.x + c.width / 2.0 - 1.0, c.y + 20.0), i, "the middle of cell {i}");
        }
        // The second row's tiles are wider: its first runs past the first
        // row's first, so the same x is another column above it.
        let x = cells[3].x + cells[3].width - 2.0;
        assert_eq!(slot_in(&rows, width, x, cells[0].y + 20.0), 1, "above, the wider tile's end is column 1");
        assert_eq!(slot_in(&rows, width, x, cells[3].y + 20.0), 3, "in its row, it is still that tile");
        // A gap belongs half to each side.
        let gap = cells[0].x + cells[0].width;
        assert_eq!(slot_in(&rows, width, gap + GAP / 2.0 - 0.5, 20.0), 0);
        assert_eq!(slot_in(&rows, width, gap + GAP / 2.0 + 0.5, 20.0), 1);
    }

    #[test]
    fn a_drop_past_the_last_tile_appends() {
        let width = 186.0;
        let rows = balanced_rows(5, 3);
        let cells = grid_cells(&rows, width);
        let last = cells[4];
        assert_eq!(slot_in(&rows, width, last.x + 4.0, last.y + 20.0), 4, "its near half is its slot");
        assert_eq!(slot_in(&rows, width, last.x + last.width - 4.0, last.y + 20.0), 5, "its far half is after it");
        assert_eq!(slot_in(&rows, width, 10.0, last.y + TILE_HEIGHT + 30.0), 5, "below the grid");
        assert_eq!(slot_in(&[], width, 10.0, 10.0), 0, "an empty grid's first");
    }
}
