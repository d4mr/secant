//! A whole browser window made of the kit's chrome parts, and a page of
//! every part in its states. Shared by the headless PNG example
//! (`kit/examples/chrome.rs`), the windowed one
//! (`shell/examples/chrome.rs`) and the kit's tests.
//!
//! Everything the window shows comes from one model, [`Browser`]: the view
//! passes facts down and the parts' callbacks change the model, as an app
//! would. No part keeps a fact of its own.

use secant::prelude::*;
use secant_kit::chrome::*;
use secant_kit::chrome::spacing::{SECTION_GAP, SIDEBAR_INSET};
use secant_kit::prelude::*;

pub const W: f32 = 1280.0;
pub const H: f32 = 820.0;

/// A site the window knows: a name and the hue of its generated favicon.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub name: &'static str,
    pub hue: f32,
}

/// The favourites bound to a live tab (Calendar, Music, Mail 2): a
/// ⌘-press demotes them.
pub const BOUND: [usize; 3] = [0, 2, 5];

pub const SITES: [Site; 12] = [
    Site { name: "Calendar", hue: 262.0 },
    Site { name: "Notes", hue: 85.0 },
    Site { name: "Music", hue: 15.0 },
    Site { name: "Books", hue: 45.0 },
    Site { name: "Mail", hue: 245.0 },
    Site { name: "Mail 2", hue: 225.0 },
    Site { name: "Post", hue: 0.0 },
    Site { name: "Video", hue: 28.0 },
    Site { name: "Films", hue: 330.0 },
    Site { name: "Charts", hue: 150.0 },
    Site { name: "Chat", hue: 277.0 },
    Site { name: "News", hue: 55.0 },
];

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: u32,
    pub title: &'static str,
    /// Index into [`SITES`], for its favicon.
    pub site: usize,
    pub audio: Audio,
    pub loading: bool,
    /// Saved tabs only: whether it is loaded (its control unloads it) or
    /// not (its control removes it).
    pub loaded: bool,
}

/// What a drag in the sidebar carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dragged {
    /// A favorite, by its index in [`Browser::favorites`].
    Favorite(usize),
    /// A tab, by id.
    Tab(u32),
}

/// Where a tab lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Saved,
    Folder,
    Today,
}

/// A space's own rows: what the sidebar shows when it is the active one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceTabs {
    pub saved: Vec<Tab>,
    pub folder: Vec<Tab>,
    pub folder_open: bool,
    pub today: Vec<Tab>,
    pub tab: u32,
}

/// Whose context menu is open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Menu {
    /// A space's: from its header (a secondary press or its "…") or its
    /// icon on the rail.
    Space(usize),
    /// A Today tab's, or a favourite's with a live tab (`id` is its site).
    Tab { id: u32, favorite: bool },
    Folder,
    /// A saved tab's (in Saved or in the folder).
    Saved(u32),
}

/// The profiles a space can change to.
pub const PROFILES: [&str; 2] = ["Default", "Studio"];

/// The window's whole state.
#[derive(Clone, Debug, PartialEq)]
pub struct Browser {
    /// Favorites, as indices into [`SITES`], in their order.
    pub favorites: Vec<usize>,
    pub favorite: Option<usize>,
    /// Saved tabs, above the folder.
    pub saved: Vec<Tab>,
    pub folder: Vec<Tab>,
    pub folder_open: bool,
    pub today: Vec<Tab>,
    /// The selected tab's id.
    pub tab: u32,
    pub spaces: Vec<&'static str>,
    pub space: usize,
    /// The other spaces' rows, by space (the active space's slot is empty:
    /// its rows are the fields above).
    pub stash: Vec<SpaceTabs>,
    pub command: bool,
    /// The command bar's armed row, if any.
    pub command_selected: Option<usize>,
    pub find: bool,
    pub found: usize,
    /// The split's divider, as a fraction of the page area's width.
    pub split: f32,
    /// The page is loading (Reload starts it, Stop ends it).
    pub loading: bool,
    /// When the address was last copied (the pill says "Copied").
    pub copied: Option<f64>,
    /// The site's settings menu is open.
    pub site_menu: bool,
    /// The sliders button's centre (window x), as the host reads it from
    /// `ui.rect_of_key("site-settings")`: the beak points there.
    pub site_tip: Option<f32>,
    /// The page's zoom, in percent.
    pub zoom: i32,
    /// The site's camera permission, and its third-party cookies.
    pub camera: bool,
    pub cookies: bool,
    /// Extensions pinned to the toolbar.
    pub pinned_ext: Vec<String>,
    /// The open context menu: whose, and where it was asked for.
    pub menu: Option<(Menu, f32, f32)>,
    /// The active space's saved rows are folded under its header.
    pub saved_collapsed: bool,
    /// Spaces whose folder was deleted.
    pub no_folder: Vec<usize>,
    /// Each space's profile, by space: a tab moves only between spaces of
    /// one profile.
    pub profiles: Vec<&'static str>,
    /// Library · Spaces is open.
    pub overview: bool,
    pub log: Vec<String>,
}

impl Default for Browser {
    fn default() -> Self {
        let tab = |id, title, site| Tab { id, title, site, audio: Audio::Silent, loading: false, loaded: false };
        Browser {
            favorites: (0..12).collect(),
            favorite: Some(5),
            saved: vec![Tab { loaded: true, ..tab(1, "Secant \u{00B7} a line that cuts a circle", 10) }, tab(8, "Field notes", 1)],
            folder: vec![tab(2, "Oklab, a perceptual color space", 4), tab(3, "APCA contrast: the readability model behind it all", 9)],
            folder_open: true,
            today: vec![
                tab(4, "Release notes", 9),
                Tab { audio: Audio::Playing, ..tab(5, "Late night radio, live", 2) },
                Tab { loading: true, ..tab(6, "Loading a page", 7) },
                tab(7, "A title long enough that it has to fade out at the end of its row", 11),
            ],
            tab: 4,
            spaces: vec!["Personal", "Work", "Research", "Travel"],
            space: 0,
            stash: vec![
                SpaceTabs::default(),
                SpaceTabs {
                    saved: vec![Tab { loaded: true, ..tab(20, "Team calendar", 0) }],
                    folder: vec![tab(21, "Quarterly plan", 9)],
                    folder_open: false,
                    today: vec![tab(22, "Inbox", 4), tab(23, "Design review notes", 10), tab(24, "Build dashboard", 9)],
                    tab: 22,
                },
                SpaceTabs {
                    saved: vec![tab(30, "Reading list", 11)],
                    folder: Vec::new(),
                    folder_open: false,
                    today: vec![tab(31, "Colour appearance models", 4), tab(32, "Perceptual uniformity, revisited", 6)],
                    tab: 31,
                },
                SpaceTabs {
                    saved: Vec::new(),
                    folder: Vec::new(),
                    folder_open: false,
                    today: vec![tab(40, "Trains to Lyon", 7), tab(41, "Weather, this week", 3)],
                    tab: 40,
                },
            ],
            command: false,
            command_selected: Some(1),
            find: true,
            found: 3,
            split: 0.62,
            loading: false,
            copied: None,
            site_menu: false,
            site_tip: None,
            zoom: 100,
            camera: true,
            cookies: false,
            pinned_ext: vec!["highlighter".to_string()],
            menu: None,
            saved_collapsed: false,
            no_folder: Vec::new(),
            profiles: vec!["Default", "Default", "Studio", "Default"],
            overview: false,
            log: Vec::new(),
        }
    }
}

/// The sidebar's width, dragged from its edge. A model of its own so that
/// while it is dragged only what depends on it rebuilds (the sidebar and
/// its favorites; not the page, not the tab lists).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarWidth(pub f32);

impl Default for SidebarWidth {
    fn default() -> Self {
        SidebarWidth(200.0)
    }
}

