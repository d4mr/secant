//! Contact sheets of the chrome glyphs and the Library tray, for looking at:
//! at the sizes chrome uses (15 to 18 points) and enlarged (48), dark and light, at 2x.
//!
//!   cargo test -p secant-kit --test icon_sheet -- --ignored
//!
//! writes `out/kit/icons/` (or `SECANT_ICON_SHEET_DIR`). The sync sheets
//! include the account and data rows at their menu size.

use secant::gpu::Headless;
use secant::prelude::*;
use secant::vector::Icon;
use secant_kit::chrome::{CommandKind, FOLDER_STAGES, Glyph, PALETTES, SpaceIcon, command_bar, command_row, folder_glyph, glyph, space_rail};

const DT: f32 = 1.0 / 60.0;
const SIZES: [f32; 5] = [15.0, 16.0, 17.0, 18.0, 48.0];

fn current() -> Vec<(&'static str, Icon)> {
    vec![
        ("sliders", glyph(Glyph::Sliders)),
        ("split", glyph(Glyph::Split)),
        ("sidebar", glyph(Glyph::Sidebar)),
        ("tab", glyph(Glyph::Tab)),
        ("lock", glyph(Glyph::Lock)),
        ("link", glyph(Glyph::Link)),
        ("link-broken", glyph(Glyph::LinkBroken)),
        ("reload", glyph(Glyph::Reload)),
        ("back", glyph(Glyph::Back)),
        ("folder", glyph(Glyph::Folder)),
    ]
}

/// The folder at every stage from shut to open.
fn folder_stages() -> Vec<(&'static str, Icon)> {
    (0..=FOLDER_STAGES).map(|stage| (if stage == 0 { "shut" } else if stage == FOLDER_STAGES { "open" } else { "" }, folder_glyph(stage as f32 / FOLDER_STAGES as f32))).collect()
}

