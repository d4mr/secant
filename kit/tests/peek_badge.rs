//! The badge a favorite wears while a Peek is open over its page: the peeked
//! page's icon on the tile's own, on every tile a sidebar can hold.

use secant::prelude::*;
use secant_kit::chrome::*;

const DT: f32 = 1.0 / 60.0;
const RED: [u8; 4] = [0xe0, 0x20, 0x30, 0xff];
const GREEN: [u8; 4] = [0x10, 0xb0, 0x40, 0xff];

fn flat(color: [u8; 4]) -> Bitmap {
    Bitmap::from_rgba(24, 24, color.repeat(24 * 24)).unwrap()
}

fn rect(ui: &Ui, key: &str) -> [f32; 4] {
    ui.rect_of_key(key).unwrap_or_else(|| panic!("{key} is laid out"))
}

fn centre(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

fn is(pixel: [u8; 4], color: [u8; 4]) -> bool {
    pixel.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 12)
}

/// A grid of `columns` tiles in `width`; the first is the one looked at.
fn grid(spec: ThemeSpec, width: f32, columns: usize, tile: impl Fn(&mut Cx) -> FavoriteTile + 'static) -> Ui {
    let mut ui = Ui::new(spec, move |cx| {
        let mut grid = favorites(cx).width(width).columns(columns).tile(tile(cx).key("anchor"));
        for i in 1..columns {
            grid = grid.tile(favorite(cx, format!("Other {i}")));
        }
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).child(grid)
    });
    ui.settle(width + 20.0, 64.0, DT, 60);
    ui
}

/// The peeked page's icon is painted over the tile's, clear of the tile's
/// edge and of the speaker beside it, at every width and in every state; and
/// the tile's own colors stay its own icon's.
#[test]
fn the_badge_sits_on_the_icon_and_clear_of_everything_else() {
    for (palette, appearance) in [(0, Appearance::Dark), (4, Appearance::Light), (3, Appearance::Dark)] {
        let spec = PALETTES[palette].spec(appearance);
        for (width, columns) in [(116.0, 2), (170.0, 3), (186.0, 3), (320.0, 2)] {
            for selected in [false, true] {
                let what = format!("{appearance:?}, {width} in {columns}, selected {selected}");
                let mut ui = grid(spec, width, columns, move |cx| {
                    favorite(cx, "Anchor").icon(&flat(GREEN)).selected(selected).audio(Audio::Playing).on_audio(|_| {}).in_other_window(true).peek(Some(PeekBadge::Icon(flat(RED))))
                });
                let (tile, badge, sound, other) = (rect(&ui, "anchor"), rect(&ui, "peek"), rect(&ui, "audio"), rect(&ui, "other-window"));
                assert!(badge[1] - tile[1] >= 4.0 && tile[0] + tile[2] - (badge[0] + badge[2]) >= 4.0, "{what}: off the tile's edge: {badge:?} in {tile:?}");
                for (name, part) in [("speaker", sound), ("window mark", other)] {
                    let apart = part[0] >= badge[0] + badge[2] || part[0] + part[2] <= badge[0] || part[1] >= badge[1] + badge[3];
                    assert!(apart, "{what}: the {name} {part:?} meets the badge {badge:?}");
                }
                let image = secant::gpu::snapshot(ui.scene(), width + 20.0, 64.0, 2.0).expect("a GPU");
                let at = |(x, y): (f32, f32)| image.pixel((x * 2.0) as u32, (y * 2.0) as u32);
                assert!(is(at(centre(badge)), RED), "{what}: the peeked page's icon");
                let icon = (tile[0] + tile[2] / 2.0 - 5.0, tile[1] + tile[3] / 2.0 + 5.0);
                assert!(is(at(icon), GREEN), "{what}: the tile's own icon still shows");

                // Hovered, pressed: the badge stays where it is.
                let (x, y) = centre(tile);
                ui.input(Input::PointerMove { x, y });
                ui.settle(width + 20.0, 64.0, DT, 60);
                assert_eq!(rect(&ui, "peek"), badge, "{what}: steady under the pointer");
            }
        }
    }
}

/// The badge never colors its tile: the stroke and wash are the same with a
/// badge of another color as with none.
#[test]
fn the_badge_never_colors_the_tile() {
    let edge = |peek: bool| {
        let ui = grid(PALETTES[0].spec(Appearance::Dark), 186.0, 3, move |cx| {
            favorite(cx, "Anchor").icon(&flat(GREEN)).selected(true).peek(peek.then(|| PeekBadge::Icon(flat(RED))))
        });
        let tile = rect(&ui, "anchor");
        let image = secant::gpu::snapshot(ui.scene(), 206.0, 64.0, 2.0).expect("a GPU");
        let y = ((tile[1] + tile[3] / 2.0) * 2.0) as u32;
        [tile[0] + 0.6, tile[0] + 8.0, tile[0] + tile[2] - 0.6].map(|x| image.pixel((x * 2.0) as u32, y))
    };
    assert_eq!(edge(true), edge(false));
}

/// What stands in for an icon, and what assistive technology is told.
#[test]
fn a_badge_without_an_icon_still_says_a_peek_is_open() {
    for badge in [PeekBadge::Loading, PeekBadge::Blank] {
        let ui = grid(PALETTES[0].spec(Appearance::Dark), 186.0, 3, move |cx| favorite(cx, "Anchor").peek(Some(badge.clone())));
        assert!(ui.rect_of_key("peek").is_some());
        let tree = secant::a11y::Bridge::new().full(&ui);
        assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("Anchor") && n.description() == Some("Peek open")), "it is said, and the name stays the tab's");
    }
    let ui = grid(PALETTES[0].spec(Appearance::Dark), 186.0, 3, |cx| favorite(cx, "Anchor"));
    assert!(ui.rect_of_key("peek").is_none(), "no Peek, no badge");
}