/// The spaces' motion: a swipe from the trackpad, or a slide from the rail
/// or Ctrl+1..9. A model of its own, so that while the sidebar slides only
/// the sidebar and the frame rebuild.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spaces {
    pub swipe: SpaceSwipe,
    /// A discrete switch: from, to, when it started, and the colour on
    /// screen as it started.
    pub slide: Option<(usize, usize, f64, Colour)>,
}

/// Where the frame's colour travels from: a space's own, or whatever was on
/// screen when a slide began (the last frame's theme, so a pick mid-motion
/// carries on from there).
#[derive(Clone, Debug, PartialEq)]
pub enum Colour {
    Space(usize),
    /// The motion showing then, held where it was.
    Shown(Box<Motion>),
}

impl Colour {
    pub fn theme(&self, base: &secant::theme::Theme) -> secant::theme::Theme {
        match self {
            Colour::Space(i) => space_theme(base, *i),
            Colour::Shown(m) => m.theme(base),
        }
    }
}

/// What the sidebar and the frame show while spaces move.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    /// The column the sheet is keyed off, and the one beside it.
    pub anchor: usize,
    pub neighbour: Option<usize>,
    /// The anchor's progress, in sidebar widths.
    pub p: f32,
    /// The frame travels from the `from` colour to `to`'s, `t` of the way.
    pub from: Colour,
    pub to: usize,
    pub t: f32,
}

impl Motion {
    /// The frame's theme now.
    pub fn theme(&self, base: &secant::theme::Theme) -> secant::theme::Theme {
        secant::theme::Theme::lerp(&self.from.theme(base), &space_theme(base, self.to), self.t)
    }
}

impl Spaces {
    /// The motion showing at `now`, if any.
    pub fn motion(&self, now: f64, reduced: bool) -> Option<Motion> {
        if let Some(swipe) = self.swipe.live(now) {
            let p = swipe.display(now);
            let neighbour = swipe.neighbour(p);
            return Some(Motion { anchor: swipe.anchor, neighbour, p, from: Colour::Space(swipe.anchor), to: neighbour.unwrap_or(swipe.anchor), t: p.abs().min(1.0) });
        }
        let (from, to, at, colour) = self.slide.clone()?;
        let eased = slide_progress(now - at, reduced);
        if eased >= 1.0 || from == to {
            return None;
        }
        // The incoming column is the anchor, coming in from the side it
        // lies on; the outgoing one goes out the other way.
        let dir = if to > from { 1.0 } else { -1.0 };
        Some(Motion { anchor: to, neighbour: Some(from), p: -dir * (1.0 - eased), from: colour, to, t: eased })
    }
}

/// Space `i`'s theme: the window's seed turned round the hue wheel, so each
/// space has its own frame colour at the same lightness (the chrome's inks
/// hold over all of them).
pub fn space_theme(base: &secant::theme::Theme, i: usize) -> secant::theme::Theme {
    const TURNS: [f32; 4] = [0.0, 110.0, 200.0, 290.0];
    if i == 0 {
        return base.clone();
    }
    let seed = base.seed();
    let h_deg = seed.h_deg + TURNS[i % TURNS.len()];
    secant::theme::Theme::resolve(ThemeSpec {
        seed: Seed::new(seed.l, seed.s, h_deg.rem_euclid(360.0)),
        appearance: if base.dark { Appearance::Dark } else { Appearance::Light },
    })
}

/// The window frame's colour: the active space's, travelling while spaces
/// move.
fn frame(cx: &mut Cx) -> El {
    let b = cx.read::<Browser>();
    let now = cx.now();
    let motion = cx.read::<Spaces>().motion(now, cx.reduced_motion());
    cx.animate_while(motion.is_some());
    let base = cx.theme().clone();
    match motion {
        Some(m) => window_frame(&m.from.theme(&base)).travel(&space_theme(&base, m.to), m.t).into(),
        None => window_frame(&space_theme(&base, b.space)).into(),
    }
}

/// Switch to space `to` with the discrete slide.
fn pick_space(act: &mut Act, to: usize) {
    let (from, count) = {
        let b = act.read::<Browser>();
        (b.space, b.spaces.len())
    };
    if to == from || to >= count {
        return;
    }
    let now = act.now();
    let colour = act.read::<Spaces>().motion(now, act.reduced_motion()).map_or(Colour::Space(from), |m| Colour::Shown(Box::new(m)));
    act.update::<Spaces>(|s| {
        s.swipe = SpaceSwipe::default();
        s.slide = Some((from, to, now, colour));
    });
    act.update::<Browser>(|b| b.switch_space(to));
    log(act, format!("space {to}"));
}

fn log(act: &mut Act, entry: impl Into<String>) {
    let entry = entry.into();
    act.update::<Browser>(|b| b.log.push(entry));
}

impl Browser {
    /// Make space `to` the active one: its rows come out of the stash and
    /// the current space's go in.
    pub fn switch_space(&mut self, to: usize) {
        if to >= self.spaces.len() || to == self.space {
            return;
        }
        let current = SpaceTabs {
            saved: std::mem::take(&mut self.saved),
            folder: std::mem::take(&mut self.folder),
            folder_open: self.folder_open,
            today: std::mem::take(&mut self.today),
            tab: self.tab,
        };
        let next = std::mem::replace(&mut self.stash[to], SpaceTabs::default());
        self.stash[self.space] = current;
        self.saved = next.saved;
        self.folder = next.folder;
        self.folder_open = next.folder_open;
        self.today = next.today;
        self.tab = next.tab;
        self.space = to;
    }

    /// Delete space `i` (never the last): its rows go with it. Deleting
    /// the active one shows its neighbour first.
    pub fn delete_space(&mut self, i: usize) {
        if self.spaces.len() <= 1 || i >= self.spaces.len() {
            return;
        }
        if i == self.space {
            self.switch_space(if i == 0 { 1 } else { i - 1 });
        }
        self.spaces.remove(i);
        self.stash.remove(i);
        self.profiles.remove(i);
        self.no_folder = self.no_folder.iter().filter(|&&f| f != i).map(|&f| if f > i { f - 1 } else { f }).collect();
        if self.space > i {
            self.space -= 1;
        }
    }

    /// Delete the active space's folder: its rows move up into Saved.
    pub fn delete_folder(&mut self) {
        let rows = std::mem::take(&mut self.folder);
        self.saved.extend(rows);
        if !self.no_folder.contains(&self.space) {
            self.no_folder.push(self.space);
        }
    }

    /// Space `i`'s open tabs, wherever they are kept.
    fn today_of(&mut self, i: usize) -> &mut Vec<Tab> {
        if i == self.space { &mut self.today } else { &mut self.stash[i].today }
    }

    /// Move space `from`'s open tab `n` to the end of space `to`'s (another
    /// space of its profile; anything else is refused).
    pub fn move_tab(&mut self, from: usize, n: usize, to: usize) {
        if from == to || to >= self.spaces.len() || from >= self.spaces.len() || self.profiles[from] != self.profiles[to] || n >= self.today_of(from).len() {
            return;
        }
        let tab = self.today_of(from).remove(n);
        let id = tab.id;
        self.today_of(to).push(tab);
        // The window's tab left: the space shows its next.
        if from == self.space && self.tab == id {
            self.tab = self.today.first().map_or(0, |t| t.id);
        }
    }

    /// Space `i`'s rows, wherever they are kept.
    pub fn tabs_of(&self, i: usize) -> SpaceTabs {
        if i == self.space {
            SpaceTabs { saved: self.saved.clone(), folder: self.folder.clone(), folder_open: self.folder_open, today: self.today.clone(), tab: self.tab }
        } else {
            self.stash.get(i).cloned().unwrap_or_default()
        }
    }

