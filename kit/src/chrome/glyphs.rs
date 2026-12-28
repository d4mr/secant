//! The line icons chrome draws, on a 24-unit grid with round strokes. Most
//! are drawn here from plain geometry; the framed ones (sliders, split,
//! sidebar, tab) share one continuous-curve outline, [`frame`]. Those noted
//! as Lucide's are Lucide's paths (ISC), and those noted as Tabler's or
//! Phosphor's are drawn after those sets (MIT): see `THIRD_PARTY.md`. Each
//! is made once per thread and shared.

use std::cell::RefCell;
use std::collections::HashMap;

use secant::vector::{Icon, Path, Shape};

/// A chrome icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Minus,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    Speaker,
    SpeakerMuted,
    Pin,
    Search,
    Folder,
    FolderOpen,
    Download,
    Sidebar,
    More,
    Lock,
    Check,
    Globe,
    Translate,
    Clock,
    Bolt,
    Tab,
    Bookmark,
    File,
    Split,
    Share,
    /// Lucide's user-round: a profile.
    UserRound,
    /// Lucide's palette: a theme.
    Palette,
    /// Two interlocked chain links: copy the address.
    Link,
    /// Lucide's unlink: two chain links pulled apart.
    LinkBroken,
    /// Two sliders in the shared frame, each a track with a hollow knob:
    /// the site's settings.
    Sliders,
    /// A warning triangle (Lucide's triangle-alert): a page that is not
    /// secure, or dangerous.
    TriangleAlert,
    /// A jigsaw piece: an extension without its own icon,
    /// the extensions.
    Puzzle,
    /// An i in a circle (Lucide's info): a notice.
    Info,
    /// The loading arc (Lucide's loader), turned by
    /// [`loader`](super::loader).
    Loader,
    /// A printer (Lucide's printer).
    Printer,
    /// Angle brackets and a slash (Lucide's code-xml): developer tools,
    /// JavaScript.
    Code,
    /// A magnifier with a plus (Lucide's zoom-in).
    ZoomIn,
    /// A shield (Lucide's shield): a permission without its own glyph.
    Shield,
    /// A shield with an exclamation (Lucide's shield-alert): not secure.
    ShieldAlert,
    /// Lucide's cookie: third-party cookies, storage access.
    Cookie,
    /// Lucide's camera.
    Camera,
    /// Lucide's mic.
    Mic,
    /// Lucide's map-pin: location.
    MapPin,
    /// Lucide's bell: notifications.
    Bell,
    /// Lucide's clipboard.
    Clipboard,
    /// Lucide's external-link: pop-ups.
    External,
    /// Opposing diagonal arrows (NW / SE): expand a Peek into a full tab.
    Expand,
    /// A plus in a circle, the shape of a space on the rail: a new space.
    SpaceNew,
    /// A plus in the shared frame: a new window.
    WindowNew,
    /// Two overlapping squircle windows: tab active in another window.
    OtherWindow,
    /// A clock wound backwards: the history.
    History,
    /// The Library bin with its keepsakes, still: downloads, the library.
    Library,
    /// The Tab key's arrow to a stop: the next tab.
    TabNext,
    /// The same arrow the other way: the previous tab.
    TabPrevious,
    /// An arrow turning back: reopen what was closed.
    Undo,
    /// A bookmark with a plus: save here.
    BookmarkAdd,
    /// A magnifier with a minus.
    ZoomOut,
    /// A magnifier with a 1: actual size.
    ZoomActual,
    /// The frame with a small filled window in its corner.
    PictureInPicture,
    /// A soft eight-lobed cog: settings.
    Cog,
    /// Four filled tiles: a gallery.
    Grid,
    /// A compass: WebKit.
    Compass,
    /// The split's two halves pulled apart: separate the split.
    SplitApart,
    /// Two arrows passing: swap sides.
    Swap,
    /// The split with one pane filled: the other pane.
    SplitFocus,
    /// The split with a bar in each half: equal widths.
    SplitEqual,
    /// Three broken ridges for device authentication.
    Fingerprint,
    /// A two-toothed key (Lucide's key): a saved password.
    Key,
    /// A screen above its base (Tabler's device-laptop): signed-in devices.
    Laptop,
    /// An arrow leaving a door (Tabler's logout): sign out.
    SignOut,
    /// An envelope (Lucide's mail): an email address.
    Mail,
    /// A keyhole in a shield (Tabler's shield-lock): the recovery key.
    Recovery,
    /// A key between Phosphor's arrows-clockwise: replace the encryption key.
    KeyRenew,
    /// A lidded bin (Tabler's trash): erase for good.
    Trash,
    /// Tabler's circle, sized to the ring of `SpaceNew`: a space on the rail.
    Space,
    /// A house with an open door (Lucide's house): a postal address.
    Home,
    /// A profile in Phosphor's address-book: contact suggestions.
    Contact,
    /// An open dictionary (Lucide's book-open): learned words.
    Words,
    /// A stripe and a short dash (Lucide's credit-card): payment cards.
    CreditCard,
    /// Three columns under a pediment (Phosphor's bank): bank accounts.
    Bank,
    /// An open eye (Lucide's eye): show a password.
    Eye,
    /// The eye struck through (Lucide's eye-off): hide it again.
    EyeOff,
}

