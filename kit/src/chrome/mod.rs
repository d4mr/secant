//! Browser chrome: the parts a browser window is made of, general enough
//! for any browser and holding no browser logic.
//!
//! Every part is a function taking the theme (any [`Themed`]) and returning
//! a small builder: facts go in as plain values (`.selected(true)`,
//! `.loading(true)`, `.audio(Audio::Playing)`), what the person does comes
//! out through callbacks (`.on_press`, `.on_close`, `.on_reorder`). A part
//! keeps no state of its own beyond presentation (which submenu is open),
//! so the app's model stays the one authority. Turn a builder into an [`El`]
//! with `.into()` or `El::from(..)`, or pass it to `.child(..)`.
//!
//! ```
//! use secant::prelude::*;
//! use secant_kit::chrome::*;
//!
//! fn side(cx: &mut Cx) -> El {
//!     let tabs = favorites(cx)
//!         .tile(favorite(cx, "Mail").selected(true).on_press(|_, _modifiers| {}))
//!         .tile(favorite(cx, "Notes"));
//!     sidebar(cx)
//!         .child(tabs)
//!         .child(section_header(cx, "Today"))
//!         .child(row_list(cx, "Today").child(tab_row(cx, "Release notes").selected(true).on_close(|_| {})))
//!         .into()
//! }
//!
//! let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
//!     stack().fill_width().fill_height().child(window_frame(cx)).child(side(cx))
//! });
//! ui.frame(900.0, 600.0, 0.0);
//! assert!(ui.find_label("Release notes").is_some());
//! assert!(ui.diagnostics().is_empty());
//! ```
//!
//! What is here:
//!
//! * The frame: [`window_frame`] (the deep translucent frame over the
//!   host's blur, a gradient seeded by the theme) and
//!   [`sidebar`] (the column on it).
//! * The sidebar set: [`favorites`] and [`favorite`] (the icon tile grid,
//!   reorderable by dragging, with empty slots and drops),
//!   [`tab_row`] (favicon, a title that fades, close on hover, audio,
//!   loading and pinned), [`folder_row`] (a disclosure and its rows),
//!   [`section_header`], [`action_row`] (New Tab), [`space_pill`] and
//!   [`space_dots`] (the space switcher).
//! * The page card: [`page_card`] (the page and its toolbar row as one
//!   card), [`top_bar`], [`url_pill`], [`toolbar_button`], and the
//!   window's control geometry ([`CONTROL_AXIS`], [`TRAFFIC_LIGHTS_X`]).
//! * Floating parts: [`command_bar`] and [`command_row`], [`context_menu`]
//!   (with submenus), [`find_bar`]; and in the window: [`download_row`],
//!   [`split_divider`]. Toasts and the update notice are the kit's
//!   [`toast`](crate::toast) and [`notice`](crate::notice).
//! * [`Glaze`]: how chrome washes the frame, and [`glyph`]: the line icons
//!   the parts draw.
//!
//! Inks are never chosen here: every text and icon is an [`Ink`] role that
//! core solves against what is actually under it (the host's blur band, the
//! frame tint, the wash), so each part is legible on every theme, light and
//! dark. With Reduce Motion on (`Ui::set_reduced_motion`), springs fade
//! but nothing travels: folders open in place, tiles do not shrink when
//! pressed.

mod bars;
mod command;
mod drag;
mod favicon;
mod favorites;
mod frame;
mod glyphs;
mod phosphor;
mod sheet;
mod menu;
mod overview;
mod press;
mod rows;
mod site;
mod spaces;
pub mod spacing;
mod window;