    pub fn section(&mut self, section: Section) -> &mut Vec<Tab> {
        match section {
            Section::Saved => &mut self.saved,
            Section::Folder => &mut self.folder,
            Section::Today => &mut self.today,
        }
    }

    /// Take tab `id` out of wherever it is.
    fn take(&mut self, id: u32) -> Option<(Section, usize, Tab)> {
        for section in [Section::Saved, Section::Folder, Section::Today] {
            let list = self.section(section);
            if let Some(i) = list.iter().position(|t| t.id == id) {
                return Some((section, i, list.remove(i)));
            }
        }
        None
    }

    /// What dropping `what` at `slot` of `to` does.
    pub fn drop_into(&mut self, what: Dragged, to: Section, slot: usize) {
        match what {
            Dragged::Tab(id) => {
                let Some((from, i, tab)) = self.take(id) else { return };
                // The slot counted the tab where it was.
                let slot = if from == to && i < slot { slot - 1 } else { slot };
                let list = self.section(to);
                list.insert(slot.min(list.len()), tab);
            }
            Dragged::Favorite(i) => {
                let site = self.favorites.remove(i);
                let id = 100 + site as u32;
                let tab = Tab { id, title: SITES[site].name, site, audio: Audio::Silent, loading: false, loaded: to == Section::Saved };
                let list = self.section(to);
                list.insert(slot.min(list.len()), tab);
            }
        }
    }

    /// What dropping `what` at `slot` of the favorites does.
    pub fn drop_on_favorites(&mut self, what: Dragged, slot: usize) {
        match what {
            Dragged::Favorite(i) => {
                // A grid slot is where the tile ends up.
                let site = self.favorites.remove(i);
                self.favorites.insert(slot.min(self.favorites.len()), site);
            }
            Dragged::Tab(id) => {
                if let Some((_, _, tab)) = self.take(id) {
                    self.favorites.insert(slot.min(self.favorites.len()), tab.site);
                }
            }
        }
    }
}

/// A 64 px favicon: a rounded square in a gradient of `hue` with a simple
/// mark. Made once per site and kept (the renderer caches a bitmap by its
/// identity).
pub fn favicon(index: usize) -> Bitmap {
    thread_local! {
        static MADE: std::cell::RefCell<Vec<Option<Bitmap>>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    MADE.with_borrow_mut(|made| {
        if made.len() <= index {
            made.resize(index + 1, None);
        }
        made[index].get_or_insert_with(|| draw_favicon(index, SITES[index % SITES.len()].hue)).clone()
    })
}

fn draw_favicon(index: usize, hue: f32) -> Bitmap {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    let neutral = hue == 0.0;
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32);
            let (qx, qy) = ((u - 0.5).abs() - 0.5 + 0.22, (v - 0.5).abs() - 0.5 + 0.22);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 0.22;
            let body = (0.5 - outside * n as f32).clamp(0.0, 1.0);
            let l = if neutral { 0.97 - 0.06 * v } else { 0.78 - 0.22 * v };
            let c = if neutral { 0.0 } else { 0.17 };
            let (mut r, mut g, mut b) = Oklch::new(l, c, hue + 25.0 * u).to_srgb();
            let (dx, dy) = (u - 0.5, v - 0.5);
            let d = dx.hypot(dy);
            let mark = match index % 3 {
                0 => 0.5 - (d - 0.16) * n as f32,
                1 => 0.5 - ((dx.abs() - 0.20).max(dy.abs() - 0.07)) * n as f32,
                _ => 0.5 - ((d - 0.17).abs() - 0.05) * n as f32,
            }
            .clamp(0.0, 1.0);
            let ink = if neutral { 0.12 } else { 1.0 };
            r += (ink - r) * mark;
            g += (ink - g) * mark;
            b += (ink - b) * mark;
            let at = (y * n + x) * 4;
            rgba[at..at + 4].copy_from_slice(&[(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, (body * 255.0) as u8]);
        }
    }
    Bitmap::from_rgba(n as u32, n as u32, rgba).expect("a valid favicon")
}

/// A calm desktop for the glass to blur in headless renders: two soft
/// color fields and a few shapes.
pub fn wallpaper() -> El {
    let raw = |l: f32, c: f32, h: f32| Paint::Raw(Oklch::new(l, c, h), 1.0);
    let blob = |x: f32, y: f32, d: f32, color: Paint| el().size(d, d).offset(x, y).radius(d / 2.0).fill(color);
    stack().fill_width().fill_height().children([
        el().fill_width().fill_height().fill(Gradient::linear(135.0).stop(0.0, raw(0.42, 0.12, 250.0)).stop(0.55, raw(0.55, 0.13, 330.0)).stop(1.0, raw(0.72, 0.12, 60.0))),
        blob(-80.0, 380.0, 520.0, raw(0.30, 0.10, 200.0)),
        blob(820.0, -120.0, 480.0, raw(0.80, 0.10, 90.0)),
        blob(420.0, 520.0, 360.0, raw(0.62, 0.15, 20.0)),
    ])
}

/// The whole window.
pub fn browser(cx: &mut Cx) -> El {
    let b = cx.read::<Browser>();
    // The command bar's query: New Tab opens it empty, the address opens
    // it holding the address to edit.
    let query = cx.state("query", || "okl".to_string());
    let window = cx.size().map_or(W, |s| s.0);
    let mut root = stack().fill_width().fill_height().child(cx.scope("frame", frame)).child(
        row()
            .fill_width()
            .fill_height()
            .child(cx.scope("sidebar", move |cx| {
                // The sidebar is built and painted in the shown space's
                // theme: its rows, plates and inks travel with the frame.
                let base = cx.theme().clone();
                let shown = shown_theme(cx, &base);
                cx.themed(&shown, move |cx| side(cx, query, &base))
            }))
            // The page card, its top bar and what hangs from it are in the
            // shown theme too: the whole window's theme travels.
            // Built from the model and that theme alone, so a sidebar drag
            // only lays it out again.
            .child(cx.scope("page", move |cx| {
                let shown = shown_theme(cx, &cx.theme().clone());
                cx.themed(&shown.clone(), move |cx| cx.memo("body", (query, window, shown), |cx, &(query, window, _)| page(cx, query, window)))
            })),
    );
    if b.command {
        root = root.child(cx.scope("command", move |cx| {
            let shown = shown_theme(cx, &cx.theme().clone());
            cx.themed(&shown, move |cx| command(cx, query))
        }));
    }
    // Library · Spaces, over the page from the sidebar's edge (the kit's
    // part grows in and draws back on its own).
    let open = b.overview;
    root = root.child(cx.scope("spaces-overview", move |cx| {
        let base = cx.theme().clone();
        let shown = shown_theme(cx, &base);
        cx.themed(&shown, move |cx| overview(cx, &base, open, window))
    }));
    if b.site_menu {
        root = root.child(cx.scope("site", move |cx| {
            let shown = shown_theme(cx, &cx.theme().clone());
            cx.themed(&shown, move |cx| site(cx, window))
        }));
    }
    if let Some((menu, x, y)) = b.menu {
        root = root.child(cx.scope("menu", move |cx| {
            let shown = shown_theme(cx, &cx.theme().clone());
            cx.themed(&shown, move |cx| context(cx, menu, x, y))
        }));
    }
    // Ctrl+1..9: straight to a space, with the slide.
    for i in 1..=9usize {
        root = root.shortcut(&format!("ctrl-{i}"), move |act| pick_space(act, i - 1));
    }
    root
}

