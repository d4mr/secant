//! An expanding notice: a flat pill that lives in its surface ("New version
//! available") and, under the pointer or keyboard focus, grows upward into
//! a panel holding a few controls, then folds back when they leave. It is
//! sized to sit quietly in a sidebar (24 points at rest, 88 open, an
//! 11.5-point title):
//!
//! * At rest it sits *in* the surface: 8% white, a 12% white hairline,
//!   fully round, 24 points tall, no shadow, no gloss. Hover only lightens
//!   the fill.
//! * It opens the moment the pointer is on it (the hover rule: instant
//!   in), or when focus reaches it from the keyboard; a press opens it too.
//!   It closes when the pointer has left the pill and its panel for
//!   [`GRACE`] (so a pointer brushing past an edge does not shut it) and
//!   keyboard focus is not in it.
//! * Opening, the bottom edge stays put and the top travels up on a
//!   critically damped spring (about 230 ms): the panel goes near black,
//!   the corners go from round to 10 points, and the label rides up with
//!   the top edge to become the header. The body is revealed by the
//!   growing clip, sliding up a few points and fading in a beat behind the
//!   container.
//! * Closing, it holds, black and full size, for a couple of frames (the
//!   grace), then
//!   shrinks in about five, greying and fading its body as it goes (about
//!   half grey half way down), and lands as the pill with a small settle.
//! * The body's sheen button (`lit_by(NOTICE_GROUP)`) glows only while the
//!   pointer is in the notice, and goes flat the frame it leaves.
//! * Nothing around it moves: the panel overlays what is above it.
//!
//! How it animates without rebuilding per frame: the container is one
//! element whose rect, fill and radius spring together (rect top and height
//! on the same spring, so the bottom cannot drift). The body and the black
//! skin are laid out at the same place in both states (the
//! open panel's place, where the clip hides what is outside the pill), so
//! their own springs move only the skin's alpha and the body's opacity and
//! slide, never their position. The header and the body's well sit on the
//! skin, so their inks are solved against the black as it is shown (light
//! text stays light until the skin has greyed), and move on the panel's own
//! spring. The rim is a pass-through overlay on the
//! container's spring, so it traces the edge over the skin.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::prelude::*;
use secant::theme::Theme;

use crate::Themed;

/// The hover group a notice's panel names: body controls can restyle while
/// the pointer is anywhere in the notice (`button(..).lit_by(NOTICE_GROUP)`).
pub const NOTICE_GROUP: &str = "kit-notice";

/// The resting pill's height.
pub const PILL_HEIGHT: f32 = 24.0;
/// The open panel's height by default, header included: room for a
/// small checkbox and a small button.
pub const OPEN_HEIGHT: f32 = 88.0;
/// The open panel's corner radius.
const OPEN_RADIUS: f32 = 10.0;

/// The container: critically damped, snappy, opening.
pub const OPEN: Spring = Spring::new(0.24, 0.0);
/// How long the pointer may be out of the notice before it closes:
/// a couple of frames, which is enough for a pointer that slips over an edge and back.
pub const GRACE: f64 = 0.05;
/// Closing: once the grace is over, quicker than opening (down in about
/// five frames), with a slight settle as it lands.
pub const CLOSE: Spring = Spring::new(0.12, 0.05);
/// The body arriving: a beat behind the container.
pub const BODY_IN: Spring = Spring::new(0.18, 0.0).delay(0.03);
/// The body leaving: with the container, sliding down and fading as it
/// shrinks.
pub const BODY_OUT: Spring = Spring::new(0.10, 0.0);
/// How opaque the open panel's near black is.
const SKIN_ALPHA: f32 = 0.94;
/// The black skin arriving: with the container.
pub const SKIN_IN: Spring = OPEN;
/// The black skin leaving: with the container, so the
/// panel is black while it holds and greys as it shrinks (half grey at
/// about half way), landing as the pill.
pub const SKIN_OUT: Spring = Spring::new(0.12, 0.0);

/// What holds a notice open: the app never sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hold {
    /// The pointer is in the pill or its panel.
    pointer: bool,
    /// When the pointer last left, while the grace runs.
    left: Option<f64>,
    /// Focus is in it, and came from the keyboard.
    keys: bool,
    /// The keys have gone on into the body.
    entered: bool,
}