/// `icon` as an SVG document, for use outside Secant.
fn svg(icon: &Icon) -> String {
    use secant::vector::{Draw, Seg};
    let [x, y, w, h] = icon.view();
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {w} {h}\">");
    for shape in icon.shapes() {
        let d: String = shape
            .segs
            .iter()
            .map(|seg| match seg {
                Seg::Move([x, y]) => format!("M{x:.2} {y:.2}"),
                Seg::Line([x, y]) => format!("L{x:.2} {y:.2}"),
                Seg::Quad([a, b], [x, y]) => format!("Q{a:.2} {b:.2} {x:.2} {y:.2}"),
                Seg::Cubic([a, b], [c, d], [x, y]) => format!("C{a:.2} {b:.2} {c:.2} {d:.2} {x:.2} {y:.2}"),
                Seg::Close => "Z".to_string(),
            })
            .collect();
        out += &match shape.draw {
            Draw::Fill { .. } => format!("<path d=\"{d}\" fill=\"currentColor\"/>"),
            Draw::Stroke { width, .. } => format!("<path d=\"{d}\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"{width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"),
        };
    }
    out + "</svg>\n"
}

/// What each of the browser's commands wears in the command bar.
fn actions() -> Vec<(&'static str, Glyph)> {
    vec![
        ("New Space", Glyph::SpaceNew),
        ("Toggle Sidebar", Glyph::Sidebar),
        ("Copy Current URL", Glyph::Link),
        ("Show History", Glyph::History),
        ("Downloads", Glyph::Library),
        ("Next Tab", Glyph::TabNext),
        ("Previous Tab", Glyph::TabPrevious),
        ("Reopen Closed Tab", Glyph::Undo),
        ("Save Tab to Space", Glyph::BookmarkAdd),
        ("Close Tab", Glyph::Close),
        ("Find in Page", Glyph::Search),
        ("Reload Page", Glyph::Reload),
        ("Print", Glyph::Printer),
        ("New Window", Glyph::WindowNew),
        ("Zoom In", Glyph::ZoomIn),
        ("Zoom Out", Glyph::ZoomOut),
        ("Actual Size", Glyph::ZoomActual),
        ("Developer Tools", Glyph::Code),
        ("Picture in Picture", Glyph::PictureInPicture),
        ("Settings", Glyph::Cog),
        ("About This App", Glyph::Info),
        ("Surface Gallery", Glyph::Grid),
        ("Extensions", Glyph::Puzzle),
        ("Play with WebKit", Glyph::Compass),
        ("Add Split View", Glyph::Split),
        ("Separate Split", Glyph::SplitApart),
        ("Swap Split Sides", Glyph::Swap),
        ("Focus Other Pane", Glyph::SplitFocus),
        ("Reset Split to Equal Widths", Glyph::SplitEqual),
    ]
}

/// Sync and account icons beside their neighbours in chrome.
fn sync_icons() -> Vec<(&'static str, Icon)> {
    vec![
        ("Lock", glyph(Glyph::Lock)),
        ("Key", glyph(Glyph::Key)),
        ("Fingerprint", glyph(Glyph::Fingerprint)),
        ("Search", glyph(Glyph::Search)),
        ("Recovery", glyph(Glyph::Recovery)),
        ("KeyRenew", glyph(Glyph::KeyRenew)),
        ("Link", glyph(Glyph::Link)),
        ("History", glyph(Glyph::History)),
        ("SignOut", glyph(Glyph::SignOut)),
        ("Laptop", glyph(Glyph::Laptop)),
        ("Split", glyph(Glyph::Split)),
        ("Mail", glyph(Glyph::Mail)),
        ("CreditCard", glyph(Glyph::CreditCard)),
        ("Sliders", glyph(Glyph::Sliders)),
        ("UserRound", glyph(Glyph::UserRound)),
        ("Contact", glyph(Glyph::Contact)),
        ("Home", glyph(Glyph::Home)),
        ("Words", glyph(Glyph::Words)),
        ("Bank", glyph(Glyph::Bank)),
        ("Trash", glyph(Glyph::Trash)),
        ("Eye", glyph(Glyph::Eye)),
        ("EyeOff", glyph(Glyph::EyeOff)),
        ("Cog", glyph(Glyph::Cog)),
        ("Space", glyph(Glyph::Space)),
        ("SpaceNew", glyph(Glyph::SpaceNew)),
    ]
}

/// The sync menu and account actions on the left, kinds of data on the right.
fn sync_rows(dark: bool) -> El {
    let back = if dark { Paint::rgb8(26, 27, 34) } else { Paint::rgb8(248, 248, 250) };
    let entry = |label: &'static str, which: Glyph| {
        row()
            .fill_width()
            .height(46.0)
            .gap(12.0)
            .align(Align::Center)
            .child(icon(&glyph(which)).size(17.0, 17.0).ink(Ink::Quiet).decorative())
            .child(text(label).font_size(14.0).ink(Ink::Primary).grow())
            .child(icon(&glyph(Glyph::ChevronRight)).size(13.0, 13.0).ink(Ink::Faint).decorative())
    };
    row().fill_width().fill_height().fill(back).children([
        column().grow().basis(0.0).padding_xy(20.0, 12.0).children([
            entry("Passwords, payments and cookies", Glyph::Key),
            entry("Devices and open tabs", Glyph::Laptop),
            entry("Bring back earlier data", Glyph::History),
            entry("Password and account", Glyph::Lock),
            entry("Sign out", Glyph::SignOut),
            entry("Change email address", Glyph::Mail),
            entry("New recovery key", Glyph::Recovery),
            entry("New encryption key", Glyph::KeyRenew),
            entry("Erase account", Glyph::Trash),
        ]),
        column().grow().basis(0.0).padding_xy(20.0, 12.0).children([
            entry("Spaces", Glyph::Space),
            entry("Bookmarks, folders and saved tabs", Glyph::Bookmark),
            entry("Saved passwords", Glyph::Key),
            entry("Addresses", Glyph::Home),
            entry("Contact suggestions", Glyph::Contact),
            entry("Dictionary words", Glyph::Words),
            entry("Payment cards", Glyph::CreditCard),
            entry("Bank accounts", Glyph::Bank),
            entry("Cookies", Glyph::Cookie),
        ]),
    ])
}