/// A tab's row in `section`: Today's select on press-down and are in the
/// Tab walk; saved ones act on release.
fn tab_el(cx: &Cx, t: &Tab, selected: u32, section: Section) -> El {
    let id = t.id;
    let mut row = tab_row(cx, t.title)
        .key(id)
        .favicon(&favicon(t.site))
        .selected(t.id == selected)
        .loading(t.loading)
        .audio(t.audio)
        .indent(if section == Section::Folder { 1 } else { 0 })
        .drag(Dragged::Tab(id))
        .on_press(move |act, m| {
            log(act, format!("select {id}{}", if m.cmd { " cmd" } else { "" }));
            act.update::<Browser>(|b| b.tab = id)
        })
        // Today's rows have the tab menu; saved ones (and the folder's), Rename.
        .on_context_menu(move |act, p| {
            let menu = if section == Section::Today { Menu::Tab { id, favorite: false } } else { Menu::Saved(id) };
            open_menu(act, menu, p)
        });
    row = match section {
        Section::Today => row.press_on(PressOn::Down).focusable(true).on_close(move |act| {
            act.update::<Browser>(|b| b.today.retain(|t| t.id != id))
        }),
        _ if t.loaded => row.end(RowEnd::Unload, move |act| {
            act.update::<Browser>(|b| b.saved.iter_mut().chain(b.folder.iter_mut()).filter(|t| t.id == id).for_each(|t| t.loaded = false))
        }),
        _ => row.end(RowEnd::Remove, move |act| {
            act.update::<Browser>(|b| {
                b.saved.retain(|t| t.id != id);
                b.folder.retain(|t| t.id != id);
            })
        }),
    };
    if t.audio != Audio::Silent {
        row = row.on_audio(move |act| {
            act.update::<Browser>(|b| {
                for t in b.today.iter_mut().chain(b.folder.iter_mut()).chain(b.saved.iter_mut()).filter(|t| t.id == id) {
                    t.audio = if t.audio == Audio::Muted { Audio::Playing } else { Audio::Muted };
                }
            })
        });
    }
    row.into()
}

/// Library · Spaces: a column per space, in its own theme.
fn overview(cx: &mut Cx, base: &secant::theme::Theme, open: bool, window: f32) -> El {
    let b = cx.read::<Browser>();
    let left = cx.read::<SidebarWidth>().0;
    let height = cx.size().map_or(H, |s| s.1);
    let mut o = spaces_overview(cx, "overview").open(open).area(window - left, height);
    for (i, name) in b.spaces.iter().enumerate() {
        let tabs = b.tabs_of(i);
        let theme = space_theme(base, i);
        let mut column = overview_column(&theme, *name).icon(default_space_emoji(name)).profile(b.profiles[i]).current(i == b.space);
        for t in &tabs.saved {
            column = column.saved(overview_row(t.title).favicon(&favicon(t.site)).active(t.id == b.tab && i == b.space));
        }
        if !tabs.folder.is_empty() && !b.no_folder.contains(&i) {
            column = column.saved(overview_row("Reading").folder(true));
        }
        for t in &tabs.today {
            column = column.tab(overview_row(t.title).favicon(&favicon(t.site)).active(t.id == b.tab && i == b.space));
        }
        o = o.column(column);
    }
    let overview = o
        .on_go(|act, space, pick| {
            log(act, format!("go {space} {pick:?}"));
            act.update::<Browser>(|b| {
                b.overview = false;
                b.switch_space(space);
                let id = match pick {
                    Some(OverviewPick::Tab(n)) => b.today.get(n).map(|t| t.id),
                    Some(OverviewPick::Saved(n)) => b.saved.get(n).map(|t| t.id),
                    None => None,
                };
                if let Some(id) = id {
                    b.tab = id;
                }
            })
        })
        .on_move(|act, from, n, to| {
            log(act, format!("move {from}:{n} to {to}"));
            act.update::<Browser>(|b| b.move_tab(from, n, to))
        })
        .on_new_space(|act| log(act, "new space"))
        .on_close(|act| act.update::<Browser>(|b| b.overview = false))
        .build(cx);
    row().fill_width().fill_height().padding_sides([left, 0.0, 0.0, 0.0]).child(overview).into()
}

/// Open `menu` at the pointer.
fn open_menu(act: &mut Act, menu: Menu, p: Pointer) {
    act.update::<Browser>(|b| b.menu = Some((menu, p.x, p.y)))
}

/// The theme the window shows: the active space's, or the one travelling
/// while spaces move.
fn shown_theme(cx: &mut Cx, base: &secant::theme::Theme) -> secant::theme::Theme {
    let space = cx.read::<Browser>().space;
    let motion = cx.read::<Spaces>().motion(cx.now(), cx.reduced_motion());
    cx.animate_while(motion.is_some());
    match motion {
        Some(m) => m.theme(base),
        None => space_theme(base, space),
    }
}