impl Hold {
    fn open(&self, now: f64) -> bool {
        self.pointer || self.keys || self.left.is_some_and(|t| now - t < GRACE)
    }

    fn closing(&self, now: f64) -> bool {
        !self.pointer && !self.keys && self.left.is_some_and(|t| now - t < GRACE)
    }
}

/// An expanding notice. Build with [`notice`].
pub struct Notice {
    theme: Theme,
    title: String,
    hold: State<Hold>,
    /// The pill itself, for focus to come back to.
    pill: Target,
    is_open: bool,
    keys: bool,
    height: f32,
    body: Vec<El>,
    focus_first: Option<String>,
}

/// A notice titled `title`. `name` keys its open state in the current
/// scope, so two notices in one view need two names.
///
/// A pill that opens into a panel while the pointer or the focus is on it.
///
/// ```rust,live
/// use secant::prelude::*;
/// use secant_kit::prelude::*;
///
/// fn update(cx: &mut Cx) -> El {
///     let news = notice(cx, "update", "New version available").focus_first("Restart");
///     let open = news.is_open();
///     let restart = button(cx, "Restart").primary().grow().inert(!open);
///     let restart = restart.lit_by(NOTICE_GROUP).on_press(|_| {});
///     // Pinned at the bottom: it opens upward.
///     let news = news.child(row().fill_width().child(restart));
///     column().size(240.0, 120.0).justify(Justify::End).child(news)
/// }
/// ```
pub fn notice(cx: &mut Cx, name: &str, title: impl Into<String>) -> Notice {
    let (hold, pill) = cx.component("notice", |cx| (cx.state(name, Hold::default), cx.target(name)));
    let h = hold.get(cx);
    let now = cx.now();
    // Built again when the grace runs out, to close.
    cx.animate_while(h.closing(now));
    Notice { theme: cx.kit_theme().clone(), title: title.into(), hold, pill, is_open: h.open(now), keys: h.keys, height: OPEN_HEIGHT, body: Vec::new(), focus_first: None }
}

impl Notice {
    /// Colour it from `theme` rather than the window's (a space's theme,
    /// travelling with it): the open panel's near black takes its hue.
    /// Build the body's controls from the same theme.
    pub fn theme(mut self, theme: &Theme) -> Self {
        self.theme = theme.clone();
        self
    }

    /// Whether it was opened from the keyboard (so a body control lit by
    /// the pointer can light for the keys too).
    pub fn by_keys(&self) -> bool {
        self.keys
    }

    /// The open panel's height, header included ([`OPEN_HEIGHT`] by default).
    pub fn open_height(mut self, height: f32) -> Self {
        self.height = height.max(PILL_HEIGHT);
        self
    }

    /// Put `child` in the body, under the header.
    pub fn child(mut self, child: impl Into<El>) -> Self {
        self.body.push(child.into());
        self
    }

    /// Opened from the keyboard, focus moves to the element with this
    /// label (the body's first control).
    pub fn focus_first(mut self, label: impl Into<String>) -> Self {
        self.focus_first = Some(label.into());
        self
    }

    /// Whether it is open (for building body controls: they should be out
    /// of reach while they are hidden, so Tab skips them: `.inert(!open)`
    /// on a kit button, which keeps its look as the notice closes, and
    /// `.disabled(!open)` on other elements).
    pub fn is_open(&self) -> bool {
        self.is_open
    }
}