const STROKE: f32 = 1.7;
/// ViewBox and matched stroke for full-bleed 20/24 Lucide paths so they render
/// at the exact same optical size and rendered stroke weight as the 15–16/24
/// core chrome glyphs (`Lock`, `Back`, `Forward`, `Reload`, `Sidebar`, `Link`).
const LUCIDE_VIEW: [f32; 4] = [-2.5, -2.5, 29.0, 29.0];
const LUCIDE_STROKE: f32 = STROKE * (29.0 / 24.0);

fn stroke(d: &str) -> Shape {
    Path::parse(d).expect("a valid glyph path").stroke(STROKE)
}

fn lucide(d: &str) -> Shape {
    Path::parse(d).expect("a valid glyph path").stroke(LUCIDE_STROKE)
}

fn fill(d: &str) -> Shape {
    Path::parse(d).expect("a valid glyph path").fill()
}

/// How far along each side a [`squircle`]'s corner reaches in the framed
/// glyphs, and how far its handles are pulled into the corner (0.55 would
/// be a circular arc; nearer 1 the side eases into the turn, as a
/// superellipse's does).
const FRAME_REACH: f32 = 5.5;
const SQUIRCLE_HUG: f32 = 0.85;
/// The framed glyphs' outline: 17 by 16 units, as wide as `Link` and as
/// tall as `Lock`.
const FRAME: [f32; 4] = [3.5, 4.0, 20.5, 20.0];
/// The lighter stroke of marks drawn inside the frame, which at the frame's
/// own weight would close up at 15 points.
const INNER_STROKE: f32 = 1.5;

/// A rounded rectangle with continuous-curve corners, from the middle of
/// its top side clockwise: each corner is one cubic over `reach` units of
/// both sides.
fn squircle([x0, y0, x1, y1]: [f32; 4], reach: f32) -> Path {
    let r = reach;
    let h = reach * SQUIRCLE_HUG;
    Path::new()
        .move_to((x0 + x1) * 0.5, y0)
        .line_to(x1 - r, y0)
        .cubic_to(x1 - r + h, y0, x1, y0 + r - h, x1, y0 + r)
        .line_to(x1, y1 - r)
        .cubic_to(x1, y1 - r + h, x1 - r + h, y1, x1 - r, y1)
        .line_to(x0 + r, y1)
        .cubic_to(x0 + r - h, y1, x0, y1 - r + h, x0, y1 - r)
        .line_to(x0, y0 + r)
        .cubic_to(x0, y0 + r - h, x0 + r - h, y0, x0 + r, y0)
        .close()
}

/// The shared outline of the framed glyphs.
fn frame() -> Path {
    squircle(FRAME, FRAME_REACH)
}

/// The shallower frame shared by the envelope and payment card.
fn card_frame() -> Path {
    squircle([3.2, 5.2, 20.8, 18.8], 4.8)
}

/// The frame cut top to bottom at `x`.
fn frame_split(x: f32) -> Shape {
    frame().move_to(x, FRAME[1]).line_to(x, FRAME[3]).stroke(STROKE)
}

/// A closed polygon with each corner rounded by a quadratic that starts and
/// ends `r` units from it (less where a side is too short for both of its
/// corners).
fn rounded(corners: &[[f32; 3]]) -> Path {
    let n = corners.len();
    let side = |i: usize, j: usize| ((corners[j][0] - corners[i][0]).powi(2) + (corners[j][1] - corners[i][1]).powi(2)).sqrt();
    let mut path = Path::new();
    for i in 0..n {
        let (prev, next) = ((i + n - 1) % n, (i + 1) % n);
        let [x, y, r] = corners[i];
        let toward = |j: usize| {
            let len = side(i, j).max(1e-4);
            let reach = r.min(len * 0.5);
            (x + (corners[j][0] - x) / len * reach, y + (corners[j][1] - y) / len * reach)
        };
        let (from, to) = (toward(prev), toward(next));
        path = if i == 0 { path.move_to(from.0, from.1) } else { path.line_to(from.0, from.1) };
        path = path.quad_to(x, y, to.0, to.1);
    }
    path.close()
}

/// How many steps the folder takes from shut to open.
pub const FOLDER_STAGES: usize = 16;