/// The sidebar, built in the shown space's theme (`cx.theme()`); `base` is
/// the window's own, which every space's theme turns from.
fn side(cx: &mut Cx, query: State<String>, base: &secant::theme::Theme) -> El {
    let b = cx.read::<Browser>();
    let width = cx.read::<SidebarWidth>().0;
    let favorite_now = b.favorite;
    let grid = favorites(cx)
        .width(width - 2.0 * SIDEBAR_INSET)
        .tiles(b.favorites.iter().enumerate().map(|(i, &site)| {
            favorite(cx, SITES[site].name)
                .key(site)
                .icon(&favicon(site))
                .selected(favorite_now == Some(site))
                .audio(if site == 2 { Audio::Playing } else { Audio::Silent })
                .drag(Dragged::Favorite(i))
                // A ⌘-press on a bound tile (one with a live tab) demotes
                // it and never drags; an unbound one still drags.
                .on_down(move |act, keys| {
                    if keys.cmd && BOUND.contains(&site) {
                        log(act, format!("demote {site}"));
                        act.no_drag();
                    }
                })
                .on_press(move |act, _| act.update::<Browser>(|b| b.favorite = Some(site)))
                // A favourite with a live tab has the tab menu (with Remove
                // Favorite); a saved one has none.
                .on_context_menu(move |act, p| {
                    if BOUND.contains(&site) {
                        open_menu(act, Menu::Tab { id: site as u32, favorite: true }, p)
                    }
                })
        }))
        .on_drop::<Dragged>(|act, what, slot| act.update::<Browser>(|b| b.drop_on_favorites(what, slot)));
    let space = b.space;
    let spaces = b.spaces.clone();
    let now = cx.now();
    let reduced = cx.reduced_motion();
    let model = cx.read::<Spaces>();
    let motion = model.motion(now, reduced);
    cx.animate_while(motion.is_some());
    let base = base.clone();
    let rail_theme = cx.theme().clone();
    let rail_swipe = model.swipe.live(now).map(|s| (s.anchor, s.display(now)));
    let mut rail = space_rail(cx, "rail", width).theme(&rail_theme).active(space).swipe(rail_swipe);
    for (i, name) in spaces.iter().enumerate() {
        let theme = space_theme(&base, i);
        rail = rail.space(*name, SpaceIcon::Emoji(default_space_emoji(name).to_string()), theme.seed());
    }
    let rail = rail
        .on_downloads(|act| log(act, "downloads"))
        .on_pick(pick_space)
        .on_context_menu(|act, i, p| open_menu(act, Menu::Space(i), p))
        .on_add(|act| log(act, "new space"))
        .build(cx);
    let mut side = sidebar(cx)
        .width(width)
        .control(toolbar_button(cx, Glyph::Sidebar, "Toggle Sidebar").focus_stop(false).on_press(|act| {
            log(act, "toggle sidebar");
            // No focus stop itself: it hands focus to the sidebar.
            act.focus_key(SIDEBAR_NAV)
        }))
        .edge(sidebar_edge(cx, "sidebar-edge").on_resize(|act, w| act.update::<SidebarWidth>(|s| s.0 = w)))
        .child(grid);
    side = match motion {
        // Steady: the active space's name, and its rows scrolling below.
        // (The lists are built only here: under a slide they are not, so
        // they come back fresh and land still.)
        None => {
        // The tab lists rebuild only when their tabs or the selection change
        // (not while the sidebar is resized).
        let has_folder = !b.no_folder.contains(&space);
        let saved = cx.memo("saved", (b.saved.clone(), b.folder.clone(), b.folder_open, b.tab, has_folder), |cx, (saved, folder, open, tab, has_folder)| {
            let folder = folder_row(cx, "Reading", *open)
                .key("reading")
                .on_toggle(|act| act.update::<Browser>(|b| b.folder_open = !b.folder_open))
                .on_context_menu(|act, p| open_menu(act, Menu::Folder, p))
                .on_drop::<Dragged>(|act, what, slot| act.update::<Browser>(|b| b.drop_into(what, Section::Folder, slot)))
                .on_drop_into::<Dragged>(|act, what| act.update::<Browser>(|b| {
                    let end = b.folder.len();
                    b.drop_into(what, Section::Folder, end)
                }))
                .children(folder.iter().map(|t| tab_el(cx, t, *tab, Section::Folder)))
                .motion(cx);
            let mut list = row_list(cx, "Saved").children(saved.iter().map(|t| tab_el(cx, t, *tab, Section::Saved)));
            if *has_folder {
                list = list.child(folder);
            }
            list.on_drop::<Dragged>(|act, what, slot| act.update::<Browser>(|b| b.drop_into(what, Section::Saved, slot)))
                .motion(cx)
                .into()
        });
        let today = cx.memo("today", (b.today.clone(), b.tab), |cx, (today, tab)| {
            row_list(cx, "Today")
                .grow(true)
                .children(today.iter().map(|t| tab_el(cx, t, *tab, Section::Today)))
                .on_drop::<Dragged>(|act, what, slot| act.update::<Browser>(|b| b.drop_into(what, Section::Today, slot)))
                .motion(cx)
                .into()
        });
            let name = b.spaces[space];
            let has_saved = !b.saved.is_empty() || (has_folder && !b.folder.is_empty());
            let side = side.child(
                space_pill(&rail_theme, name)
                    .mark(default_space_emoji(name))
                    .collapsed(b.saved_collapsed, has_saved)
                    .on_toggle(|act| act.update::<Browser>(|b| b.saved_collapsed = !b.saved_collapsed))
                    .on_menu(move |act, p| open_menu(act, Menu::Space(space), p))
                    // A tab dropped on the space's header is saved, at the top.
                    .on_drop::<Dragged>("Saved", |act, what| act.update::<Browser>(|b| b.drop_into(what, Section::Saved, 0)))
                    .motion(cx),
            );
            // Folded, the saved rows (and the folder) are gone.
            let side = if b.saved_collapsed { side } else { side.body(saved) };
            side
            .body(section_header(cx, "Today").action("Clear", |act| act.update::<Browser>(|b| b.today.clear())))
            .body(action_row(cx, Glyph::Plus, "New Tab").hint("\u{2318}T").on_press(move |act, _| {
                query.set(act, String::new());
                act.update::<Browser>(|b| b.command = true);
                act.focus_key("palette-production-input")
            }))
            .body(today)
        }
        // Moving: each space's column (its name and rows) on the sheet.
        Some(m) => {
            let column_of = |cx: &mut Cx, i: usize| {
                let tabs = b.tabs_of(i);
                let name = b.spaces[i];
                let theme = space_theme(&base, i);
                cx.scope(format!("space-column-{i}").as_str(), move |cx| space_column(cx, &theme, name, &tabs))
            };
            let mut sheet = space_sheet(width - 2.0 * SIDEBAR_INSET).progress(m.p).anchor(column_of(cx, m.anchor));
            if let Some(n) = m.neighbour {
                sheet = sheet.neighbour(column_of(cx, n));
            }
            side.sheet(sheet)
        }
    };
    let active = space;
    let count = spaces.len();
    let inert = b.command;
    El::from(side.footer(cx.memo("update", rail_theme.clone(), |cx, theme| update(cx, theme))).footer(rail)).on_scroll(move |act, delta| {
        // Two fingers sideways over the sidebar swipe between spaces.
        let now = act.now();
        let before = (*act.read::<Spaces>()).clone();
        let mut spaces = before.clone();
        let effect = spaces.swipe.scroll(&delta, now, SwipeContext { active, spaces: count, width, inert, reduced });
        if let SwipeEffect::Took | SwipeEffect::Commit(_) = effect {
            spaces.slide = None;
        }
        if spaces != before {
            act.update::<Spaces>(|s| *s = spaces.clone());
        }
        // A wheel swipe has no Ended: it lets go after a silence, which
        // the next notch puts off.
        if let Some(silence) = spaces.swipe.wheel_release_in() {
            act.after("space wheel release", silence, move |act| {
                let now = act.now();
                let mut effect = SwipeEffect::Pass;
                act.update::<Spaces>(|s| effect = s.swipe.wheel_silent(now));
                swipe_effect(act, effect, active, count);
            });
        }
        swipe_effect(act, effect, active, count)
    })
}

/// Act on what a scroll (or a wheel's silence) did to the space swipe.
fn swipe_effect(act: &mut Act, effect: SwipeEffect, active: usize, count: usize) -> Handled {
    match effect {
        SwipeEffect::Pass => Handled::No,
        SwipeEffect::Took => Handled::Yes,
        SwipeEffect::Commit(dir) => {
            let to = (active as i32 + dir).clamp(0, count as i32 - 1) as usize;
            act.update::<Browser>(|b| b.switch_space(to));
            log(act, format!("space {to}"));
            Handled::Yes
        }
    }
}

/// A space's column while spaces move: its name and its rows, as the
/// steady sidebar shows them (without scrolling: the sheet clips it).
fn space_column(cx: &mut Cx, theme: &secant::theme::Theme, name: &'static str, tabs: &SpaceTabs) -> El {
    let folder = folder_row(cx, "Reading", tabs.folder_open).key("reading").children(tabs.folder.iter().map(|t| tab_el(cx, t, tabs.tab, Section::Folder)));
    let mark = default_space_emoji(name);
    let mut saved = row_list(cx, "Saved").children(tabs.saved.iter().map(|t| tab_el(cx, t, tabs.tab, Section::Saved)));
    if !tabs.folder.is_empty() {
        saved = saved.child(folder);
    }
    let parts: [El; 5] = [
        // Where the steady sidebar's gap after the favourites puts it.
        El::from(space_pill(theme, name).mark(mark)).margin_sides([0.0, SECTION_GAP, 0.0, 0.0]),
        saved.into(),
        section_header(cx, "Today").into(),
        action_row(cx, Glyph::Plus, "New Tab").hint("\u{2318}T").into(),
        row_list(cx, "Today").children(tabs.today.iter().map(|t| tab_el(cx, t, tabs.tab, Section::Today))).into(),
    ];
    column().fill_width().children(parts)
}

pub const UPDATE: &str = "New Version Available";

/// The update notice, in the space's colours (`theme`, travelling with it
/// while spaces move): its button is the space's accent with a drifting
/// second hue.
fn update(cx: &mut Cx, theme: &secant::theme::Theme) -> El {
    let auto = cx.state("auto", || false);
    let on = auto.get(cx);
    let still = cx.reduced_motion();
    let notice = notice(cx, "open", UPDATE).theme(theme).focus_first("Automatic Updates");
    let open = notice.is_open();
    let mut restart = button(theme, "Restart and Update").size(Size::Small).variant(Variant::Primary).inert(!open).on_press(|_| {});
    if !notice.by_keys() {
        restart = restart.lit_by(NOTICE_GROUP);
    }
    if open {
        restart = restart.drift(still);
    }
    notice
        .child(checkbox(theme, "Automatic Updates", on, move |act, on| auto.set(act, on)).disabled(!open))
        .child(El::from(restart).fill_width())
        .into()
}

