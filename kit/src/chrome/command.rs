//! The command bar: a field over a list of results, each of a kind (an
//! open tab, an address, a search, history, a bookmark, an action), with
//! an optional shortcut. The app owns the query, the results and which one
//! is selected; the bar reports keys and presses.

use std::rc::Rc;

use secant::paint::BorderPlace;
use secant::Id;
use secant::prelude::*;
use secant::theme::Theme;

use crate::keys::shortcut;
use super::{Glyph, candy_rim, contact_shadow, glaze, mark};
use crate::behave::Popup;
use crate::{Kit, Themed};

type Handler = Rc<dyn Fn(&mut Act)>;
type Arm = Rc<dyn Fn(&mut Act, Option<usize>)>;
type Edit = Rc<dyn Fn(&mut Act, &str)>;

/// What a result is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    /// An open tab: choosing it switches to it.
    Tab,
    /// An address to open.
    Url,
    /// Words to search for.
    Search,
    History,
    Bookmark,
    /// Something the browser does (New Window, Copy URL).
    Action,
}

impl CommandKind {
    fn glyph(self) -> Glyph {
        match self {
            CommandKind::Tab => Glyph::Tab,
            CommandKind::Url => Glyph::Globe,
            CommandKind::Search => Glyph::Search,
            CommandKind::History => Glyph::Clock,
            CommandKind::Bookmark => Glyph::Bookmark,
            CommandKind::Action => Glyph::Bolt,
        }
    }

    /// What choosing it does, shown on the selected row.
    pub fn verb(self) -> &'static str {
        match self {
            CommandKind::Tab => "Switch to Tab",
            CommandKind::Url | CommandKind::History | CommandKind::Bookmark => "Open",
            CommandKind::Search => "Search",
            CommandKind::Action => "Run",
        }
    }

    /// Quiet right-column category tag shown on unselected rows without a shortcut.
    fn tag(self) -> &'static str {
        match self {
            CommandKind::Tab => "Tab",
            CommandKind::Url => "Link",
            CommandKind::Search => "Search",
            CommandKind::History => "History",
            CommandKind::Bookmark => "Saved",
            CommandKind::Action => "Command",
        }
    }
}

/// One result.
pub struct CommandRow {
    kind: CommandKind,
    title: String,
    detail: Option<String>,
    shortcut: Option<String>,
    icon: Option<Bitmap>,
    glyph: Option<Glyph>,
    words: Option<String>,
    key: Option<Id>,
}

pub fn command_row(_cx: &impl Themed, kind: CommandKind, title: impl Into<String>) -> CommandRow {
    CommandRow { kind, title: title.into(), detail: None, shortcut: None, icon: None, glyph: None, words: None, key: None }
}

impl CommandRow {
    /// A second, quieter line of words after the title (an address).
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The keys that run it from anywhere ("⌘T").
    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// A favicon in place of the kind's glyph.
    pub fn icon(mut self, icon: &Bitmap) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    /// This row's own glyph in place of its kind's: what an action does
    /// (a favicon, when given, still comes first).
    pub fn glyph(mut self, glyph: Glyph) -> Self {
        self.glyph = Some(glyph);
        self
    }

    /// What the field holds once this row is taken over to edit: the words
    /// it searches for, or its address. Without any, the row can only be
    /// chosen.
    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.words = Some(words.into());
        self
    }

    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// The command bar. Up and Down call `on_select` with the row to select,
/// Enter calls `on_pick` with the selected row (or with none when there are
/// no rows, for the query itself), Escape calls `on_dismiss`; pressing a
/// row picks it. Right at the end of the query puts the selected row's
/// [`words`](CommandRow::words) in the field, to edit.
pub struct CommandBar {
    theme: Theme,
    query: State<String>,
    placeholder: String,
    rows: Vec<CommandRow>,
    selected: Option<usize>,
    picked: bool,
    width: f32,
    on_select: Option<Arm>,
    on_edit: Option<Edit>,
    on_pick: Option<Rc<dyn Fn(&mut Act, Option<usize>)>>,
    on_dismiss: Option<Handler>,
    /// How far it has arrived, 0..1 (1 without [`CommandBar::motion`]).
    visibility: f32,
    /// True when the host cannot supply live blurred pixels behind the bar
    /// (e.g. WebKit tabs), switching the glass tint to a high-opacity frost.
    frost_fallback: bool,
    /// Previous-layout scroll state of the results, so the bottom fade
    /// dissolves cleanly to zero once scrolled to the end.
    results_scroll: Option<secant::ScrollState>,
    /// Set into a page ([`CommandBar::inline`]) instead of floating over one.
    inline: Option<Inline>,
    /// The keys that reach the field, shown at the head's far end.
    hint: Option<String>,
}

