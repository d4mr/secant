//! Layers: elements drawn above everything else, out of their place in the
//! tree. Menus, popovers, tooltips, toasts and dialogs.
//!
//! An element marked [`El::layer`](crate::El::layer) is lifted out of its
//! parent when the tree is built: it is laid out on its own at the surface
//! (its size is its own, or its `left/top/right/bottom` pin it to the
//! surface), drawn after the whole tree (later layers above earlier ones),
//! never cut by its ancestors' clips, and hit before anything under it. It
//! keeps its path, its view scope and its state, so it is written where it
//! belongs: next to the button that opens it.
//!
//! [`Place::Anchored`] puts it beside its parent (the *anchor*): on a side,
//! aligned to a start, center or end, `gap` points away. If it does not fit
//! on that side of the surface and fits better on the other, it flips; then
//! it is shifted along the side to stay [`MARGIN`] points inside the surface.
//!
//! **Dismissal** is opt-in: a layer with `.on_dismiss(..)` hears Escape
//! (when it is the topmost dismissible layer) and presses outside it and
//! outside its anchor (so the anchor's own press can toggle it).
//!
//! **Modal**: a `.modal()` layer traps Tab inside it, takes focus (its
//! first focusable element) when it appears and gives it back to whatever
//! had it when it goes, and nothing under it can be hovered or pressed.
//!
//! **Tooltips**: `.tooltip(..)` shows a layer below the element after the
//! pointer rests on it for [`TOOLTIP_DELAY`]; once one has shown, others
//! show at once until the pointer has been off tooltips for
//! [`TOOLTIP_WARM`]. A press hides it.

/// Seconds the pointer rests on an element before its tooltip shows.
pub const TOOLTIP_DELAY: f32 = 0.5;
/// Seconds after a tooltip hides during which the next shows at once.
pub const TOOLTIP_WARM: f32 = 0.6;
/// Points an anchored layer is kept inside the surface's edges.
pub const MARGIN: f32 = 8.0;

/// Which side of its anchor a layer goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Above,
    Right,
    Left,
}

/// How a layer lines up along its anchor's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Start,
    Center,
    End,
}

/// Where a layer goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// On the surface, where its own `left/top/right/bottom` say (or the
    /// top-left).
    Surface,
    /// Beside its parent.
    Anchored { side: Side, along: Along, gap: f32 },
}

impl Place {
    /// Below the anchor, start-aligned, 4 points away: a menu.
    pub const MENU: Place = Place::Anchored { side: Side::Below, along: Along::Start, gap: 4.0 };
    /// Below the anchor, centered, 6 points away: a tooltip.
    pub const TOOLTIP: Place = Place::Anchored { side: Side::Below, along: Along::Center, gap: 6.0 };
}

/// The top-left for a `size` layer anchored to `anchor` on a `surface`.
pub(crate) fn place(anchor: [f32; 4], size: [f32; 2], surface: [f32; 2], side: Side, along: Along, gap: f32) -> [f32; 2] {
    let gap = if gap.is_finite() { gap } else { 0.0 };
    let [ax, ay, aw, ah] = anchor;
    let [w, h] = size;
    // Flip to the other side when this one is short and that one less so.
    let room = |side: Side| match side {
        Side::Below => surface[1] - (ay + ah + gap) - MARGIN,
        Side::Above => ay - gap - MARGIN,
        Side::Right => surface[0] - (ax + aw + gap) - MARGIN,
        Side::Left => ax - gap - MARGIN,
    };
    let need = match side {
        Side::Below | Side::Above => h,
        Side::Right | Side::Left => w,
    };
    let opposite = match side {
        Side::Below => Side::Above,
        Side::Above => Side::Below,
        Side::Right => Side::Left,
        Side::Left => Side::Right,
    };
    let side = if room(side) < need && room(opposite) > room(side) { opposite } else { side };
    let cross = |start: f32, length: f32, own: f32| match along {
        Along::Start => start,
        Along::Center => start + (length - own) / 2.0,
        Along::End => start + length - own,
    };
    let (x, y) = match side {
        Side::Below => (cross(ax, aw, w), ay + ah + gap),
        Side::Above => (cross(ax, aw, w), ay - gap - h),
        Side::Right => (ax + aw + gap, cross(ay, ah, h)),
        Side::Left => (ax - gap - w, cross(ay, ah, h)),
    };
    // Shift along the side to stay inside the surface (the start edge wins
    // when it cannot fit at all).
    let shift = |v: f32, own: f32, span: f32| v.min(span - MARGIN - own).max(MARGIN);
    match side {
        Side::Below | Side::Above => [shift(x, w, surface[0]), y],
        Side::Right | Side::Left => [x, shift(y, h, surface[1])],
    }
}