/// The page: built from the model alone (not from its own size or the
/// sidebar's width), so a sidebar drag only lays it out again.
fn page(cx: &mut Cx, query: State<String>, window: f32) -> El {
    let b = cx.read::<Browser>();
    let site_open = b.site_menu;
    let bar = top_bar(cx)
        .on_back(|act| log(act, "back"))
        .loading(b.loading)
        .on_reload(|act| {
            log(act, "reload");
            act.update::<Browser>(|b| b.loading = true)
        })
        .on_stop(|act| {
            log(act, "stop");
            act.update::<Browser>(|b| b.loading = false)
        })
        .address(url_pill(cx, "example.com").secure(true).on_page_info(|act, _| log(act, "page info")).copied(cx, b.copied).on_copy(|act| {
            log(act, "copy link");
            let now = act.now();
            act.update::<Browser>(|b| b.copied = Some(now))
        }).on_press(move |act| {
            query.set(act, "example.com".to_string());
            act.update::<Browser>(|b| b.command = true);
            // Opened on the address, all of it selected.
            act.focus_key("palette-production-input")
        }))
        .pinned(pinned_action("Highlighter", |act, _| log(act, "highlighter")).badge("2").on_context_menu(|act| log(act, "highlighter menu")))
        .site_settings(b.site_menu, move |act| {
            log(act, "site settings");
            // From the state this press found: the press outside the open
            // menu has closed it already, and the button only closes it.
            act.update::<Browser>(|b| b.site_menu = !site_open)
        })
        .trailing(toolbar_button(cx, Glyph::Split, "Split View").active(true).on_press(|act| log(act, "split")))
        .trailing(toolbar_button(cx, Glyph::Download, "Downloads").on_press(|act| log(act, "downloads")))
        .trailing(toolbar_button(cx, Glyph::More, "More").on_press(|act| log(act, "more")))
        .motion(cx);
    let split = b.split;
    let divider = split_divider(cx, "split")
        .on_drag(move |act, x| {
            let side = act.read::<SidebarWidth>().0;
            let total = (window - side - WINDOW_INSET - 8.0).max(1.0);
            act.update::<Browser>(|b| b.split = ((x - side) / total).clamp(0.25, 0.8));
        })
        .on_nudge(|act, d| act.update::<Browser>(|b| b.split = (b.split + d * 0.02).clamp(0.25, 0.8)))
        .on_reset(|act| act.update::<Browser>(|b| b.split = 0.62));
    let words = article(cx);
    let mut reading = stack().fill_width().fill_height().child(words);
    if b.find {
        let query = cx.state("find", || "oklab".to_string());
        let found = b.found;
        // The find bar hangs under the toolbar row, at the page's corner.
        reading = reading.child(
            row().fill_width().padding_sides([0.0, 8.0, 8.0, 0.0]).justify(Justify::End).child(El::from(
                find_bar(cx, query)
                    .found(found, 12)
                    .on_next(|act| act.update::<Browser>(|b| b.found = b.found % 12 + 1))
                    .on_previous(|act| act.update::<Browser>(|b| b.found = (b.found + 10) % 12 + 1))
                    .on_close(|act| act.update::<Browser>(|b| b.find = false)),
            )),
        );
    }
    let files = downloads(cx);
    // The split as weights: the panes share what the divider leaves.
    page_card(cx).toolbar(bar).pane(split, reading).divider(divider).pane(1.0 - split, files).into()
}

fn article(_cx: &mut Cx) -> El {
    column().padding(30.0).gap(12.0).children([
        text("Oklab, a perceptual color space").font_size(24.0).weight(650.0),
        text("Oklab predicts lightness, chroma and hue the way people see them, so a gradient through it has no muddy middle and two colors at the same L read as equally light.")
            .font_size(14.0)
            .ink(Ink::Quiet)
            .wrap(),
        text("The page is opaque and on its own elevation; the frame around it is the system's blur of the desktop, tinted with the theme's own deep gradient.")
            .font_size(14.0)
            .ink(Ink::Quiet)
            .wrap(),
    ])
}

fn downloads(cx: &mut Cx) -> El {
    column().padding(14.0).gap(4.0).children([
        text("Downloads").font_size(15.0).weight(650.0).padding_xy(10.0, 6.0),
        download_row(cx, "secant-0.4.dmg", Download::Running { fraction: Some(0.42), detail: "17 MB of 40 MB, 1 minute left".into() }).on_cancel(|act| log(act, "cancel")).into(),
        download_row(cx, "oklab-notes.pdf", Download::Done { detail: "2.1 MB \u{00B7} example.com".into() }).on_open(|act| log(act, "open")).on_reveal(|act| log(act, "reveal")).into(),
        download_row(cx, "dataset.zip", Download::Failed { detail: "Network error".into() }).on_retry(|act| log(act, "retry")).into(),
    ])
}

fn command(cx: &mut Cx, query: State<String>) -> El {
    let b = cx.read::<Browser>();
    // This scope's root covers the window: its width sizes the bar.
    let window = cx.size().map_or(1200.0, |(w, _)| w);
    let rows = [
        command_row(cx, CommandKind::Tab, "Oklab, a perceptual color space").detail("example.com/notes/oklab").icon(&favicon(4)),
        command_row(cx, CommandKind::Search, "oklab vs oklch").detail("Search"),
        command_row(cx, CommandKind::History, "Oklab \u{2013} Wikipedia").detail("en.wikipedia.org/wiki/Oklab"),
        command_row(cx, CommandKind::Bookmark, "A perceptual color space for image processing").detail("bottosson.github.io/posts/oklab"),
        command_row(cx, CommandKind::Action, "New Window").shortcut("\u{2318}N"),
    ];
    // The modal is the whole window (nothing under it takes the pointer);
    // the bar sits centered near its top.
    let bar = command_bar(cx, query)
        .window_width(window)
        .rows(rows)
        .selected(b.command_selected)
        .on_select(|act, i| act.update::<Browser>(|b| b.command_selected = i))
        // Each edit re-arms the first row.
        .on_edit(|act, text| {
            log(act, format!("edit {text}"));
            act.update::<Browser>(|b| b.command_selected = Some(0))
        })
        .on_pick(|act, i| {
            log(act, format!("pick {i:?}"));
            act.update::<Browser>(|b| b.command = false)
        })
        .on_dismiss(|act| act.update::<Browser>(|b| b.command = false))
        .motion(cx);
    let scrim = bar.scrim();
    column()
        .layer(Place::Surface)
        .top(0.0)
        .left(0.0)
        .right(0.0)
        .bottom(0.0)
        // 96 points down, and a press on the dim closes it.
        .padding_sides([0.0, 96.0, 0.0, 0.0])
        .align(Align::Center)
        .fill(scrim)
        .on_pointer_down(|act, _| act.update::<Browser>(|b| b.command = false))
        .modal()
        .label("Command bar")
        .child(El::from(bar))
}