/// Where an inline bar's parts are keyed: its field, its panel and the
/// scrolling results under them.
struct Inline {
    field: String,
    panel: String,
    results: String,
}

/// A command bar editing `query`.
pub fn command_bar(cx: &impl Themed, query: State<String>) -> CommandBar {
    CommandBar {
        theme: cx.kit_theme().clone(),
        query,
        placeholder: "Search or enter address".into(),
        rows: Vec::new(),
        selected: Some(0),
        picked: false,
        width: 560.0,
        on_select: None,
        on_edit: None,
        on_pick: None,
        on_dismiss: None,
        visibility: 1.0,
        frost_fallback: cx.frost_fallback(),
        results_scroll: cx.scroll_state(RESULTS),
        inline: None,
        hint: None,
    }
}

/// The floating bar's keys: its field, its panel and its scrolling
/// results.
const FIELD: &str = "palette-production-input";
const PANEL: &str = "palette";
const RESULTS: &str = "palette-results";

/// The command bar's arrival: 160 ms on the house ease-out, rising this
/// far into place.
const ARRIVE: f64 = 0.160;
const RISE: f32 = 6.0;

/// Visible whole-row cap before scrolling: 7 complete 38pt rows with 2pt gaps
/// plus 8pt top / 10pt bottom padding so no row is hard-clipped at rest.
const VISIBLE_ROWS: usize = 7;
const RESULTS_MAX: f32 = 38.0 * VISIBLE_ROWS as f32 + 2.0 * (VISIBLE_ROWS - 1) as f32 + 18.0;

impl CommandBar {
    /// The head's height: the field's row, over the results.
    pub const HEAD: f32 = 54.0;
    /// The panel's corner radius.
    pub const RADIUS: f32 = 16.0;

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Set the bar into a page as that page's own field, rather than float
    /// it over one: it fills the width it is given, rests low and quiet, and
    /// rises (with a ring of the accent) while its field holds the keyboard.
    /// Its results hang under the head, so pin the bar's top in a slot one
    /// head tall ([`CommandBar::HEAD`]) and they open over what is below
    /// without moving the field. `field` and `panel` key its field and its
    /// glass; a press anywhere on the head goes to the field, and a press on
    /// a result leaves the keyboard where it is.
    pub fn inline(mut self, cx: &impl Themed, field: &str, panel: &str) -> Self {
        let results = format!("{panel}-results");
        self.results_scroll = cx.scroll_state(&results);
        self.inline = Some(Inline { field: field.into(), panel: panel.into(), results });
        self
    }

    /// The keys that bring the keyboard to the field ("⌘T"), as a quiet
    /// keycap at the head's far end. Pass it while the field is empty.
    pub fn hint(mut self, keys: impl Into<String>) -> Self {
        self.hint = Some(keys.into());
        self
    }

    pub fn row(mut self, row: CommandRow) -> Self {
        self.rows.push(row);
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = CommandRow>) -> Self {
        self.rows.extend(rows);
        self
    }

