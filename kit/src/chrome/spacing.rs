//! The sidebar's spacing scale: every inset, gap and row height in the
//! sidebar's rows, favourites and section headers is a whole number of
//! 4-point steps, named here by what it spaces. Rows and tiles are sized
//! for comfort (rows 32 high with clear gaps, tiles 44 high); the one
//! compact part is the update notice's closed pill, 24 points (six steps).
//!
//! | name              | steps | points | why |
//! |-------------------|-------|--------|-----|
//! | [`STEP`]          | 1     | 4      | the unit; the tightest gap (a glyph and its neighbour inside one control, a row's trailing inset) |
//! | [`SIDEBAR_INSET`] | 2     | 8      | sidebar content from the window's edges, both sides |
//! | [`ROW_HEIGHT`]    | 8     | 32     | a tab, folder, action and space row |
//! | [`ROW_GAP`]       | 1     | 4      | between rows, so neighbouring washes never touch (pitch 36) |
//! | [`ROW_LEAD`]      | 2     | 8      | a row's leading inset, so its icon sits on the sidebar's 16-point column |
//! | [`ROW_TRAIL`]     | 1     | 4      | a row's trailing inset, before a 20-point end button (which adds its own 4 of air around a 12-point glyph) |
//! | [`ICON_GAP`]      | 2     | 8      | an icon (favicon, glyph) to its title |
//! | [`TRAILING_GAP`]  | 2     | 8      | a title to the controls after it |
//! | [`ICON`]          | 4     | 16     | a row's icon box: favicon, loader, folder and action glyphs all centre in it |
//! | [`DISCLOSURE`]    | 3     | 12     | a folder's chevron box; with [`STEP`] after it the folder glyph lands at 20 |
//! | [`INDENT`]        | 4     | 16     | a nesting level: a folder's rows indent a full icon width past the folder glyph |
//! | [`HEADER_HEIGHT`] | 6     | 24     | a section header: quieter and shorter than a row |
//! | [`SECTION_GAP`]   | 3     | 12     | before a section (favourites to the space's name, one list to the next header) |
//! | [`TILE_HEIGHT`]   | 11    | 44     | a favourite tile |
//! | [`TILE_GAP`]      | 2     | 8      | between favourite tiles, both ways |
//! | [`FOOTER_GAP`]    | 2     | 8      | between the footer's parts (the update notice and the space rail) and above them |
//!
//! Radii are not spacing and keep their own values (a row's 6, a tile's 9);
//! the space rail has its own geometry (see `spaces.rs`).

/// The scale's unit.
pub const STEP: f32 = 4.0;

const fn steps(n: f32) -> f32 {
    n * STEP
}

pub const SIDEBAR_INSET: f32 = steps(2.0);
pub const ROW_HEIGHT: f32 = steps(8.0);
pub const ROW_GAP: f32 = steps(1.0);
pub const ROW_LEAD: f32 = steps(2.0);
pub const ROW_TRAIL: f32 = steps(1.0);
pub const ICON_GAP: f32 = steps(2.0);
pub const ICON: f32 = steps(4.0);
pub const DISCLOSURE: f32 = steps(3.0);
pub const INDENT: f32 = steps(4.0);
pub const HEADER_HEIGHT: f32 = steps(6.0);
pub const SECTION_GAP: f32 = steps(3.0);
pub const TILE_HEIGHT: f32 = steps(11.0);
pub const TILE_GAP: f32 = steps(2.0);
pub const FOOTER_GAP: f32 = steps(2.0);
