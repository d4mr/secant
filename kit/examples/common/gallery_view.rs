//! The kit gallery: every material, elevation and finish, and every
//! component, over a busy backdrop. Shared by the headless PNG example and
//! the Objective-C host.

use secant::prelude::*;
use secant_kit::prelude::*;

/// Seeds the gallery cycles through: indigo, a warm coral, a forest green.
pub const SEEDS: [(f32, f32, f32); 3] = [(0.26, 0.7, 275.0), (0.30, 0.8, 30.0), (0.28, 0.6, 160.0)];

fn raw(l: f32, c: f32, h: f32) -> Paint {
    Paint::Raw(Oklch::new(l, c, h), 1.0)
}

/// Content-colored, high-contrast shapes for glass to sit over.
pub fn busy() -> El {
    let blob = |x: f32, y: f32, d: f32, color: Paint| el().size(d, d).offset(x, y).radius(d / 2.0).fill(color);
    let bar = |x: f32, y: f32, w: f32, h: f32, color: Paint| el().size(w, h).offset(x, y).radius(3.0).fill(color);
    stack().fill_width().fill_height().children([
        el().fill_width().fill_height().fill(
            Gradient::linear(120.0)
                .stop(0.0, raw(0.55, 0.20, 300.0))
                .stop(0.45, raw(0.70, 0.17, 30.0))
                .stop(1.0, raw(0.80, 0.16, 95.0)),
        ),
        blob(40.0, 30.0, 220.0, raw(0.90, 0.17, 110.0)),
        blob(560.0, 120.0, 260.0, raw(0.35, 0.18, 265.0)),
        blob(900.0, 480.0, 300.0, raw(0.98, 0.0, 0.0)),
        blob(300.0, 600.0, 240.0, raw(0.18, 0.05, 280.0)),
        bar(0.0, 260.0, 1200.0, 14.0, raw(0.15, 0.02, 0.0)),
        bar(0.0, 520.0, 1200.0, 10.0, raw(0.97, 0.0, 0.0)),
        bar(700.0, 0.0, 16.0, 900.0, raw(0.25, 0.12, 150.0)),
        text("SECANT").font_size(160.0).weight(900.0).offset(40.0, 330.0).ink(Paint::white(0.9)),
    ])
}

/// A tiny generated icon, so rows and buttons have images without any
/// third-party artwork. Made once per hue and kept: the renderer caches
/// a bitmap by its identity, so a view must not decode or generate images
/// on every build.
pub fn icon(hue: f32) -> Bitmap {
    thread_local! {
        static ICONS: std::cell::RefCell<Vec<(u32, Bitmap)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let key = hue.to_bits();
    ICONS.with_borrow_mut(|icons| {
        if let Some((_, bitmap)) = icons.iter().find(|(k, _)| *k == key) {
            return bitmap.clone();
        }
        let bitmap = draw_icon(hue);
        icons.push((key, bitmap.clone()));
        bitmap
    })
}

fn draw_icon(hue: f32) -> Bitmap {
    let n = 32u32;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / (n - 1) as f32, y as f32 / (n - 1) as f32);
            let c = Oklch::new(0.62 + 0.25 * (1.0 - v), 0.16, hue + 40.0 * u);
            let (r, g, b) = c.to_srgb();
            let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            let dot = if d < 0.18 { 1.0 } else { 0.0 };
            let mix = |a: f32| ((a * (1.0 - dot) + dot) * 255.0).round() as u8;
            rgba.extend_from_slice(&[mix(r), mix(g), mix(b), 255]);
        }
    }
    Bitmap::from_rgba(n, n, rgba).expect("a valid icon")
}

/// A section label: small caps on a thin glass pill, so it reads over the
/// busiest part of the backdrop.
fn label(cx: &mut Cx, title: &str) -> El {
    row().child(
        row()
            .height(22.0)
            .padding_xy(10.0, 0.0)
            .align(Align::Center)
            .radius(11.0)
            .material(cx, Material::Thin)
            .child(text(title).font_size(10.5).weight(650.0).ink(Ink::Primary)),
    )
}