/// A dragged tile takes its badge along while it is a tile.
#[test]
fn the_badge_goes_with_a_dragged_tile() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let grid = favorites(cx)
            .width(186.0)
            .columns(3)
            .tile(favorite(cx, "Anchor").key("anchor").icon(&flat(GREEN)).drag(0usize).peek(Some(PeekBadge::Icon(flat(RED)))))
            .tile(favorite(cx, "Two").drag(1usize))
            .tile(favorite(cx, "Three").drag(2usize))
            .on_drop::<usize>(|_, _, _| {});
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).child(grid)
    });
    ui.settle(206.0, 64.0, DT, 60);
    let (x, y) = centre(rect(&ui, "anchor"));
    let to = x + 90.0;
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    for step in 1..=30 {
        ui.input(Input::PointerMove { x: x + (to - x) * (step as f32 / 8.0).min(1.0), y });
        ui.frame(206.0, 64.0, DT);
    }
    let image = secant::gpu::snapshot(ui.scene(), 206.0, 64.0, 2.0).expect("a GPU");
    // (The tile it was lifted from stays where it is, with its own.)
    let red: Vec<u32> = (120..412).flat_map(|x| (0..128).map(move |y| (x, y))).filter(|&(x, y)| is(image.pixel(x, y), RED)).map(|(x, _)| x).collect();
    let middle = red.iter().sum::<u32>() as f32 / red.len().max(1) as f32 / 2.0;
    assert!(red.len() > 300, "the peeked page's icon is under the pointer: {} pixels", red.len());
    assert!((middle - (to + 9.0)).abs() < 3.0, "on the icon's corner: {middle} at {to}");
}

/// Every state on one sheet, to look at: `PEEK_BADGE_PNG=<file>`.
#[test]
#[ignore = "writes a PNG; run on demand"]
fn sheet() {
    let path = std::env::var("PEEK_BADGE_PNG").expect("PEEK_BADGE_PNG");
    // Icons with a shape, as a site's are.
    let disc = |fill: [u8; 3], bar: [u8; 3]| {
        let n = 48i32;
        let mut px = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let d = (((x - 24) as f32 + 0.5).powi(2) + ((y - 24) as f32 + 0.5).powi(2)).sqrt();
                let a = ((23.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                let c = if (x - y).abs() < 6 { bar } else { fill };
                px.extend([c[0], c[1], c[2], a]);
            }
        }
        Bitmap::from_rgba(n as u32, n as u32, px).unwrap()
    };
    let site = disc([0x58, 0x65, 0xf2], [255, 255, 255]);
    let dark_site = disc([0x18, 0x18, 0x1a], [255, 255, 255]);
    let page = disc([0xf2, 0x7a, 0x1a], [255, 240, 210]);
    let pale = disc([0xf4, 0xf4, 0xf4], [0x30, 0x30, 0x30]);
    let mut sheets = Vec::new();
    for (palette, appearance) in [(0, Appearance::Dark), (3, Appearance::Dark), (0, Appearance::Light), (4, Appearance::Light)] {
        let (site, dark_site, page, pale) = (site.clone(), dark_site.clone(), page.clone(), pale.clone());
        let mut ui = Ui::new(PALETTES[palette].spec(appearance), move |cx| {
            let icon = |b: &Bitmap| Some(PeekBadge::Icon(b.clone()));
            let wide = favorites(cx).width(250.0).columns(4)
                .tile(favorite(cx, "rest").icon(&site).peek(icon(&page)))
                .tile(favorite(cx, "active").icon(&site).selected(true).peek(icon(&page)))
                .tile(favorite(cx, "none").icon(&site))
                .tile(favorite(cx, "pale").icon(&dark_site).peek(icon(&pale)))
                .tile(favorite(cx, "loading").icon(&site).peek(Some(PeekBadge::Loading)))
                .tile(favorite(cx, "blank").icon(&site).selected(true).peek(Some(PeekBadge::Blank)))
                .tile(favorite(cx, "globe").peek(icon(&site)))
                .tile(favorite(cx, "dark").icon(&pale).selected(true).peek(icon(&dark_site)));
            let narrow = favorites(cx).width(178.0).columns(3)
                .tile(favorite(cx, "n1").icon(&site).selected(true).audio(Audio::Playing).on_audio(|_| {}).peek(icon(&page)))
                .tile(favorite(cx, "n2").icon(&site).audio(Audio::Muted).on_audio(|_| {}).in_other_window(true).peek(icon(&page)))
                .tile(favorite(cx, "n3").icon(&site).in_other_window(true).peek(icon(&pale)));
            column().fill_width().fill_height().fill(Tok::Surface).padding(12.0).gap(14.0).child(wide).child(narrow)
        });
        ui.settle(274.0, 190.0, DT, 20);
        sheets.push(secant::gpu::snapshot(ui.scene(), 274.0, 190.0, 4.0).expect("a GPU"));
    }
    for (i, sheet) in sheets.iter().enumerate() {
        sheet.write_png(path.replace(".png", &format!("-{i}.png"))).unwrap();
    }
}