/// The site menu, hanging from the top bar's sliders button with its
/// right edge on the window's (8 points in), its beak at the button.
fn site(cx: &mut Cx, window: f32) -> El {
    let b = cx.read::<Browser>();
    let left = window - 8.0 - SITE_MENU_WIDTH;
    let close = |act: &mut Act| act.update::<Browser>(|b| b.site_menu = false);
    let mut menu = site_menu(cx)
        .site("example.com")
        .extensions(["highlighter", "reader"].map(|id| {
            let title = if id == "highlighter" { "Highlighter" } else { "Reader View" };
            let e = site_extension(id, title).pinned(b.pinned_ext.iter().any(|p| p == id));
            if id == "highlighter" { e.badge("2") } else { e }
        }))
        .setting(site_setting("site-permission-0", Glyph::Camera, "Camera", if b.camera { "Allowed" } else { "Blocked" }).switch(b.camera).in_use(HUE_CAMERA))
        .setting(site_setting("site-permission-1", Glyph::MapPin, "Location", "Ask (default)"))
        .setting(site_setting("site-cookies", Glyph::Cookie, "Third-Party Cookies", if b.cookies { "Allowed · 2 sites allowed" } else { "Blocked" }).switch(b.cookies))
        .zoom(b.zoom)
        .security(SiteSecurity::Secure)
        .on_key(move |act, k| {
            log(act, format!("site key {}", k.label()));
            close(act)
        })
        .on_extension(|act, id| log(act, format!("extension {id}")))
        .on_extension_menu(move |act, id, _| {
            log(act, format!("extension menu {id}"));
            close(act)
        })
        .on_pin(|act, id| {
            let id = id.to_string();
            act.update::<Browser>(|b| if let Some(i) = b.pinned_ext.iter().position(|p| *p == id) { b.pinned_ext.remove(i); } else { b.pinned_ext.push(id) })
        })
        .on_add_extensions(move |act| {
            log(act, "add extensions");
            close(act)
        })
        .on_manage(move |act| {
            log(act, "manage extensions");
            close(act)
        })
        .on_toggle(|act, id| {
            log(act, format!("toggle {id}"));
            match id {
                "site-permission-0" => act.update::<Browser>(|b| b.camera = !b.camera),
                "site-cookies" => act.update::<Browser>(|b| b.cookies = !b.cookies),
                _ => {}
            }
        })
        .on_zoom(|act, z| act.update::<Browser>(|b| b.zoom = match z {
            SiteZoom::Out => (b.zoom - 10).max(25),
            SiteZoom::In => (b.zoom + 10).min(500),
            SiteZoom::Reset => 100,
        }))
        .on_security(move |act| {
            log(act, "page info");
            close(act)
        })
        .on_settings(move |act| {
            log(act, "site settings page");
            close(act)
        })
        .on_dismiss(close);
    if let Some(x) = b.site_tip {
        menu = menu.tip(x - left);
    }
    el().layer(Place::Surface).top(42.0).right(8.0).child(El::from(menu.motion(cx)))
}

/// The context menus, at the pointer.
fn context(cx: &mut Cx, menu: Menu, x: f32, y: f32) -> El {
    let m = match menu {
        Menu::Space(i) => {
            let mut profiles = context_menu(cx, "profiles");
            for name in PROFILES {
                profiles = profiles.item(name, move |act| log(act, format!("profile {name}")));
            }
            let profiles = profiles.separator().item("New Profile\u{2026}", |act| log(act, "new profile"));
            context_menu(cx, "space-menu")
                .item("Rename", move |act| log(act, format!("rename space {i}")))
                .item("Change Icon\u{2026}", move |act| log(act, format!("change icon {i}")))
                .item("Appearance\u{2026}", move |act| log(act, format!("appearance {i}")))
                .submenu("Change Profile", profiles)
                .separator()
                .item("New Folder", move |act| {
                    log(act, "new folder");
                    act.update::<Browser>(|b| b.no_folder.retain(|&f| f != b.space))
                })
                .separator()
                // No confirmation.
                .item("Delete Space", move |act| {
                    log(act, format!("delete space {i}"));
                    act.update::<Browser>(|b| b.delete_space(i))
                })
        }
        Menu::Tab { id, favorite } => {
            let m = context_menu(cx, "tab-menu")
                .item("Rename\u{2026}", move |act| log(act, format!("rename {id}")))
                .item("Copy Link", move |act| log(act, format!("copy link {id}")))
                .separator()
                .item("Close Tab", move |act| {
                    log(act, format!("close {id}"));
                    if !favorite {
                        act.update::<Browser>(|b| b.today.retain(|t| t.id != id))
                    }
                });
            if favorite {
                m.separator().item("Remove Favorite", move |act| {
                    log(act, format!("remove favorite {id}"));
                    act.update::<Browser>(|b| b.favorites.retain(|&s| s as u32 != id))
                })
            } else {
                m
            }
        }
        Menu::Folder => {
            let n = cx.read::<Browser>().folder.len();
            context_menu(cx, "folder-menu")
                .item("Rename", |act| log(act, "rename folder"))
                .item("Set icon", |act| log(act, "set folder icon"))
                .separator()
                // Its rows move up into Saved; no confirmation.
                .item("Delete folder", |act| {
                    log(act, "delete folder");
                    act.update::<Browser>(|b| b.delete_folder())
                })
                // Always there, with its count. An app asks first; the mock
                // notes the ask.
                .item(format!("Delete folder and {n} items\u{2026}"), move |act| log(act, format!("confirm delete folder and {n} items")))
        }
        Menu::Saved(id) => context_menu(cx, "saved-menu").item("Rename", move |act| log(act, format!("rename {id}"))),
    };
    m.at(x, y).on_dismiss(|act| act.update::<Browser>(|b| b.menu = None)).into()
}