impl From<Notice> for El {
    fn from(n: Notice) -> El {
        let open = n.is_open;
        let state = n.hold;
        let rest = PILL_HEIGHT;
        let h = if open { n.height } else { rest };
        // How far the top travels when open: the body is laid out at its
        // open place in both states.
        let rise = n.height - rest;
        let hue = n.theme.seed().h_deg;
        let skin_color = Oklch::new(0.075, 0.006, hue);
        let panel_fill = Paint::Raw(skin_color, SKIN_ALPHA);
        let rim = Paint::white(0.12);
        let radius = if open { OPEN_RADIUS } else { rest / 2.0 };
        let spring = if open { OPEN } else { CLOSE };
        let first = n.focus_first.clone().map(Rc::new);
        let pill = n.pill;
        // The header and the well live on the skin, so their inks are solved
        // against the black they are shown on for as long as it is shown
        // (core solves inks against a springing fill as presented). The
        // skin stays put, so they move on the panel's own spring instead of
        // riding it: the same targets, the same spring, the same motion.
        let header = row()
            .key("header")
            .fill_width()
            .height(rest)
            .offset(0.0, if open { 0.0 } else { rise })
            .animate(spring)
            .align(Align::Center)
            .justify(Justify::Center)
            .child(text(n.title.clone()).font_size(11.5).weight(500.0).ink(Ink::Primary).truncate());
        // The divider sits under the header on the container's own spring,
        // so it travels with the header's bottom edge.
        let divider = el()
            .key("divider")
            .fill_width()
            .height(1.0)
            .offset(0.0, rest)
            .hairline_sides([true, false, false, false], Paint::white(0.08))
            .opacity(if open { 1.0 } else { 0.0 })
            .animate(spring);
        let body = column()
            .key("body")
            .fill_width()
            .offset(0.0, if open { 1.0 } else { 1.0 - rise })
            .height(rise - 1.0)
            .padding_sides([6.0, 5.0, 6.0, 5.0])
            .gap(4.0)
            .opacity(if open { 1.0 } else { 0.0 })
            .translate(0.0, if open { 0.0 } else { 16.0 })
            .animate(if open { BODY_IN } else { BODY_OUT })
            .children(n.body);
        // The rim, over everything inside: pinned to the panel's edges on the
        // panel's own spring, so it moves exactly as the panel does.
        let edge = el()
            .key("rim")
            .inset(0.0)
            .radius(radius)
            .hairline(rim)
            .border_place(BorderPlace::Inside)
            .pass_through()
            .animate(spring);
        // The well under the header: its top is the header's bottom edge,
        // and its clip keeps the body (which stays put while the top
        // travels) from ever showing through the header.
        let well = stack()
            .key("well")
            .fill_width()
            .height(rise)
            .offset(0.0, if open { rest } else { rise + rest })
            .animate(spring)
            .clip()
            .child(body);
        // The near-black skin, at the open panel's place in both states: the
        // panel's clip shows as much of it as the panel covers, and only its
        // fill's alpha springs (delayed when closing), so what is on it does
        // not fade with it.
        let skin = stack()
            .key("skin")
            .fill_width()
            .height(n.height)
            .offset(0.0, if open { 0.0 } else { rest - n.height })
            .fill(Paint::Raw(skin_color, if open { SKIN_ALPHA } else { 0.0 }))
            .animate(if open { SKIN_IN } else { SKIN_OUT })
            .children([well, header]);
        let mut panel = stack()
            .key("panel")
            .fill_width()
            .height(h)
            .offset(0.0, rest - h)
            .radius(radius)
            .clip()
            .fill(if open { panel_fill } else { Paint::white(0.08) })
            .group(NOTICE_GROUP)
            .role(Role::Button)
            .label(n.title)
            .target(n.pill)
            .expanded(open)
            .focusable()
            .cursor(Cursor::Pointer)
            .on_press(move |act| state.update(act, |h| h.pointer = true))
            .on_hover(move |act, over| {
                let now = act.now();
                state.update(act, |h| {
                    h.pointer = over;
                    h.left = (!over).then_some(now);
                })
            })
            .on_focus_change(move |act, inside| {
                let keys = inside && act.focus_visible();
                state.update(act, |h| {
                    h.keys = keys;
                    h.entered &= inside;
                })
            })
            .on_key(move |act, press| {
                if !press.modifiers.is_empty() {
                    return Handled::No;
                }
                match press.key {
                    Key::Escape if open => {
                        state.set(act, Hold::default());
                        // This notice, though another may share its title.
                        pill.focus(act);
                        Handled::Yes
                    }
                    // Focus reaching it opened it; Enter or Space takes the
                    // keys on into the body (once: past that, the body's
                    // own controls have them).
                    Key::Enter | Key::Char(' ') if !state.get(act).entered => {
                        state.update(act, |h| {
                            h.keys = true;
                            h.entered = true;
                        });
                        if let Some(first) = &first {
                            act.focus(first);
                        }
                        Handled::Yes
                    }
                    _ => Handled::No,
                }
            })
            .animate(spring)
            .children([skin, divider, edge]);
        if !open {
            panel = panel.hover(|s| s.fill(Paint::white(0.14)));
        }
        // The slot keeps the pill's place in the parent's layout; the open
        // panel grows out of it, over whatever is above.
        stack().fill_width().height(rest).child(panel)
    }
}