    /// Which row is armed (the first by default): the one Enter acts on
    /// and that looks selected. `None` arms none (while the bar
    /// still holds the page's own address: Enter goes there).
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }

    /// Whether the person picked the armed row (with the arrows or the
    /// pointer) rather than it leading the list: Right then takes its words
    /// even while the whole query is selected, as an address is when the bar
    /// opens on it.
    pub fn picked(mut self, picked: bool) -> Self {
        self.picked = picked;
        self
    }

    /// Size the bar for a window `width` wide: 45% of it, kept between
    /// 500 and 660. 560 when not set.
    pub fn window_width(mut self, width: f32) -> Self {
        self.width = (width * 0.45).clamp(500.0, 660.0);
        self
    }

    /// Down and Up arm the next and previous row, going round: Up from the
    /// first arms the last, Down from the last the first. The pointer arms
    /// the row it is on.
    pub fn on_select(mut self, handler: impl Fn(&mut Act, Option<usize>) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Told the field's whole text after every edit (what the host runs its
    /// suggestions from, arming the first row again).
    pub fn on_edit(mut self, handler: impl Fn(&mut Act, &str) + 'static) -> Self {
        self.on_edit = Some(Rc::new(handler));
        self
    }

    pub fn on_pick(mut self, handler: impl Fn(&mut Act, Option<usize>) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// The arrival, read from the clock (build the bar only while it
    /// is open, and call this last): it rises 6 points into place and fades
    /// in over 160 ms, its [`scrim`](CommandBar::scrim) with it, and is
    /// complete on the first frame under Reduce Motion. Closing is a cut.
    pub fn motion(mut self, cx: &mut Cx) -> Self {
        let now = cx.now();
        // Born the build the bar first appears; gone when it is not built.
        let opened = cx.component("command-bar", |cx| cx.state("opened", || now)).get(cx);
        let t = if cx.reduced_motion() { 1.0 } else { ((now - opened) / ARRIVE).min(1.0) };
        cx.animate_while(t < 1.0);
        self.visibility = super::ease_out_cubic(t as f32);
        self
    }

    /// The arrival driven by the host instead of the kit's clock: `progress`
    /// runs 0 (closed) to 1 (open), linear, for a host whose open and close
    /// live elsewhere (an embedder's own animation). Eased and shown exactly
    /// as [`motion`](Self::motion) shows its own; the host owns Reduce
    /// Motion (pass 1). Use one or the other.
    pub fn arrival(mut self, progress: f32) -> Self {
        let t = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 1.0 };
        self.visibility = super::ease_out_cubic(t);
        self
    }

    /// What the window under the bar is dimmed with (fill the modal layer
    /// holding the bar): black, at 0.45 over a dark theme and 0.25 over a
    /// light one, arriving with the bar.
    pub fn scrim(&self) -> Paint {
        Paint::Raw(Oklch::new(0.0, 0.0, 0.0), if self.theme.dark { 0.45 } else { 0.25 } * self.visibility)
    }
}

/// How tall the keys of a row's shortcut and the head's hint are.
const KEYS: f32 = 20.0;