#[derive(Clone, Default)]
pub struct Controls {
    pub toggle: bool,
    pub segment: usize,
    pub row: usize,
    pub presses: u32,
    pub tab: usize,
    pub tabs_closed: u32,
}

pub fn gallery(cx: &mut Cx) -> El {
    let controls = cx.read::<Controls>();
    let name = cx.state("name", String::new);
    // The materials and elevations read nothing that changes: memoized,
    // they build once, and a toggle or a typed name rebuilds the rest only.
    let materials = cx.memo("materials", (), |cx, _| {
        let edit_menu = El::from(menu(cx).item("Copy", Some("\u{2318}C"), |_| {}).item("Paste", Some("\u{2318}V"), |_| {}).separator().item("Select All", Some("\u{2318}A"), |_| {}))
            .layer(Place::MENU);
        row()
            .gap(18.0)
            .children(Material::ALL.map(|m| {
                panel(cx, m).width(170.0).height(118.0).children([
                    text(m.name()).font_size(15.0).weight(700.0),
                    text("Primary ink, solved against the worst backdrop.").font_size(11.5).ink(Ink::Quiet).wrap(),
                    text("faint").font_size(11.0).ink(Ink::Faint),
                ])
            }))
            // A menu open under its button, on core's layers: above
            // everything, never clipped.
            .child(El::from(button(cx, "Edit").variant(Variant::Ghost)).child(edit_menu))
    });
    let elevations = cx.memo("elevations", (), |cx, _| {
        row().gap(22.0).children((0..=5u8).map(|level| {
            card(cx).width(96.0).height(72.0).justify(Justify::Center).align(Align::Center).children([
                text(format!("{level}")).font_size(20.0).weight(700.0),
                text("elevation").font_size(10.5).ink(Ink::Quiet),
            ])
        }))
    });
    let buttons = row().gap(12.0).align(Align::Center).children([
        El::from(button(cx, "Primary").primary().key("primary").on_press(|act| act.update::<Controls>(|c| c.presses += 1))),
        button(cx, "Secondary").key("secondary").into(),
        button(cx, "Danger").variant(Variant::Danger).into(),
        button(cx, "Ghost").variant(Variant::Ghost).into(),
        button(cx, "Glass").variant(Variant::Glass).into(),
        button(cx, "Matte primary").primary().finish(Finish::Matte).into(),
        button(cx, "Elevated").primary().elevation(3).into(),
        button(cx, "Subtle").primary().finish(Finish::Candy(Gloss::Subtle)).elevation(1).into(),
        button(cx, "Candy").primary().finish(Finish::CANDY).elevation(1).into(),
        button(cx, "Lush").primary().finish(Finish::Candy(Gloss::Lush)).elevation(1).into(),
        button(cx, "Disabled").primary().disabled(true).into(),
    ]);
    let sizes = row().gap(12.0).align(Align::Center).children([
        El::from(button(cx, "Small").primary().size(Size::Small)),
        button(cx, "Medium").primary().size(Size::Medium).into(),
        button(cx, "Large").primary().size(Size::Large).icon(&icon(200.0)).into(),
        button(cx, "Large").size(Size::Large).into(),
        toggle(cx, "Wi-Fi", controls.toggle, |act, on| act.update::<Controls>(|c| c.toggle = on)),
        toggle(cx, "Sync", !controls.toggle, |act, on| act.update::<Controls>(|c| c.toggle = !on)),
        segmented(cx, &["Day", "Week", "Month"], controls.segment, |act, i| act.update::<Controls>(|c| c.segment = i)),
    ]);
    let rows = ["Inbox", "Drafts", "Archive", "Trash"];
    let list = panel(cx, Material::Regular).width(300.0).gap(2.0).padding(8.0).children(
        rows.iter().enumerate().map(|(i, title)| {
            El::from(
                list_row(cx, *title)
                    .key(i)
                    .icon(&icon(40.0 + 70.0 * i as f32))
                    .detail(format!("{}", 3 * i + 1))
                    .selected(i == controls.row)
                    .on_press(move |act| act.update::<Controls>(|c| c.row = i)),
            )
        }),
    );
    let form = card(cx).width(320.0).children([
        text("Text field").font_size(13.0).weight(600.0),
        text_field(cx, name).placeholder("Your name").label("Name").into(),
        divider(cx),
        row().gap(10.0).justify(Justify::End).children([El::from(button(cx, "Cancel").variant(Variant::Ghost)), button(cx, "Save").primary().into()]),
    ]);
    // Things that float, on core's layers: a toast in the window's corner.
    // The toolbar's tooltip is shown open under Reload; the other toolbar
    // buttons show theirs on a rest.
    let theme = cx.theme().clone();
    let toast = toast(cx, "Downloaded", Some("report.pdf, 2.4 MB")).width(260.0).layer(Place::Surface).right(28.0).bottom(28.0);
    // In-surface parts: a sidebar with a toolbar, tabs and the update notice.
    let tabs = ["Release notes", "Oklab", "Secant"];
    let sidebar = panel(cx, Material::Regular).width(250.0).height(196.0).padding(8.0).gap(2.0).children([
        row().gap(2.0).align(Align::Center).children([
            icon_button(cx, "\u{2039}", "Back").on_press(|_| {}).tooltip({
                let theme = theme.clone();
                move || tooltip(&theme, "Go back")
            }),
            icon_button(cx, "\u{203a}", "Forward").on_press(|_| {}).tooltip({
                let theme = theme.clone();
                move || tooltip(&theme, "Go forward")
            }),
            icon_button(cx, "\u{21bb}", "Reload").on_press(|_| {}).child(tooltip(&theme, "Reload this page").layer(Place::TOOLTIP)),
            el().grow(),
            badge(cx, "3"),
            icon_button(cx, "+", "New Tab").on_press(|_| {}),
        ]),
    ]);
    let mut sidebar = sidebar;
    for (i, title) in tabs.iter().enumerate() {
        sidebar = sidebar.child(El::from(
            tab_item(cx, *title)
                .icon(&icon(120.0 + 60.0 * i as f32))
                .selected(i == controls.tab)
                .on_press(move |act| act.update::<Controls>(|c| c.tab = i))
                .on_close(|act| act.update::<Controls>(|c| c.tabs_closed += 1)),
        ));
    }
    let auto = cx.state("auto", || false);
    let on = auto.get(cx);
    let update = notice(cx, "update", "New Version Available");
    let open = update.is_open();
    let update: El = update
        .child(checkbox(cx, "Automatic Updates", on, move |act, on| auto.set(act, on)).disabled(!open))
        .child(El::from(button(cx, "Restart and Update").size(Size::Small).variant(Variant::Positive).lit_by(NOTICE_GROUP).inert(!open).on_press(|_| {})).fill_width())
        .into();
    let sidebar = sidebar.child(el().grow()).child(update);
    let meters = panel(cx, Material::Regular).width(200.0).padding(12.0).gap(14.0).children([
        progress(cx, "Downloading", 0.62),
        row().gap(12.0).align(Align::Center).children([spinner(cx), text("Loading").font_size(12.0).ink(Ink::Quiet)]),
        row().height(110.0).gap(10.0).children([
            column().grow().gap(4.0).children([
                text("Scroll").font_size(12.0).weight(600.0),
                row().gap(6.0).align(Align::Center).children([badge(cx, "New"), text("thumb, at 40%").font_size(11.5).ink(Ink::Quiet)]),
            ]),
            scroll_thumb(cx, 0.35, 0.4),
        ]),
    ]);
    stack().fill_width().fill_height().child(busy()).child(
        column().fill_width().fill_height().padding(28.0).gap(12.0).children([
            label(cx, "MATERIALS"),
            materials,
            label(cx, "ELEVATION"),
            elevations,
            label(cx, "FINISHES AND CONTROLS"),
            // Controls live in a surface: the in-surface ones are a wash
            // of it, so they are shown on one.
            row().child(panel(cx, Material::Regular).padding(12.0).gap(12.0).children([buttons, sizes])),
            row().gap(24.0).align(Align::Start).children([list, form, sidebar, meters]),
        ]),
    )
    .child(toast)
}
