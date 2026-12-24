//! The demo app shared by the headless example and the embedded host.

use secant::color::constrain;
use secant::prelude::*;

#[derive(Clone)]
pub struct Tab {
    id: u32,
    hue: f32,
    title: String,
}

#[derive(Clone)]
pub struct Tabs {
    open: Vec<Tab>,
    active: u32,
    next_id: u32,
}

impl Default for Tabs {
    fn default() -> Self {
        let titles = ["Inbox", "Design review", "wgpu docs", "Flights to Lisbon and back again in spring"];
        let open = titles
            .iter()
            .enumerate()
            .map(|(i, title)| Tab { id: i as u32, hue: 20.0 + 85.0 * i as f32, title: title.to_string() })
            .collect();
        Tabs { open, active: 1, next_id: titles.len() as u32 }
    }
}

impl Tabs {
    fn rename_active(&mut self, title: &str) {
        let active = self.active;
        if let Some(tab) = self.open.iter_mut().find(|tab| tab.id == active) {
            tab.title = title.to_string();
        }
    }

    fn add(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        self.open.push(Tab { id, hue: (id as f32 * 85.0 + 20.0) % 360.0, title: "New tab".into() });
        self.active = id;
    }
}

pub fn app(cx: &mut Cx) -> El {
    row()
        .fill(Tok::Surface)
        .fill_width()
        .fill_height()
        // App-wide keys live on the root; a focused field's own editing
        // keys come first.
        .shortcut("cmd-l", |act| act.focus("Address"))
        .shortcut("cmd-t", |act| act.update::<Tabs>(Tabs::add))
        .child(cx.scope("tabs", tab_strip))
        .child(cx.scope("page", page))
}

fn tab_strip(cx: &mut Cx) -> El {
    let tabs = cx.read::<Tabs>();
    let active = tabs.active;
    column()
        .role(Role::TabList)
        .label("Tabs")
        .width(220.0)
        .fill_height()
        .padding(10.0)
        .gap(4.0)
        .scroll()
        .children(each(cx, &tabs.open, |tab| tab.id, |cx, tab| tab_row(cx, tab, tab.id == active)))
        .child(new_tab_button())
}

fn tab_row(cx: &mut Cx, tab: &Tab, active: bool) -> El {
    let hovered = cx.state("hovered", || false);
    let id = tab.id;
    let fill = if active {
        Paint::Tok(Tok::Raised)
    } else if hovered.get(cx) {
        Paint::Tok(Tok::Hover)
    } else {
        Paint::Clear
    };
    row()
        .role(Role::Tab)
        .label(tab.title.clone())
        .height(34.0)
        .padding_xy(9.0, 0.0)
        .gap(9.0)
        .align(Align::Center)
        .radius(9.0)
        .fill(fill)
        .animate(motion::SNAPPY)
        .cursor(Cursor::Pointer)
        .on_hover(move |act, over| hovered.set(act, over))
        .on_press(move |act| act.update::<Tabs>(|tabs| tabs.active = id))
        // A favicon is content, not chrome: a raw color, still on the manifold.
        .child(el().size(16.0, 16.0).radius(5.0).fill(constrain(0.68, 1.0, tab.hue)))
        .child(
            text(tab.title.clone())
                .grow()
                .truncate()
                .weight(if active { 600.0 } else { 400.0 })
                .ink(if active { Ink::Primary } else { Ink::Quiet }),
        )
}

fn new_tab_button() -> El {
    row()
        .role(Role::Button)
        .label("New tab")
        .height(34.0)
        .radius(9.0)
        .fill(Tok::Accent)
        .align(Align::Center)
        .justify(Justify::Center)
        .on_press(|act| act.update::<Tabs>(Tabs::add))
        .child(text("New tab").weight(600.0))
}

fn page(cx: &mut Cx) -> El {
    let address = cx.state("address", String::new);
    el().grow().fill_height().padding(10.0).child(
        stack()
            .grow()
            .child(el().fill(Tok::Raised).radius(14.0).border(1.0, Tok::Border))
            .child(
                column()
                    .padding(22.0)
                    .gap(14.0)
                    .child(
                        field(address)
                            .label("Address")
                            .placeholder("Search or enter address")
                            .fill_width()
                            .padding_xy(10.0, 7.0)
                            .radius(8.0)
                            .fill(Tok::Sunken)
                            .border(1.0, Tok::Border)
                            // Enter names the active tab after what was typed.
                            .on_submit(move |act| {
                                let typed = address.get(act);
                                act.update::<Tabs>(|tabs| tabs.rename_active(&typed));
                                act.blur();
                            }),
                    )
                    .child(text("Every ink is solved for the surface under it").font_size(17.0).weight(650.0))
                    .child(
                        text("One seed makes the whole palette. Change the hue or flip to light and every \
                              label below keeps its contrast, because no view names a color.")
                            .wrap()
                            .ink(Ink::Quiet),
                    )
                    .child(swatches())
                    .child(
                        row()
                            .grow()
                            .gap(12.0)
                            // The hole: whatever the host draws under this
                            // surface (in a browser, the live page) shows
                            // through here.
                            .child(el().label("Page viewport").grow().fill_height().radius(10.0).cut())
                            .child(cx.scope("history", history)),
                    ),
            ),
    )
}

const VISITED: [&str; 12] = [
    "example.com", "Inbox", "wgpu docs", "Parley editing", "taffy layout", "OKLCH explorer",
    "Flights to Lisbon", "Design review", "Metal frame capture", "Rust 2024 edition", "APCA contrast", "Field notes",
];

/// A scrolling list: the offset is the runtime's, so scrolling never
/// rebuilds it.
fn history(cx: &mut Cx) -> El {
    let visits = (0..36u32).map(|i| (i, VISITED[i as usize % VISITED.len()]));
    column()
        .label("History")
        .width(170.0)
        .fill_height()
        .radius(10.0)
        .fill(Tok::Sunken)
        .padding(6.0)
        .gap(2.0)
        .scroll()
        .children(each(cx, visits, |(i, _)| *i, |cx, (_, title)| {
            let hovered = cx.state("hovered", || false);
            row()
                .label(title)
                .height(26.0)
                .padding_xy(8.0, 0.0)
                .radius(6.0)
                .align(Align::Center)
                .fill(if hovered.get(cx) { Paint::Tok(Tok::Hover) } else { Paint::Clear })
                .cursor(Cursor::Pointer)
                .on_hover(move |act, over| hovered.set(act, over))
                .on_press(move |act| act.update::<Tabs>(|tabs| tabs.rename_active(title)))
                .child(text(title).grow().truncate().ink(Ink::Quiet))
        }))
}

/// Every ink role on every surface role. Each bar is a different color,
/// solved for the surface under it.
fn swatches() -> El {
    let surfaces = [Tok::Surface, Tok::Raised, Tok::Sunken, Tok::Accent];
    let inks = [(Ink::Primary, "Primary"), (Ink::Quiet, "Quiet"), (Ink::Faint, "Faint"), (Ink::Accent, "Accent")];
    row().gap(12.0).children(surfaces.map(|surface| {
        column()
            .grow()
            .padding(14.0)
            .gap(3.0)
            .align(Align::Start)
            .radius(10.0)
            .fill(surface)
            .border(1.0, Tok::Border)
            .children(inks.map(|(ink, name)| text(name).ink(ink)))
    }))
}