/// Every part, in its states, on the frame: for the gallery PNGs.
pub fn parts(cx: &mut Cx) -> El {
    let label = |words: &str| text(words.to_string()).font_size(11.0).weight(650.0).ink(Ink::Faint).padding_sides([10.0, 10.0, 0.0, 2.0]);
    let tab = |cx: &Cx, title: &'static str, site: usize| tab_row(cx, title).favicon(&favicon(site)).on_close(|_| {}).on_press(|_, _| {});
    let tiles = favorites(cx)
        .tile(favorite(cx, "Rest").icon(&favicon(0)))
        .tile(favorite(cx, "Selected").icon(&favicon(4)).selected(true))
        .tile(favorite(cx, "Loading").loading(true))
        .tile(favorite(cx, "Playing").icon(&favicon(2)).audio(Audio::Playing))
        .tile(favorite(cx, "No icon"))
        .slots(8);
    let sidebar_column = column().width(186.0).gap(1.0).children([
        label("FAVORITES  states, empty slots"),
        tiles.into(),
        label("TAB ROWS"),
        tab(cx, "Selected tab", 4).selected(true).into(),
        tab(cx, "A tab at rest", 9).into(),
        tab(cx, "Playing audio", 2).audio(Audio::Playing).into(),
        tab(cx, "Muted", 7).audio(Audio::Muted).into(),
        tab(cx, "Loading", 1).loading(true).into(),
        tab(cx, "Pinned, no close", 10).pinned(true).into(),
        tab(cx, "Saved, loaded", 6).end(RowEnd::Unload, |_| {}).selected(true).into(),
        tab(cx, "Saved, not loaded", 5).end(RowEnd::Remove, |_| {}).selected(true).into(),
        tab(cx, "A title long enough to fade out at the end of the row", 11).into(),
        label("FOLDERS AND SECTIONS"),
        folder_row(cx, "Open folder", true).on_toggle(|_| {}).child(tab(cx, "Inside the folder", 3).indent(1)).into(),
        folder_row(cx, "Closed folder", false).on_toggle(|_| {}).child(tab(cx, "Hidden", 3).indent(1)).into(),
        section_header(cx, "Today").action("Clear", |_| {}).into(),
        section_header(cx, "Collapsible").collapsible(false, |_| {}).into(),
        action_row(cx, Glyph::Plus, "New Tab").hint("\u{2318}T").on_press(|_, _| {}).into(),
        label("SPACE"),
        row().gap(8.0).align(Align::Center).children([
            row().key("personal").width(200.0).child(space_pill(cx, "Personal").on_toggle(|_| {}).on_menu(|_, _| {})),
            row().key("work").width(200.0).child(space_pill(cx, "Work").mark("\u{1F4BC}").collapsed(true, true)),
        ]),
        space_dots(cx).spaces(["Personal", "Work", "Research", "Travel"]).active(1).on_pick(|_, _| {}).on_add(|_| {}).into(),
    ]);
    let find_query = cx.state("find", || "secant".to_string());
    let empty_query = cx.state("find-empty", || "zzz".to_string());
    let bars_column = column().width(520.0).gap(6.0).children([
        label("TOP BAR  back enabled, forward disabled, reload"),
        top_bar(cx).on_back(|_| {}).on_reload(|_| {}).address(url_pill(cx, "example.com").secure(true).on_press(|_| {})).trailing(toolbar_button(cx, Glyph::More, "More")).into(),
        label("TOP BAR  loading: stop"),
        top_bar(cx).on_back(|_| {}).on_forward(|_| {}).loading(true).on_stop(|_| {}).address(url_pill(cx, "a-very-long-address.example.org/path/to/a/page")).into(),
        label("TOP BAR  zoom, a pinned action with its badge, not secure"),
        top_bar(cx)
            .on_back(|_| {})
            .on_reload(|_| {})
            .address(url_pill(cx, "plain.example").marker(Some(SiteMarker::NotSecure)).on_page_info(|_, _| {}))
            .zoom(125, |_| {})
            .pinned(pinned_action("Highlighter", |_, _| {}).badge("12"))
            .site_settings(false, |_| {})
            .into(),
        label("TOOLBAR BUTTONS  enabled, active, disabled"),
        row().gap(6.0).children([
            El::from(toolbar_button(cx, Glyph::Sidebar, "Toggle Sidebar").on_press(|_| {})),
            toolbar_button(cx, Glyph::Split, "Split View").active(true).on_press(|_| {}).into(),
            toolbar_button(cx, Glyph::Download, "Downloads").enabled(false).into(),
        ]),
        label("FIND BAR"),
        find_bar(cx, find_query).found(3, 12).into(),
        find_bar(cx, empty_query).found(0, 0).into(),
        label("DOWNLOADS  running, unknown size, paused, done, failed"),
        download_row(cx, "secant-0.4.dmg", Download::Running { fraction: Some(0.42), detail: "17 MB of 40 MB".into() }).on_cancel(|_| {}).into(),
        download_row(cx, "stream.mov", Download::Running { fraction: None, detail: "Starting".into() }).on_cancel(|_| {}).into(),
        download_row(cx, "paused.iso", Download::Paused { fraction: 0.7, detail: "Paused".into() }).on_cancel(|_| {}).into(),
        download_row(cx, "notes.pdf", Download::Done { detail: "2.1 MB".into() }).on_open(|_| {}).on_reveal(|_| {}).into(),
        download_row(cx, "dataset.zip", Download::Failed { detail: "Network error".into() }).on_retry(|_| {}).into(),
        label("SPLIT DIVIDER"),
        row().height(70.0).fill_width().children([
            el().grow().fill_height().radius(8.0).fill(Tok::Raised),
            split_divider(cx, "divider").on_drag(|_, _| {}).into(),
            el().grow().fill_height().radius(8.0).fill(Tok::Raised),
        ]),
    ]);
    let command_query = cx.state("query", || "okl".to_string());
    let share = context_menu(cx, "share").item("Copy Link", |_| {}).glyph(Glyph::Tab).item("Mail", |_| {}).glyph(Glyph::Share);
    let floating_column = column().gap(10.0).children([
        label("COMMAND BAR"),
        command_bar(cx, command_query)
            .rows([
                command_row(cx, CommandKind::Tab, "Oklab, a perceptual color space").detail("example.com/notes/oklab").icon(&favicon(4)),
                command_row(cx, CommandKind::Search, "oklab vs oklch"),
                command_row(cx, CommandKind::History, "Oklab \u{2013} Wikipedia").detail("en.wikipedia.org/wiki/Oklab"),
                command_row(cx, CommandKind::Action, "New Window").shortcut("\u{2318}N"),
            ])
            .selected(Some(1))
            .into(),
        label("CONTEXT MENU  with a submenu, a check, a disabled item"),
        context_menu(cx, "menu")
            .item("Reload", |_| {})
            .glyph(Glyph::Reload)
            .shortcut("\u{2318}R")
            .submenu("Share", share)
            .glyph(Glyph::Share)
            .item("Mute Tab", |_| {})
            .glyph(Glyph::SpeakerMuted)
            .item("Show Favorites", |_| {})
            .checked(true)
            .separator()
            .item("Close Others", |_| {})
            .enabled(false)
            .into(),
        label("TOAST"),
        toast(cx, "Copied link", Some("example.com/notes/oklab")),
        label("TOP BAR  dangerous, a notice under it"),
        El::from(top_bar(cx).on_back(|_| {}).on_reload(|_| {}).address(url_pill(cx, "phish.example").marker(Some(SiteMarker::Dangerous))).notice("Extensions can't run here", Some(0.0))).width(520.0),
        row().height(40.0),
        label("TOP BAR  an empty space: no reload, address or settings"),
        El::from(top_bar(cx).on_back(|_| {}).on_reload(|_| {}).address(url_pill(cx, "example.com")).site_settings(false, |_| {}).zoom(90, |_| {}).surface(StripSurface::Landing)).width(520.0),
        label("TOP BAR  receding under a Peek, half way"),
        El::from(top_bar(cx).on_back(|_| {}).on_reload(|_| {}).address(url_pill(cx, "example.com").secure(true)).site_settings(false, |_| {}).recede(0.5)).width(520.0),
    ]);
    stack().fill_width().fill_height().child(window_frame(cx)).child(
        row().fill_width().fill_height().padding_sides([24.0, 30.0, 24.0, 24.0]).gap(30.0).children([sidebar_column.into(), El::from(bars_column), floating_column.into()]),
    )
}

/// A 16 px icon in vertical bands of these colors (RGB), as wide as their
/// weights: a stand-in for a real favicon with those brand colors.
fn bands(colors: &[([u8; 3], usize)]) -> Bitmap {
    let total: usize = colors.iter().map(|c| c.1).sum();
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..16 {
        for x in 0..16 {
            let mut at = x * total / 16;
            let color = colors.iter().find(|c| if at < c.1 { true } else { at -= c.1; false }).map_or([0, 0, 0], |c| c.0);
            rgba.extend_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    Bitmap::from_rgba(16, 16, rgba).expect("a valid icon")
}

/// Favorites wearing their icons' colors: each icon selected, and once at
/// rest, for the favicon PNGs.
pub fn favicons(cx: &mut Cx) -> El {
    let icons: [(&str, Bitmap); 6] = [
        ("Four colors", bands(&[([0xea, 0x43, 0x35], 8), ([0x42, 0x85, 0xf4], 4), ([0x34, 0xa8, 0x53], 3), ([0xfb, 0xbc, 0x04], 2)])),
        ("One green", bands(&[([0x1e, 0xd7, 0x60], 6), ([0, 0, 0], 10)])),
        ("Orange, violet", bands(&[([0xff, 0x98, 0x00], 9), ([0x59, 0x2a, 0xcb], 4), ([0xff, 0x40, 0x40], 2)])),
        ("Generated", favicon(4)),
        ("Gray", bands(&[([0x80, 0x80, 0x80], 1)])),
        ("Calendar", favicon(0)),
    ];
    let label = |words: &str| text(words.to_string()).font_size(11.0).weight(600.0).ink(Ink::Faint);
    let column = |cx: &Cx, name: &'static str, icon: &Bitmap| {
        column().gap(8.0).align(Align::Center).children([
            El::from(favorites(cx).width(150.0).columns(2).tile(favorite(cx, name).icon(icon).selected(true)).tile(favorite(cx, "rest").icon(icon))),
            label(name).into(),
        ])
    };
    let row = row().gap(24.0).padding(28.0).children(icons.iter().map(|(name, icon)| column(cx, name, icon)));
    stack().fill_width().fill_height().child(window_frame(cx)).child(row)
}