/// The folder `open` of the way open (0 shut, 1 open; a spring may carry it
/// a little past either): its back, with the tab, and its front flap, in
/// one path so the two fill once. Opening, the flap's top edge drops from
/// just under the tab's shoulder and leans right, a gap parts it from the
/// back, and past halfway the back shows as a sliver down its left side.
fn folder_shape(open: f32) -> Shape {
    let o = open.clamp(-0.1, 1.15);
    // The gap and the corners it makes come in over the first third.
    let k = (o / 0.35).clamp(0.0, 1.0);
    let gap = 1.3 * k;
    let (left, right, top, shoulder, foot) = (2.5, 21.5, 4.8, 7.2, 19.5);
    // The flap: its top edge, and how far each corner has leaned.
    let lid = 9.2 + 2.1 * o;
    let (flap_left, foot_left, foot_right) = (left + 2.4 * o, left + 0.6 * o, right - 2.0 * o);
    let flap = rounded(&[[flap_left, lid, 1.4 * k], [right, lid, 1.4 * k], [foot_right, foot, 2.1], [foot_left, foot, 2.1]]);
    // The back: the tab, then down to the gap above the flap, and along the
    // gap beside the flap's leaning left edge as far as the folder's side.
    let back_right = right - 0.7 * o.max(0.0);
    let cut = lid - gap;
    let (run, fall) = (flap_left - foot_left, foot - lid);
    let beside = flap_left - gap * (run * run + fall * fall).sqrt() / fall;
    let mut back = vec![[left, top, 2.2], [10.1, top, 1.0], [12.8, shoulder, 1.0], [back_right, shoulder, 2.2 - 0.4 * k], [back_right, cut, 0.6 * k]];
    if beside > left + 0.05 && run > 0.0 {
        back.push([beside, cut, 0.6]);
        back.push([left, (lid + (beside - left) * fall / run).min(foot - 2.1), 0.3]);
    } else {
        back.push([left, cut, 0.6 * k]);
    }
    let mut path = rounded(&back);
    for seg in flap.segs() {
        path = match *seg {
            secant::vector::Seg::Move([x, y]) => path.move_to(x, y),
            secant::vector::Seg::Line([x, y]) => path.line_to(x, y),
            secant::vector::Seg::Quad([cx, cy], [x, y]) => path.quad_to(cx, cy, x, y),
            secant::vector::Seg::Cubic([ax, ay], [bx, by], [x, y]) => path.cubic_to(ax, ay, bx, by, x, y),
            secant::vector::Seg::Close => path.close(),
        };
    }
    path.fill()
}

/// The Library bin's parts, on the 24 grid: the animated mark on the rail
/// (`library_tray_icon`) and the still [`Glyph::Library`] draw the same ones.
///
/// One open-topped body, 15.6 by 11.1: tight corners at the rim, deep
/// continuous-curve ones at the foot (each a cubic reaching 4.2 units along
/// both sides), and the handle a pill wound the other way, a fifth of the
/// way down.
pub(super) const LIBRARY_BIN: &str = "M 5.6 11.4 L 18.4 11.4 C 19.2 11.4 19.8 12.0 19.8 12.8 L 19.8 18.3 C 19.8 21.3 18.6 22.5 15.6 22.5 L 8.4 22.5 C 5.4 22.5 4.2 21.3 4.2 18.3 L 4.2 12.8 C 4.2 12.0 4.8 11.4 5.6 11.4 Z \
     M 10.6 12.9 A 1.1 1.1 0 0 0 10.6 15.1 L 13.4 15.1 A 1.1 1.1 0 0 0 13.4 12.9 Z";
/// A cloud on a flat foot: a tall puff left of its middle and a small one
/// on its shoulder, all wound one way so the overlaps fill once.
pub(super) const LIBRARY_CLOUD: &str = "M 4.6 9.5 A 1.3 1.3 0 0 1 4.6 6.9 L 12.6 6.9 A 1.3 1.3 0 0 1 12.6 9.5 Z \
     M 5.5 6.3 A 2.6 2.6 0 0 1 10.7 6.3 A 2.6 2.6 0 0 1 5.5 6.3 Z \
     M 9.8 7.1 A 1.7 1.7 0 0 1 13.2 7.1 A 1.7 1.7 0 0 1 9.8 7.1 Z";
/// A soft wedge leaning out to the right.
pub(super) const LIBRARY_WEDGE: &str = "M 16.89 5.63 Q 17.10 4.50 17.99 5.23 L 20.81 7.57 Q 21.70 8.30 20.63 8.71 L 17.07 10.09 Q 16.00 10.50 16.21 9.37 Z";
/// A plump dot above the gap between them: centre and radius.
pub(super) const LIBRARY_DOT: [f32; 3] = [14.9, 3.3, 1.45];

/// A magnifier around `mark`, drawn in its lens.
fn magnifier(mark: &str) -> Shape {
    stroke(&format!("M19 11 A8 8 0 1 1 3 11 A8 8 0 1 1 19 11 Z M21 21 L16.7 16.7 {mark}"))
}

/// A bookmark with soft shoulders.
fn bookmark() -> Path {
    rounded(&[[7.0, 4.0, 1.8], [17.0, 4.0, 1.8], [17.0, 20.0, 0.5], [12.0, 16.0, 0.4], [7.0, 20.0, 0.5]])
}

fn is_lucide_bleed(which: Glyph) -> bool {
    matches!(
        which,
        Glyph::TriangleAlert
            | Glyph::Info
            | Glyph::Printer
            | Glyph::Shield
            | Glyph::ShieldAlert
            | Glyph::Cookie
            | Glyph::Eye
            | Glyph::EyeOff
            | Glyph::Camera
            | Glyph::Mic
            | Glyph::MapPin
            | Glyph::Bell
            | Glyph::Clipboard
            | Glyph::External
            | Glyph::UserRound
            | Glyph::Palette
    )
}