fn sheet(set: Vec<(&'static str, Icon)>, dark: bool) -> (impl Fn(&mut Cx) -> El, f32, f32) {
    let cell = 62.0;
    let (w, h) = (24.0 + cell * set.len() as f32, 24.0 + 14.0 + 30.0 * 4.0 + 64.0);
    let view = move |_: &mut Cx| {
        let back = if dark { Paint::black(1.0) } else { Paint::white(1.0) };
        let names = row().children(set.iter().map(|(name, _)| row().width(cell).child(text(*name).font_size(8.0).ink(Ink::Quiet))));
        let rows = SIZES.map(|size| {
            row().height(if size > 20.0 { 64.0 } else { 30.0 }).align(Align::Center).children(
                set.iter().map(|(_, shape)| row().width(cell).child(icon(shape).size(size, size).ink(Ink::Primary).opacity(0.86).decorative())),
            )
        });
        column().fill_width().fill_height().fill(back).padding_xy(12.0, 12.0).child(names).children(rows)
    };
    (view, w, h)
}

#[test]
#[ignore = "writes PNGs to look at"]
fn icon_contact_sheets() {
    let dir = std::env::var("SECANT_ICON_SHEET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../out/kit/icons"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut gpu = Headless::new().expect("a GPU");
    let svgs = dir.join("svg");
    std::fs::create_dir_all(&svgs).unwrap();
    for stage in 0..=FOLDER_STAGES {
        std::fs::write(svgs.join(format!("folder-{stage:02}.svg")), svg(&folder_glyph(stage as f32 / FOLDER_STAGES as f32))).unwrap();
    }
    for (name, shape) in current() {
        std::fs::write(svgs.join(format!("{name}.svg")), svg(&shape)).unwrap();
    }
    for (appearance, tone) in [(Appearance::Dark, "dark"), (Appearance::Light, "light")] {
        let dark = appearance == Appearance::Dark;
        let spec = PALETTES[0].spec(appearance);
        let action_glyphs = || actions().into_iter().map(|(name, which)| (name.split(' ').next_back().unwrap(), glyph(which))).collect::<Vec<_>>();
        for (name, set) in [("current", current()), ("sync", sync_icons()), ("folder-stages", folder_stages()), ("actions-a", action_glyphs()[..15].to_vec()), ("actions-b", action_glyphs()[15..].to_vec())] {
            let (view, w, h) = sheet(set, dark);
            let mut ui = Ui::new(spec, view);
            ui.frame(w, h, 0.0);
            ui.frame(w, h, DT);
            let path = dir.join(format!("{name}-{tone}.png"));
            gpu.render(ui.scene(), w, h, 2.0).unwrap().write_png(&path).unwrap();
            println!("{}", path.display());
        }
        // Nine 46-point rows with 12 points above and below.
        let (w, h) = (744.0, 9.0 * 46.0 + 24.0);
        let mut ui = Ui::new(spec, move |_| sync_rows(dark));
        ui.frame(w, h, 0.0);
        ui.frame(w, h, DT);
        let path = dir.join(format!("sync-rows-{tone}.png"));
        gpu.render(ui.scene(), w, h, 2.0).unwrap().write_png(&path).unwrap();
        println!("{}", path.display());
        // The command bar wearing them, seven rows a page.
        for (half, rows) in actions().chunks(7).enumerate() {
            let rows = rows.to_vec();
            let mut ui = Ui::new(spec, move |cx| {
                let q = cx.state("q", String::new);
                let mut bar = command_bar(cx, q).window_width(700.0);
                for (i, (title, which)) in rows.iter().enumerate() {
                    bar = bar.row(command_row(cx, CommandKind::Action, *title).glyph(*which).key(format!("row-{i}")));
                }
                let back = if dark { Paint::black(1.0) } else { Paint::white(1.0) };
                stack().fill_width().fill_height().fill(back).child(El::from(bar))
            });
            ui.settle(700.0, 520.0, DT, 60);
            let path = dir.join(format!("command-bar-{tone}-{half}.png"));
            gpu.render(ui.scene(), 700.0, 520.0, 2.0).unwrap().write_png(&path).unwrap();
            println!("{}", path.display());
        }
        // The Library tray as the rail draws it, at rest and under the
        // pointer, at the rail's own size and enlarged.
        for hovered in [false, true] {
            let mut ui = Ui::new(spec, move |cx| {
                let seed = cx.theme().seed();
                let rail = space_rail(cx, "rail", 220.0).dock_capsule(true).space("Home", SpaceIcon::Phosphor("house".into()), seed).active(0).on_downloads(|_| {}).on_add(|_| {}).build(cx);
                let back = if dark { Paint::black(1.0) } else { Paint::white(1.0) };
                column().width(220.0).fill_height().fill(back).padding_xy(0.0, 12.0).child(rail)
            });
            ui.frame(220.0, 64.0, 0.0);
            ui.frame(220.0, 64.0, DT);
            let (x, y) = ui.find_label("Downloads").unwrap();
            if hovered {
                ui.input(Input::PointerMove { x, y });
            }
            // Every third frame of the way there, enlarged, then of the
            // way back: the choreography as a strip.
            if hovered {
                for way in ["in", "out"] {
                    if way == "out" {
                        ui.settle(220.0, 64.0, DT, 240);
                        ui.input(Input::PointerMove { x: 200.0, y: 60.0 });
                    }
                    for frame in 0..36 {
                        ui.frame(220.0, 64.0, DT);
                        if frame % 3 == 0 {
                            let path = dir.join(format!("strip-{tone}-{way}-{:02}.png", frame / 3));
                            gpu.render(ui.scene(), 44.0, 52.0, 6.0).unwrap().write_png(&path).unwrap();
                        }
                    }
                }
                ui.input(Input::PointerMove { x, y });
            }
            ui.settle(220.0, 64.0, DT, 240);
            let state = if hovered { "hover" } else { "rest" };
            for (scale, zoom) in [(2.0, "2x"), (8.0, "8x")] {
                let path = dir.join(format!("rail-{state}-{tone}-{zoom}.png"));
                gpu.render(ui.scene(), 64.0, 64.0, scale).unwrap().write_png(&path).unwrap();
                println!("{}", path.display());
            }
        }
    }
}