impl From<CommandBar> for El {
    fn from(b: CommandBar) -> El {
        let t = &b.theme;
        let g = glaze(t);
        let count = b.rows.len();
        let selected = b.selected.filter(|&i| i < count);
        let select = b.on_select.unwrap_or_else(|| Rc::new(|_, _| {}));
        let pick = b.on_pick.unwrap_or_else(|| Rc::new(|_, _| {}));
        let dismiss = b.on_dismiss.unwrap_or_else(|| Rc::new(|_| {}));
        let (field_key, panel_key, results_key) = match &b.inline {
            Some(inline) => (inline.field.clone(), inline.panel.clone(), inline.results.clone()),
            None => (FIELD.to_owned(), PANEL.to_owned(), RESULTS.to_owned()),
        };
        let inline = b.inline.is_some();
        // Key paths for each result row so keyboard navigation scrolls the
        // selected row into view inside the results.
        let row_paths: Rc<Vec<String>> = Rc::new(
            b.rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let key = r.key.as_ref().map_or_else(|| i.to_string(), |id| id.as_str().to_owned());
                    format!("{results_key}/rows/{key}")
                })
                .collect(),
        );
        // The selection as keys move it: several can arrive before the app
        // passes the new one back, and each moves on from the last.
        let now = Rc::new(std::cell::Cell::new(selected));
        let picked = now.clone();
        let step = |by: isize| {
            let select = select.clone();
            let now = now.clone();
            let row_paths = row_paths.clone();
            move |act: &mut Act| {
                if count == 0 {
                    return;
                }
                // The list goes round, so its end is one Up away.
                let next = match (now.get(), by > 0) {
                    (None, true) => 0,
                    (Some(i), true) => (i + 1) % count,
                    (None | Some(0), false) => count - 1,
                    (Some(i), false) => i - 1,
                };
                if Some(next) == now.get() {
                    return;
                }
                now.set(Some(next));
                if let Some(path) = row_paths.get(next) {
                    act.scroll_to(path);
                }
                // From the keys: the highlight moves at once.
                act.at_once();
                select(act, Some(next));
            }
        };
        let (up, down) = (step(-1), step(1));
        let submit = pick.clone();
        let edit = b.on_edit;
        let completion = selected.and_then(|i| b.rows[i].words.clone());
        let mut words = field(b.query)
            // The field's key, and its placeholder as its name.
            .key(field_key.clone())
            // The rest of the head after the glyph: vertical padding 16pt
            // centers the 17pt line (`17 * 1.3 = 22.1pt`) cleanly on the 54pt
            // header axis (`y = 27.0`), matching the 22pt search glyph slot.
            .grow()
            .height(CommandBar::HEAD)
            .padding_xy(0.0, 16.0)
            .font_size(17.0)
            .weight(450.0)
            .focus_ring(false)
            .placeholder(b.placeholder.clone())
            .label(b.placeholder.clone())
            .on_submit(move |act| submit(act, picked.get()))
            // Escape closes it, and Up and Down move the selection (not
            // the caret), each leaving the key to the host.
            .on_key(move |act, k| {
                if k.key == Key::Escape {
                    dismiss(act);
                }
                Handled::No
            })
            .shortcut_through("up", up)
            .shortcut_through("down", down);
        if let Some(completion) = completion {
            words = words.completes_to(completion, b.picked);
        }
        if let Some(edit) = edit {
            let first = row_paths.first().cloned();
            words = words.on_edit(move |act, text| {
                if let Some(path) = &first {
                    act.scroll_to(path);
                }
                edit(act, text);
            });
        }
        // Padding 16pt + 22pt glyph slot centers the search icon at x = 27.0
        // (matching every 22pt row icon slot at 8 + 8 + 11) and starts the
        // input text at x = 48.0 (matching every row title).
        let search_slot = row()
            .key("palette-search-icon")
            .size(22.0, 22.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .child(mark(Glyph::Search, 17.0, Ink::Faint));
        let mut head = row()
            .fill_width()
            .height(CommandBar::HEAD)
            .padding_xy(16.0, 0.0)
            .gap(10.0)
            .align(Align::Center)
            .child(search_slot)
            .child(words);
        if let Some(keys) = b.hint {
            head = head.child(shortcut(t, &keys, KEYS).decorative());
        }
        if inline {
            // The whole head is the field's: a press beside the words (the
            // glyph, the margins) brings the keyboard to it.
            let field = field_key.clone();
            head = head.cursor(Cursor::Text).on_press(move |act| act.focus_key(&field));
        }

        let seed = t.seed();
        let h = seed.h_deg;
        let surface = t.surface;
        // The chosen row is a quiet wash of the theme's hue, like a chosen
        // row in the sidebar, not a block of accent colour.
        let selected_fill: Fill = if t.dark {
            let top = Paint::Raw(secant::color::constrain(0.96, 0.14, h), 0.15);
            let bot = Paint::Raw(secant::color::constrain(0.90, 0.16, h), 0.10);
            Gradient::vertical().stop(0.0, top).stop(1.0, bot).into()
        } else {
            let top = Paint::Raw(secant::color::constrain(0.99, 0.06, h), 0.82);
            let bot = Paint::Raw(secant::color::constrain(0.96, 0.08, h), 0.66);
            Gradient::vertical().stop(0.0, top).stop(1.0, bot).into()
        };
        let icon_badge_fill = if t.dark { Paint::white(0.07) } else { Paint::black(0.05) };
        let icon_badge_rim = if t.dark {
            Gradient::vertical().stop(0.0, Paint::white(0.14)).stop(1.0, Paint::white(0.03))
        } else {
            Gradient::vertical().stop(0.0, Paint::white(0.75)).stop(1.0, Paint::black(0.06))
        };

        let mut list = column()
            .key("rows")
            .fill_width()
            .padding_sides([8.0, 0.0, 8.0, 0.0])
            .gap(2.0)
            .role(Role::List)
            .label("Results");
        for (i, r) in b.rows.into_iter().enumerate() {
            let on = selected == Some(i);
            let pick = pick.clone();
            let select = select.clone();
            let leading = match &r.icon {
                Some(icon) => row()
                    .key("row-icon")
                    .size(22.0, 22.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(image(icon).size(18.0, 18.0).radius(5.0).squircle().decorative()),
                None => row()
                    .key("row-icon")
                    .size(22.0, 22.0)
                    .radius(6.0)
                    .squircle()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .fill(icon_badge_fill)
                    .hairline(icon_badge_rim.clone())
                    .border_place(BorderPlace::Inside)
                    .child(mark(r.glyph.unwrap_or(r.kind.glyph()), 13.5, if on { Ink::Primary } else { Ink::Quiet })),
            };
            let mut line = row()
                .key(r.key.unwrap_or_else(|| Id::from(i)))
                .fill_width()
                .height(38.0)
                .padding_xy(8.0, 0.0)
                .gap(10.0)
                .align(Align::Center)
                .radius(10.0)
                .squircle()
                .border_place(BorderPlace::Inside)
                // Selection snaps to the single armed row: no trail of accent
                // over several rows, and no grey hover wash for a frame
                // before `on_hover` arms.
                .animate(motion::INSTANT)
                .role(Role::ListItem)
                .label(r.title.clone())
                .selected(on)
                .cursor(Cursor::Pointer)
                // Only genuine pointer movement arms a row: scrolling rows past
                // a stationary cursor during Up/Down keyboard navigation must
                // never yank selection back to the pointer.
                .on_pointer_move(move |act, _| {
                    if !on {
                        select(act, Some(i));
                    }
                })
                // Picked as the button goes down: the
                // down taken, the release left to the host.
                .on_press_down({
                    let pick = pick.clone();
                    move |act| pick(act, Some(i))
                })
                // Assistive technology presses it.
                .on_press(move |act| {
                    if !act.by_pointer() {
                        pick(act, Some(i))
                    }
                })
                .child(leading)
                // Steady weight across selected/unselected so hovering a row
                // never shifts or re-truncates its title or detail text.
                .child(text(r.title).font_size(13.5).weight(450.0).ink(Ink::Primary).truncate());
            if on {
                line = line.fill(selected_fill.clone()).hairline(candy_rim(t)).shadow(contact_shadow(g));
            } else {
                line = line.fill(Paint::Clear);
            }
            // The keys are read with the row, not as a picture in it.
            let said: Vec<&str> = [&r.detail, &r.shortcut].into_iter().flatten().map(String::as_str).collect();
            if !said.is_empty() {
                line = line.description(said.join(", "));
            }
            if let Some(detail) = r.detail {
                line = line.child(text(detail).font_size(12.5).ink(Ink::Faint).fade_end(28.0).grow());
            } else {
                line = line.child(el().grow());
            }
            if let Some(keys) = r.shortcut {
                line = line.child(shortcut(t, &keys, KEYS).decorative());
            } else {
                // Keep the trailing tag and weight identical on hover/select
                // (brightening ink only) so titles never jump horizontally.
                line = line.child(
                    text(r.kind.tag())
                        .font_size(12.0)
                        .weight(450.0)
                        .ink(if on { Ink::Quiet } else { Ink::Faint }),
                );
            }
            list = list.child(line);
        }

        // Frosted glass with a lifted dark floor (L >= 0.19 over #000), so the
        // panel stands out from a pure-black page and the Space's hue still
        // reads. `floating` adds the light inner rim and dark outer contour.
        let (backdrop, fade_color, grain) = if t.dark {
            let l = (surface.l + 0.025).clamp(0.18, 0.23);
            let floor = (surface.l + 0.01).clamp(0.14, 0.18);
            let c = (surface.c * 0.75).min(0.85 * secant::color::gamut_max_chroma(l, h));
            let alpha = if b.frost_fallback { 0.95 } else { 0.72 };
            let base = Oklch::new(l, c, h);
            let tint = Paint::Raw(base, alpha);
            (Backdrop::blur(18.0).saturate(1.35).lightness(floor, 0.40).refract(2.0).tint(tint), base, 0.06)
        } else {
            let c = (surface.c * 0.55).min(0.028).min(0.85 * secant::color::gamut_max_chroma(0.965, h));
            let alpha = if b.frost_fallback { 0.95 } else { 0.64 };
            let base = Oklch::new(0.965, c, h);
            let tint = Paint::Raw(base, alpha);
            (Backdrop::blur(18.0).saturate(1.45).lightness(0.55, 0.96).refract(2.0).tint(tint), base, 0.015)
        };
        let panel = column().key(panel_key).radius(CommandBar::RADIUS).squircle().clip().backdrop(backdrop).grain(grain);
        let panel = if inline {
            // Set into its page: low at rest, a step up under the pointer,
            // and up where the floating bar hangs while it holds the keyboard
            // or shows results, ringed in the accent while focused. Only the
            // look springs; the panel is where layout puts it each frame.
            let lit = t.clone();
            let (ring, glow) = if t.dark { (0.62, 0.20) } else { (0.36, 0.16) };
            let (ring, glow) = (Paint::Raw(t.accent, ring), Paint::Raw(t.accent, glow));
            // A hairline of the accent hugging the edge, in a soft bloom of it.
            let engaged = move |el: El| {
                el.floating(&lit, 4).shadow(Shadow::drop(0.0, 14.0).spread(1.0).paint(glow)).shadow(Shadow::drop(0.0, 0.0).spread(1.0).paint(ring))
            };
            let hovered = t.clone();
            let rest = if count > 0 { 4 } else { 2 };
            panel
                .fill_width()
                .floating(t, rest)
                .animate_look(motion::SMOOTH)
                .hover(move |el| el.floating(&hovered, rest.max(3)))
                .focused(engaged)
                .press_keeps_focus()
        } else {
            panel.width(b.width).floating(t, 4).role(Role::Dialog).label("Command bar")
        }
        .child(head);
        // A press on the panel goes no further: the layer around it may
        // close the bar on one.
        let mut panel = Popup::PALETTE.wrap(panel, None);
        if count > 0 {
            let overflows = count > VISIBLE_ROWS;
            let results = column()
                .key(results_key)
                .fill_width()
                .padding_sides([0.0, 8.0, 0.0, 10.0])
                .max_height(RESULTS_MAX)
                .scroll()
                .child(list);
            panel = panel
                .child(el().fill_width().height(1.0).hairline_sides([true, false, false, false], g.rule).decorative())
                .child(results);
            let fade_alpha = if !overflows {
                0.0
            } else if let Some(s) = b.results_scroll {
                // Dissolve smoothly to 0 as the user reaches the bottom so the
                // final row is never veiled once scrolled all the way down.
                if s.max <= 0.5 {
                    0.0
                } else {
                    ((s.max - s.offset).max(0.0) / 18.0).clamp(0.0, 1.0)
                }
            } else {
                1.0
            };
            if fade_alpha > 0.01 {
                // The fade stops 1pt short of the edge, so the glass rim stays
                // unbroken while scrolled rows dissolve above it.
                let fade = el()
                    .left(1.0)
                    .right(1.0)
                    .bottom(1.0)
                    .height(22.0)
                    .radii([0.0, 0.0, 15.0, 15.0])
                    .squircle()
                    .fill(
                        Gradient::vertical()
                            .stop(0.0, Paint::Raw(fade_color, 0.0))
                            .stop(1.0, Paint::Raw(fade_color, 0.90 * fade_alpha)),
                    )
                    .pass_through()
                    .decorative();
                panel = panel.child(fade);
            }
        }
        if b.visibility < 1.0 {
            panel = panel.opacity(b.visibility).translate(0.0, RISE * (1.0 - b.visibility));
        }
        panel
    }
}