fn shapes(which: Glyph) -> Vec<Shape> {
    match which {
        Glyph::Back => vec![stroke("M19 12 L5 12 M11 6 L5 12 L11 18")],
        Glyph::Forward => vec![stroke("M5 12 L19 12 M13 6 L19 12 L13 18")],
        Glyph::Reload => vec![stroke("M19.5 12 A7.5 7.5 0 1 1 16.9 6.3"), stroke("M17.4 2.9 L17.4 6.8 L13.5 6.8")],
        Glyph::Close => vec![stroke("M6.5 6.5 L17.5 17.5 M17.5 6.5 L6.5 17.5")],
        Glyph::Plus => vec![stroke("M12 5 L12 19 M5 12 L19 12")],
        Glyph::Minus => vec![stroke("M6 12 L18 12")],
        // Two tracks a third of the way in from the frame, each broken by
        // its knob: the upper one right of centre, the lower one left. The
        // knobs' holes are 2.3 units, 1.4 points at the 15 the toolbar draws.
        Glyph::Sliders => {
            let (left, right, knob) = (7.4, 16.6, 1.9);
            let slider = |y: f32, x: f32| {
                [
                    Path::new().move_to(left, y).line_to(x - knob, y).move_to(x + knob, y).line_to(right, y).stroke(INNER_STROKE),
                    Path::circle(x, y, knob).stroke(INNER_STROKE),
                ]
            };
            let mut shapes = vec![frame().stroke(STROKE)];
            shapes.extend(slider(9.2, 13.9));
            shapes.extend(slider(14.8, 10.1));
            shapes
        }
        // Two interlocked links on the rising diagonal, spanning 3.65..20.35
        // (17/24, `Lock`'s stature). Each is a 3.4-unit stadium left open
        // where it passes under the other, so the pair weaves: the upper
        // link over at the lower crossing, under at the upper one.
        Glyph::Link => vec![stroke(
            "M12.35 16.45 L10.30 18.51 A3.4 3.4 0 0 1 5.49 13.70 L8.46 10.73 A3.4 3.4 0 0 1 13.72 11.28 \
             M11.65 7.55 L13.70 5.49 A3.4 3.4 0 0 1 18.51 10.30 L15.54 13.27 A3.4 3.4 0 0 1 10.28 12.72",
        )],
        Glyph::LinkBroken => vec![lucide(
            "m18.84 12.25 1.72-1.71a5 5 0 0 0-.12-7.07 5 5 0 0 0-6.95 0l-1.72 1.71 \
             M5.17 11.75l-1.71 1.71a5 5 0 0 0 .12 7.07 5 5 0 0 0 6.95 0l1.71-1.71 \
             M8 2v3 M2 8h3 M16 19v3 M19 16h3",
        )],
        Glyph::TriangleAlert => vec![lucide("m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3 M12 9 L12 13 M12 17 L12.01 17")],
        // A jigsaw piece: a squircle 12.6 square with a knob out of its
        // top and its right side and a socket into its bottom and its left,
        // each a 2.1-unit circle on a 3-unit neck. 16.3 across both ways,
        // optically nudged (+0.75, -0.75) so the body mass + knobs balance
        // around (12, 12) inside square icon tiles.
        Glyph::Puzzle => {
            let [x0, y0, x1, y1] = [4.55, 6.85, 17.15, 19.45];
            let (r, knob, neck) = (3.4, 2.1, 1.5);
            let h = r * SQUIRCLE_HUG;
            let (kx, ky) = (x0 + (x1 - x0) * 0.5, y0 + (y1 - y0) * 0.5);
            vec![Path::new()
                .move_to(x0 + r, y0)
                .line_to(kx - neck, y0)
                .arc_to(knob, knob, 0.0, true, true, kx + neck, y0)
                .line_to(x1 - r, y0)
                .cubic_to(x1 - r + h, y0, x1, y0 + r - h, x1, y0 + r)
                .line_to(x1, ky - neck)
                .arc_to(knob, knob, 0.0, true, true, x1, ky + neck)
                .line_to(x1, y1 - r)
                .cubic_to(x1, y1 - r + h, x1 - r + h, y1, x1 - r, y1)
                .line_to(kx + neck, y1)
                .arc_to(knob, knob, 0.0, true, false, kx - neck, y1)
                .line_to(x0 + r, y1)
                .cubic_to(x0 + r - h, y1, x0, y1 - r + h, x0, y1 - r)
                .line_to(x0, ky + neck)
                .arc_to(knob, knob, 0.0, true, false, x0, ky - neck)
                .line_to(x0, y0 + r)
                .cubic_to(x0, y0 + r - h, x0 + r - h, y0, x0 + r, y0)
                .close()
                .stroke(STROKE)]
        }
        Glyph::Info => vec![lucide("M22 12 A10 10 0 1 1 2 12 A10 10 0 1 1 22 12 Z M12 16 L12 12 M12 8 L12.01 8")],
        Glyph::Loader => vec![Path::parse("M21 12a9 9 0 1 1-6.219-8.56").expect("a valid glyph path").stroke(2.0)],
        Glyph::ChevronRight => vec![stroke("M9.5 6 L15.5 12 L9.5 18")],
        Glyph::ChevronDown => vec![stroke("M6 9.5 L12 15.5 L18 9.5")],
        Glyph::ChevronUp => vec![stroke("M6 14.5 L12 8.5 L18 14.5")],
        Glyph::Speaker => vec![
            fill("M4 9.5 L7.5 9.5 L12 5.5 L12 18.5 L7.5 14.5 L4 14.5 Z"),
            stroke("M15.5 9 A4.2 4.2 0 0 1 15.5 15"),
            stroke("M18.2 6.5 A7.8 7.8 0 0 1 18.2 17.5"),
        ],
        Glyph::SpeakerMuted => {
            vec![fill("M4 9.5 L7.5 9.5 L12 5.5 L12 18.5 L7.5 14.5 L4 14.5 Z"), stroke("M15.5 9.5 L20.5 14.5 M20.5 9.5 L15.5 14.5")]
        }
        Glyph::Pin => vec![stroke("M9 4 L15 4 M10 4 L10 10 L7 14 L17 14 L14 10 L14 4 M12 14 L12 20")],
        Glyph::Search => vec![stroke("M17 11 A6 6 0 1 1 5 11 A6 6 0 1 1 17 11 Z M15.5 15.5 L20 20")],
        Glyph::Folder => vec![folder_shape(0.0)],
        Glyph::FolderOpen => vec![folder_shape(1.0)],
        // An arrow into an open tray, whose foot has the frame's corners.
        Glyph::Download => vec![stroke("M12 3.8 L12 14.6 M7.6 10.4 L12 14.8 L16.4 10.4 M4 14.6 L4 15.8 C4 19.2 4.8 20 8.2 20 L15.8 20 C19.2 20 20 19.2 20 15.8 L20 14.6")],
        // Cut a third of the way in.
        Glyph::Sidebar => vec![frame_split(9.2)],
        Glyph::More => vec![fill("M7.5 12 A1.5 1.5 0 1 1 4.5 12 A1.5 1.5 0 1 1 7.5 12 Z M13.5 12 A1.5 1.5 0 1 1 10.5 12 A1.5 1.5 0 1 1 13.5 12 Z M19.5 12 A1.5 1.5 0 1 1 16.5 12 A1.5 1.5 0 1 1 19.5 12 Z")],
        Glyph::Lock => vec![
            squircle([6.0, 11.0, 18.0, 20.0], 3.4).stroke(STROKE),
            stroke("M8.5 11 L8.5 8 A3.5 3.5 0 0 1 15.5 8 L15.5 11"),
        ],
        Glyph::Fingerprint => vec![Path::parse(
            "M4 9.5 C5 5.5 8 3.5 12 3.5 C16.6 3.5 20 6.9 20 11.5 L20 13.5 \
             M3.9 13 C3.9 14.1 3.7 15.1 3.4 16 \
             M5.6 18.5 C6.5 16.8 7 14.7 7 11.5 C7 8.7 9.2 6.5 12 6.5 C14.8 6.5 17 8.7 17 11.5 \
             M16.9 14.7 C16.8 16.4 16.4 18.1 15.8 19.7 \
             M8.3 20 C9.4 17.6 10 15.3 10 11.5 C10 10.4 10.9 9.5 12 9.5 C13.1 9.5 14 10.4 14 11.5 \
             C14 15.7 13.3 18.7 12.2 21",
        ).expect("fingerprint path").stroke(INNER_STROKE)],
        Glyph::Key => vec![
            Path::circle(14.9, 8.35, 4.85).stroke(STROKE),
            stroke("M11.47 11.78 L4.35 18.9 M4.35 18.9 L6.65 21.2 M7.5 15.75 L9.51 17.77"),
        ],
        Glyph::Laptop => vec![squircle([4.5, 4.6, 19.5, 14.9], 3.6).stroke(STROKE), stroke("M2.9 18.7 L21.1 18.7")],
        Glyph::SignOut => vec![
            stroke("M13.5 8 C13.5 4.6 12.9 4 9.5 4 L8 4 C4.6 4 4 4.6 4 8 L4 16 C4 19.4 4.6 20 8 20 L9.5 20 C12.9 20 13.5 19.4 13.5 16"),
            stroke("M9 12 L21 12 M17 8 L21 12 L17 16"),
        ],
        Glyph::Mail => vec![
            card_frame().stroke(STROKE),
            Path::new().move_to(3.68, 7.8).line_to(10.3, 13.25).quad_to(12.0, 14.65, 13.7, 13.25).line_to(20.32, 7.8).stroke(INNER_STROKE),
        ],
        Glyph::Recovery => vec![
            stroke("M11 3.5 Q12 2.9 13 3.5 Q15.3 4.9 18.2 5.3 Q19.4 5.5 19.4 6.7 L19.4 10.4 Q19.4 17.7 13 20.65 \
             Q12 21.15 11 20.65 Q4.6 17.7 4.6 10.4 L4.6 6.7 Q4.6 5.5 5.8 5.3 Q8.7 4.9 11 3.5 Z"),
            Path::circle(12.0, 10.5, 2.25).stroke(INNER_STROKE),
            Path::new().move_to(12.0, 12.75).line_to(12.0, 15.15).stroke(INNER_STROKE),
        ],
        // The turns leave room for a horizontal key with a 3.2-unit hole.
        Glyph::KeyRenew => vec![
            stroke("M5.6 6.45 Q12 0.55 19 6.6 M19 3 L19 6.6 L15.4 6.6 M18.4 17.55 Q12 23.45 5 17.4 M5 21 L5 17.4 L8.6 17.4"),
            Path::circle(8.2, 12.0, 2.35).stroke(INNER_STROKE),
            Path::new().move_to(10.55, 12.0).line_to(18.0, 12.0).line_to(18.0, 14.35).stroke(INNER_STROKE),
        ],
        Glyph::Trash => vec![
            stroke("M5.6 7.1 L6.45 17 C6.96 19.89 6.96 20.4 9.85 20.4 L14.15 20.4 C17.04 20.4 17.04 19.89 17.55 17 L18.4 7.1 \
             M3.6 7.1 L20.4 7.1 M9.5 3.75 L14.5 3.75"),
            Path::new().move_to(10.0, 10.8).line_to(10.0, 16.8).move_to(14.0, 10.8).line_to(14.0, 16.8).stroke(INNER_STROKE),
        ],
        Glyph::Space => vec![Path::circle(12.0, 12.0, 8.0).stroke(STROKE)],
        Glyph::Home => vec![rounded(&[
            [4.3, 10.0, 1.5],
            [12.0, 3.05, 1.9],
            [19.7, 10.0, 1.5],
            [19.7, 19.8, 2.7],
            [14.5, 19.8, 0.65],
            [14.5, 13.0, 1.5],
            [9.5, 13.0, 1.5],
            [9.5, 19.8, 0.65],
            [4.3, 19.8, 2.7],
        ]).stroke(STROKE)],
        Glyph::Contact => vec![
            squircle([5.6, 4.0, 20.2, 20.0], 4.5).stroke(STROKE),
            stroke("M3.5 9 L7.4 9 M3.5 15 L7.4 15"),
            Path::circle(13.0, 10.0, 2.25).stroke(INNER_STROKE),
            Path::new().move_to(9.35, 15.9).arc_to(3.65, 3.65, 0.0, false, true, 16.65, 15.9).stroke(INNER_STROKE),
        ],
        Glyph::Words => vec![stroke(
            "M12 7.8 Q10 5.05 7 5.05 L4.9 5.05 Q3.3 5.05 3.3 6.65 L3.3 15.5 Q3.3 17.1 4.9 17.1 L7 17.1 Q10 17.1 12 19.85 \
             Q14 17.1 17 17.1 L19.1 17.1 Q20.7 17.1 20.7 15.5 L20.7 6.65 Q20.7 5.05 19.1 5.05 L17 5.05 Q14 5.05 12 7.8 Z M12 7.8 L12 19.85",
        )],
        Glyph::CreditCard => vec![
            card_frame().stroke(STROKE),
            Path::new().move_to(3.2, 9.8).line_to(20.8, 9.8).move_to(7.6, 14.4).line_to(10.6, 14.4).stroke(INNER_STROKE),
        ],
        Glyph::Bank => vec![
            rounded(&[[2.6, 9.0, 0.9], [12.0, 3.0, 1.6], [21.4, 9.0, 0.9]]).stroke(STROKE),
            stroke("M3.8 19.8 L20.2 19.8"),
            Path::new().move_to(6.6, 9.0).line_to(6.6, 19.8).move_to(12.0, 9.0).line_to(12.0, 19.8).move_to(17.4, 9.0).line_to(17.4, 19.8).stroke(INNER_STROKE),
        ],
        Glyph::Check => vec![stroke("M5 12.5 L10 17.5 L19 7")],
        Glyph::Translate => vec![
            stroke("M2.5 6 L14 6 M8 3.5 L8 6 M11.5 6 Q10.5 12 3.5 16 M5 9 Q7 12.5 10 14"),
            stroke("M11.5 20.5 L16.5 9 L21.5 20.5 M13 17 L20 17"),
        ],
        Glyph::Globe => vec![stroke("M20 12 A8 8 0 1 1 4 12 A8 8 0 1 1 20 12 Z M4 12 L20 12 M12 4 Q16 8 16 12 Q16 16 12 20 Q8 16 8 12 Q8 8 12 4 Z")],
        Glyph::Clock => vec![stroke("M20 12 A8 8 0 1 1 4 12 A8 8 0 1 1 20 12 Z M12 7.5 L12 12 L15 14")],
        Glyph::Bolt => vec![fill("M13 3 L5 14 L11 14 L10 21 L19 10 L13 10 Z")],
        // The frame with its title strip, cut where the top corners end.
        Glyph::Tab => vec![frame().move_to(FRAME[0], FRAME[1] + FRAME_REACH).line_to(FRAME[2], FRAME[1] + FRAME_REACH).stroke(STROKE)],
        Glyph::Bookmark => vec![bookmark().stroke(STROKE)],
        Glyph::BookmarkAdd => vec![bookmark().move_to(12.0, 7.0).line_to(12.0, 12.0).move_to(9.5, 9.5).line_to(14.5, 9.5).stroke(STROKE)],
        Glyph::SpaceNew => vec![stroke("M20 12 A8 8 0 1 1 4 12 A8 8 0 1 1 20 12 Z M12 8.6 L12 15.4 M8.6 12 L15.4 12")],
        Glyph::WindowNew => vec![frame().move_to(12.0, 8.7).line_to(12.0, 15.3).move_to(8.7, 12.0).line_to(15.3, 12.0).stroke(STROKE)],
        // A clock whose rim runs back into its arrow, one line.
        Glyph::History => vec![stroke("M3.8 12.6 A8.2 8.2 0 1 0 4 8.9 M4 4.6 L4 8.9 L8.3 8.9 M12 7.7 L12 12.2 L15 14")],
        Glyph::Library => vec![fill(LIBRARY_BIN), fill(LIBRARY_CLOUD), fill(LIBRARY_WEDGE), Path::circle(LIBRARY_DOT[0], LIBRARY_DOT[1], LIBRARY_DOT[2]).fill()],
        Glyph::TabNext => vec![stroke("M4 12 L15.2 12 M10.9 7.7 L15.2 12 L10.9 16.3 M19.6 6.4 L19.6 17.6")],
        Glyph::TabPrevious => vec![stroke("M20 12 L8.8 12 M13.1 7.7 L8.8 12 L13.1 16.3 M4.4 6.4 L4.4 17.6")],
        Glyph::Undo => vec![stroke("M5 9.5 L14.4 9.5 A4.8 4.8 0 0 1 14.4 19.1 L9.6 19.1 M8.9 5.6 L5 9.5 L8.9 13.4")],
        Glyph::ZoomOut => vec![magnifier("M8 11 L14 11")],
        Glyph::ZoomActual => vec![magnifier("M9.6 9.2 L11.4 7.8 L11.4 14.2")],
        Glyph::PictureInPicture => vec![frame().stroke(STROKE), squircle([11.0, 11.2, 17.4, 16.6], 2.0).fill()],
        // Eight teeth and a hub: a circle whose radius swells eight times
        // round, each swell flattened into a tooth, with a gap at the top.
        Glyph::Cog => {
            let (teeth, steps) = (8.0, 192);
            let at = |i: usize| {
                let turn = i as f32 / steps as f32 * std::f32::consts::TAU;
                let r = 7.45 - 1.1 * (1.8 * (teeth * turn).cos()).tanh();
                (12.0 + r * turn.cos(), 12.0 + r * turn.sin())
            };
            let mut rim = Path::new().move_to(at(0).0, at(0).1);
            for i in 1..steps {
                rim = rim.line_to(at(i).0, at(i).1);
            }
            vec![rim.close().stroke(STROKE), Path::circle(12.0, 12.0, 2.9).stroke(STROKE)]
        }
        Glyph::Grid => [[3.6, 3.6], [13.0, 3.6], [3.6, 13.0], [13.0, 13.0]].iter().map(|&[x, y]| squircle([x, y, x + 7.4, y + 7.4], 2.7).fill()).collect(),
        Glyph::Compass => vec![
            stroke("M20 12 A8 8 0 1 1 4 12 A8 8 0 1 1 20 12 Z"),
            rounded(&[[15.9, 8.1, 0.7], [13.5, 13.5, 0.5], [8.1, 15.9, 0.7], [10.5, 10.5, 0.5]]).fill(),
        ],
        Glyph::SplitApart => vec![squircle([3.4, 4.0, 10.2, 20.0], 3.2).stroke(STROKE), squircle([13.8, 4.0, 20.6, 20.0], 3.2).stroke(STROKE)],
        Glyph::Swap => vec![stroke("M5 8.3 L19 8.3 M15.8 5.1 L19 8.3 L15.8 11.5 M19 15.7 L5 15.7 M8.2 12.5 L5 15.7 L8.2 18.9")],
        Glyph::SplitFocus => vec![frame_split(12.0), squircle([14.3, 6.4, 18.1, 17.6], 1.9).fill()],
        Glyph::SplitEqual => vec![frame_split(12.0), Path::new().move_to(6.5, 12.0).line_to(9.1, 12.0).move_to(14.9, 12.0).line_to(17.5, 12.0).stroke(INNER_STROKE)],
        Glyph::File => vec![stroke("M6.5 3.5 L13.5 3.5 L18.5 8.5 L18.5 20.5 L6.5 20.5 Z M13.5 3.5 L13.5 8.5 L18.5 8.5")],
        Glyph::Split => vec![frame_split(12.0)],
        Glyph::Printer => vec![lucide(
            "M6 9V3a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v6 M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2 M7 14h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1z",
        )],
        Glyph::Code => vec![stroke("M18 16 L22 12 L18 8 M6 8 L2 12 L6 16 M14.5 4 L9.5 20")],
        Glyph::ZoomIn => vec![stroke("M19 11 A8 8 0 1 1 3 11 A8 8 0 1 1 19 11 Z M21 21 L16.7 16.7 M11 8 L11 14 M8 11 L14 11")],
        Glyph::Shield => vec![lucide("M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z")],
        Glyph::ShieldAlert => vec![lucide("M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z M12 8 L12 12 M12 16 L12.01 16")],
        Glyph::Eye => vec![lucide(
            "M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0 M15 12 A3 3 0 1 1 9 12 A3 3 0 1 1 15 12 Z",
        )],
        Glyph::EyeOff => vec![lucide(
            "M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49 M14.084 14.158a3 3 0 0 1-4.242-4.242 \
             M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143 M3.5 3.5 L20.5 20.5",
        )],
        Glyph::Cookie => vec![lucide(
            "M12 2a10 10 0 1 0 10 10 4 4 0 0 1-5-5 4 4 0 0 1-5-5 M8.5 8.5 L8.5 8.51 M16 15.5 L16 15.51 M12 12 L12 12.01 M11 17 L11 17.01 M7 14 L7 14.01",
        )],
        Glyph::Camera => vec![lucide(
            "M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3z M15 13 A3 3 0 1 1 9 13 A3 3 0 1 1 15 13 Z",
        )],
        Glyph::Mic => vec![lucide("M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z M19 10v2a7 7 0 0 1-14 0v-2 M12 19 L12 22")],
        Glyph::MapPin => vec![lucide("M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0Z M15 10 A3 3 0 1 1 9 10 A3 3 0 1 1 15 10 Z")],
        Glyph::Bell => vec![lucide("M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9 M10.3 21a1.94 1.94 0 0 0 3.4 0")],
        Glyph::Clipboard => vec![lucide(
            "M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2",
        )],
        Glyph::External => vec![lucide("M15 3h6v6 M10 14 L21 3 M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6")],
        Glyph::Expand => vec![stroke("M5.5 10.5 L5.5 5.5 L10.5 5.5 M5.5 5.5 L10.2 10.2 M13.5 18.5 L18.5 18.5 L18.5 13.5 M18.5 18.5 L13.8 13.8")],
        Glyph::OtherWindow => vec![
            squircle([4.0, 8.5, 15.5, 19.8], 3.1).stroke(STROKE),
            Path::new().move_to(6.8, 11.5).line_to(12.7, 11.5).stroke(INNER_STROKE),
            stroke("M8.6 6.2 L8.6 5.9 Q8.6 4.2 10.5 4.2 L17.7 4.2 Q19.8 4.2 19.8 6.3 L19.8 13.5 Q19.8 15.4 17.9 15.4 L17.6 15.4"),
        ],
        Glyph::UserRound => vec![lucide("M17 8 A5 5 0 1 1 7 8 A5 5 0 1 1 17 8 Z"), lucide("M20 21a8 8 0 0 0-16 0")],
        Glyph::Palette => vec![
            lucide("M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z"),
            Path::circle(13.5, 6.5, 1.33).fill(),
            Path::circle(17.5, 10.5, 1.33).fill(),
            Path::circle(6.5, 12.5, 1.33).fill(),
            Path::circle(8.5, 7.5, 1.33).fill(),
        ],
        Glyph::Share => vec![stroke("M12 15 L12 3.5 M8 7.5 L12 3.5 L16 7.5 M8 10.5 L6.5 10.5 L6.5 20.5 L17.5 20.5 L17.5 10.5 L16 10.5")],
    }
}