pub use bars::{
    CARD_RADIUS, CONTROL_AXIS, FindBar, MenuAnchor, PEEK_RECEDE_INSET, PageCard, PinnedAction, RELOAD_SPIN_HOLD, SIDEBAR_URL_BAR_HEIGHT, SidebarUrlBar, SiteMarker,
    StripSurface, TOOLBAR_HEIGHT, TRAFFIC_LIGHTS_X, TopBar, ToolbarButton, UrlPill, WINDOW_INSET, find_bar, loading_gutter, page_card, page_fill,
    page_plate, pinned_action, reload_button, reload_twirl_angle, sidebar_url_bar, toolbar_button, top_bar, url_pill,
};
pub use command::{CommandBar, CommandKind, CommandRow, command_bar, command_row};
pub use drag::{DragFeel, DragHaptics, DropAim, GhostPartner, aimed, drop_aim, ghost_within, page_ghost_size, retarget};
pub use favicon::{bitmap_palette, favicon_palette};
pub use favorites::{FavoriteTile, Favorites, PeekBadge, favorite, favorites};
pub(crate) use frame::{candy_rim, contact_shadow, effective_surface_l};
pub use frame::{Glaze, PALETTES, Palette, SIDEBAR_BODY, SIDEBAR_NAV, Sidebar, SidebarEdge, WindowFrame, frame_gradient, frame_gradient_between, glaze, sidebar, sidebar_edge, window_frame};
pub use glyphs::{FOLDER_STAGES, Glyph, folder_glyph, glyph};
pub use phosphor::{phosphor, phosphor_names};
pub use sheet::{FieldRow, HoverNote, SHEET_ROW_HEIGHT, field_row, hover_note};
pub use menu::{ContextMenu, context_menu};
pub use overview::{OverviewColumn, OverviewPick, OverviewRow, SpacesOverview, overview_column, overview_row, spaces_overview};
pub use rows::{
    ActionRow, Audio, FolderRow, FolderStyle, OntoSide, RowEnd, RowList, SectionHeader, SpaceDots, SpacePill, TabRow, action_row, folder_row, row_list,
    header_drop, section_header, space_dots, space_pill, tab_row,
};
pub use press::PressOn;
pub use site::{HUE_CAMERA, HUE_MIC, POINTED_PANEL_RADIUS, SITE_MENU_GLASS, SITE_MENU_WIDTH, SiteExtension, SiteKey, SiteMenu, SiteSecurity, SiteSetting, SiteZoom, panel_above, site_extension, site_menu, site_setting};
pub use spaces::{
    BAND_LIMIT, COMMIT_PROGRESS, FLICK_MIN_PROGRESS, FLICK_MIN_VELOCITY, RAIL_DOT_SIZE, RAIL_DRAFT_DIM, RAIL_EMOJI_REST_OPACITY, RAIL_EMOJI_WASH_ALPHA, RAIL_FLANK_GAP, RAIL_GLYPH_CRAMPED, RAIL_GLYPH_FULL,
    RAIL_GLYPH_TIGHT, RAIL_HEIGHT, RAIL_INK_HOVER, RAIL_INK_REST, RAIL_ITEM_FULL, RAIL_ITEM_TIGHT, RAIL_MORPH, RAIL_PLATE, RailLayout, RailTier, SETTLE_TICK, SPACE_SLIDE, SpaceIcon, SpaceRail, SpaceSheet,
    SpaceSwipe, Swipe, SwipeContext, SwipeEffect, band, default_space_emoji, ease_out_cubic, identity_mark, rail_available, rail_layout,
    rail_ink, release_target, slide_progress, space_rail, space_sheet, spring_done, spring_step,
};
pub use window::{Download, DownloadRow, SplitDivider, download_row, split_divider};

use secant::prelude::*;

/// A glyph drawn at `size` points in `ink`: the icon element every part
/// uses.
pub(crate) fn mark(which: Glyph, size: f32, ink: Ink) -> El {
    icon(&glyph(which)).size(size, size).ink(ink).decorative()
}

/// How long the loading arc takes to turn once.
pub const LOADER_PERIOD: f32 = 0.82;

/// The loading indicator for a favicon slot: an arc (Lucide's
/// loader) in the accent ink, `size` points (15 in a 16-point slot), one
/// turn every [`LOADER_PERIOD`] seconds. A progress bar named "Loading".
pub fn loader(size: f32) -> El {
    icon(&glyph(Glyph::Loader))
        .size(size, size)
        .ink(Ink::Accent)
        .cycle(motion::Cycle::Spin { period: LOADER_PERIOD })
        .role(Role::ProgressBar)
        .label("Loading")
}