thread_local! {
    static MADE: RefCell<HashMap<Glyph, Icon>> = RefCell::new(HashMap::new());
}

/// The icon for `which`, made once per thread.
pub fn glyph(which: Glyph) -> Icon {
    MADE.with(|made| {
        made.borrow_mut()
            .entry(which)
            .or_insert_with(|| {
                let view = if is_lucide_bleed(which) { LUCIDE_VIEW } else { [0.0, 0.0, 24.0, 24.0] };
                Icon::new(view, shapes(which))
            })
            .clone()
    })
}

thread_local! {
    static FOLDERS: RefCell<HashMap<i32, Icon>> = RefCell::new(HashMap::new());
}

/// The folder glyph `open` of the way open (0 is [`Glyph::Folder`], 1 is
/// [`Glyph::FolderOpen`]), snapped to the nearest of [`FOLDER_STAGES`]
/// steps, each made once per thread: drive it with a spring and the folder
/// opens and shuts through the stages between. A spring's overshoot shows
/// as up to two steps past either end.
pub fn folder_glyph(open: f32) -> Icon {
    let stages = FOLDER_STAGES as f32;
    let stage = if open.is_finite() { (open * stages).round().clamp(-1.0, stages + 2.0) as i32 } else { 0 };
    FOLDERS.with(|made| made.borrow_mut().entry(stage).or_insert_with(|| Icon::new([0.0, 0.0, 24.0, 24.0], vec![folder_shape(stage as f32 / stages)])).clone())
}
