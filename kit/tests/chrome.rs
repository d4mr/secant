//! The browser chrome: every part in every palette, light and dark, builds
//! cleanly with legible, solved inks and named controls; and each part's
//! states, keys and callbacks do what its docs say.

use secant_kit::chrome::spacing::ROW_HEIGHT as ROW;
use secant::color::{self, Oklch};
use secant::prelude::*;
use secant_kit::chrome::*;
use secant::serde_json::Value;

#[path = "../examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

const DT: f32 = 1.0 / 60.0;

fn nodes(ui: &Ui) -> Vec<Value> {
    ui.tree_json()["nodes"].as_array().unwrap().clone()
}

fn node(ui: &Ui, label: &str) -> Value {
    nodes(ui).into_iter().find(|n| n["label"] == label).unwrap_or_else(|| panic!("no node labelled {label:?}"))
}

fn hex_l(hex: &str) -> f32 {
    let v = u32::from_str_radix(hex.trim_start_matches('#').get(0..6).unwrap(), 16).unwrap();
    Oklch::from_srgb((v >> 16) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0).l
}

fn click(ui: &mut Ui, label: &str, w: f32, h: f32) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("{label:?} is on screen"));
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(w, h, DT);
    ui.frame(w, h, DT);
}

fn key(ui: &mut Ui, key: Key, shift: bool, w: f32, h: f32) {
    let modifiers = Modifiers { shift, ..Modifiers::NONE };
    ui.input(Input::KeyDown { key, modifiers, repeat: false });
    ui.frame(w, h, DT);
    ui.frame(w, h, DT);
}

fn browser(spec: ThemeSpec) -> Ui {
    let mut ui = Ui::new(spec, view::browser);
    let (lo, hi) = secant_kit::host_band(spec.appearance == Appearance::Dark);
    ui.set_host_backdrop(lo, hi);
    ui.provide(view::Browser::default());
    ui.frame(view::W, view::H, 0.0);
    ui.frame(view::W, view::H, DT);
    ui
}

/// Both pages in every palette and appearance: no diagnostics, every
/// control named, and every visible text's ink reaching at least the
/// quietest role's contrast over the whole band it can sit on.
#[test]
fn every_palette_builds_named_and_legible() {
    for palette in PALETTES {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let spec = palette.spec(appearance);
            let (lo, hi) = secant_kit::host_band(appearance == Appearance::Dark);
            for (page, w, h) in [("browser", view::W, view::H), ("parts", 1700.0, 1000.0)] {
                let mut ui = if page == "browser" { Ui::new(spec, view::browser) } else { Ui::new(spec, view::parts) };
                ui.set_host_backdrop(lo, hi);
                ui.provide(view::Browser::default());
                ui.frame(w, h, 0.0);
                ui.settle(w, h, DT, 240);
                let at = format!("{} {appearance:?} {page}", palette.name);
                assert!(ui.diagnostics().is_empty(), "{at}: {:?}", ui.diagnostics());
                let all = nodes(&ui);
                // Hidden: at no opacity themselves or inside something that is.
                let faded: Vec<String> =
                    all.iter().filter(|n| n["opacity"].as_f64().is_some_and(|o| o < 0.99)).map(|n| n["path"].as_str().unwrap().to_string()).collect();
                let hidden = |path: &str| faded.iter().any(|f| path == f || path.starts_with(&format!("{f}/")));
                let mut texts = 0;
                for n in &all {
                    let path = n["path"].as_str().unwrap();
                    if n["focusable"] == true || n["pressable"] == true {
                        assert!(n["label"].as_str().is_some_and(|l| !l.is_empty()), "{at}: {path} can be pressed but has no name");
                        assert!(n["role"].is_string(), "{at}: {path} can be pressed but has no role");
                    }
                    let (Some(ink), Some(band)) = (n["ink"].as_str(), n["under"].as_array()) else { continue };
                    if hidden(path) || n["text"].as_str().is_none_or(|t| t.trim().is_empty()) {
                        continue;
                    }
                    // An emoji (a space's icon) is drawn in its own colours,
                    // not in the ink.
                    if n["text"].as_str().is_some_and(|t| !t.chars().any(char::is_alphanumeric)) {
                        continue;
                    }
                    let (blo, bhi) = (band[0].as_f64().unwrap() as f32, band[1].as_f64().unwrap() as f32);
                    let lc = color::lc_over_range(hex_l(ink), blo, bhi);
                    // The tree rounds the ink to 8-bit hex and the band to
                    // two places: worth up to about 1.5 Lc either way.
                    assert!(lc + 1.5 >= color::LC_QUIET, "{at}: {path} ({:?}) reaches Lc {lc:.1} over L {blo:.2}..{bhi:.2}", n["text"]);
                    texts += 1;
                }
                let words = all.iter().filter(|n| n["text"].as_str().is_some_and(|t| !t.trim().is_empty())).count();
                assert!(texts > 20 && texts * 2 > words, "{at}: the check saw the page's words ({texts} of {words})");
            }
        }
    }
}

/// The chrome never picks an ink: every text and icon names a role that
/// core solves. A literal ink in the source would get past the legibility
/// sweep on the themes it happens to suit.
#[test]
fn chrome_names_ink_roles_and_never_literal_inks() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/chrome");
    let mut files = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        for (i, line) in source.lines().enumerate() {
            assert!(!line.contains(".ink(Paint"), "{}:{}: a literal ink: {line}", path.display(), i + 1);
        }
        files += 1;
    }
    assert!(files >= 8, "read the chrome's sources ({files})");
}

/// The favorites' washes, in pixels: over a known opaque surface, a
/// favorite tile is white at 10% and a selected one at 22.5%.
#[test]
fn favorite_tiles_wash_the_frame() {
    let spec = PALETTES[0].spec(Appearance::Dark);
    let mut ui = Ui::new(spec, |cx| {
        column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).child(
            favorites(cx).width(200.0).columns(2).tile(favorite(cx, "Rest")).tile(favorite(cx, "On").selected(true)),
        )
    });
    ui.frame(240.0, 80.0, 0.0);
    let image = secant::gpu::snapshot(ui.scene(), 240.0, 80.0, 1.0).expect("a GPU");
    let surface = image.pixel(3, 3);
    let check = |label: &str, alpha: f32| {
        let (x, y) = ui.find_label(label).unwrap();
        // Left of the icon, inside the rim.
        let p = image.pixel((x - 30.0) as u32, y as u32);
        for c in 0..3 {
            let want = surface[c] as f32 + (255.0 - surface[c] as f32) * alpha;
            assert!((p[c] as f32 - want).abs() <= 3.0, "{label}: channel {c} is {} (want {want:.0} for white at {alpha})", p[c]);
        }
    };
    check("Rest", 0.10);
    check("On", 0.225);
}

/// The favicon's colors on the selected tile, in pixels: its stroke
/// runs from the icon's first color at the left edge to its last at the
/// right, its plate is the faintest wash of the main color, and a tile
/// that is not selected wears none of it. A colorless icon's stroke is the
/// accent.
#[test]
fn the_selected_favorite_wears_its_icon_colors() {
    let red_blue = Bitmap::from_rgba(3, 1, vec![0xea, 0x43, 0x35, 0xff, 0xea, 0x43, 0x35, 0xff, 0x42, 0x85, 0xf4, 0xff]).unwrap();
    let gray = Bitmap::from_rgba(1, 1, vec![0x80, 0x80, 0x80, 0xff]).unwrap();
    for (palette, appearance) in [(0, Appearance::Dark), (4, Appearance::Light)] {
        let spec = PALETTES[palette].spec(appearance);
        let accent = secant::theme::Theme::resolve(spec).accent;
        let (icon, plain) = (red_blue.clone(), gray.clone());
        let mut ui = Ui::new(spec, move |cx| {
            column().fill_width().fill_height().fill(Tok::Surface).padding(10.0).child(
                favorites(cx)
                    .width(320.0)
                    .columns(3)
                    .tile(favorite(cx, "On").icon(&icon).selected(true))
                    .tile(favorite(cx, "Off").icon(&icon))
                    .tile(favorite(cx, "Gray").icon(&plain).selected(true)),
            )
        });
        ui.frame(340.0, 70.0, 0.0);
        let image = secant::gpu::snapshot(ui.scene(), 340.0, 70.0, 2.0).expect("a GPU");
        let at = |x: f32, y: f32| {
            let p = image.pixel((x * 2.0) as u32, (y * 2.0) as u32);
            Oklch::from_srgb(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0)
        };
        let rect = |label: &str| ui.rect_of(ui.tree_json()["nodes"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap()["path"].as_str().unwrap()).unwrap();
        let hue_near = |c: Oklch, hue: f32, what: &str| {
            let d = (c.h_deg - hue).rem_euclid(360.0);
            assert!(d.min(360.0 - d) < 25.0 && c.c > 0.04, "{appearance:?}: {what} is {c:?}, not hue {hue}");
        };
        let on = rect("On");
        let mid = on[1] + on[3] / 2.0;
        // The stroke's middle, half a point in from each side.
        hue_near(at(on[0] + 0.6, mid), 28.0, "the left edge");
        hue_near(at(on[0] + on[2] - 0.6, mid), 264.0, "the right edge");
        let plate = at(on[0] + 12.0, mid);
        assert!(plate.c < 0.03, "{appearance:?}: the plate is a faint wash: {plate:?}");
        let off = rect("Off");
        let edge = at(off[0] + 0.6, off[1] + off[3] / 2.0);
        assert!(edge.c < 0.03, "{appearance:?}: a tile not selected has no colored stroke: {edge:?}");
        let gray_tile = rect("Gray");
        let ring = at(gray_tile[0] + 0.6, gray_tile[1] + gray_tile[3] / 2.0);
        let (a, b) = (ring.to_oklab(), accent.to_oklab());
        let distance = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt();
        assert!(distance < 0.04, "{appearance:?}: a colorless icon's stroke is the accent {accent:?}, got {ring:?}");
    }
}

/// Press, hold and move from `from` to `to` in steps, then let go.
fn drag(ui: &mut Ui, from: (f32, f32), to: (f32, f32), w: f32, h: f32) {
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(w, h, DT);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        ui.input(Input::PointerMove { x: from.0 + (to.0 - from.0) * t, y: from.1 + (to.1 - from.1) * t });
        ui.frame(w, h, DT);
    }
    ui.input(Input::PointerUp { x: to.0, y: to.1 });
    ui.frame(w, h, DT);
    // Let rows that moved arrive before anyone looks for them.
    ui.settle(w, h, DT, 120);
}

/// Drag from `from` onto the element labelled `label`, aiming each frame
/// at where it is now (rooms open and move it), and holding there until it
/// stops, as a hand would.
fn drag_onto(ui: &mut Ui, from: (f32, f32), label: &str, w: f32, h: f32) {
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(w, h, DT);
    let mut at = from;
    for i in 1..=60 {
        let to = ui.find_label(label).unwrap_or_else(|| panic!("{label:?} on screen"));
        let t = (i as f32 / 8.0).min(1.0);
        at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.frame(w, h, DT);
    }
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(w, h, DT);
    ui.settle(w, h, DT, 120);
}

/// Favorites move by dragging: a tile dropped on another's slot lands
/// there; empty slots fill out the grid and take drops but never start
/// one.
#[test]
fn favorites_move_by_dragging_and_empty_slots_stay_put() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let calendar = ui.find_label("Calendar").unwrap();
    let post = ui.find_label("Post").unwrap();
    drag(&mut ui, calendar, (post.0 + 10.0, post.1), view::W, view::H);
    let order = ui.read::<view::Browser>().favorites.clone();
    assert_eq!(order[..7], [1, 2, 3, 4, 5, 6, 0], "Calendar moved to Post's slot");

    // Empty slots: there, decorative, and a drag from one moves nothing.
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column().padding(10.0).child(
            favorites(cx)
                .tile(favorite(cx, "One").drag(0usize))
                .tile(favorite(cx, "Two").drag(1usize))
                .slots(8)
                .on_drop::<usize>(|act, from, slot| act.update::<Moved>(|m| m.0 = Some((from, slot)))),
        )
    });
    ui.provide(Moved(None));
    ui.frame(400.0, 200.0, 0.0);
    let empties: Vec<String> =
        nodes(&ui).iter().filter_map(|n| n["path"].as_str().filter(|p| p.contains("empty-")).map(str::to_string)).collect();
    assert_eq!(empties.len(), 6, "six empty slots after two tiles");
    let slot = ui.rect_of(&empties[3]).unwrap();
    let empty = (slot[0] + slot[2] / 2.0, slot[1] + slot[3] / 2.0);
    let one = ui.find_label("One").unwrap();
    drag(&mut ui, empty, one, 400.0, 200.0);
    assert_eq!(ui.read::<Moved>().0, None, "a drag from an empty slot carries nothing");
    // A tile dropped on an empty slot reports that slot.
    let two = ui.find_label("Two").unwrap();
    drag(&mut ui, two, empty, 400.0, 200.0);
    assert_eq!(ui.read::<Moved>().0, Some((1, 5)), "Two dropped on the sixth slot");
}

#[derive(Clone, Default)]
struct Moved(Option<(usize, usize)>);

/// The node labelled `label` in role `role` (labels repeat across parts:
/// the space pill and its dot, the top bar's Reload and the menu's).
fn node_as(ui: &Ui, label: &str, role: &str) -> Value {
    nodes(ui).into_iter().find(|n| n["label"] == label && n["role"] == role).unwrap_or_else(|| panic!("no {role} labelled {label:?}"))
}

#[test]
fn multi_selected_tab_rows_have_their_own_plate() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column().width(200.0)
            .child(tab_row(cx, "Plain"))
            .child(tab_row(cx, "Active").selected(true))
            .child(tab_row(cx, "Multi-selected").multi_selected(true))
    });
    ui.settle(200.0, 160.0, DT, 60);
    let plain = node_as(&ui, "Plain", "tab");
    let active = node_as(&ui, "Active", "tab");
    let selected = node_as(&ui, "Multi-selected", "tab");
    assert_eq!(plain["selected"], false);
    assert_eq!(selected["selected"], true);
    assert!(plain["fill"].is_null());
    assert!(selected["fill"].is_string());
    assert_ne!(selected["fill"], active["fill"]);
}

/// A tab row: its control hidden at rest and shown on hover (always on the
/// selected tab), named from its title; loading and audio are said to
/// assistive technology; a long title fades instead of ending in an
/// ellipsis; the speaker mutes.
#[test]
fn tab_rows_show_their_states() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let opacity = |ui: &Ui, label: &str| {
        let close = node(ui, label);
        let path = close["path"].as_str().unwrap();
        let holder = path.rsplit_once('/').unwrap().0;
        nodes(ui).into_iter().find(|n| n["path"] == holder).unwrap()["opacity"].as_f64().unwrap_or(1.0)
    };
    assert_eq!(opacity(&ui, "Close Release notes"), 1.0, "the selected tab's close shows");
    assert_eq!(opacity(&ui, "Close Late night radio, live"), 0.0, "another's is hidden");
    let (x, y) = ui.find_label("Late night radio, live").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.settle(view::W, view::H, DT, 60);
    assert_eq!(opacity(&ui, "Close Late night radio, live"), 1.0, "and shows on hover");
    let secant = "Secant \u{00B7} a line that cuts a circle";
    assert_eq!(node_as(&ui, secant, "tab")["label"], secant);
    assert!(node(&ui, &format!("Unload {secant}"))["role"] == "button", "a loaded saved tab unloads");
    assert_eq!(node(&ui, "Remove Field notes")["role"], "button", "an unloaded one is removed");
    assert!(nodes(&ui).iter().all(|n| n["label"] != format!("Close {secant}")), "a saved tab has no close");
    assert!(nodes(&ui).iter().any(|n| n["path"].as_str().unwrap().contains("favicon") && n["role"] == "progressbar"), "a loading tab spins");
    // The long title is whole (no ellipsis) and drawn fading.
    let long = "A title long enough that it has to fade out at the end of its row";
    assert!(nodes(&ui).iter().any(|n| n["text"] == long), "the title is not cut with an ellipsis");
    let faded = ui.scene().prims.iter().filter(|p| matches!(p, secant::scene::Prim::Text(t) if t.fade.is_some())).count();
    assert!(faded >= 2, "long titles fade ({faded})");
    let (x, y) = ui.find_label("Late night radio, live").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.settle(view::W, view::H, DT, 60);
    click(&mut ui, "Mute Late night radio, live", view::W, view::H);
    assert_eq!(ui.read::<view::Browser>().today[1].audio, Audio::Muted);
    assert!(ui.find_label("Unmute Late night radio, live").is_some(), "the button now unmutes");
    // The saved tab's controls: unload, then remove once unloaded.
    let (x, y) = ui.find_label(secant).unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.settle(view::W, view::H, DT, 60);
    click(&mut ui, &format!("Unload {secant}"), view::W, view::H);
    assert!(!ui.read::<view::Browser>().saved[0].loaded, "Unload calls back");
    assert!(node(&ui, &format!("Remove {secant}"))["role"] == "button", "and the control is now Remove");
    click(&mut ui, "Close Release notes", view::W, view::H);
    assert!(ui.read::<view::Browser>().today.iter().all(|t| t.title != "Release notes"), "close calls back");
}

/// A folder toggles from a press and from the arrows; its rows are there
/// only while it is open. With Reduce Motion, they arrive in place and
/// only fade.
#[test]
fn folders_open_and_close_and_respect_reduced_motion() {
    let mut ui = browser(PALETTES[2].spec(Appearance::Light));
    assert_eq!(node(&ui, "Reading")["expanded"], true);
    let inside = "APCA contrast: the readability model behind it all";
    assert!(ui.find_label(inside).is_some());
    click(&mut ui, "Reading", view::W, view::H);
    assert_eq!(node(&ui, "Reading")["expanded"], false);
    ui.settle(view::W, view::H, DT, 120);
    assert!(ui.find_label(inside).is_none(), "a closed folder's rows are gone");
    // The folder is a button out of the Tab walk, with a menu.
    assert_eq!(node(&ui, "Reading")["role"], "button");
    assert!(node(&ui, "Reading")["focusable"].is_null(), "not in the Tab walk");
    let (x, y) = ui.find_label("Reading").unwrap();
    ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(view::W, view::H, DT);
    assert!(matches!(ui.read::<view::Browser>().menu, Some((view::Menu::Folder, ..))), "the folder's menu");
    // Made focusable, Right opens it and Left closes it.
    let mut ui = Ui::new(PALETTES[2].spec(Appearance::Light), |cx| {
        let open = cx.read::<Open>().0;
        column().width(300.0).child(folder_row(cx, "F", open).focusable(true).on_toggle(|act| act.update::<Open>(|o| o.0 = !o.0)))
    });
    ui.provide(Open(false));
    ui.frame(300.0, 100.0, 0.0);
    focus_in(&mut ui, "F", 300.0, 100.0);
    key(&mut ui, Key::Right, false, 300.0, 100.0);
    assert!(ui.read::<Open>().0, "Right opens");
    key(&mut ui, Key::Left, false, 300.0, 100.0);
    assert!(!ui.read::<Open>().0, "Left closes");

    let rows_y = |ui: &Ui| {
        let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/rows")).unwrap();
        let moved = n["transform"].as_array().map_or(0.0, |xf| xf[5].as_f64().unwrap());
        ((n["rect"][1].as_f64().unwrap() + moved) as f32, n["opacity"].as_f64().unwrap_or(1.0))
    };
    for still in [false, true] {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        ui.set_reduced_motion(still);
        ui.update::<view::Browser>(|b| b.folder_open = false);
        ui.settle(view::W, view::H, DT, 120);
        ui.update::<view::Browser>(|b| b.folder_open = true);
        ui.frame(view::W, view::H, DT);
        ui.frame(view::W, view::H, DT);
        let (y, shown) = rows_y(&ui);
        ui.settle(view::W, view::H, DT, 120);
        let (end, _) = rows_y(&ui);
        assert!(shown < 0.95, "the rows fade in either way ({shown})");
        if still {
            assert!((y - end).abs() < 0.01, "with Reduce Motion they arrive in place ({y} vs {end})");
        } else {
            assert!(end - y > 1.0, "otherwise they slide down into place ({y} vs {end})");
        }
    }

    // Hovering a nested row lights the enclosing folder container to show lineage.
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let folder_box = |ui: &Ui| {
        nodes(ui).into_iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/reading"))).unwrap()
    };
    assert!(folder_box(&ui)["fill"].is_null(), "at rest the folder lineage container is clear");
    let (cx, cy) = ui.find_label(inside).unwrap();
    ui.input(Input::PointerMove { x: cx, y: cy });
    ui.settle(view::W, view::H, DT, 60);
    assert!(folder_box(&ui)["fill"].is_string(), "hovering a nested item washes the folder lineage container");

    // A folder mounted without motion (as during a space swipe) never plays an enter fade/slide.
    let mut swipe_ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column().width(240.0).child(folder_row(cx, "SwipeFolder", true).key("sf").child(tab_row(cx, "Child").indent(1)))
    });
    swipe_ui.frame(240.0, 200.0, DT);
    let rows_node = nodes(&swipe_ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/rows")).unwrap();
    let opacity = rows_node["opacity"].as_f64().unwrap_or(1.0);
    let dy = rows_node["transform"].as_array().map_or(0.0, |xf| xf[5].as_f64().unwrap());
    assert!((opacity - 1.0).abs() < 0.01 && dy.abs() < 0.01, "static swipe folder lands still: opacity={opacity} dy={dy}");

    // Closing a folder animates a clipped height drawer so items below glide up
    // in lockstep with zero overlap.
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let full_bottom = {
        let r = ui.rect_of(folder_box(&ui)["path"].as_str().unwrap()).unwrap();
        r[1] + r[3]
    };
    click(&mut ui, "Reading", view::W, view::H);
    for _ in 0..3 {
        ui.frame(view::W, view::H, DT);
    }
    let mid_folder = ui.rect_of(folder_box(&ui)["path"].as_str().unwrap()).unwrap();
    let mid_bottom = mid_folder[1] + mid_folder[3];
    let mid_new_tab = ui.rect_of(node(&ui, "New Tab")["path"].as_str().unwrap()).unwrap();
    assert!(mid_bottom < full_bottom - 1.0, "folder height shrinks during close ({mid_bottom} vs {full_bottom})");
    assert!(mid_new_tab[1] >= mid_bottom - 1.0, "New Tab never overlaps closing folder ({} vs {mid_bottom})", mid_new_tab[1]);
    ui.settle(view::W, view::H, DT, 120);
    assert!(ui.find_label(inside).is_none(), "after close settles, rows unmount cleanly");

    // Dropping a tab onto a closed folder triggers the catch-pulse glow and `+1` badge.
    let from = ui.find_label("Field notes").unwrap();
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(view::W, view::H, DT);
    let mut at = from;
    for i in 1..=20 {
        let r = ui.rect_of(node(&ui, "Reading")["path"].as_str().unwrap()).unwrap();
        let to = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let t = (i as f32 / 8.0).min(1.0);
        at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.frame(view::W, view::H, DT);
    }
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let has_glow = nodes(&ui).iter().any(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/absorb-glow")));
    let has_badge = nodes(&ui).iter().any(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/absorb-badge")));
    assert!(has_glow && has_badge, "closed folder shows catch glow and +1 badge on drop");
    ui.settle(view::W, view::H, DT, 120);
    let badge_after = nodes(&ui).iter().any(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/absorb-badge")));
    assert!(!badge_after, "absorption badge settles cleanly away");
}

/// The section header's action shows on hover and calls back; the space
/// dots are tabs with a menu and a New Space button, and, made focusable,
/// Left and Right move between them.
#[test]
fn section_actions_and_space_dots() {
    let mut ui = browser(PALETTES[1].spec(Appearance::Dark));
    let action = node(&ui, "Clear Today");
    assert_eq!(action["opacity"], 0.0, "hidden until the pointer is on the header");
    let (x, y) = ui.find_label("Today").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.settle(view::W, view::H, DT, 60);
    assert!(node(&ui, "Clear Today")["opacity"].is_null(), "shown on hover");
    click(&mut ui, "Clear Today", view::W, view::H);
    assert!(ui.read::<view::Browser>().today.is_empty(), "Clear calls back");

    assert_eq!(node(&ui, "Spaces")["role"], "tablist");
    assert_eq!(node_as(&ui, "Personal", "tab")["selected"], true);
    let work = ui.rect_of(node_as(&ui, "Work", "tab")["path"].as_str().unwrap()).unwrap();
    let work = (work[0] + work[2] / 2.0, work[1] + work[3] / 2.0);
    ui.input(Input::PointerMove { x: work.0, y: work.1 });
    ui.input(Input::PointerDown { x: work.0, y: work.1 });
    ui.input(Input::PointerUp { x: work.0, y: work.1 });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().space, 1);
    assert_eq!(node_as(&ui, "Work", "tab")["selected"], true);
    ui.input(Input::PointerButton { x: work.0, y: work.1, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.input(Input::PointerButton { x: work.0, y: work.1, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(view::W, view::H, DT);
    assert!(matches!(ui.read::<view::Browser>().menu, Some((view::Menu::Space(1), ..))), "the space's menu");
    ui.update::<view::Browser>(|b| b.menu = None);
    ui.frame(view::W, view::H, DT);
    click(&mut ui, "New Space", view::W, view::H);
    assert_eq!(ui.read::<view::Browser>().log.last().map(String::as_str), Some("new space"));

    // Focusable, the arrows move between spaces.
    let mut ui = Ui::new(PALETTES[1].spec(Appearance::Dark), |cx| {
        let at = cx.read::<Space>().0;
        column().width(300.0).child(space_dots(cx).spaces(["A", "B", "C"]).active(at).focusable(true).on_pick(|act, i| act.update::<Space>(|s| s.0 = i)))
    });
    ui.provide(Space(0));
    ui.frame(300.0, 60.0, 0.0);
    focus_in(&mut ui, "A", 300.0, 60.0);
    key(&mut ui, Key::Right, false, 300.0, 60.0);
    assert_eq!(ui.read::<Space>().0, 1, "Right picks the next space");
    key(&mut ui, Key::Left, false, 300.0, 60.0);
    assert_eq!(ui.read::<Space>().0, 0);
}

#[derive(Clone, Default)]
struct Space(usize);

#[derive(Clone, Default)]
struct Open(bool);

/// Tab until `label` has focus, in a `w` by `h` window.
fn focus_in(ui: &mut Ui, label: &str, w: f32, h: f32) {
    for _ in 0..40 {
        if focused(ui) == label {
            return;
        }
        key(ui, Key::Tab, false, w, h);
    }
    panic!("Tab never reached {label}");
}

/// Downloads is the last Tab stop below the Today tabs in this sidebar.
/// The space switcher and the rows' own buttons stay out of the walk.
#[test]
fn the_sidebar_tab_walk_ends_with_downloads_after_today() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.update::<view::Browser>(|b| b.find = false);
    ui.frame(view::W, view::H, DT);
    let sidebar = node(&ui, "Sidebar")["path"].as_str().unwrap().to_string();
    let mut walk = Vec::new();
    for _ in 0..40 {
        key(&mut ui, Key::Tab, false, view::W, view::H);
        let Some(at) = nodes(&ui).into_iter().find(|n| n["focused"] == true) else { continue };
        let path = at["path"].as_str().unwrap();
        if !path.starts_with(&format!("{sidebar}/")) {
            continue;
        }
        let label = at["label"].as_str().unwrap_or("").to_string();
        // The footer's update notice is the app's, not a chrome part (and
        // keyboard focus opens it, so the walk goes on through its body).
        if ["New Version Available", "Automatic Updates", "Restart and Update"].contains(&label.as_str()) {
            continue;
        }
        if walk.first() == Some(&label) {
            break;
        }
        walk.push(label);
    }
    assert_eq!(
        walk,
        [
            "New Tab",
            "Release notes",
            "Late night radio, live",
            "Loading a page",
            "A title long enough that it has to fade out at the end of its row",
            "Downloads",
        ],
        "the sidebar's Tab walk"
    );
}

/// Today's tabs select as the button goes down; saved tabs and favorites as
/// it comes up over them, and not at all if it comes up elsewhere. Both
/// hear the modifiers held.
#[test]
fn press_timing_and_modifiers() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let button = |ui: &mut Ui, (x, y): (f32, f32), down: bool, modifiers: Modifiers| {
        ui.input(Input::PointerButton { x, y, button: Button::Primary, down, clicks: 1, modifiers });
        ui.frame(view::W, view::H, DT);
    };
    let last = |ui: &mut Ui| ui.read::<view::Browser>().log.last().cloned().unwrap_or_default();

    let radio = ui.find_label("Late night radio, live").unwrap();
    ui.input(Input::PointerMove { x: radio.0, y: radio.1 });
    button(&mut ui, radio, true, Modifiers::NONE);
    assert_eq!(ui.read::<view::Browser>().tab, 5, "a Today tab is selected as the button goes down");
    button(&mut ui, radio, false, Modifiers::NONE);
    assert_eq!(ui.read::<view::Browser>().log.iter().filter(|e| e.starts_with("select 5")).count(), 1, "and once");

    let notes = ui.find_label("Field notes").unwrap();
    ui.input(Input::PointerMove { x: notes.0, y: notes.1 });
    button(&mut ui, notes, true, Modifiers::NONE);
    assert_eq!(ui.read::<view::Browser>().tab, 5, "a saved tab waits for the button to come up");
    button(&mut ui, notes, false, Modifiers::NONE);
    assert_eq!(ui.read::<view::Browser>().tab, 8, "and then selects");

    // Down on it, up elsewhere: nothing.
    let secant = ui.find_label("Secant \u{00B7} a line that cuts a circle").unwrap();
    ui.input(Input::PointerMove { x: secant.0, y: secant.1 });
    button(&mut ui, secant, true, Modifiers::NONE);
    ui.input(Input::PointerMove { x: secant.0, y: secant.1 + 200.0 });
    button(&mut ui, (secant.0, secant.1 + 200.0), false, Modifiers::NONE);
    assert_eq!(ui.read::<view::Browser>().tab, 8, "released elsewhere, the saved tab is not selected");

    // Command-click, both ways. (The drag above may have moved rows: find
    // them again.)
    ui.settle(view::W, view::H, DT, 60);
    let radio = ui.find_label("Late night radio, live").unwrap();
    let notes = ui.find_label("Field notes").unwrap();
    ui.input(Input::PointerMove { x: radio.0, y: radio.1 });
    button(&mut ui, radio, true, Modifiers::CMD);
    button(&mut ui, radio, false, Modifiers::CMD);
    assert_eq!(last(&mut ui), "select 5 cmd");
    ui.input(Input::PointerMove { x: notes.0, y: notes.1 });
    button(&mut ui, notes, true, Modifiers::CMD);
    button(&mut ui, notes, false, Modifiers::CMD);
    assert_eq!(last(&mut ui), "select 8 cmd");
    button(&mut ui, notes, true, Modifiers::NONE);
    button(&mut ui, notes, false, Modifiers::NONE);
    assert_eq!(last(&mut ui), "select 8", "the modifiers are this press's");
}

/// Rows and tiles are drag sources; each section, folder and the
/// favorites report the slot a drop lands on.
#[test]
fn drags_cross_sections_and_report_slots() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let at = |ui: &Ui, label: &str| ui.find_label(label).unwrap_or_else(|| panic!("{label:?} on screen"));
    // A Today tab onto the top half of another: before it.
    let radio = at(&ui, "Late night radio, live");
    let release = at(&ui, "Release notes");
    drag(&mut ui, radio, (release.0, release.1 - 8.0), view::W, view::H);
    let ids = |b: &view::Browser, s: view::Section| -> Vec<u32> { let mut b = b.clone(); b.section(s).iter().map(|t| t.id).collect() };
    assert_eq!(ids(&ui.read::<view::Browser>(), view::Section::Today), [5, 4, 6, 7], "moved before Release notes");
    // A Today tab into the folder, after its first row.
    let release = at(&ui, "Release notes");
    // (The page's heading says the same words: the row is the tab.)
    let oklab = ui.rect_of(node_as(&ui, "Oklab, a perceptual color space", "tab")["path"].as_str().unwrap()).unwrap();
    let oklab = (oklab[0] + oklab[2] / 2.0, oklab[1] + oklab[3] / 2.0);
    drag(&mut ui, release, (oklab.0, oklab.1 + 8.0), view::W, view::H);
    assert_eq!(ids(&ui.read::<view::Browser>(), view::Section::Folder), [2, 4, 3], "into the folder at slot 1");
    // A saved tab onto the folder's own row: into it, at the end.
    // (Rooms open as it travels, moving the folder: aim at where it is.)
    let notes = at(&ui, "Field notes");
    drag_onto(&mut ui, notes, "Reading", view::W, view::H);
    assert_eq!(ids(&ui.read::<view::Browser>(), view::Section::Folder), [2, 4, 3, 8], "dropped on the folder: at its end");
    // A favorite into Today, at its end (the list's own space).
    let news = at(&ui, "News");
    let last = at(&ui, "A title long enough that it has to fade out at the end of its row");
    drag(&mut ui, news, (last.0, last.1 + 22.0), view::W, view::H);
    let b = ui.read::<view::Browser>();
    assert_eq!(b.today.last().map(|t| t.title), Some("News"), "a favorite dropped past Today's last row");
    assert!(!b.favorites.contains(&11));
    // A Today tab onto the favorites' first slot.
    let radio = at(&ui, "Late night radio, live");
    let calendar = at(&ui, "Calendar");
    drag(&mut ui, radio, calendar, view::W, view::H);
    assert_eq!(ui.read::<view::Browser>().favorites[0], 2, "the radio's site is the first favorite");
}

/// The top bar: back and forward disabled unless the app gives them
/// somewhere to go; reload turns into stop while loading.
#[test]
fn top_bar_buttons_follow_the_facts() {
    let view = |cx: &mut Cx| -> El {
        let loading = cx.read::<Loading>().0;
        top_bar(cx).on_back(|_| {}).loading(loading).on_reload(|_| {}).on_stop(|_| {}).address(url_pill(cx, "example.com").secure(true)).into()
    };
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), view);
    ui.frame(800.0, 44.0, 0.0);
    assert!(node(&ui, "Back")["disabled"].is_null());
    assert_eq!(node(&ui, "Forward")["disabled"], true);
    assert!(ui.find_label("Reload").is_some() && ui.find_label("Stop").is_none());
    assert_eq!(node(&ui, "Address")["role"], "textfield");
    ui.provide(Loading(true));
    ui.frame(800.0, 44.0, DT);
    assert!(ui.find_label("Stop").is_some() && ui.find_label("Reload").is_none(), "loading: stop");
}

/// The command bar's field sits inside its panel in every state (no rows,
/// a few, more than fit, typed into); Up, Down and a row press answer not
/// taken, so the host handles them; the results cap at
/// 7 rows and scroll, so the panel never runs
/// past the window and the scrim under it takes a press and closes it.
#[test]
fn command_bar_fits_its_panel_and_leaves_keys_to_the_host() {
    #[derive(Clone, Default)]
    struct Count(usize);
    let (w, h) = (1200.0, 900.0);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let n = cx.read::<Count>().0;
        let q = cx.state("q", String::new);
        let rows = (0..n).map(|i| command_row(cx, CommandKind::History, format!("Result {i}")).detail("example.com"));
        column().width(1200.0).padding_sides([0.0, 96.0, 0.0, 0.0]).align(Align::Center).child(command_bar(cx, q).window_width(1200.0).rows(rows).on_select(|_, _| {}).on_pick(|_, _| {}))
    });
    let rect = |ui: &Ui, end: &str| {
        let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(end)).unwrap_or_else(|| panic!("{end}"));
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()
    };
    let inside = |ui: &Ui, state: &str| {
        let (p, f) = (rect(ui, "/palette"), rect(ui, "/palette-production-input"));
        assert!(
            f[0] >= p[0] - 0.01 && f[1] >= p[1] - 0.01 && f[0] + f[2] <= p[0] + p[2] + 0.01 && f[1] + f[3] <= p[1] + p[3] + 0.01,
            "{state}: the field {f:?} inside the panel {p:?}"
        );
    };
    for (n, state) in [(0usize, "no rows"), (5, "five rows"), (40, "forty rows")] {
        ui.provide(Count(n));
        ui.frame(w, h, 0.0);
        ui.frame(w, h, DT);
        inside(&ui, state);
    }
    // A 1400-wide window, an empty query, no results.
    {
        let mut wide = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
            let q = cx.state("q", String::new);
            column().width(1400.0).padding_sides([0.0, 96.0, 0.0, 0.0]).align(Align::Center).child(command_bar(cx, q).window_width(1400.0).on_pick(|_, _| {}).motion(cx))
        });
        // Every frame of the arrival, the first included: the panel and
        // its field rise together.
        wide.frame(1400.0, 900.0, 0.0);
        for i in 0..30 {
            let (p, f) = (rect(&wide, "/palette"), rect(&wide, "/palette-production-input"));
            assert_eq!(f[1], p[1], "frame {i}: the field at the panel's top ({p:?}, {f:?})");
            inside(&wide, "1400 wide, empty, arriving");
            wide.frame(1400.0, 900.0, DT);
        }
    }
    assert!(ui.focus_key("palette-production-input"));
    ui.input(Input::Commit { text: "a long query that runs on well past the end of the field, on and on".into() });
    ui.frame(w, h, DT);
    inside(&ui, "typed into");
    // Forty rows: the list caps at 7 rows and its padding, and scrolls.
    let list = rect(&ui, "/palette-results");
    assert!(list[3] <= 34.0 * 8.5 + 16.0 + 0.5, "capped ({})", list[3]);
    let results = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/palette-results")).unwrap();
    assert_eq!(results["role"], "scrollarea");
    assert!(results["scroll"]["max"].as_f64().unwrap() > 34.0 * 30.0, "the rest scrolls ({})", results["scroll"]);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    let p = rect(&ui, "/palette");
    assert!(p[1] + p[3] < h, "the panel ends inside the window ({p:?})");
    // Up and Down move the selection and leave the key to the host.
    for key in [Key::Down, Key::Up] {
        assert_eq!(ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false }), Handled::No, "{key:?} is not taken");
        ui.frame(w, h, DT);
    }
    // A row picks on the down: the down taken, the release
    // left to the host.
    let (x, y) = ui.find_label("Result 1").unwrap();
    ui.input(Input::PointerMove { x, y });
    assert_eq!(ui.input(Input::PointerDown { x, y }), Handled::Yes, "a row's down is taken");
    assert_eq!(ui.input(Input::PointerUp { x, y }), Handled::No, "its release is not");

    // The mock in a 900-high window: a press at (700, 800) is on the scrim,
    // and closes the bar.
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.update::<view::Browser>(|b| b.command = true);
    ui.frame(view::W, 900.0, DT);
    ui.frame(view::W, 900.0, DT);
    let p = rect(&ui, "/palette");
    assert!(p[1] + p[3] < 800.0, "the panel ends above (700, 800): {p:?}");
    assert!(ui.interactive_at(700.0, 800.0), "the scrim takes the press");
    ui.input(Input::PointerMove { x: 700.0, y: 800.0 });
    assert_eq!(ui.input(Input::PointerDown { x: 700.0, y: 800.0 }), Handled::Yes, "the scrim's press is taken");
    ui.input(Input::PointerUp { x: 700.0, y: 800.0 });
    ui.frame(view::W, 900.0, DT);
    assert!(!ui.read::<view::Browser>().command, "a press on the scrim closes the bar");
    // A press inside the panel (off its rows) does not.
    ui.update::<view::Browser>(|b| b.command = true);
    ui.frame(view::W, 900.0, DT);
    ui.frame(view::W, 900.0, DT);
    let p = rect(&ui, "/palette");
    let (x, y) = (p[0] + 6.0, p[1] + 25.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, 900.0, DT);
    assert!(ui.read::<view::Browser>().command, "a press in the panel keeps it open");
}

/// A menu press answers the host part by part:
/// Today's rows, the space header and the rail leave it (down and release
/// not taken); saved rows take both; the folder and a pinned top-bar
/// action take the down and leave the release. Each still
/// opens its menu.
#[test]
fn menu_presses_answer_part_by_part() {
    let cases: [(&str, &str, Handled, Handled, &str); 7] = [
        ("Release notes", "/sidebar-body/", Handled::No, Handled::No, "tab"),
        ("Field notes", "/sidebar-body/", Handled::Yes, Handled::Yes, "saved"),
        ("Oklab, a perceptual color space", "/sidebar-body/", Handled::Yes, Handled::Yes, "saved"),
        ("Reading", "/sidebar-body/", Handled::Yes, Handled::No, "folder"),
        ("Personal", "/space-header", Handled::No, Handled::No, "space"),
        ("Work", "/space-rail/", Handled::No, Handled::No, "space"),
        ("Highlighter", "", Handled::Yes, Handled::No, "log"),
    ];
    for (label, within, want_down, want_up, kind) in cases {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        let node = nodes(&ui)
            .into_iter()
            .find(|n| n["label"] == label && n["path"].as_str().unwrap().contains(within) && n["role"] != "text")
            .unwrap_or_else(|| panic!("{label}"));
        let r = ui.rect_of(node["path"].as_str().unwrap()).unwrap();
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        ui.input(Input::PointerMove { x, y });
        let down = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
        let up = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
        ui.frame(view::W, view::H, DT);
        assert_eq!((down, up), (want_down, want_up), "{label}: the menu press's down and release");
        let b = ui.read::<view::Browser>();
        let menu = b.menu.map(|(m, _, _)| m);
        let opened = match (kind, menu) {
            ("tab", Some(view::Menu::Tab { .. })) | ("saved", Some(view::Menu::Saved(_))) | ("folder", Some(view::Menu::Folder)) | ("space", Some(view::Menu::Space(_))) => true,
            ("log", _) => b.log.iter().any(|l| l == "highlighter menu"),
            _ => false,
        };
        assert!(opened, "{label}: its menu opened ({menu:?}, {:?})", b.log);
    }
}

/// A row that leaves its presses to the host (`claims(false)`) still takes
/// a secondary press when it has a menu: the menu is the UI's.
#[test]
fn a_row_that_leaves_presses_still_takes_its_menu_press() {
    #[derive(Clone, Default)]
    struct Log(Vec<&'static str>);
    fn log(act: &mut Act, said: &'static str) {
        act.update::<Log>(|l| l.0.push(said));
    }
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column()
            .width(240.0)
            .child(tab_row(cx, "Saved").key("s").claims(false).on_press(|act, _| log(act, "press s")).on_context_menu(|act, _| log(act, "menu s")))
            .child(folder_row(cx, "Folder", false).key("f").claims(false).on_toggle(|act| log(act, "toggle f")).on_context_menu(|act, _| log(act, "menu f")))
    });
    ui.provide(Log::default());
    ui.frame(300.0, 300.0, 0.0);
    ui.frame(300.0, 300.0, DT);
    for (label, said) in [("Saved", "menu s"), ("Folder", "menu f")] {
        ui.update::<Log>(|l| l.0.clear());
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        let down = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
        ui.frame(300.0, 300.0, DT);
        assert_eq!(down, Handled::Yes, "{label}: the secondary down is taken");
        assert_eq!(ui.read::<Log>().0, [said], "{label}: its menu, once");
        // The primary press still passes through.
        ui.update::<Log>(|l| l.0.clear());
        let down = ui.input(Input::PointerDown { x, y });
        let up = ui.input(Input::PointerUp { x, y });
        ui.frame(300.0, 300.0, DT);
        assert_eq!((down, up), (Handled::No, Handled::No), "{label}: the primary press is left to the host");
    }
    // The host's choice wins over the default, either way.
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column()
            .width(240.0)
            .child(tab_row(cx, "Saved").key("s").menu_press(MenuPress::Through).on_press(|_, _| {}).on_context_menu(|_, _| {}))
            .child(tab_row(cx, "Today").key("t").press_on(PressOn::Down).menu_press(MenuPress::Taken).on_press(|_, _| {}).on_context_menu(|_, _| {}))
    });
    ui.frame(300.0, 300.0, 0.0);
    for (label, want) in [("Saved", Handled::No), ("Today", Handled::Yes)] {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        let down = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
        ui.frame(300.0, 300.0, DT);
        assert_eq!(down, want, "{label}: as the host set it");
    }
    // A folder takes the down and leaves the release however it presses.
    for on in [PressOn::Down, PressOn::Release] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            column().width(240.0).child(folder_row(cx, "Folder", false).key("f").press_on(on).on_toggle(|_| {}).on_context_menu(|_, _| {}))
        });
        ui.frame(300.0, 300.0, 0.0);
        let (x, y) = ui.find_label("Folder").unwrap();
        ui.input(Input::PointerMove { x, y });
        let down = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
        let up = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
        assert_eq!((down, up), (Handled::Yes, Handled::No), "a folder pressing on {on:?}: its menu press");
    }
    // The space dots leave a menu press.
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column().width(240.0).child(El::from(space_dots(cx).spaces(["Personal", "Work"]).on_pick(|_, _| {}).on_context_menu(|_, _, _| {})))
    });
    ui.frame(300.0, 300.0, 0.0);
    let dot = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/space-dot-1")).expect("a dot");
    let r = ui.rect_of(dot["path"].as_str().unwrap()).unwrap();
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    ui.input(Input::PointerMove { x, y });
    let down = ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    assert_eq!(down, Handled::No, "a space dot's menu press is the host's too");
}

#[derive(Clone, Default)]
struct Loading(bool);

/// The command bar: Down and Up select (wrapping), Enter picks the
/// selected row, Escape dismisses, the pointer selects what it is on.
#[test]
fn command_bar_keys_and_pointer() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.update::<view::Browser>(|b| b.command = true);
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    assert!(nodes(&ui).iter().any(|n| n["label"] == "Command bar" && n["role"] == "dialog"));
    // The input is a text field named by its placeholder, with no search
    // group of its own in front of it.
    let input = node(&ui, "Search or enter address");
    assert_eq!(input["role"], "textfield");
    assert!(input["path"].as_str().unwrap().ends_with("/palette-production-input"));
    let bar = format!("{}/", node(&ui, "Command bar")["path"].as_str().unwrap());
    assert!(nodes(&ui).iter().filter(|n| n["path"].as_str().unwrap().starts_with(&bar)).all(|n| n["role"] != "search"), "no extra Search node");
    assert!(nodes(&ui).iter().all(|n| n["label"] != "Command"), "not named Command");
    assert!(ui.focus_key("palette-production-input"));
    ui.frame(view::W, view::H, DT);
    assert_eq!(node(&ui, "oklab vs oklch")["selected"], true);
    let answer = |ui: &mut Ui, key: Key| {
        let a = ui.input(Input::KeyDown { key, modifiers: Modifiers::NONE, repeat: false });
        ui.frame(view::W, view::H, DT);
        ui.frame(view::W, view::H, DT);
        a
    };
    let sel = |ui: &mut Ui| ui.read::<view::Browser>().command_selected;
    answer(&mut ui, Key::Down);
    assert_eq!(sel(&mut ui), Some(2));
    for _ in 0..2 {
        answer(&mut ui, Key::Down);
    }
    assert_eq!(sel(&mut ui), Some(4), "the last row");
    answer(&mut ui, Key::Down);
    assert_eq!(sel(&mut ui), Some(0), "Down from the last row goes round to the first");
    answer(&mut ui, Key::Up);
    assert_eq!(sel(&mut ui), Some(4), "Up from the first row goes round to the last");
    // Keys faster than frames: each moves on from the one before.
    for _ in 0..2 {
        ui.input(Input::KeyDown { key: Key::Up, modifiers: Modifiers::NONE, repeat: false });
    }
    ui.frame(view::W, view::H, DT);
    assert_eq!(sel(&mut ui), Some(2), "two Ups in one frame move two rows");
    // None is armed while the bar still holds the page's own address.
    let none = |ui: &mut Ui| {
        ui.update::<view::Browser>(|b| b.command_selected = None);
        ui.frame(view::W, view::H, DT);
        ui.frame(view::W, view::H, DT);
    };
    none(&mut ui);
    answer(&mut ui, Key::Up);
    assert_eq!(sel(&mut ui), Some(4), "Up with none armed arms the last row");
    none(&mut ui);
    answer(&mut ui, Key::Down);
    assert_eq!(sel(&mut ui), Some(0), "Down with none armed arms the first row");
    none(&mut ui);
    assert!(nodes(&ui).iter().all(|n| n["role"] != "listitem" || n["selected"] != true), "and none looks armed");
    answer(&mut ui, Key::Enter);
    assert_eq!(ui.read::<view::Browser>().log.last().map(String::as_str), Some("pick None"), "Enter with none armed goes to the text");
    ui.update::<view::Browser>(|b| {
        b.command = true;
        b.command_selected = Some(2);
    });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    ui.focus_key("palette-production-input");
    // Typed keys are taken; each edit is reported (the host re-arms).
    // Typed text reaches a field as a commit from the input method (a
    // printable key down is left to the host so its input method can
    // make the text); the text is taken.
    assert_eq!(ui.input(Input::Commit { text: "k".into() }), Handled::Yes, "typed text is taken");
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    assert!(ui.read::<view::Browser>().log.iter().any(|l| l.starts_with("edit ") && l.ends_with('k')), "the edit is reported");
    assert_eq!(sel(&mut ui), Some(0), "and the host re-armed the first row");
    let (x, y) = ui.find_label("Oklab \u{2013} Wikipedia").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    assert_eq!(sel(&mut ui), Some(2), "the pointer selects");
    answer(&mut ui, Key::Enter);
    let b = ui.read::<view::Browser>();
    assert_eq!(b.log.last().map(String::as_str), Some("pick Some(2)"));
    assert!(!b.command, "picking closes it");
    ui.update::<view::Browser>(|b| b.command = true);
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    ui.focus_key("palette-production-input");
    assert_eq!(answer(&mut ui, Key::Escape), Handled::No, "Escape is left to the host");
    assert!(!ui.read::<view::Browser>().command, "and dismisses");
}

/// The context menu (the space's, which has the one submenu):
/// hovering a submenu's item opens it beside; Right opens it and focuses
/// its first item, Left comes back; Up and Down walk the items.
#[test]
fn context_menu_submenus_and_keys() {
    let open = |ui: &mut Ui| {
        ui.update::<view::Browser>(|b| b.menu = Some((view::Menu::Space(0), 400.0, 200.0)));
        ui.frame(view::W, view::H, DT);
        ui.frame(view::W, view::H, DT);
    };
    let mut ui = browser(PALETTES[3].spec(Appearance::Dark));
    open(&mut ui);
    node_as(&ui, "Rename", "menuitem");
    assert!(menu_item(&ui, "Studio").is_none(), "the submenu starts closed");
    let profile = ui.rect_of(node_as(&ui, "Change Profile", "menuitem")["path"].as_str().unwrap()).unwrap();
    let (x, y) = (profile[0] + profile[2] / 2.0, profile[1] + profile[3] / 2.0);
    ui.input(Input::PointerMove { x, y });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let (cx, _) = menu_item(&ui, "Studio").expect("hovering Change Profile opens its submenu");
    assert!(cx > x + 60.0, "beside it, to the right");
    assert_eq!(node_as(&ui, "Change Profile", "menuitem")["expanded"], true);
    // Keys: from Rename, Down three times reaches Change Profile; Right enters it.
    ui.input(Input::PointerMove { x: 5.0, y: 5.0 });
    let mut ui = browser(PALETTES[3].spec(Appearance::Dark));
    open(&mut ui);
    focus_as(&mut ui, "Rename", "menuitem");
    for next in ["Change Icon\u{2026}", "Appearance\u{2026}", "Change Profile"] {
        key(&mut ui, Key::Down, false, view::W, view::H);
        assert_eq!(focused(&ui), next);
    }
    key(&mut ui, Key::Right, false, view::W, view::H);
    assert_eq!(focused(&ui), "Default", "Right enters the submenu");
    key(&mut ui, Key::Left, false, view::W, view::H);
    assert_eq!(focused(&ui), "Change Profile", "Left comes back");
    assert!(menu_item(&ui, "Studio").is_none(), "and closes it");
    for _ in 0..4 {
        key(&mut ui, Key::Up, false, view::W, view::H);
    }
    assert_eq!(focused(&ui), "Delete Space", "Up wraps");
    key(&mut ui, Key::Enter, false, view::W, view::H);
    let b = ui.read::<view::Browser>();
    assert_eq!(b.log.last().map(String::as_str), Some("delete space 0"));
    assert!(b.menu.is_none(), "choosing an item closes the menu");
    open(&mut ui);
    key(&mut ui, Key::Escape, false, view::W, view::H);
    assert!(ui.read::<view::Browser>().menu.is_none(), "Escape dismisses");
    // An item in a submenu closes the whole menu.
    open(&mut ui);
    let profile = ui.rect_of(node_as(&ui, "Change Profile", "menuitem")["path"].as_str().unwrap()).unwrap();
    ui.input(Input::PointerMove { x: profile[0] + profile[2] / 2.0, y: profile[1] + profile[3] / 2.0 });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let (x, y) = menu_item(&ui, "Studio").expect("the submenu");
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    let b = ui.read::<view::Browser>();
    assert_eq!(b.log.last().map(String::as_str), Some("profile Studio"));
    assert!(b.menu.is_none(), "a submenu's item closes the whole menu");
}

/// The one arrow walk: each part's preset, at its ends, with Home and End,
/// and never with a modifier held.
#[test]
fn roving_walks_as_each_part_says() {
    use secant_kit::behave::{Rove, Roving};
    let k = |key| KeyPress::new(key, Modifiers::NONE);
    let m = Roving::MENU;
    assert_eq!(m.rove(&k(Key::Down), 0, 3), Rove::To(1));
    assert_eq!(m.rove(&k(Key::Down), 2, 3), Rove::To(0), "a menu wraps");
    assert_eq!(m.rove(&k(Key::Up), 0, 3), Rove::To(2));
    assert_eq!(m.rove(&k(Key::Right), 0, 3), Rove::Not, "a menu walks Up and Down only");
    assert_eq!(m.rove(&k(Key::Home), 2, 3), Rove::Not);
    assert_eq!(m.rove(&KeyPress::new(Key::Down, Modifiers { shift: true, ..Modifiers::NONE }), 0, 3), Rove::Not, "modified");
    let s = Roving::SEGMENTED;
    assert_eq!(s.rove(&k(Key::Left), 0, 3), Rove::Held, "a segmented control holds at its ends");
    assert_eq!(s.rove(&k(Key::Down), 1, 3), Rove::To(2));
    assert_eq!(s.rove(&k(Key::Up), 1, 3), Rove::To(0));
    assert_eq!(s.rove(&k(Key::End), 0, 3), Rove::To(2));
    assert_eq!(s.rove(&k(Key::Home), 0, 3), Rove::Held);
    let t = Roving::TABS;
    assert_eq!(t.rove(&k(Key::Right), 2, 3), Rove::Not, "the space dots leave the key at their ends");
    assert_eq!(t.rove(&k(Key::Right), 1, 3), Rove::To(2));
    assert_eq!(t.rove(&k(Key::Down), 1, 3), Rove::Not);
    assert_eq!(m.rove(&k(Key::Down), 0, 0), Rove::Not, "nothing to walk");
}

#[test]
fn a_tracking_menu_chooses_once_on_release_from_its_trigger() {
    for tracking in [false, true] {
        let picked = std::rc::Rc::new(std::cell::Cell::new(0));
        let log = picked.clone();
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let count = log.clone();
            let menu = context_menu(cx, "history").item("Previous", move |_| count.set(count.get() + 1));
            column().width(320.).height(200.)
                .child(el().size(80., 30.).on_press(|_| {}))
                .child(El::from(if tracking { menu.track_release() } else { menu }))
        });
        ui.frame(320., 200., DT);
        let [x, y, w, h] = ui.rect_of_key("history-item-0").unwrap();
        let (x, y) = (x + w / 2., y + h / 2.);
        for start in [(10., 10.), (x, y)] {
            ui.input(Input::PointerDown { x: start.0, y: start.1 });
            ui.frame(320., 200., DT);
            ui.input(Input::PointerUp { x, y });
            ui.frame(320., 200., DT);
            assert_eq!(picked.replace(0), i32::from(tracking || start == (x, y)));
        }
    }
}

/// Two items with one title are two stops: the arrows track rows by key,
/// skipping separators and disabled items, wrapping.
#[test]
fn a_menu_walks_by_key_not_title() {
    let build = |cx: &mut Cx| {
        let menu = context_menu(cx, "m")
            .item("Copy", |_| {})
            .item("Copy", |_| {})
            .separator()
            .item("Paste", |_| {})
            .enabled(false)
            .item("Undo", |_| {});
        column().width(400.0).height(300.0).child(El::from(menu))
    };
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), build);
    ui.frame(400.0, 300.0, DT);
    assert!(ui.focus_key("m-item-0"));
    ui.frame(400.0, 300.0, DT);
    let mut seen = Vec::new();
    for k in [Key::Down, Key::Down, Key::Down, Key::Up] {
        key(&mut ui, k, false, 400.0, 300.0);
        seen.push(ui.focused_key().unwrap_or("-").to_string());
    }
    assert_eq!(seen, ["m-item-1", "m-item-4", "m-item-0", "m-item-4"]);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

/// The open menu's entries, in order: items by title, separators as "-".
fn menu_entries(ui: &Ui, menu_key: &str) -> Vec<String> {
    nodes(ui)
        .into_iter()
        .filter(|n| n["path"].as_str().unwrap().contains(&format!("/{menu_key}")))
        .filter_map(|n| match n["role"].as_str() {
            Some("menuitem") => n["label"].as_str().map(str::to_string),
            Some("separator") => Some("-".to_string()),
            _ => None,
        })
        .collect()
}

fn secondary(ui: &mut Ui, x: f32, y: f32) {
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
}

/// The open menu's top-left corner.
fn menu_corner(ui: &Ui) -> (f32, f32) {
    let n = nodes(ui).into_iter().find(|n| n["role"] == "menu").expect("a menu is open");
    let r = ui.rect_of(n["path"].as_str().unwrap()).unwrap();
    (r[0], r[1])
}

#[test]
fn space_menu_only_highlights_under_its_own_pointer() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        let mut ui = browser(PALETTES[0].spec(appearance));
        let [x, y, w, h] = ui.rect_of(node_as(&ui, "Personal", "button")["path"].as_str().unwrap()).unwrap();
        let (x, y) = (x + w * 0.4, y + h / 2.0);
        ui.input(Input::PointerMove { x, y });
        ui.settle(view::W, view::H, DT, 60);
        for folded in [true, false] {
            ui.input(Input::PointerDown { x, y });
            ui.settle(view::W, view::H, DT, 60);
            assert_eq!(ui.read::<view::Browser>().saved_collapsed, folded);
            assert!(ui.read::<view::Browser>().menu.is_none());
            assert!(node(&ui, "Space menu")["fill"].is_null(), "folding the header lit the menu");
            ui.input(Input::PointerUp { x, y });
            ui.settle(view::W, view::H, DT, 60);
        }
        let (x, y) = ui.find_label("Space menu").unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.settle(view::W, view::H, DT, 60);
        let hover = node(&ui, "Space menu")["alpha"].as_f64().unwrap();
        assert!(hover > 0.0, "direct hover should light the menu");
        ui.input(Input::PointerDown { x, y });
        ui.settle(view::W, view::H, DT, 60);
        assert!(matches!(ui.read::<view::Browser>().menu, Some((view::Menu::Space(0), ..))));
        assert!(!ui.read::<view::Browser>().saved_collapsed);
        let held = node(&ui, "Space menu")["alpha"].as_f64().unwrap();
        assert!(held > hover, "direct press should deepen the hover");
    }
}

/// The four context menus: their titles in their
/// order, who opens them, at the pointer, and what their items do.
#[test]
fn the_context_menus_hold_their_items_in_order() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let dismiss = |ui: &mut Ui| {
        key(ui, Key::Escape, false, view::W, view::H);
        assert!(ui.read::<view::Browser>().menu.is_none());
    };
    // The space's header: a secondary press opens its menu, at the pointer.
    let header = ui.rect_of(node_as(&ui, "Personal", "button")["path"].as_str().unwrap()).unwrap();
    let (hx, hy) = (header[0] + header[2] * 0.6, header[1] + header[3] / 2.0);
    secondary(&mut ui, hx, hy);
    assert_eq!(
        menu_entries(&ui, "space-menu"),
        ["Rename", "Change Icon\u{2026}", "Appearance\u{2026}", "Change Profile", "-", "New Folder", "-", "Delete Space"],
        "the space's menu"
    );
    let (mx, my) = menu_corner(&ui);
    assert!((mx - hx).abs() < 1.5 && (my - hy).abs() < 1.5, "at the pointer: ({mx}, {my}) vs ({hx}, {hy})");
    let profile = ui.rect_of(node_as(&ui, "Change Profile", "menuitem")["path"].as_str().unwrap()).unwrap();
    ui.input(Input::PointerMove { x: profile[0] + profile[2] / 2.0, y: profile[1] + profile[3] / 2.0 });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    assert_eq!(menu_entries(&ui, "profiles"), ["Default", "Studio", "-", "New Profile\u{2026}"], "a profile each, then New Profile");
    dismiss(&mut ui);

    // A press going down on the header folds the saved rows; again unfolds.
    let saved_row = "Field notes";
    assert!(ui.find_label(saved_row).is_some());
    ui.input(Input::PointerMove { x: hx, y: hy });
    ui.input(Input::PointerDown { x: hx, y: hy });
    ui.frame(view::W, view::H, DT);
    assert!(ui.read::<view::Browser>().saved_collapsed, "folds on the press going down");
    ui.input(Input::PointerUp { x: hx, y: hy });
    ui.settle(view::W, view::H, DT, 60);
    assert!(ui.find_label(saved_row).is_none(), "folded, the saved rows are gone");
    assert!(ui.find_label("Reading").is_none(), "and the folder");
    assert_eq!(node_as(&ui, "Personal", "button")["expanded"], false);
    click(&mut ui, "Personal", view::W, view::H);
    assert!(!ui.read::<view::Browser>().saved_collapsed);
    ui.settle(view::W, view::H, DT, 60);
    assert!(ui.find_label(saved_row).is_some(), "unfolded, they are back");

    // The "…": hidden until the pointer is on the header; its press opens the
    // menu and does not fold.
    let dots = |ui: &Ui| nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/space-header/space-menu")).expect("the dots' holder")["opacity"].clone();
    ui.input(Input::PointerMove { x: 5.0, y: view::H - 5.0 });
    ui.settle(view::W, view::H, DT, 60);
    assert_eq!(dots(&ui), 0.0, "hidden at rest");
    ui.input(Input::PointerMove { x: hx, y: hy });
    ui.settle(view::W, view::H, DT, 60);
    assert!(dots(&ui).is_null(), "shown on hover");
    click(&mut ui, "Space menu", view::W, view::H);
    let b = ui.read::<view::Browser>();
    assert!(matches!(b.menu, Some((view::Menu::Space(0), ..))), "the dots open the space's menu");
    assert!(!b.saved_collapsed, "and do not fold");
    dismiss(&mut ui);

    // A Today tab: the tab menu, without Remove Favorite; Close Tab closes it.
    let (x, y) = ui.find_label("Release notes").unwrap();
    secondary(&mut ui, x, y);
    assert_eq!(menu_entries(&ui, "tab-menu"), ["Rename\u{2026}", "Copy Link", "-", "Close Tab"], "a Today tab's menu");
    let (cx, cy) = menu_item(&ui, "Close Tab").unwrap();
    ui.input(Input::PointerMove { x: cx, y: cy });
    ui.input(Input::PointerDown { x: cx, y: cy });
    ui.input(Input::PointerUp { x: cx, y: cy });
    ui.frame(view::W, view::H, DT);
    let b = ui.read::<view::Browser>();
    assert!(b.menu.is_none() && !b.today.iter().any(|t| t.id == 4), "Close Tab closes it");

    // A favourite with a live tab: the tab menu, with Remove Favorite.
    let tile = |ui: &Ui, site: usize| {
        let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(&format!("/{site}")) && n["role"] == "tab").unwrap();
        let r = ui.rect_of(n["path"].as_str().unwrap()).unwrap();
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    };
    let (x, y) = tile(&ui, 2);
    secondary(&mut ui, x, y);
    assert_eq!(menu_entries(&ui, "tab-menu"), ["Rename\u{2026}", "Copy Link", "-", "Close Tab", "-", "Remove Favorite"], "a live favourite's");
    let (rx, ry) = menu_item(&ui, "Remove Favorite").unwrap();
    ui.input(Input::PointerMove { x: rx, y: ry });
    ui.input(Input::PointerDown { x: rx, y: ry });
    ui.input(Input::PointerUp { x: rx, y: ry });
    ui.frame(view::W, view::H, DT);
    assert!(!ui.read::<view::Browser>().favorites.contains(&2), "Remove Favorite removes it");
    // A saved favourite (no live tab) has no menu.
    let (x, y) = tile(&ui, 3);
    secondary(&mut ui, x, y);
    assert!(ui.read::<view::Browser>().menu.is_none(), "a saved favourite has no menu");

    // A saved tab: Rename alone.
    let (x, y) = ui.find_label(saved_row).unwrap();
    secondary(&mut ui, x, y);
    assert_eq!(menu_entries(&ui, "saved-menu"), ["Rename"], "a saved tab's menu");
    dismiss(&mut ui);

    // The folder: its count in the destructive item; Delete folder promotes
    // its rows into Saved.
    let (x, y) = ui.find_label("Reading").unwrap();
    secondary(&mut ui, x, y);
    assert_eq!(menu_entries(&ui, "folder-menu"), ["Rename", "Set icon", "-", "Delete folder", "Delete folder and 2 items\u{2026}"], "the folder's menu");
    let (dx, dy) = menu_item(&ui, "Delete folder").unwrap();
    ui.input(Input::PointerMove { x: dx, y: dy });
    ui.input(Input::PointerDown { x: dx, y: dy });
    ui.input(Input::PointerUp { x: dx, y: dy });
    ui.settle(view::W, view::H, DT, 60);
    let b = ui.read::<view::Browser>();
    assert!(b.folder.is_empty() && b.saved.iter().any(|t| t.id == 2) && b.saved.iter().any(|t| t.id == 3), "its rows move up into Saved");
    assert!(ui.find_label("Reading").is_none(), "the folder is gone");
    assert!(ui.find_label("Oklab, a perceptual color space").is_some(), "its rows stay, in Saved");

    // A space's icon on the rail: the space's menu; Delete Space deletes it.
    let work = ui.rect_of(node_as(&ui, "Work", "tab")["path"].as_str().unwrap()).unwrap();
    secondary(&mut ui, work[0] + work[2] / 2.0, work[1] + work[3] / 2.0);
    assert!(matches!(ui.read::<view::Browser>().menu, Some((view::Menu::Space(1), ..))));
    let (dx, dy) = menu_item(&ui, "Delete Space").unwrap();
    ui.input(Input::PointerMove { x: dx, y: dy });
    ui.input(Input::PointerDown { x: dx, y: dy });
    ui.input(Input::PointerUp { x: dx, y: dy });
    ui.frame(view::W, view::H, DT);
    let b = ui.read::<view::Browser>();
    assert_eq!(b.spaces, ["Personal", "Research", "Travel"], "Delete Space deletes it, with no confirmation");
    assert_eq!(b.space, 0);
}

fn overview_gallery(appearance: Appearance, w: f32, h: f32) -> Ui {
    let mut ui = Ui::new(PALETTES[0].spec(appearance), move |cx| {
        let mut gallery = spaces_overview(cx, "overview").open(true).refined(true).area(w, h)
            .on_back(|act| act.update::<Vec<String>>(|log| log.push("back".into())))
            .on_close(|act| act.update::<Vec<String>>(|log| log.push("close".into())))
            .on_new_space(|act| act.update::<Vec<String>>(|log| log.push("new".into())))
            .on_go(|act, i, pick| act.update::<Vec<String>>(|log| log.push(format!("{i} {pick:?}"))));
        for i in 0..5 {
            let mut card = overview_column(cx, format!("Space {i}")).current(i == 0)
                .profile(format!("key-{i}")).profile_name(format!("Long profile {i}"));
            if i == 3 {
                card = card.saved(overview_row("Favorite").anchor("fav", true))
                    .saved(overview_row("Folder").folder(true))
                    .saved(overview_row("Pin")).tab(overview_row("First")).tab(overview_row("Find me"));
            }
            gallery = gallery.column(card);
        }
        column().child(el().focusable().label("Behind")).child(gallery.build(cx))
    });
    ui.set_reduced_motion(true);
    ui.frame(w, h, DT);
    ui
}

#[test]
fn overview_filtered_keys_use_visible_rows_and_each_windows_own_filter() {
    let (w, h) = (600., 400.);
    let mut one = overview_gallery(Appearance::Dark, w, h);
    let mut two = overview_gallery(Appearance::Light, w, h);
    assert!(one.focus_key("search-field"));
    one.input(Input::Commit { text: "Find me".into() });
    one.frame(w, h, DT);
    assert!(one.find_label("Space 0").is_none());
    assert!(two.find_label("Space 0").is_some());
    key(&mut one, Key::Enter, false, w, h);
    assert_eq!(focused(&one), "Space 3");
    key(&mut one, Key::Down, false, w, h);
    assert_eq!(focused(&one), "Find me");
    key(&mut one, Key::Enter, false, w, h);
    assert_eq!(&**one.read::<Vec<String>>(), &["3 Some(Tab(1))"]);
    assert!(two.read::<Vec<String>>().is_empty());
    key(&mut one, Key::Right, false, w, h);
    assert_eq!(focused(&one), "New Space");
    key(&mut one, Key::Char(' '), false, w, h);
    key(&mut one, Key::Escape, false, w, h);
    assert_eq!(&**one.read::<Vec<String>>(), &["3 Some(Tab(1))", "new", "close"]);
    assert!(one.diagnostics().is_empty(), "{:?}", one.diagnostics());
}

#[test]
fn overview_walks_every_control_including_overflowing_profiles() {
    for (appearance, w, h) in [(Appearance::Dark, 600., 400.), (Appearance::Light, 1200., 800.)] {
        let mut ui = overview_gallery(appearance, w, h);
        let mut walked = Vec::new();
        for _ in 0..25 {
            key(&mut ui, Key::Tab, false, w, h);
            ui.settle(w, h, DT, 60);
            let name = focused(&ui);
            if name == "Back" && !walked.is_empty() { break; }
            let path = ui.focused_path().unwrap().to_owned();
            let [x, y, width, height] = ui.rect_of(&path).unwrap();
            assert!(x >= -0.5 && x + width <= w + 0.5 && y >= 0. && y + height <= h + 0.5, "{name}: {x} {y} {width} {height} at {w}");
            ui.input(Input::PointerMove { x: x + width / 2., y: y + height / 2. });
            ui.frame(w, h, DT);
            let cursor = if name == "Filter spaces and tabs" { Cursor::Text } else { Cursor::Pointer };
            assert_eq!(ui.cursor(), cursor, "{name} at {w}");
            assert_eq!(ui.tree_json()["focused"], path);
            walked.push(name);
        }
        walked.sort();
        let mut expected = ["Back", "Filter spaces and tabs", "All profiles", "Long profile 0", "Long profile 1",
            "Long profile 2", "Long profile 3", "Long profile 4", "+ New Space", "Space 0", "Space 1", "Space 2",
            "Space 3", "Favorite", "Folder", "Pin", "First", "Find me", "Space 4", "New Space"];
        expected.sort();
        assert_eq!(walked, expected);
        key(&mut ui, Key::Enter, false, w, h);
        assert_eq!(&**ui.read::<Vec<String>>(), &["back"]);
        assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    }
}

#[test]
fn overview_buttons_and_rows_activate_their_own_actions() {
    let (w, h) = (600., 400.);
    let mut ui = overview_gallery(Appearance::Light, w, h);
    for i in 0..5 {
        assert!(ui.focus_key(&format!("profile-key-{i}")));
        key(&mut ui, Key::Char(' '), false, w, h);
        for j in 0..5 {
            assert_eq!(ui.rect_of_key(&format!("column-{j}")).is_some(), i == j);
        }
    }
    assert!(ui.focus_key("all-profiles"));
    key(&mut ui, Key::Enter, false, w, h);
    assert!(ui.focus_key("profile-key-3"));
    key(&mut ui, Key::Enter, false, w, h);
    key(&mut ui, Key::Down, false, w, h);
    for (name, expected) in [
        ("Space 3", "3 None"), ("Favorite", "3 Some(Saved(0))"), ("Folder", "3 None"),
        ("Pin", "3 Some(Saved(2))"), ("First", "3 Some(Tab(0))"), ("Find me", "3 Some(Tab(1))"),
    ] {
        assert_eq!(focused(&ui), name);
        key(&mut ui, Key::Char(' '), false, w, h);
        assert_eq!(ui.read::<Vec<String>>().last().unwrap(), expected);
        key(&mut ui, Key::Down, false, w, h);
    }
    click(&mut ui, "+ New Space", w, h);
    assert_eq!(ui.read::<Vec<String>>().last().unwrap(), "new");
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

#[test]
fn overview_without_a_creation_handler_has_no_live_new_space_action() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let col = overview_column(cx, "Unbound").host_bound(false);
        spaces_overview(cx, "overview").open(true).refined(true).area(600., 400.).column(col).build(cx)
    });
    ui.set_reduced_motion(true);
    ui.frame(600., 400., DT);
    assert!(nodes(&ui).iter().any(|n| n["text"] == "Loading tabs…"));
    assert!(ui.rect_of_key("new-space").is_none());
    assert_eq!(node(&ui, "+ New Space")["disabled"], true);
    assert!(ui.focus_key("header"));
    key(&mut ui, Key::Right, false, 600., 400.);
    assert_eq!(focused(&ui), "Unbound");
}

#[test]
fn overview_chips_press_on_release_and_filters_end_with_the_visit() {
    let (w, h) = (1200., 800.);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Light), move |cx| {
        let one = overview_column(cx, "One").profile("a").profile_name("Office");
        let two = overview_column(cx, "Two").profile("b").profile_name("Home");
        let open = !*cx.read::<bool>();
        spaces_overview(cx, "overview").open(open).refined(true).area(w, h).column(one).column(two)
            .on_close(|act| act.update::<bool>(|closed| *closed = true)).build(cx)
    });
    ui.set_reduced_motion(true);
    ui.frame(w, h, DT);
    let (x, y) = ui.find_label("Home").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(w, h, DT);
    let opacity = |ui: &Ui| node(ui, "Home")["opacity"].as_f64().unwrap_or(1.);
    let hover = opacity(&ui);
    ui.input(Input::PointerDown { x, y });
    ui.frame(w, h, DT);
    assert!(opacity(&ui) < hover && hover < 1.);
    assert!(ui.find_label("One").is_some());
    ui.input(Input::PointerUp { x, y });
    ui.frame(w, h, DT);
    assert!(ui.find_label("One").is_none());
    assert!(ui.focus_key("search-field"));
    ui.input(Input::Commit { text: "missing".into() });
    ui.frame(w, h, DT);
    assert!(nodes(&ui).iter().any(|n| n["text"] == "No matching spaces or tabs"));
    key(&mut ui, Key::Escape, false, w, h);
    assert!(ui.find_label("Back").is_none());
    ui.provide(false);
    ui.frame(w, h, DT);
    assert!(ui.find_label("One").is_some() && ui.find_label("Two").is_some());
}

#[test]
fn overview_profiles_filter_by_name_and_select_by_key() {
    const A: &str = "00000000-0000-4000-8000-00000000000a";
    const B: &str = "00000000-0000-4000-8000-00000000000b";
    const C: &str = "00000000-0000-4000-8000-00000000000c";
    let (w, h) = (1500., 740.);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
        let mut overview = spaces_overview(cx, "overview").open(true).refined(true).area(w, h);
        for (space, key, name) in [("One", A, "Shared"), ("Two", B, "Shared"), ("Three", C, "Private"), ("Four", A, "Shared")] {
            overview = overview.column(overview_column(cx, space).profile(key).profile_name(name));
        }
        overview.build(cx)
    });
    ui.set_reduced_motion(true);
    ui.frame(w, h, DT);
    let all = nodes(&ui);
    for n in &all {
        for value in [&n["label"], &n["text"]] {
            let s = value.as_str().unwrap_or_default();
            assert!(![A, B, C].iter().any(|id| s.contains(id)), "profile key on screen: {s}");
        }
    }
    assert_eq!(all.iter().filter(|n| n["text"] == "Shared · 0 tabs").count(), 3);
    assert_eq!(all.iter().filter(|n| n["text"] == "Shared").count(), 2);
    let chips: Vec<_> = all.iter().filter(|n| n["label"] == "Shared" && n["role"] == "button").collect();
    assert_eq!(chips.len(), 2);
    let press = |ui: &mut Ui, [l, t, width, height]: [f32; 4]| {
        let (x, y) = (l + width / 2., t + height / 2.);
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(w, h, DT);
    };
    let shown = |ui: &Ui| ["One", "Two", "Three", "Four"].map(|s| ui.find_label(s).is_some());
    for (chip, expected) in chips.iter().zip([[true, false, false, true], [false, true, false, false]]) {
        let rect = ui.rect_of(chip["path"].as_str().unwrap()).unwrap();
        press(&mut ui, rect);
        assert_eq!(shown(&ui), expected);
    }
    click(&mut ui, "All profiles", w, h);
    let field = ui.rect_of_key("search-field").unwrap();
    press(&mut ui, field);
    ui.input(Input::Commit { text: "sHaRe".into() });
    ui.frame(w, h, DT);
    assert_eq!(shown(&ui), [true, true, false, true]);
    for _ in 0..5 {
        key(&mut ui, Key::Backspace, false, w, h);
    }
    ui.input(Input::Commit { text: A.into() });
    ui.frame(w, h, DT);
    assert_eq!(shown(&ui), [false; 4], "keys are not search terms");
}

#[test]
fn overview_drop_between_namesakes_sends_the_destination_key() {
    const A: &str = "00000000-0000-4000-8000-00000000000a";
    const B: &str = "00000000-0000-4000-8000-00000000000b";
    let (w, h) = (1100., 780.);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
        let tab = overview_row("Move me").anchor("tab", false).on_place(|act, space, profile, _| {
            act.update::<Vec<(String, String)>>(|log| log.push((space.into(), profile.into())));
        });
        let one = overview_column(cx, "One").space_id("one").profile(A).profile_name("Shared").tab(tab);
        let two = overview_column(cx, "Two").space_id("two").profile(B).profile_name("Shared");
        spaces_overview(cx, "overview").open(true).refined(true).area(w, h).column(one).column(two).build(cx)
    });
    ui.set_reduced_motion(true);
    ui.frame(w, h, DT);
    let from = ui.find_label("Move me").unwrap();
    let [l, t, width, height] = ui.rect_of_key("column-1").unwrap();
    drag(&mut ui, from, (l + width / 2., t + height * 0.75), w, h);
    assert_eq!(&**ui.read::<Vec<(String, String)>>(), &[("two".into(), B.into())]);
}

/// The overview's node whose path ends with `end`, and its centre.
fn in_overview(ui: &Ui, end: &str) -> Option<(Value, (f32, f32))> {
    let n = nodes(ui).into_iter().find(|n| {
        let path = n["path"].as_str().unwrap();
        path.contains("/spaces-overview/") && path.ends_with(end)
    })?;
    let r = ui.rect_of(n["path"].as_str().unwrap())?;
    Some((n, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)))
}

fn open_overview(ui: &mut Ui) {
    ui.update::<view::Browser>(|b| b.overview = true);
    ui.settle(view::W, view::H, DT, 120);
}

/// Dragging between spaces in the overview: a live
/// tab dragged onto another column of its profile moves there, the column
/// lighting while it would take it; a column of another profile never
/// lights and refuses it. A press that never travels goes to the tab; the
/// header goes to the space; the stage grows in from the sidebar's edge.
#[test]
fn tabs_drag_between_spaces_in_the_overview() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    assert!(in_overview(&ui, "/column-0").is_none(), "closed, nothing of it");
    ui.update::<view::Browser>(|b| b.overview = true);
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let width = |ui: &Ui| {
        let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/spaces-overview/overview")).expect("the stage");
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()[2]
    };
    let early = width(&ui);
    ui.settle(view::W, view::H, DT, 120);
    let full = width(&ui);
    let side = view::SidebarWidth::default().0;
    assert!(early < full * 0.6, "it grows in ({early} of {full})");
    assert!((full - (view::W - side)).abs() < 1.0, "to the window's edge ({full})");

    // Four columns in rail order, then New Space.
    for (i, name) in ["Personal", "Work", "Research", "Travel"].iter().enumerate() {
        let (n, _) = in_overview(&ui, &format!("/column-{i}/card")).unwrap_or_else(|| panic!("column {i}"));
        assert_eq!(n["label"], *name);
    }
    assert!(in_overview(&ui, "/new-space").is_some());

    // The radio tab (Personal's second open tab) over Research (another
    // profile): nothing lights; over Work: Work lights; dropped, it moves.
    let (_, radio) = in_overview(&ui, "/column-0/card/content/rows/row-4").expect("Personal's open tabs follow its saved rows");
    let (_, research) = in_overview(&ui, "/column-2/card").unwrap();
    let (_, work) = in_overview(&ui, "/column-1/card").unwrap();
    ui.input(Input::PointerMove { x: radio.0, y: radio.1 });
    ui.input(Input::PointerDown { x: radio.0, y: radio.1 });
    ui.frame(view::W, view::H, DT);
    let glide = |ui: &mut Ui, from: (f32, f32), to: (f32, f32)| {
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            ui.input(Input::PointerMove { x: from.0 + (to.0 - from.0) * t, y: from.1 + (to.1 - from.1) * t });
            ui.frame(view::W, view::H, DT);
        }
        ui.frame(view::W, view::H, DT);
    };
    // Low on Research, below its card: the column takes it top to bottom.
    let low = (research.0, view::H - 30.0);
    glide(&mut ui, radio, low);
    assert!(in_overview(&ui, "/column-2/card/lit").is_none(), "another profile's column never lights");
    glide(&mut ui, low, (work.0, view::H - 30.0));
    assert!(in_overview(&ui, "/column-1/card/lit").is_some(), "its profile's column lights, anywhere down it");
    assert!(in_overview(&ui, "/column-2/card/lit").is_none());
    ui.input(Input::PointerUp { x: work.0, y: view::H - 30.0 });
    ui.settle(view::W, view::H, DT, 60);
    let b = ui.read::<view::Browser>();
    assert_eq!(b.log.last().map(String::as_str), Some("move 0:1 to 1"));
    assert!(!b.today.iter().any(|t| t.id == 5) && b.stash[1].today.iter().any(|t| t.id == 5), "moved to Work");
    assert!(in_overview(&ui, "/column-1/card/lit").is_none(), "the light goes with the drop");
    assert!(b.overview, "a drop leaves the overview open");

    // Refused: a drop on Research leaves the tab where it was.
    let (_, release) = in_overview(&ui, "/column-0/card/content/rows/row-3").unwrap();
    ui.input(Input::PointerMove { x: release.0, y: release.1 });
    ui.input(Input::PointerDown { x: release.0, y: release.1 });
    ui.frame(view::W, view::H, DT);
    glide(&mut ui, release, research);
    ui.input(Input::PointerUp { x: research.0, y: research.1 });
    ui.settle(view::W, view::H, DT, 60);
    let b = ui.read::<view::Browser>();
    assert!(b.today.iter().any(|t| t.id == 4), "Research refuses a Default tab");
    assert!(!b.log.iter().any(|l| l.starts_with("move 0:0")), "and nobody hears of it");

    // A press that never travels goes to the tab.
    let (_, inbox) = in_overview(&ui, "/column-1/card/content/rows/row-2").unwrap();
    ui.input(Input::PointerMove { x: inbox.0, y: inbox.1 });
    ui.input(Input::PointerDown { x: inbox.0, y: inbox.1 });
    ui.input(Input::PointerUp { x: inbox.0, y: inbox.1 });
    ui.frame(view::W, view::H, DT);
    let b = ui.read::<view::Browser>();
    assert!(!b.overview && b.space == 1 && b.tab == 22, "goes to Work's Inbox: {:?}", b.log.last());
    ui.settle(view::W, view::H, DT, 120);
    assert!(in_overview(&ui, "/column-0").is_none(), "and draws back");

    // The header goes to the space.
    open_overview(&mut ui);
    let (_, travel) = in_overview(&ui, "/column-3/card/content/header").unwrap();
    ui.input(Input::PointerMove { x: travel.0, y: travel.1 });
    ui.input(Input::PointerDown { x: travel.0, y: travel.1 });
    ui.input(Input::PointerUp { x: travel.0, y: travel.1 });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().space, 3);
}

/// The overview's keys: the first arrow lands on the current space's
/// header; Left and Right pick a column, Up and Down a row; Enter goes;
/// Escape closes.
#[test]
fn the_overview_walks_by_key() {
    let mut ui = browser(PALETTES[1].spec(Appearance::Light));
    open_overview(&mut ui);
    // Focus it with a press on its bare stage.
    let (x, y) = (view::W - 20.0, view::H - 20.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    let lit = |ui: &Ui, end: &str| in_overview(ui, end).map(|(n, _)| n["fill"].clone());
    let rest = lit(&ui, "/column-1/card/content/header");
    key(&mut ui, Key::Right, false, view::W, view::H);
    assert_ne!(lit(&ui, "/column-0/card/content/header"), rest, "the first arrow: the current space's header");
    key(&mut ui, Key::Right, false, view::W, view::H);
    assert_ne!(lit(&ui, "/column-1/card/content/header"), rest, "Right: the next column's");
    for _ in 0..3 {
        key(&mut ui, Key::Down, false, view::W, view::H);
    }
    key(&mut ui, Key::Enter, false, view::W, view::H);
    let b = ui.read::<view::Browser>();
    assert!(!b.overview && b.space == 1, "Enter goes");
    assert_eq!(b.log.last().map(String::as_str), Some("go 1 Some(Tab(0))"), "to Work's first open tab (after its saved row and folder)");
    open_overview(&mut ui);
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    key(&mut ui, Key::Escape, false, view::W, view::H);
    assert!(!ui.read::<view::Browser>().overview, "Escape closes");
}

/// An overview of `spaces` columns, far wider than its area, with the app's
/// current space in [`OverviewCurrent`].
const STRIP_W: f32 = 800.0;
const STRIP_H: f32 = 500.0;
/// The strip's leading and trailing padding.
const STRIP_LEAD: f32 = 4.0;
const STRIP_TRAIL: f32 = 12.0;

#[derive(Clone, Default)]
struct OverviewCurrent(usize);

fn long_overview(spaces: usize, current: usize) -> Ui {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
        let current = cx.read::<OverviewCurrent>().0;
        let mut o = spaces_overview(cx, "overview").open(true).area(STRIP_W, STRIP_H);
        for i in 0..spaces {
            o = o.column(overview_column(&*cx, format!("Space {i}")).current(i == current).tab(overview_row(format!("Tab {i}"))));
        }
        o.build(cx)
    });
    ui.provide(OverviewCurrent(current));
    ui
}

fn strip_slot(ui: &Ui, end: &str) -> [f32; 4] {
    let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(&format!("strip/{end}"))).unwrap_or_else(|| panic!("{end}"));
    ui.rect_of(n["path"].as_str().unwrap()).unwrap()
}

fn assert_slot_in_view(ui: &Ui, end: &str) {
    let r = strip_slot(ui, end);
    assert!(r[0] >= STRIP_LEAD - 0.5, "{end} starts inside the strip's padding: {r:?}");
    assert!(r[0] + r[2] <= STRIP_W - STRIP_TRAIL + 0.5, "{end} ends inside the strip's padding: {r:?}");
}

fn focus_overview(ui: &mut Ui) {
    let (x, y) = (STRIP_W - 20.0, STRIP_H - 20.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(STRIP_W, STRIP_H, DT);
}

/// Arrows bring an off-screen column into view by as little as it takes,
/// and stop at the strip's padding at both ends.
#[test]
fn overview_arrows_scroll_a_column_into_view() {
    let mut ui = long_overview(8, 0);
    ui.settle(STRIP_W, STRIP_H, DT, 240);
    focus_overview(&mut ui);
    assert_eq!(strip_slot(&ui, "column-0")[0], STRIP_LEAD, "it opens at the start");
    assert!(strip_slot(&ui, "column-7")[0] > STRIP_W, "the last column starts off-screen");
    let step = |ui: &mut Ui, k: Key, end: &str| {
        key(ui, k, false, STRIP_W, STRIP_H);
        ui.settle(STRIP_W, STRIP_H, DT, 240);
        assert_slot_in_view(ui, end);
    };
    step(&mut ui, Key::Right, "column-0");
    for i in 1..8 {
        step(&mut ui, Key::Right, &format!("column-{i}"));
    }
    let last = strip_slot(&ui, "column-7");
    assert!((last[0] + last[2] - (STRIP_W - STRIP_TRAIL)).abs() < 0.5, "moved only far enough: {last:?}");
    step(&mut ui, Key::Right, "new-space");
    let end = strip_slot(&ui, "new-space");
    assert!((end[0] + end[2] - (STRIP_W - STRIP_TRAIL)).abs() < 0.5, "clamped at the far end: {end:?}");
    step(&mut ui, Key::Right, "new-space");
    assert_eq!(strip_slot(&ui, "new-space"), end, "past the end, it stays");
    for i in (0..8).rev() {
        step(&mut ui, Key::Left, &format!("column-{i}"));
    }
    assert!((strip_slot(&ui, "column-0")[0] - STRIP_LEAD).abs() < 0.5, "back at the start, past its padding");
}

/// Opening on an off-screen current space shows it; a current space already
/// in view leaves the strip still while it grows in; the app moving to
/// another space shows that one, once, so the user can scroll away again.
#[test]
fn overview_shows_the_current_space() {
    let mut ui = long_overview(8, 6);
    ui.settle(STRIP_W, STRIP_H, DT, 240);
    assert_slot_in_view(&ui, "column-6");

    let mut ui = long_overview(8, 0);
    for _ in 0..30 {
        ui.frame(STRIP_W, STRIP_H, DT);
        assert_eq!(strip_slot(&ui, "column-0")[0], STRIP_LEAD, "no sideways drift during the reveal");
    }
    ui.settle(STRIP_W, STRIP_H, DT, 240);

    ui.update::<OverviewCurrent>(|c| c.0 = 7);
    ui.settle(STRIP_W, STRIP_H, DT, 240);
    assert_slot_in_view(&ui, "column-7");

    // The user scrolls back; a rebuild with the same current space leaves it.
    ui.input(Input::PointerMove { x: 400.0, y: 300.0 });
    ui.input(Input::Scroll { x: 400.0, y: 300.0, dx: 900.0, dy: 0.0, precise: true, phase: ScrollPhase::Wheel });
    ui.settle(STRIP_W, STRIP_H, DT, 240);
    let away = strip_slot(&ui, "column-7");
    assert!(away[0] > STRIP_W - 100.0, "scrolled away from it: {away:?}");
    ui.update::<OverviewCurrent>(|c| c.0 = 7);
    ui.settle(STRIP_W, STRIP_H, DT, 240);
    assert_eq!(strip_slot(&ui, "column-7"), away, "a rebuild does not pull it back");
}

/// A header's mark: a Phosphor icon by stored value or by name, an emoji, a
/// glyph, the globe for none, and an empty slot for a name Phosphor lacks.
#[test]
fn overview_headers_draw_their_marks() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let column = |name: &str| overview_column(&*cx, name.to_string());
        let columns = [
            column("Stored").icon("phosphor:house"),
            column("Parsed").space_icon(SpaceIcon::Phosphor("books".into())),
            column("Emoji").icon("🌿"),
            column("Glyph").space_icon(SpaceIcon::Glyph(Glyph::Plus)),
            column("Plain"),
            column("Unknown").icon("phosphor:not-an-icon"),
            column("Namespace").icon("lucide:globe"),
        ];
        let mut o = spaces_overview(cx, "overview").open(true).area(2200.0, STRIP_H);
        for c in columns {
            o = o.column(c);
        }
        o.build(cx)
    });
    ui.settle(2200.0, STRIP_H, DT, 240);
    let mark_rect = |i: usize| strip_slot(&ui, &format!("column-{i}/card/content/header/mark"));
    let drawn = |i: usize| {
        let r = mark_rect(i);
        ui.scene().prims.iter().find_map(|p| match p {
            secant::scene::Prim::Vector(v) if v.rect == r => Some(v.icon.clone()),
            _ => None,
        })
    };
    assert_eq!(drawn(0), phosphor("house"), "a stored phosphor: value");
    assert_eq!(drawn(1), phosphor("books"), "a parsed SpaceIcon");
    assert!(drawn(0).is_some() && drawn(1).is_some());
    assert!(drawn(2).is_none(), "an emoji is text");
    let emoji = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("column-2/card/content/header/mark")).unwrap();
    assert_eq!(emoji["text"], "🌿");
    assert_eq!(drawn(3), Some(glyph(Glyph::Plus)), "a line glyph");
    assert_eq!(drawn(4), Some(glyph(Glyph::Globe)), "no icon: the globe");
    assert!(drawn(5).is_none(), "a name Phosphor lacks draws nothing");
    assert_eq!(mark_rect(5)[2], mark_rect(0)[2], "and keeps the slot, so names line up");
    assert_eq!(drawn(6), Some(glyph(Glyph::Globe)), "another namespace: the globe");
}

/// A column with more tabs than fit in the window caps its rows list inside
/// the card, scrolls on wheel and arrow keys, and produces no layout
/// diagnostics; a short neighbour stays snug to its own rows.
#[test]
fn overview_long_column_scrolls_vertically() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let mut long = overview_column(&*cx, "Busy").current(true);
        for i in 0..60 {
            long = long.tab(overview_row(format!("Tab {i}")));
        }
        let short = overview_column(&*cx, "Light").tab(overview_row("Only one"));
        spaces_overview(cx, "overview").open(true).area(STRIP_W, 500.0).column(long).column(short).build(cx)
    });
    ui.settle(STRIP_W, 500.0, DT, 240);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    let long_card = strip_slot(&ui, "column-0/card");
    let short_card = strip_slot(&ui, "column-1/card");
    assert!(long_card[3] <= 448.5, "long card stays inside window: {long_card:?}");
    assert!(short_card[3] < 120.0, "short card stays snug: {short_card:?}");
    let rows_node = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("column-0/card/content/rows")).expect("rows");
    let rows_rect = ui.rect_of(rows_node["path"].as_str().unwrap()).unwrap();
    let max_scroll = rows_node["scroll"]["max"].as_f64().unwrap();
    assert!(max_scroll > 1000.0, "60 tabs overflow and scroll: {}", rows_node["scroll"]);
    assert!(rows_rect[1] + rows_rect[3] <= long_card[1] + long_card[3] + 0.5, "rows stay inside card");
    // Wheel scrolling moves the rows container.
    let (wx, wy) = (rows_rect[0] + rows_rect[2] / 2.0, rows_rect[1] + rows_rect[3] / 2.0);
    ui.input(Input::PointerMove { x: wx, y: wy });
    ui.input(Input::Scroll { x: wx, y: wy, dx: 0.0, dy: -300.0, precise: true, phase: ScrollPhase::Wheel });
    ui.settle(STRIP_W, 500.0, DT, 240);
    let scrolled = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("column-0/card/content/rows")).unwrap();
    assert!(scrolled["scroll"]["offset"][1].as_f64().unwrap() > 100.0, "wheel scrolled rows: {}", scrolled["scroll"]);
    // Arrow keys down to a far tab bring it into view inside the rows viewport.
    ui.input(Input::Scroll { x: wx, y: wy, dx: 0.0, dy: 900.0, precise: true, phase: ScrollPhase::Wheel });
    ui.settle(STRIP_W, 500.0, DT, 240);
    let (fx, fy) = (STRIP_W - 20.0, 480.0);
    ui.input(Input::PointerMove { x: fx, y: fy });
    ui.input(Input::PointerDown { x: fx, y: fy });
    ui.input(Input::PointerUp { x: fx, y: fy });
    ui.frame(STRIP_W, 500.0, DT);
    for _ in 0..31 {
        key(&mut ui, Key::Down, false, STRIP_W, 500.0);
    }
    ui.settle(STRIP_W, 500.0, DT, 240);
    let row_29 = strip_slot(&ui, "column-0/card/content/rows/row-29");
    assert!(
        row_29[1] >= rows_rect[1] - 0.5 && row_29[1] + row_29[3] <= rows_rect[1] + rows_rect[3] + 0.5,
        "row-29 scrolled into rows viewport: row={row_29:?} viewport={rows_rect:?}"
    );
}

/// The rest of the drag polish: a folder lights with the
/// selected plate while a drop on its middle would put a row in; a drag
/// aimed between an open folder's rows opens a room there; a row dropped
/// in Today stays put under its ghost, which lands on it from where it was
/// let go (at once under Reduce Motion).
#[test]
fn folders_light_and_open_rooms_and_today_settles() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let rect = |ui: &Ui, label: &str| ui.rect_of(node(ui, label)["path"].as_str().unwrap()).unwrap();
    let glide = |ui: &mut Ui, from: (f32, f32), to: (f32, f32)| {
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            ui.input(Input::PointerMove { x: from.0 + (to.0 - from.0) * t, y: from.1 + (to.1 - from.1) * t });
            ui.frame(view::W, view::H, DT);
        }
        for _ in 0..30 {
            ui.input(Input::PointerMove { x: to.0, y: to.1 });
            ui.frame(view::W, view::H, DT);
        }
    };
    // Lit, the folder's row takes the selected plate (the frame's hue near
    // white), where under the pointer it would only wash (plain white).
    let lit = |ui: &Ui| node(ui, "Reading")["fill"].as_str().is_some_and(|f| f != "#ffffff");
    assert!(!lit(&ui));
    let field = ui.find_label("Field notes").unwrap();
    ui.input(Input::PointerMove { x: field.0, y: field.1 });
    ui.input(Input::PointerDown { x: field.0, y: field.1 });
    ui.frame(view::W, view::H, DT);
    // Aimed at where the folder is each frame (rooms open above it on the way).
    let onto = |ui: &mut Ui, from: (f32, f32), at: &dyn Fn(&Ui) -> (f32, f32)| {
        let mut now = from;
        for i in 1..=40 {
            let to = at(ui);
            let t = (i as f32 / 8.0).min(1.0);
            now = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            ui.input(Input::PointerMove { x: now.0, y: now.1 });
            ui.frame(view::W, view::H, DT);
        }
        now
    };
    let middle = onto(&mut ui, field, &|ui| {
        let r = rect(ui, "Reading");
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    });
    assert!(lit(&ui), "over its middle, the folder lights: {}", node(&ui, "Reading"));
    // Between the folder's two rows: a room opens there, and the light goes.
    let between = onto(&mut ui, middle, &|ui| {
        let apca = rect(ui, "APCA contrast: the readability model behind it all");
        (apca[0] + apca[2] / 2.0, apca[1] + 4.0)
    });
    assert!(!lit(&ui), "off its middle, it does not");
    let room = nodes(&ui).into_iter().find(|n| {
        let path = n["path"].as_str().unwrap();
        path.contains("/reading/") && path.ends_with("/room-1")
    });
    let room = room.expect("a room opens between the folder's rows");
    let h = ui.rect_of(room["path"].as_str().unwrap()).unwrap()[3];
    assert!((h - view_pitch()).abs() < 1.0, "a row pitch tall ({h})");
    let at = between;
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(view::W, view::H, DT);
    let ty = |ui: &Ui, id: u32| {
        nodes(ui)
            .into_iter()
            .find(|n| n["path"].as_str().unwrap().ends_with(&format!("/holding-{id}/{id}")))
            .and_then(|n| n["transform"].as_array().map(|xf| xf[5].as_f64().unwrap() as f32))
            .unwrap_or(0.0)
    };
    let b = ui.read::<view::Browser>();
    assert_eq!(b.folder.iter().map(|t| t.id).collect::<Vec<_>>(), [2, 8, 3], "dropped between them");
    ui.settle(view::W, view::H, DT, 120);

    // Today: let go half a row low, the ghost lands up onto the row.
    let release = ui.find_label("Release notes").unwrap();
    let long = rect(&ui, "A title long enough that it has to fade out at the end of its row");
    let low = (release.0, long[1] + long[3] * 0.8);
    ui.input(Input::PointerMove { x: release.0, y: release.1 });
    ui.input(Input::PointerDown { x: release.0, y: release.1 });
    ui.frame(view::W, view::H, DT);
    glide(&mut ui, release, low);
    ui.input(Input::PointerUp { x: low.0, y: low.1 });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().today.last().map(|t| t.id), Some(4), "moved to the end");
    assert!(ty(&ui, 4).abs() < 0.01, "the row is in its place");
    let row = rect(&ui, "Release notes");
    let start = ghost_rect(&ui).expect("its ghost lands");
    assert!((start[1] - row[1]).abs() > 2.0, "from where it was let go ({start:?} {row:?})");
    ui.settle(view::W, view::H, DT, 120);
    assert!(ghost_rect(&ui).is_none(), "and goes once there");
    // Reduce Motion: it lands in place.
    ui.set_reduced_motion(true);
    let notes = ui.find_label("Release notes").unwrap();
    let first = rect(&ui, "Late night radio, live");
    let high = (notes.0, first[1] + 3.0);
    ui.input(Input::PointerMove { x: notes.0, y: notes.1 });
    ui.input(Input::PointerDown { x: notes.0, y: notes.1 });
    ui.frame(view::W, view::H, DT);
    glide(&mut ui, notes, high);
    ui.input(Input::PointerUp { x: high.0, y: high.1 });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().today.first().map(|t| t.id), Some(4));
    assert!(ty(&ui, 4).abs() < 0.01, "with Reduce Motion it lands in place");
    ui.frame(view::W, view::H, DT);
    assert!(ghost_rect(&ui).is_none(), "its ghost at once");
}

/// A tab dragged over the space's header lights it: dropped, it is saved
/// at the top.
#[test]
fn the_space_header_lights_under_a_drag() {
    let mut ui = browser(PALETTES[2].spec(Appearance::Dark));
    let header = |ui: &Ui| node_as(ui, "Personal", "button");
    assert!(header(&ui)["fill"].is_null(), "clear at rest");
    let from = ui.find_label("Release notes").unwrap();
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(view::W, view::H, DT);
    let mut at = from;
    for i in 1..=40 {
        let r = ui.rect_of(header(&ui)["path"].as_str().unwrap()).unwrap();
        let to = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let t = (i as f32 / 8.0).min(1.0);
        at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.frame(view::W, view::H, DT);
    }
    assert!(!header(&ui)["fill"].is_null(), "lit while a drop would save it");
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.settle(view::W, view::H, DT, 60);
    assert_eq!(ui.read::<view::Browser>().saved.first().map(|t| t.id), Some(4), "saved at the top");
    assert!(header(&ui)["fill"].is_null(), "and the light goes");
}

/// One row and the list's gap.
fn view_pitch() -> f32 {
    secant_kit::chrome::spacing::ROW_HEIGHT + secant_kit::chrome::spacing::ROW_GAP
}

fn focus(ui: &mut Ui, label: &str) {
    focus_as(ui, label, "");
}

/// Tab until `label` (in `role`, unless empty) has focus.
fn focus_as(ui: &mut Ui, label: &str, role: &str) {
    for _ in 0..120 {
        let at = nodes(ui).into_iter().find(|n| n["focused"] == true);
        if at.as_ref().is_some_and(|n| n["label"] == label && (role.is_empty() || n["role"] == role)) {
            return;
        }
        key(ui, Key::Tab, false, view::W, view::H);
    }
    panic!("Tab never reached {label}");
}

fn focused(ui: &Ui) -> String {
    nodes(ui).into_iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_string()).unwrap_or_default()
}

/// The find bar: Enter goes to the next match, Shift-Enter to the
/// previous, Escape closes; the count is a status.
#[test]
fn find_bar_keys() {
    let mut ui = browser(PALETTES[4].spec(Appearance::Light));
    assert_eq!(node(&ui, "3 of 12")["role"], "status");
    focus(&mut ui, "Find in page");
    key(&mut ui, Key::Enter, false, view::W, view::H);
    assert_eq!(ui.read::<view::Browser>().found, 4);
    key(&mut ui, Key::Enter, true, view::W, view::H);
    key(&mut ui, Key::Enter, true, view::W, view::H);
    assert_eq!(ui.read::<view::Browser>().found, 2);
    key(&mut ui, Key::Escape, false, view::W, view::H);
    assert!(!ui.read::<view::Browser>().find);
}

/// Download rows say where they are and offer the button that fits.
#[test]
fn download_rows() {
    let ui = browser(PALETTES[0].spec(Appearance::Dark));
    assert_eq!(node(&ui, "secant-0.4.dmg")["role"], "listitem");
    let mut ui = ui;
    click(&mut ui, "Cancel secant-0.4.dmg", view::W, view::H);
    click(&mut ui, "Show oklab-notes.pdf in folder", view::W, view::H);
    click(&mut ui, "Retry dataset.zip", view::W, view::H);
    let log = ui.read::<view::Browser>().log.clone();
    assert_eq!(log, ["cancel", "reveal", "retry"]);
}

/// The split divider drags only while held, nudges with the arrows, and
/// resets on a double click.
#[test]
fn split_divider_drags_nudges_and_resets() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let before = ui.read::<view::Browser>().split;
    let (x, y) = ui.find_label("Resize split").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerMove { x: x + 80.0, y });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().split, before, "hovering does not drag");
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.frame(view::W, view::H, DT);
    ui.input(Input::PointerMove { x: x - 120.0, y });
    ui.frame(view::W, view::H, DT);
    ui.input(Input::PointerUp { x: x - 120.0, y });
    ui.frame(view::W, view::H, DT);
    let dragged = ui.read::<view::Browser>().split;
    assert!(dragged < before - 0.05, "dragging left narrows the left pane ({before} -> {dragged})");
    ui.input(Input::PointerMove { x: x + 300.0, y });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().split, dragged, "released, moves do nothing");
    focus(&mut ui, "Resize split");
    key(&mut ui, Key::Right, true, view::W, view::H);
    assert!((ui.read::<view::Browser>().split - (dragged + 0.08)).abs() < 1e-4, "Shift-Right nudges four steps");
    assert_eq!(node(&ui, "Resize split")["role"], "separator");
}

/// The landmarks: the sidebar is navigation, the top bar a toolbar, the
/// find bar a search; the command bar's field is a text field with no
/// search group around it.
#[test]
fn landmark_roles() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    assert_eq!(node(&ui, "Sidebar")["role"], "navigation");
    assert_eq!(node(&ui, "Navigation")["role"], "toolbar");
    assert_eq!(node_as(&ui, "Find in page", "search")["role"], "search");
    ui.update::<view::Browser>(|b| b.command = true);
    ui.frame(view::W, view::H, DT);
    assert_eq!(node(&ui, "Search or enter address")["role"], "textfield");
}

/// A part told not to claim its press still acts on it, but the host
/// hears the press as not taken; a claiming one is taken. Both timings.
#[test]
fn a_press_can_act_without_claiming() {
    for on in [PressOn::Release, PressOn::Down] {
        for claims in [true, false] {
            let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
                column().width(300.0).child(
                    row_list(cx, "L").child(tab_row(cx, "T").press_on(on).claims(claims).on_press(|act, _| act.update::<Moved>(|m| m.0 = Some((1, 1))))),
                )
            });
            ui.provide(Moved(None));
            ui.frame(300.0, 100.0, 0.0);
            let (x, y) = ui.find_label("T").unwrap();
            ui.input(Input::PointerMove { x, y });
            let down = ui.input(Input::PointerDown { x, y });
            let up = ui.input(Input::PointerUp { x, y });
            ui.frame(300.0, 100.0, DT);
            assert!(ui.read::<Moved>().0.is_some(), "{on:?} claims {claims}: it acts");
            let taken = if on == PressOn::Down { down } else { up };
            assert_eq!(taken == Handled::Yes, claims, "{on:?} claims {claims}: the host sees it as {taken:?}");
        }
    }
}

/// Where the menu item labelled `label` is, if one is shown.
fn menu_item(ui: &Ui, label: &str) -> Option<(f32, f32)> {
    let n = nodes(ui).into_iter().find(|n| n["label"] == label && n["role"] == "menuitem")?;
    let r = ui.rect_of(n["path"].as_str().unwrap())?;
    Some((r[0] + r[2] / 2.0, r[1] + r[3] / 2.0))
}

/// The content area is one card: its top row is the toolbar
/// (36 points, no rule between it and the page), its top edge is the
/// window's 8-point inset (above the favorites), and every window control
/// (the sidebar toggle, back, forward, reload, the address and its text,
/// the toolbar buttons) is centred on one line, [`CONTROL_AXIS`], where the
/// shell puts the traffic lights. While loading, the glint runs in the
/// gutter over the card.
#[test]
fn the_page_card_wears_the_toolbar_on_the_control_axis() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let rect = |ui: &Ui, label: &str| ui.rect_of(node(ui, label)["path"].as_str().unwrap()).unwrap();
    let centre = |r: [f32; 4]| r[1] + r[3] / 2.0;
    let bar = rect(&ui, "Navigation");
    assert_eq!((bar[1], bar[3]), (WINDOW_INSET, TOOLBAR_HEIGHT), "the toolbar row is the card's top: {bar:?}");
    assert_eq!(CONTROL_AXIS, 26.0, "the toolbar's centre line");
    let shown = nodes(&ui).into_iter().find(|n| n["text"] == "example.com").expect("the address text");
    let mut on_axis = vec![("address text", ui.rect_of(shown["path"].as_str().unwrap()).unwrap())];
    for label in ["Toggle Sidebar", "Back", "Forward", "Reload", "Address", "Copy link", "Split View", "Downloads", "More"] {
        on_axis.push((label, rect(&ui, label)));
    }
    for (label, r) in &on_axis {
        assert!((centre(*r) - CONTROL_AXIS).abs() <= 0.5, "{label} is centred on the control axis: {r:?}");
    }
    // The address sits dead-centre on the page card, even when the left and
    // right button clusters have different counts.
    let address = rect(&ui, "Address");
    let keyed = |ui: &Ui, end: &str| {
        let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(end)).unwrap();
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()
    };
    let (start, end) = (keyed(&ui, "/toolbar/start"), keyed(&ui, "/toolbar/end"));
    let between = (start[0] + start[2] + end[0]) / 2.0;
    assert!(((address[0] + address[2] / 2.0) - between).abs() <= 0.5, "the address is centred between the wings: {address:?}, {start:?}, {end:?}");
    assert!(((address[0] + address[2] / 2.0) - (bar[0] + bar[2] / 2.0)).abs() <= 0.5, "the address is dead-centre on the card: {address:?}, {bar:?}");
    // The card rises above the favorites; the lights row comes first.
    let first_tile = rect(&ui, view::SITES[0].name);
    assert!(first_tile[1] >= WINDOW_INSET + TOOLBAR_HEIGHT, "the favorites start below the traffic-light row: {first_tile:?}");
    assert!(bar[1] < first_tile[1]);
    // The toolbar row's bare space and the lights row move the window;
    // their controls do not.
    assert!(ui.window_drag_at(bar[0] + 130.0, CONTROL_AXIS));
    assert!(ui.window_drag_at(160.0, CONTROL_AXIS));
    for label in ["Toggle Sidebar", "Back", "Address", "More"] {
        let r = rect(&ui, label);
        assert!(!ui.window_drag_at(r[0] + r[2] / 2.0, centre(r)), "{label} does not move the window");
    }
    // One card: no rule between the toolbar row and the page. Down a
    // column clear of text, the row's last pixels and the page's first are
    // the same colour.
    let image = secant::gpu::snapshot(ui.scene(), view::W, view::H, 1.0).expect("a GPU");
    let x = (bar[0] + 110.0) as u32;
    let seam = (bar[1] + bar[3]) as u32;
    let below = image.pixel(x, seam + 3);
    for y in seam - 3..seam + 3 {
        let at = image.pixel(x, y);
        assert!((0..3).all(|c| at[c].abs_diff(below[c]) <= 3), "no rule between the toolbar and the page: row {y} is {at:?}, the page {below:?}");
    }
    // Loading: the glint runs in the gutter over the card.
    assert!(nodes(&ui).iter().all(|n| n["label"] != "Loading" || n["role"] != "progressbar" || ui.rect_of(n["path"].as_str().unwrap()).unwrap()[1] > 100.0));
    ui.update::<view::Browser>(|b| b.loading = true);
    // Past the glint's 150 ms delay.
    for _ in 0..12 {
        ui.frame(view::W, view::H, DT);
    }
    let glint = nodes(&ui).into_iter().find(|n| n["label"] == "Loading" && ui.rect_of(n["path"].as_str().unwrap()).unwrap()[1] < WINDOW_INSET).expect("the glint in the gutter");
    let g = ui.rect_of(glint["path"].as_str().unwrap()).unwrap();
    assert!(
        (59.5..=68.5).contains(&g[2]) && g[3] == 3.0 && ((g[0] + g[2] / 2.0) - (bar[0] + bar[2] / 2.0)).abs() <= 0.5,
        "a centred 60..68x3 breathing pill in the gutter: {g:?}, bar={bar:?}"
    );
}

/// The sidebar's edge resizes it: a drag reports the
/// width under the pointer, clamped to 160..420; hovering does nothing;
/// the favorites reflow to the width; it never moves the window.
#[test]
fn the_sidebar_edge_resizes_it() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let edge = node(&ui, "Resize sidebar");
    assert_eq!(edge["role"], "separator");
    assert_eq!(edge["cursor"], "col-resize");
    let r = ui.rect_of(edge["path"].as_str().unwrap()).unwrap();
    assert_eq!(r[2], 12.0);
    let start = view::SidebarWidth::default().0;
    assert!((r[0] + 6.0 - start).abs() < 0.5, "straddling the edge: {r:?}");
    let (x, y) = (r[0] + 6.0, 400.0);
    assert!(!ui.window_drag_at(x, y));
    ui.input(Input::PointerMove { x: x - 4.0, y });
    ui.input(Input::PointerMove { x: x + 4.0, y });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::SidebarWidth>().0, start, "moving over it without the button does not resize");
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    for to in [300.0, 250.3, 100.0] {
        ui.input(Input::PointerMove { x: to, y });
        ui.frame(view::W, view::H, DT);
    }
    assert_eq!(ui.read::<view::SidebarWidth>().0, 160.0, "clamped at 160");
    ui.input(Input::PointerMove { x: 900.0, y });
    ui.frame(view::W, view::H, DT);
    ui.input(Input::PointerUp { x: 900.0, y });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::SidebarWidth>().0, 420.0, "clamped at 420");
    ui.input(Input::PointerMove { x: 250.0, y });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::SidebarWidth>().0, 420.0, "released, moves do nothing");
    // At 420 five fit, so the twelve favorites stand in three even rows of
    // four, at once (no settling).
    let row_of = |ui: &Ui, label: &str| ui.find_label(label).unwrap().1;
    assert_eq!(row_of(&ui, "Calendar"), row_of(&ui, "Books"), "four across");
    assert!(row_of(&ui, "Mail") > row_of(&ui, "Books"), "and the fifth on the next row");
}

/// Dragging the sidebar's edge is cheap and immediate: over 200 steps each
/// frame builds once and runs no memo (the page and the tab lists are
/// reused), reshapes no sidebar text, and costs the same at the end as at the start; and the
/// width, the edge and the tiles are where the pointer says in the frame
/// it moved, with nothing springing after it.
#[test]
fn a_sidebar_drag_costs_little_and_lands_at_once() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.settle(view::W, view::H, DT, 120);
    let start = view::SidebarWidth::default().0;
    let (x, y) = (start, 400.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.frame(view::W, view::H, DT);
    let mut costs = Vec::new();
    for step in 0..200 {
        // Twice out to 420 and in to 160, a few points a frame.
        let swing = (step as f32 * std::f32::consts::TAU / 100.0).sin();
        let to = start + if swing > 0.0 { 230.0 } else { 50.0 } * swing;
        let before = ui.stats();
        ui.input(Input::PointerMove { x: to, y });
        ui.frame(view::W, view::H, DT);
        let after = ui.stats();
        costs.push((after.builds - before.builds, after.memo_runs - before.memo_runs, after.shapes - before.shapes, after.measures - before.measures));
        let want = to.round().clamp(160.0, 420.0);
        assert_eq!(ui.read::<view::SidebarWidth>().0, want, "step {step}");
        let edge = ui.rect_of(node(&ui, "Resize sidebar")["path"].as_str().unwrap()).unwrap();
        assert!((edge[0] + 6.0 - want).abs() < 0.01, "step {step}: the edge is at {} in the frame the width became {want}", edge[0] + 6.0);
        let grid = node(&ui, "Favorites")["path"].as_str().unwrap().to_string();
        let end = nodes(&ui)
            .iter()
            .filter(|n| n["role"] == "tab" && n["path"].as_str().is_some_and(|p| p.starts_with(&grid)))
            .map(|n| n["rect"][0].as_f64().unwrap() as f32 + n["rect"][2].as_f64().unwrap() as f32)
            .fold(0.0f32, f32::max);
        assert!(end <= want - 7.0 + 0.01 && end >= want - 7.0 - 5.0, "step {step}: the last tile ends at {end} (sidebar {want}; tile widths are floored)");
    }
    ui.input(Input::PointerUp { x: start, y });
    eprintln!("per frame (builds, memo runs, shapes, measures): first {:?} last {:?}", &costs[..5], &costs[195..]);
    let most = |f: fn(&(u64, u64, u64, u64)) -> u64| costs.iter().map(f).max().unwrap();
    assert_eq!(most(|c| c.0), 1, "one build a frame");
    assert_eq!(most(|c| c.1), 0, "no memo runs: the page, tab lists and notice are reused");
    // The page's two wrapped paragraphs wrap again as it narrows (in the
    // browser that page is web content); nothing in the sidebar reshapes.
    assert_eq!(most(|c| c.2), 2, "only the page's two paragraphs are shaped again");
    // Layout measures the texts whose boxes changed width (cache hits for
    // the shaper); the second lap costs what the first did.
    let lap = |r: std::ops::Range<usize>| costs[r].iter().map(|c| c.3).sum::<u64>();
    let (first, second) = (lap(1..100), lap(101..200));
    assert!(second <= first, "flat: the second lap measured {second}, the first {first}");
    // (The space rail's icons are measured again as it squeezes them.)
    assert!(most(|c| c.3) <= 128, "small: at most {} measures in a frame", most(|c| c.3));
}

fn sheet_column(ui: &Ui, which: &str) -> Option<[f32; 4]> {
    let path = nodes(ui).into_iter().find_map(|n| n["path"].as_str().filter(|p| p.contains("space-sheet/") && p.ends_with(&format!("/{which}"))).map(String::from))?;
    ui.rect_of(&path)
}

fn has_tab(ui: &Ui, title: &str) -> bool {
    nodes(ui).iter().any(|n| n["label"] == title && n["role"] == "tab")
}

fn swipe_event(ui: &mut Ui, at: (f32, f32), dx: f32, phase: ScrollPhase) {
    ui.input(Input::Scroll { x: at.0, y: at.1, dx, dy: 0.0, precise: true, phase });
    ui.frame(view::W, view::H, DT);
}

/// Two fingers sideways over the sidebar (over its tab list, which scrolls
/// up and down) swipe between spaces: the sheet follows
/// the fingers with the next space's column beside it and the frame's
/// colour on its way, a release past half commits (the space switches at
/// the release) and the sheet settles on 16 ms ticks, then the
/// steady column shows the new space's rows.
#[test]
fn a_two_finger_swipe_slides_the_spaces_and_commits_past_half() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let at = ui.find_label("Release notes").unwrap();
    let width = view::SidebarWidth::default().0 - 2.0 * secant_kit::chrome::spacing::SIDEBAR_INSET;
    assert!(sheet_column(&ui, "anchor").is_none() && has_tab(&ui, "Release notes") && !has_tab(&ui, "Inbox"));
    swipe_event(&mut ui, at, 0.0, ScrollPhase::Began);
    let mut xs = Vec::new();
    for _ in 0..5 {
        swipe_event(&mut ui, at, -25.0, ScrollPhase::Changed);
        xs.push(sheet_column(&ui, "anchor").expect("the sheet shows while the fingers move")[0]);
    }
    assert!(xs.windows(2).all(|w| w[1] < w[0]), "the anchor follows the fingers left: {xs:?}");
    let neighbour = sheet_column(&ui, "neighbour").expect("the next space's column");
    let anchor = sheet_column(&ui, "anchor").unwrap();
    assert!((neighbour[0] - anchor[0] - width).abs() < 0.5, "beside it, a sidebar's width on: {anchor:?} {neighbour:?}");
    assert!(has_tab(&ui, "Inbox"), "showing Work's rows");
    let motion = ui.read::<view::Spaces>().motion(0.0, false).map(|m| (m.from, m.to));
    assert_eq!(motion, Some((view::Colour::Space(0), 1)), "the frame travels from Personal's colour to Work's");
    assert_eq!(ui.read::<view::Browser>().space, 0, "nothing switches until the fingers lift");
    swipe_event(&mut ui, at, 0.0, ScrollPhase::Ended);
    assert_eq!(ui.read::<view::Browser>().space, 1, "past half, the release switches to Work");
    // The settle: monotone toward one width over, done in well under half
    // a second, then the steady column.
    let mut settle = Vec::new();
    while let Some(r) = sheet_column(&ui, "anchor") {
        settle.push(r[0]);
        ui.frame(view::W, view::H, DT);
        assert!(settle.len() < 40, "the sheet settles: {settle:?}");
    }
    assert!(settle.windows(2).all(|w| w[1] <= w[0] + 0.01), "it settles one way: {settle:?}");
    assert!(has_tab(&ui, "Inbox") && !has_tab(&ui, "Release notes"), "Work's rows, steady");
    assert_eq!(node_as(&ui, "Work", "tab")["selected"], true, "and the rail says so");
}

/// A short swipe springs back; up-and-down scrolling over the tabs never
/// swipes.
#[test]
fn a_short_swipe_springs_back_and_vertical_scrolls_stay_the_lists() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let at = ui.find_label("Release notes").unwrap();
    swipe_event(&mut ui, at, 0.0, ScrollPhase::Began);
    swipe_event(&mut ui, at, -20.0, ScrollPhase::Changed);
    assert!(sheet_column(&ui, "anchor").is_some());
    swipe_event(&mut ui, at, 0.0, ScrollPhase::Ended);
    ui.settle(view::W, view::H, DT, 60);
    assert_eq!(ui.read::<view::Browser>().space, 0, "under half, slowly: back to Personal");
    assert!(sheet_column(&ui, "anchor").is_none() && has_tab(&ui, "Release notes"));
    let settled = ui.read::<view::Spaces>().swipe.swipe;
    ui.input(Input::Scroll { x: at.0, y: at.1, dx: 0.0, dy: 0.0, precise: true, phase: ScrollPhase::Began });
    for _ in 0..4 {
        ui.input(Input::Scroll { x: at.0, y: at.1, dx: 1.0, dy: -20.0, precise: true, phase: ScrollPhase::Changed });
        ui.frame(view::W, view::H, DT);
    }
    ui.input(Input::Scroll { x: at.0, y: at.1, dx: 0.0, dy: 0.0, precise: true, phase: ScrollPhase::Ended });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Spaces>().swipe.swipe, settled, "up and down is the list's: no swipe began");
    assert!(sheet_column(&ui, "anchor").is_none());
}

/// A rail pick and Ctrl+digit switch at once and slide the columns over
/// 200 ms on an ease-out (the incoming column from the side it lies on).
#[test]
fn a_rail_pick_and_ctrl_digit_slide_over_200_ms() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let work = ui.rect_of(node_as(&ui, "Work", "tab")["path"].as_str().unwrap()).unwrap();
    let (x, y) = (work[0] + work[2] / 2.0, work[1] + work[3] / 2.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().space, 1, "the pick switches at once");
    let mut xs = Vec::new();
    while let Some(r) = sheet_column(&ui, "anchor") {
        xs.push(r[0]);
        ui.frame(view::W, view::H, DT);
        assert!(xs.len() < 20, "done in 200 ms: {xs:?}");
    }
    assert!((10..=13).contains(&xs.len()), "about 12 frames at 60 Hz: {xs:?}");
    assert!(xs.windows(2).all(|w| w[1] < w[0]), "Work comes in from the right: {xs:?}");
    // The list is seeded anew after a slide: Work's rows land still, no
    // arrival cascade.
    for _ in 0..3 {
        let holders: Vec<f32> = nodes(&ui).into_iter().filter(|n| n["path"].as_str().unwrap().rsplit('/').next().unwrap().starts_with("holding-")).map(|n| ui.rect_of(n["path"].as_str().unwrap()).unwrap()[3]).collect();
        assert!(!holders.is_empty() && holders.iter().all(|&h| h == ROW), "no cascade after the slide: {holders:?}");
        ui.frame(view::W, view::H, DT);
    }
    // The list learned Work's rows as it came back: a new tab is the only
    // one to grow in.
    ui.update::<view::Browser>(|b| b.today.push(new_tab(990)));
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let short: Vec<String> = nodes(&ui)
        .into_iter()
        .filter(|n| n["path"].as_str().unwrap().rsplit('/').next().unwrap().starts_with("holding-") && ui.rect_of(n["path"].as_str().unwrap()).unwrap()[3] < ROW)
        .map(|n| n["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string())
        .collect();
    assert_eq!(short, ["holding-990"], "only the new tab grows in");
    ui.settle(view::W, view::H, DT, 30);
    // Ease-out: most of the way in the first half.
    let (first, last) = (xs[0], *xs.last().unwrap());
    let half = xs[xs.len() / 2];
    assert!((first - half) > 0.7 * (first - last), "ease-out: {xs:?}");
    assert!(has_tab(&ui, "Inbox"));
    ui.input(Input::KeyDown { key: Key::Char('3'), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().space, 2, "Ctrl+3 is Research");
    ui.settle(view::W, view::H, DT, 30);
    assert!(has_tab(&ui, "Colour appearance models"));
    // And back with Ctrl+1: Personal's rows are as they were left.
    ui.input(Input::KeyDown { key: Key::Char('1'), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    ui.settle(view::W, view::H, DT, 30);
    assert_eq!(ui.read::<view::Browser>().space, 0);
    assert!(has_tab(&ui, "Release notes") && has_tab(&ui, "Field notes"));
}

/// With Reduce Motion, a space switch lands at once: no slide.
#[test]
fn spaces_switch_without_sliding_under_reduce_motion() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.set_reduced_motion(true);
    ui.frame(view::W, view::H, DT);
    ui.input(Input::KeyDown { key: Key::Char('2'), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().space, 1);
    assert!(sheet_column(&ui, "anchor").is_none(), "no sheet: Work's rows at once");
    assert!(has_tab(&ui, "Inbox"));
}

/// A pick mid-slide travels on from the colour on screen (the last frame's
/// theme): the frame never jumps.
#[test]
fn a_pick_mid_slide_carries_the_colour_on() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let base = secant::theme::Theme::resolve(PALETTES[0].spec(Appearance::Dark));
    let ctrl = |ui: &mut Ui, c| ui.input(Input::KeyDown { key: Key::Char(c), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    ctrl(&mut ui, '2');
    for _ in 0..5 {
        ui.frame(view::W, view::H, DT);
    }
    let shown = ui.read::<view::Spaces>().motion(ui.now(), false).expect("mid-slide").theme(&base);
    assert_ne!(shown, view::space_theme(&base, 1), "partway, not yet Work's");
    ctrl(&mut ui, '3');
    let fresh = ui.read::<view::Spaces>().motion(ui.now(), false).expect("the new slide");
    assert_eq!(fresh.theme(&base), shown, "the new slide starts from the colour on screen");
    ui.settle(view::W, view::H, DT, 30);
    assert!(ui.read::<view::Spaces>().motion(ui.now(), false).is_none());
}

/// A mouse wheel's horizontal notches swipe too (no Began, no Ended), and
/// the swipe ends on silence: 90 ms after the last notch it is released on
/// its own (a commit, here), with no other input.
#[test]
fn a_wheel_swipe_releases_after_its_silence() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let r = ui.rect_of(node_as(&ui, "Tabs", "scrollarea")["path"].as_str().unwrap()).unwrap();
    let at = (r[0] + r[2] / 2.0, r[1] + 40.0);
    let notch = |ui: &mut Ui, dx: f32, dy: f32| {
        ui.input(Input::Scroll { x: at.0, y: at.1, dx, dy, precise: false, phase: ScrollPhase::Wheel });
        ui.frame(view::W, view::H, DT);
    };
    for _ in 0..3 {
        notch(&mut ui, -3.0, 0.0);
    }
    assert!(sheet_column(&ui, "neighbour").is_some(), "three notches left: Work's column comes in");
    assert_eq!(ui.read::<view::Browser>().space, 0, "nothing switches mid-swipe");
    // The notch was heard at the last frame before it: 83 ms of silence
    // after four more frames, still held.
    for _ in 0..4 {
        ui.frame(view::W, view::H, DT);
    }
    assert_eq!(ui.read::<view::Browser>().space, 0, "not silent long enough yet");
    ui.frame(view::W, view::H, DT);
    assert_eq!(ui.read::<view::Browser>().space, 1, "past half and silent: the swipe released onto Work");
    ui.settle(view::W, view::H, DT, 60);
    assert!(sheet_column(&ui, "anchor").is_none() && has_tab(&ui, "Inbox"), "settled on Work's rows");
}


// --- The top bar's motions --------------------------------------------------

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The glint's capsule rect and active fill opacity/gradient flag, if showing.
fn glint_state(ui: &Ui) -> Option<([f32; 4], f32, bool)> {
    let all = nodes(ui);
    let track = all.iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/glint")) && n["role"] == "progressbar")?;
    let track_path = track["path"].as_str().unwrap();
    let rect = ui.rect_of(track_path)?;
    let prefix = format!("{track_path}/");
    let fill = all
        .iter()
        .find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/glint-fill") && p.starts_with(&prefix)))
        .or_else(|| all.iter().find(|n| n["path"].as_str().unwrap().starts_with(&prefix)))?;
    Some((rect, fill["opacity"].as_f64().unwrap_or(1.0) as f32, fill["gradient"].is_number()))
}

fn glint_light(ui: &Ui) -> Option<(f32, bool)> {
    glint_state(ui).map(|(_, o, g)| (o, g))
}

/// The page-loading indicator has four stages:
/// 1. Breathing pill (`0..3.0s`): 2 smooth sine breaths (`1.5s` each) rising
///    from 0, peaking at `0.75s` and `2.25s`.
/// 2. Quick load (`~0.25s`): gentle whisper breath that smoothly exhales over
///    `~0.32s`; sub-30ms blip shows nothing.
/// 3. Bloom morph (`3.0..3.7s`) into `160pt` sliding track (`3.7s+`) with
///    left-to-right fill and drain sweeps over a persistent subtle rail.
/// 4. Completion from sliding: contracts symmetrically back toward center while
///    fading out over `0.42s`.
#[test]
fn the_glint_waits_then_fades_in_and_out() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.update::<view::Browser>(|b| b.loading = true);
    ui.frame(view::W, view::H, DT);
    let t0 = ui.now();

    // Stage 1: breathing pill peaks around 0.75s (~68pt wide, ~0.78 opacity).
    while ui.now() - t0 < 0.75 {
        ui.frame(view::W, view::H, DT);
    }
    let (peak_r, peak_o, _) = glint_state(&ui).expect("breathing pill at peak 1");
    assert!((peak_r[2] - 68.0).abs() < 1.5, "breathing peak width ~68pt, got {}", peak_r[2]);
    assert!(peak_o > 0.70, "breathing peak opacity > 0.70, got {peak_o}");

    // Trough around 1.50s fades cleanly near zero before breath 2.
    while ui.now() - t0 < 1.50 {
        ui.frame(view::W, view::H, DT);
    }
    let trough_o = glint_light(&ui).map_or(0.0, |(o, _)| o);
    assert!(trough_o < 0.06, "breathing trough near 0, got {trough_o}");

    // Stage 2 -> Stage 3: by 3.50s the capsule has bloomed symmetrically to the 160pt sliding track.
    while ui.now() - t0 < 3.50 {
        ui.frame(view::W, view::H, DT);
    }
    let (track_r, _, _) = glint_state(&ui).expect("bloomed 160pt track");
    assert!((track_r[2] - 160.0).abs() < 1.0, "sliding track width 160pt, got {}", track_r[2]);
    let cx_peak = peak_r[0] + peak_r[2] / 2.0;
    let cx_track = track_r[0] + track_r[2] / 2.0;
    assert!((cx_peak - cx_track).abs() < 1.0, "bloom stays centered ({cx_peak} vs {cx_track})");

    // Stage 3: advance into a sliding sweep (~4.25s) and verify the fill travels across the 160pt track.
    while ui.now() - t0 < 4.25 {
        ui.frame(view::W, view::H, DT);
    }
    let (sweep_r, sweep_o, _) = glint_state(&ui).expect("sliding sweep active");
    assert!((sweep_r[2] - 160.0).abs() < 1.0 && sweep_o > 0.75, "sweep on 160pt rail: {sweep_r:?} {sweep_o}");

    // Stage 4: finishing during Stage 3 contracts symmetrically toward center and fades out over 0.42s.
    ui.update::<view::Browser>(|b| b.loading = false);
    for _ in 0..10 {
        ui.frame(view::W, view::H, DT);
    }
    let (contract_r, contract_o, _) = glint_state(&ui).expect("contracting on completion");
    assert!(contract_r[2] < 150.0 && contract_r[2] > 56.0, "contracted width {}, expected 56..150", contract_r[2]);
    assert!(contract_o > 0.0 && contract_o < 0.85, "fading during contraction: {contract_o}");
    for _ in 0..25 {
        ui.frame(view::W, view::H, DT);
    }
    assert!(glint_light(&ui).is_none(), "gone after the 420 ms contraction fade-out");

    // Quick load (~250ms): gives a gentle whisper breath and smoothly exhales instead of snapping off.
    ui.update::<view::Browser>(|b| b.loading = true);
    let q0 = ui.now();
    while ui.now() - q0 < 0.25 {
        ui.frame(view::W, view::H, DT);
    }
    let quick_before = glint_light(&ui).map_or(0.0, |(o, _)| o);
    assert!(quick_before > 0.08 && quick_before < 0.35, "quick load whisper breath: {quick_before}");
    ui.update::<view::Browser>(|b| b.loading = false);
    for _ in 0..5 {
        ui.frame(view::W, view::H, DT);
    }
    let quick_mid = glint_light(&ui).map_or(0.0, |(o, _)| o);
    assert!(quick_mid > 0.0 && quick_mid < quick_before, "quick load smoothly exhales: {quick_before} -> {quick_mid}");
    for _ in 0..20 {
        ui.frame(view::W, view::H, DT);
    }
    assert!(glint_light(&ui).is_none(), "quick load exhale completes cleanly");

    // Instant sub-30ms blip shows nothing.
    ui.update::<view::Browser>(|b| b.loading = true);
    ui.frame(view::W, view::H, DT);
    ui.update::<view::Browser>(|b| b.loading = false);
    for _ in 0..10 {
        ui.frame(view::W, view::H, DT);
        assert!(glint_light(&ui).is_none_or(|(o, _)| o == 0.0), "an instant blip shows nothing");
    }
}

/// Under Reduce Motion the glint is a still, quiet line: there once the
/// delay is past, gone the moment the load ends.
#[test]
fn under_reduce_motion_the_glint_is_a_still_line() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.set_reduced_motion(true);
    ui.update::<view::Browser>(|b| b.loading = true);
    for _ in 0..8 {
        ui.frame(view::W, view::H, DT);
    }
    assert!(glint_light(&ui).is_none());
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let (opacity, gradient) = glint_light(&ui).expect("the still line");
    assert!((opacity - 0.4).abs() < 0.01 && !gradient, "a flat line at 0.4: {opacity} {gradient}");
    ui.frame_at(view::W, view::H, ui.now() + 2.0);
    assert_eq!(glint_light(&ui).map(|(o, _)| o), Some(opacity), "and it stays still");
    ui.update::<view::Browser>(|b| b.loading = false);
    ui.frame(view::W, view::H, DT);
    assert!(glint_light(&ui).is_none(), "gone at once");
}

/// A toolbar glyph's sideways shift from its place, and its turn in
/// degrees, as drawn.
fn glyph_motion(ui: &Ui, label: &str) -> (f32, f32) {
    // Drawn centres, so the button's own press scale (about its centre)
    // is not taken for the glyph's lean.
    let centre = |n: &Value| {
        let r: Vec<f32> = n["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        let xf: Vec<f32> = n["transform"].as_array().map_or(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0], |a| a.iter().map(|v| v.as_f64().unwrap() as f32).collect());
        let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        (xf[0] * cx + xf[2] * cy + xf[4], xf[1].atan2(xf[0]).to_degrees(), xf[0].hypot(xf[1]))
    };
    let button = node_as(ui, label, "button");
    let path = format!("{}/", button["path"].as_str().unwrap());
    let glyph = nodes(ui)
        .into_iter()
        .find(|n| n["path"].as_str().is_some_and(|p| p.starts_with(&path) && !p.ends_with("/plate")))
        .expect("the glyph");
    let ((bx, _, scale), (gx, turn, _)) = (centre(&button), centre(&glyph));
    ((gx - bx) / scale, turn)
}

fn press_down(ui: &mut Ui, label: &str) -> (f32, f32) {
    let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("{label:?} is on screen"));
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.frame(view::W, view::H, DT);
    (x, y)
}

/// Back acts as the button goes down, and its glyph leans 1.5 points back
/// while held (in over 90 ms), settling over 240 ms once let go; Reduce
/// Motion keeps the press and drops the lean.
#[test]
fn back_acts_on_the_press_and_leans_while_held() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let (x, y) = press_down(&mut ui, "Back");
    assert_eq!(ui.read::<view::Browser>().log.last().map(String::as_str), Some("back"), "on the press, before the release");
    assert_eq!(glyph_motion(&ui, "Back").0, 0.0, "the press's own frame: from rest");
    ui.frame(view::W, view::H, DT);
    let first = glyph_motion(&ui, "Back").0;
    for _ in 0..5 {
        ui.frame(view::W, view::H, DT);
    }
    let held = glyph_motion(&ui, "Back").0;
    assert!(first < 0.0 && first > held, "on its way: {first} then {held}");
    assert!((held + 1.5).abs() < 0.08, "leaning 1.5 points back: {held}");
    ui.input(Input::PointerUp { x, y });
    let mut back = Vec::new();
    for _ in 0..16 {
        ui.frame(view::W, view::H, DT);
        back.push(glyph_motion(&ui, "Back").0);
    }
    assert!(back[3] < -0.05 && back[3] > held, "settling, not snapping: {back:?}");
    assert!(back.last().unwrap().abs() < 0.01, "home in 240 ms: {back:?}");
    ui.set_reduced_motion(true);
    press_down(&mut ui, "Back");
    for _ in 0..6 {
        ui.frame(view::W, view::H, DT);
    }
    assert!(glyph_motion(&ui, "Back").0.abs() < 0.01, "no lean under Reduce Motion");
    assert_eq!(ui.read::<view::Browser>().log.iter().filter(|l| *l == "back").count(), 2, "but the press still goes back");
}

/// A long press parks the arrow at a quarter turn. Releasing outside the
/// button must still unwind it, without firing a second reload.
#[test]
fn reload_winds_on_down_and_holds_until_release() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    press_down(&mut ui, "Reload");
    assert!(ui.read::<view::Browser>().loading, "reloading on the press");
    ui.frame(view::W, view::H, DT);
    let first = glyph_motion(&ui, "Reload").1;
    assert!((1.0..80.0).contains(&first), "starts winding on down: {first}");
    for i in 0..60 {
        ui.frame(view::W, view::H, DT);
        if i == 12 || i == 59 {
            let held = glyph_motion(&ui, "Reload").1;
            assert!((held - 90.0).abs() < 0.1, "held at a quarter turn: {held}");
        }
    }
    ui.input(Input::PointerUp { x: 1.0, y: 1.0 });
    let mut previous = 90.1;
    for _ in 0..11 {
        ui.frame(view::W, view::H, DT);
        let angle = glyph_motion(&ui, "Reload").1;
        assert!(angle >= 0.0 && angle <= previous, "unwinds once: {previous} -> {angle}");
        previous = angle;
    }
    assert!(previous < 0.01);
    for _ in 0..8 {
        ui.frame(view::W, view::H, DT);
    }
    assert!(glyph_motion(&ui, "Stop").1.abs() < 0.01);
    assert_eq!(ui.read::<view::Browser>().log.iter().filter(|l| *l == "reload").count(), 1);
    // From the keyboard: the load stopped, focus Reload, Enter.
    ui.update::<view::Browser>(|b| b.loading = false);
    ui.frame(view::W, view::H, DT);
    focus_as(&mut ui, "Reload", "button");
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, DT);
    let first = glyph_motion(&ui, "Reload").1;
    assert!(first > 10.0 && first < 85.0, "keyboard Enter flicks clockwise from upright: {first}");
}

#[test]
fn reload_fast_clicks_still_flick_and_longer_clicks_turn_farther() {
    let flick = |frames, reduced| {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        ui.set_reduced_motion(reduced);
        let (x, y) = ui.find_label("Reload").unwrap();
        ui.input(Input::PointerDown { x, y });
        for _ in 0..frames {
            ui.frame(view::W, view::H, DT);
        }
        ui.input(Input::PointerUp { x, y });
        let mut peak = 0.0_f32;
        for _ in 0..10 {
            ui.frame(view::W, view::H, DT);
            peak = peak.max(glyph_motion(&ui, "Reload").1);
        }
        assert!(ui.read::<view::Browser>().loading);
        peak
    };
    let tap = flick(0, false);
    let click = flick(5, false);
    assert!((30.0..55.0).contains(&tap) && (60.0..90.0).contains(&click), "tap {tap}, click {click}");
    assert_eq!(flick(0, true), 0.0);
}

#[test]
fn compact_reload_rests_while_held_and_represses_from_the_current_angle() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        reload_button(cx, false, 0, |_| {}, |_| {}).compact(true).into()
    });
    ui.frame(view::W, view::H, 0.0);
    let (x, y) = press_down(&mut ui, "Reload");
    ui.settle(view::W, view::H, DT, 90);
    assert!(!ui.animating(), "holding a settled arrow needs no animation frames");
    assert!((glyph_motion(&ui, "Reload").1 - 90.0).abs() < 0.1);
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    ui.frame(view::W, view::H, 0.06);
    let returning = glyph_motion(&ui, "Reload").1;
    assert!((20.0..70.0).contains(&returning), "partway back: {returning}");
    ui.input(Input::PointerDown { x, y });
    ui.frame(view::W, view::H, 0.0);
    assert!((glyph_motion(&ui, "Reload").1 - returning).abs() < 0.1, "no jump on a second press");
    ui.frame(view::W, view::H, DT);
    assert!(glyph_motion(&ui, "Reload").1 > returning);
}

/// Copy link turns the pill to "Copied": the address fades
/// under it and the words rise 3 points in over 160 ms, the pill's width
/// held; 1.2 s later it is the address again. Under Reduce Motion the
/// words change and nothing moves.
#[test]
fn copy_link_turns_the_pill_to_copied() {
    for reduced in [false, true] {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        ui.set_reduced_motion(reduced);
        let pill = || -> Box<dyn Fn(&Ui) -> [f32; 4]> { Box::new(|ui: &Ui| ui.rect_of(node_as(ui, "Address", "textfield")["path"].as_str().unwrap()).unwrap()) };
        let before = pill()(&ui);
        let copied = |ui: &Ui| nodes(ui).into_iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/copied")));
        let address_opacity = |ui: &Ui| nodes(ui).into_iter().find(|n| n["text"] == "example.com").unwrap()["opacity"].as_f64().unwrap_or(1.0) as f32;
        click(&mut ui, "Copy link", view::W, view::H);
        let t0 = ui.now();
        let mut rises = Vec::new();
        while ui.now() - t0 < 0.2 {
            let c = copied(&ui).expect("Copied, at once");
            let r = ui.rect_of(c["path"].as_str().unwrap()).unwrap();
            let shown = c["opacity"].as_f64().unwrap_or(1.0) as f32;
            rises.push((r[1] - pill()(&ui)[1], shown, address_opacity(&ui)));
            ui.frame(view::W, view::H, DT);
        }
        let last = *rises.last().unwrap();
        assert!(last.0.abs() < 0.05 && last.1 > 0.99 && last.2 < 0.01, "in: {rises:?}");
        if reduced {
            assert!(rises.iter().all(|r| r.0.abs() < 0.05 && r.1 > 0.99), "no rise, no fade: {rises:?}");
        } else {
            assert!(rises[1].0 > 0.5 && rises[1].1 < 0.9 && rises[1].2 > 0.1, "rising in, the address fading: {rises:?}");
        }
        assert_eq!(pill()(&ui)[2], before[2], "the pill keeps its width");
        while ui.now() - t0 < 1.15 {
            ui.frame(view::W, view::H, DT);
        }
        assert!(copied(&ui).is_some(), "held past a second");
        for _ in 0..8 {
            ui.frame(view::W, view::H, DT);
        }
        assert!(copied(&ui).is_none() && address_opacity(&ui) > 0.99, "the address again after 1.2 s");
    }
}

/// The command bar rises 6 points into place
/// and fades in over 160 ms on the house ease-out, the window dimming
/// with it (to 0.45 over a dark theme); closing is a cut. Under Reduce
/// Motion it is there on its first frame.
#[test]
fn the_command_bar_rises_in_over_160_ms() {
    for reduced in [false, true] {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        ui.set_reduced_motion(reduced);
        // Both are named; the modal layer holds the panel.
        let named = |ui: &Ui| {
            let mut all: Vec<Value> = nodes(ui).into_iter().filter(|n| n["label"] == "Command bar").collect();
            all.sort_by_key(|n| n["path"].as_str().unwrap().len());
            all
        };
        let panel = |ui: &Ui| named(ui).pop().filter(|_| named(ui).len() == 2);
        let modal = |ui: &Ui| named(ui).into_iter().next();
        ui.update::<view::Browser>(|b| b.command = true);
        ui.frame(view::W, view::H, DT);
        let t0 = ui.now();
        let mut seen = Vec::new();
        for _ in 0..12 {
            let p = panel(&ui).expect("the bar");
            let opacity = p["opacity"].as_f64().unwrap_or(1.0) as f32;
            let rise = p["transform"].as_array().map_or(0.0, |xf| xf[5].as_f64().unwrap() as f32);
            let scrim = modal(&ui).unwrap()["alpha"].as_f64().unwrap_or(0.0) as f32;
            let t = (ui.now() - t0) as f32;
            let want = if reduced { 1.0 } else { ease(t / 0.16) };
            assert!((opacity - want).abs() < 0.02 && (rise - 6.0 * (1.0 - want)).abs() < 0.05 && (scrim - 0.45 * want).abs() < 0.02, "at {t:.3}s: opacity {opacity}, rise {rise}, scrim {scrim}; expected {want}");
            seen.push(opacity);
            ui.frame(view::W, view::H, DT);
        }
        if !reduced {
            assert!(seen[0] < 0.05 && seen[4] > 0.6, "fading in: {seen:?}");
        }
        assert_eq!(*seen.last().unwrap(), 1.0);
        ui.update::<view::Browser>(|b| b.command = false);
        ui.frame(view::W, view::H, DT);
        assert!(panel(&ui).is_none(), "closing is a cut");
    }
}

fn rect_by_path_end(ui: &Ui, end: &str) -> Option<[f32; 4]> {
    nodes(ui).into_iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with(end))).map(|n| ui.rect_of(n["path"].as_str().unwrap()).unwrap())
}

fn new_tab(id: u32) -> view::Tab {
    view::Tab { id, title: view::SITES[1].name, site: 1, audio: Audio::Silent, loading: false, loaded: false }
}

/// A tab arriving in Today grows in: 0 to its full height over
/// 140 ms on the house ease-out, its ink in over the last 60%. A tab
/// closed collapses where it was over 100 ms, easing in, its ink gone by
/// 40%. More than 8 at once land still, and so does everything under
/// Reduce Motion.
#[test]
fn tabs_grow_in_and_collapse_out() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.update::<view::Browser>(|b| b.today.push(new_tab(900)));
    ui.frame(view::W, view::H, DT);
    let t0 = ui.now();
    let mut heights = Vec::new();
    while ui.now() - t0 < 0.2 {
        let h = rect_by_path_end(&ui, "/holding-900").expect("the new row's holder")[3];
        let t = (ui.now() - t0) as f32;
        let want = if t >= 0.14 { ROW } else { ROW * ease(t / 0.14) };
        assert!((h - want).abs() < 0.6, "at {t:.3}s: {h}, expected {want}");
        heights.push(h);
        ui.frame(view::W, view::H, DT);
    }
    assert!(heights[0] < 1.0 && heights[3] > 10.0 && heights[3] < ROW - 1.0, "growing in: {heights:?}");
    // Closing it: collapses where it was.
    let at = rect_by_path_end(&ui, "/holding-900").unwrap();
    ui.update::<view::Browser>(|b| b.today.retain(|t| t.id != 900));
    ui.frame(view::W, view::H, DT);
    let t0 = ui.now();
    let mut out = Vec::new();
    while let Some(r) = rect_by_path_end(&ui, "/leaving-0") {
        let t = (ui.now() - t0) as f32;
        let want = ROW * (1.0 - (t / 0.1).clamp(0.0, 1.0).powi(3));
        assert!((r[3] - want).abs() < 0.6 && (r[1] - at[1]).abs() < 0.5, "at {t:.3}s: {r:?}, expected {want} at {at:?}");
        out.push(r[3]);
        ui.frame(view::W, view::H, DT);
        assert!(out.len() < 10, "gone in 100 ms: {out:?}");
    }
    assert!(out.len() >= 5 && out[1] > 0.7 * ROW, "easing in, so slow to start: {out:?}");
    // A burst lands still.
    ui.update::<view::Browser>(|b| b.today.extend((0..9).map(|i| new_tab(910 + i))));
    ui.frame(view::W, view::H, DT);
    assert_eq!(rect_by_path_end(&ui, "/holding-910").unwrap()[3], ROW, "nine at once: no motion");
    // Under Reduce Motion, at once.
    ui.set_reduced_motion(true);
    ui.update::<view::Browser>(|b| b.today.push(new_tab(950)));
    ui.frame(view::W, view::H, DT);
    assert_eq!(rect_by_path_end(&ui, "/holding-950").unwrap()[3], ROW);
    ui.update::<view::Browser>(|b| b.today.retain(|t| t.id != 950));
    ui.frame(view::W, view::H, DT);
    assert!(rect_by_path_end(&ui, "/leaving-0").is_none());
}

/// The sidebar is on one 4-point scale (`chrome::spacing`), measured from
/// the laid-out mock: the insets, the favourite tiles and their gaps, the
/// rows' height and pitch, the gaps inside a row, a folder's rows under its
/// glyph, and a section's gap above its header.
#[test]
fn the_sidebar_sits_on_its_spacing_scale() {
    use secant_kit::chrome::spacing::*;
    let ui = browser(PALETTES[0].spec(Appearance::Dark));
    let all = nodes(&ui);
    let rect = |path: &str| ui.rect_of(path).unwrap_or_else(|| panic!("no element at {path}"));
    let path_of = |n: &Value| n["path"].as_str().unwrap().to_string();
    let children = |parent: &str| -> Vec<[f32; 4]> {
        all.iter().filter(|n| path_of(n).strip_prefix(&format!("{parent}/")).is_some_and(|rest| !rest.contains('/'))).map(|n| rect(&path_of(n))).collect()
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    // Favourites: inset from the window's edge, tiles 44 high and 8 apart.
    let grid = path_of(&node(&ui, "Favorites"));
    let tiles = children(&grid);
    assert!(tiles.len() >= 6, "{tiles:?}");
    assert!(near(rect(&grid)[0], SIDEBAR_INSET), "the sidebar's inset: {:?}", rect(&grid));
    for t in &tiles {
        assert!(near(t[3], TILE_HEIGHT), "a tile is {TILE_HEIGHT} high: {t:?}");
    }
    let (a, b) = (tiles[0], tiles[1]);
    assert!(near(b[0] - (a[0] + a[2]), TILE_GAP), "tiles {TILE_GAP} apart across: {a:?} {b:?}");
    let below = tiles.iter().find(|t| t[1] > a[1] + 1.0).unwrap();
    assert!(near(below[1] - (a[1] + a[3]), TILE_GAP), "and down: {a:?} {below:?}");
    let right = tiles.iter().map(|t| t[0] + t[2]).fold(0.0, f32::max);
    let width = view::SidebarWidth::default().0;
    assert!((width - SIDEBAR_INSET - right).abs() < 1.0, "the grid ends an inset from the sidebar's edge: {right}");
    // The space's name a section gap under the grid.
    let pill = rect(&path_of(&node(&ui, "Personal")));
    let grid_bottom = tiles.iter().map(|t| t[1] + t[3]).fold(0.0, f32::max);
    assert!(near(pill[1] - grid_bottom, SECTION_GAP), "the space's name {SECTION_GAP} under the favourites: {pill:?}");
    // Today's rows: 32 high, 36 apart, the favicon a lead in and the title
    // an icon gap after it.
    // (The list is keyed "today"; it is no named group.)
    let rows: Vec<Value> = all.iter().filter(|n| n["role"] == "tab" && path_of(n).contains("/today/")).cloned().collect();
    assert!(rows.len() >= 3, "the Today rows: {}", rows.len());
    let rects: Vec<[f32; 4]> = rows.iter().map(|n| rect(&path_of(n))).collect();
    for (r, w) in rects.iter().zip(rects.iter().skip(1)) {
        assert!(near(r[3], ROW_HEIGHT), "a row is {ROW_HEIGHT} high: {r:?}");
        assert!(near(w[1] - r[1], ROW_HEIGHT + ROW_GAP), "rows {} apart: {r:?} {w:?}", ROW_HEIGHT + ROW_GAP);
    }
    let first = path_of(&rows[0]);
    let favicon = rect(&format!("{first}/favicon"));
    assert!(near(favicon[0] - rects[0][0], ROW_LEAD) && near(favicon[2], ICON), "the favicon {ROW_LEAD} in, {ICON} wide: {favicon:?} in {:?}", rects[0]);
    let title = all.iter().find(|n| n["text"] == rows[0]["label"] && path_of(n).starts_with(&first)).map(|n| rect(&path_of(n))).expect("the title");
    assert!(near(title[0] - (favicon[0] + favicon[2]), ICON_GAP), "the title {ICON_GAP} after the favicon: {title:?}");
    // A folder's glyph aligns flush with top-level favicons, its chevron sits
    // on the trailing (right) side, and nested rows indent by `INDENT`.
    let glyph = rect_by_path_end(&ui, "/folder/glyph").expect("the folder's glyph");
    let disclosure = rect_by_path_end(&ui, "/folder/disclosure").expect("the folder's disclosure chevron");
    let inner = all.iter().find(|n| path_of(n).contains("/rows/") && n["role"] == "tab").map(path_of).expect("a row in the folder");
    let inner_icon = rect(&format!("{inner}/favicon"));
    assert!(near(glyph[0], favicon[0]), "a folder's glyph aligns with favicons: {glyph:?} vs {favicon:?}");
    assert!(disclosure[0] > glyph[0] + glyph[2], "disclosure chevron sits on the right: {disclosure:?} vs {glyph:?}");
    assert!(near(inner_icon[0], glyph[0] + INDENT), "a folder's row's favicon indents by {INDENT}: {inner_icon:?} {glyph:?}");
    // The Today header a section gap under the list above it.
    let header = rect(&path_of(&node(&ui, "Today")));
    assert!(near(header[3], HEADER_HEIGHT), "a header is {HEADER_HEIGHT} high: {header:?}");
    let saved = rect_by_path_end(&ui, "/saved").expect("the saved list");
    assert!(near(header[1] - (saved[1] + saved[3]), SECTION_GAP), "a section gap above the header: {saved:?} {header:?}");
}

/// The update notice takes the space's colours: its button is the space's
/// accent, and while spaces move it travels with the frame, from one
/// space's to the next's.
#[test]
fn the_updater_wears_the_space_colour_and_travels_with_it() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let base = secant::theme::Theme::resolve(PALETTES[0].spec(Appearance::Dark));
    let pill = ui.rect_of(node(&ui, view::UPDATE)["path"].as_str().unwrap()).unwrap();
    ui.input(Input::PointerMove { x: pill[0] + pill[2] / 2.0, y: pill[1] + pill[3] / 2.0 });
    ui.settle(view::W, view::H, DT, 60);
    let hue = |ui: &Ui| {
        let n = node(ui, "Restart and Update");
        let hex = n["fill"].as_str().unwrap_or_else(|| panic!("the button's fill: {n}")).to_string();
        let v = u32::from_str_radix(hex.trim_start_matches('#').get(0..6).unwrap(), 16).unwrap();
        Oklch::from_srgb((v >> 16) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0).h_deg
    };
    let turn = |a: f32, b: f32| (b - a + 540.0).rem_euclid(360.0) - 180.0;
    let (home, work) = (view::space_theme(&base, 0).accent.h_deg, view::space_theme(&base, 1).accent.h_deg);
    assert!(turn(home, work).abs() > 60.0, "two spaces far apart in hue: {home} {work}");
    assert!(turn(hue(&ui), home).abs() < 12.0, "Personal's accent: {} against {home}", hue(&ui));
    ui.input(Input::KeyDown { key: Key::Char('2'), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    let mut seen = Vec::new();
    for _ in 0..16 {
        ui.frame(view::W, view::H, DT);
        seen.push(turn(home, hue(&ui)));
    }
    let to = turn(home, work);
    assert!((seen.last().unwrap() - to).abs() < 12.0, "Work's accent at the end: {seen:?}, want {to}");
    let between = seen.iter().filter(|&&h| h.abs() > 12.0 && (h - to).abs() > 12.0).count();
    assert!(between >= 3, "it travels through the colours between: {seen:?}");
}

/// The rows under an arriving one move exactly with it: a row's hover wash
/// eases, its place does not.
#[test]
fn rows_below_an_arrival_move_exactly_with_it() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let below = nodes(&ui)
        .into_iter()
        .map(|n| n["path"].as_str().unwrap().to_string())
        .find(|p| p.contains("/today/") && p.rsplit('/').next().unwrap().starts_with("holding-"))
        .unwrap();
    let key = below.rsplit('/').next().unwrap().trim_start_matches("holding-").to_string();
    let start = ui.rect_of(&below).unwrap()[1];
    ui.update::<view::Browser>(|b| b.today.insert(0, new_tab(900)));
    for _ in 0..12 {
        ui.frame(view::W, view::H, DT);
        let (holder, row) = (ui.rect_of(&below).unwrap(), ui.rect_of(&format!("{below}/{key}")).unwrap());
        assert_eq!(row[1], holder[1], "the row is where its holder is");
    }
    assert!(ui.rect_of(&below).unwrap()[1] > start + 20.0, "and it moved down for the new row");
}

/// An open folder arriving in a `RowList` (such as when uncollapsing a space's
/// saved section) grows smoothly to its full `rest_height()` instead of being
/// clamped to `ROW_HEIGHT` (32pt) and snapping open on the frame arrival ends.
#[test]
fn open_folder_arriving_in_row_list_grows_to_full_height_without_snapping() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let shown = cx.read::<bool>();
        let mut list = row_list(cx, "Saved");
        if *shown {
            let folder = folder_row(cx, "Entertainment", true)
                .key("folder-ent")
                .folder_style(FolderStyle::Clean)
                .child(tab_row(cx, "One").key("one").indent(1))
                .child(tab_row(cx, "Two").key("two").indent(1))
                .motion(cx);
            let h = folder.rest_height();
            list = list.child_sized(folder, h).child(tab_row(cx, "After").key("after"));
        }
        column().width(240.0).child(list.motion(cx))
    });
    ui.provide(false);
    ui.frame(240.0, 400.0, 0.0);
    ui.frame(240.0, 400.0, DT);

    // Uncollapse Saved: the open folder arrives with full rest_height (> 100pt).
    ui.provide(true);
    let mut max_mid_h = 0.0_f32;
    let mut prev_h = 0.0_f32;
    let mut prev_after_y = 0.0_f32;
    for step in 0..8 {
        ui.frame(240.0, 400.0, DT);
        let holder = ui.rect_of_key("holding-folder-ent").expect("folder holder present");
        let after = ui.rect_of_key("holding-after").expect("after holder present");
        if step > 0 {
            assert!(holder[3] >= prev_h - 0.01, "folder height must grow monotonically: prev={prev_h}, now={}", holder[3]);
            assert!(after[1] >= prev_after_y - 0.01, "row below must move down monotonically");
        }
        prev_h = holder[3];
        prev_after_y = after[1];
        max_mid_h = max_mid_h.max(holder[3]);
    }
    // Mid-arrival must already exceed single-row ROW_HEIGHT (32pt).
    assert!(max_mid_h > 60.0, "arriving open folder must not be clamped to ROW_HEIGHT (got max {max_mid_h})");

    // Settle past ARRIVE (140ms): zero snap jump from the final animating frame.
    ui.frame(240.0, 400.0, DT);
    let settled = ui.rect_of_key("holding-folder-ent").unwrap()[3];
    assert!(settled > 100.0, "open 2-child Clean folder should settle around 105pt (got {settled})");
    assert!((settled - prev_h).abs() < 12.0, "must not snap open at arrival end: prev={prev_h}, settled={settled}");
}

/// A tab row's close and mute act as the button goes down: the row does
/// not hear that press
/// (no selection), the host sees the down taken and the release not. A
/// press on the row, with either button, focuses it, though Tab passes it
/// by. A favorite tile is a tab, selected when its page shows.
#[test]
fn row_controls_act_on_the_down_and_rows_focus_on_press() {
    #[derive(Clone, Default)]
    struct Log(Vec<&'static str>);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column()
            .width(300.0)
            .child(favorites(cx).tile(favorite(cx, "Docs").selected(true)).tile(favorite(cx, "Mail")))
            .child(
                row_list(cx, "L").child(
                    tab_row(cx, "T")
                        .press_on(PressOn::Down)
                        .claims(false)
                        .audio(Audio::Playing)
                        .on_press(|act, _| act.update::<Log>(|l| l.0.push("select")))
                        .on_audio(|act| act.update::<Log>(|l| l.0.push("mute")))
                        .on_close(|act| act.update::<Log>(|l| l.0.push("close"))),
                ),
            )
            .child(action_row(cx, Glyph::Plus, "New Tab"))
    });
    ui.provide(Log::default());
    ui.frame(300.0, 300.0, 0.0);
    ui.frame(300.0, 300.0, DT);
    assert_eq!(node_as(&ui, "Docs", "tab")["selected"], true, "a favorite is a selected tab");
    assert_eq!(node_as(&ui, "Mail", "tab")["selected"], false);
    for (label, said) in [("Mute T", "mute"), ("Close T", "close")] {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.frame(300.0, 300.0, DT);
        ui.update::<Log>(|l| l.0.clear());
        let down = ui.input(Input::PointerDown { x, y });
        ui.frame(300.0, 300.0, DT);
        assert_eq!(ui.read::<Log>().0, [said], "{label}: acts on the down, and the row does not select");
        let up = ui.input(Input::PointerUp { x, y });
        ui.frame(300.0, 300.0, DT);
        assert_eq!((down, up), (Handled::Yes, Handled::No), "{label}: the down taken, the release not");
        assert_eq!(ui.read::<Log>().0, [said], "{label}: once");
        assert_ne!(focused(&ui), "T", "{label}: the row did not take focus");
    }
    // The row: a click focuses it; Tab passes it by.
    let (x, y) = ui.find_label("T").unwrap();
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(300.0, 300.0, DT);
    assert_eq!(focused(&ui), "T", "a click focuses the row");
    ui.input(Input::PointerDown { x: 290.0, y: 290.0 });
    ui.input(Input::PointerUp { x: 290.0, y: 290.0 });
    ui.frame(300.0, 300.0, DT);
    let secondary = |down| Input::PointerButton { x, y, button: Button::Secondary, down, clicks: 1, modifiers: Modifiers::NONE };
    ui.input(secondary(true));
    ui.input(secondary(false));
    ui.frame(300.0, 300.0, DT);
    assert_eq!(focused(&ui), "T", "so does a secondary click");
    let walk: Vec<String> = (0..4)
        .map(|_| {
            ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
            ui.frame(300.0, 300.0, DT);
            focused(&ui)
        })
        .collect();
    assert_eq!(walk, ["New Tab"; 4], "Tab passes the row by");
}

/// The space rail acts on the down: a space is
/// picked and New Space asked for as the button goes down; claiming, the
/// press is the UI's, and with `.claims(false)` the host sees it as not
/// taken either way. A secondary press asks for
/// the space's menu and picks nothing; assistive technology presses it.
#[test]
fn the_space_rail_picks_and_adds_on_the_down() {
    #[derive(Clone, Default)]
    struct Log(Vec<String>);
    for claims in [true, false] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let seed = cx.theme().seed();
            let mut rail = space_rail(cx, "rail", 300.0);
            for name in ["Personal", "Work"] {
                rail = rail.space(name, SpaceIcon::Emoji("🌿".into()), seed);
            }
            let rail = rail
                .claims(claims)
                .on_pick(|act, i| act.update::<Log>(|l| l.0.push(format!("pick {i}"))))
                .on_context_menu(|act, i, _| act.update::<Log>(|l| l.0.push(format!("menu {i}"))))
                .on_add(|act| act.update::<Log>(|l| l.0.push("add".into())))
                .build(cx);
            column().width(300.0).child(rail)
        });
        ui.provide(Log::default());
        ui.frame(300.0, 100.0, 0.0);
        ui.frame(300.0, 100.0, DT);
        let taken = if claims { Handled::Yes } else { Handled::No };
        for (label, said) in [("Work", "pick 1"), ("New Space", "add")] {
            let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("{label} on screen"));
            ui.input(Input::PointerMove { x, y });
            ui.update::<Log>(|l| l.0.clear());
            let down = ui.input(Input::PointerDown { x, y });
            ui.frame(300.0, 100.0, DT);
            assert_eq!(ui.read::<Log>().0, [said], "{label}: on the down");
            let up = ui.input(Input::PointerUp { x, y });
            ui.frame(300.0, 100.0, DT);
            assert_eq!((down, up), (taken, taken), "{label}, claims {claims}");
            assert_eq!(ui.read::<Log>().0, [said], "{label}: once");
        }
        let (x, y) = ui.find_label("Personal").unwrap();
        ui.update::<Log>(|l| l.0.clear());
        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
        ui.frame(300.0, 100.0, DT);
        assert_eq!(ui.read::<Log>().0, ["menu 0"], "a secondary press: the menu, no pick");
    }
}

/// Pressing a part that takes no focus of its own (a favourite, a space in
/// the rail) focuses the sidebar; a tab row takes it
/// itself. Tab never stops on the sidebar.
#[test]
fn a_press_in_the_sidebar_focuses_it_when_the_part_does_not() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let rail_space = nodes(&ui)
        .into_iter()
        .find(|n| n["role"] == "tab" && n["path"].as_str().is_some_and(|p| p.contains("/space-rail/")))
        .map(|n| n["label"].as_str().unwrap().to_string())
        .expect("a space in the rail");
    for label in ["Calendar", rail_space.as_str()] {
        ui.input(Input::PointerDown { x: 900.0, y: 400.0 });
        ui.input(Input::PointerUp { x: 900.0, y: 400.0 });
        ui.frame(view::W, view::H, DT);
        let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("{label} on screen"));
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(view::W, view::H, DT);
        assert_eq!(focused(&ui), "Sidebar", "pressing {label} focuses the sidebar");
    }
    click(&mut ui, "Release notes", view::W, view::H);
    assert_eq!(focused(&ui), "Release notes", "a tab row takes focus itself");
    let body = ui.rect_of_key(SIDEBAR_BODY).expect("the sidebar's body is keyed for hosts");
    assert_eq!(Some(body), ui.rect_of(nodes(&ui).iter().find(|n| n["label"] == "Tabs").unwrap()["path"].as_str().unwrap()));
    for _ in 0..40 {
        key(&mut ui, Key::Tab, false, view::W, view::H);
        assert_ne!(focused(&ui), "Sidebar", "Tab passes the sidebar by");
    }
}

/// The top bar's accessible names: the toolbar is "Navigation", the
/// address a text input, "Copy link", and a "Site settings" button that
/// acts as it goes down and says whether its menu is open.
#[test]
fn the_top_bar_names_its_parts() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    assert_eq!(node(&ui, "Navigation")["role"], "toolbar");
    assert_eq!(node(&ui, "Address")["role"], "textfield");
    assert_eq!(node(&ui, "Copy link")["role"], "button");
    let site = node(&ui, "Site settings");
    assert_eq!(site["role"], "button");
    assert_eq!(site["expanded"], false, "{site}");
    let (x, y) = ui.find_label("Site settings").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.frame(view::W, view::H, DT);
    assert!(ui.read::<view::Browser>().site_menu, "opened as the button went down");
    ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    assert!(ui.read::<view::Browser>().site_menu, "and the release did not close it");
    assert_eq!(node(&ui, "Site settings")["expanded"], true);
}

/// A press's answer to the host, going down and coming up, at a point.
fn answers(ui: &mut Ui, x: f32, y: f32) -> (Handled, Handled) {
    ui.input(Input::PointerMove { x, y });
    let down = ui.input(Input::PointerDown { x, y });
    ui.frame(view::W, view::H, DT);
    let up = ui.input(Input::PointerUp { x, y });
    ui.frame(view::W, view::H, DT);
    (down, up)
}

/// The top bar shares presses with the host: its buttons, the address,
/// the strip's bare gap and the gutter over the card act (or move the
/// window) and leave the press to the host, down and up; Copy link takes
/// its down and leaves the up. A bare sidebar press focuses the sidebar and
/// leaves the press to the host too (it is a window drag zone).
#[test]
fn the_top_bar_and_bare_sidebar_leave_presses_to_the_host() {
    use Handled::{No, Yes};
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    for label in ["Back", "Reload", "Address", "Site settings", "Split View", "Downloads", "More"] {
        let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("{label} on screen"));
        assert_eq!(answers(&mut ui, x, y), (No, No), "{label}");
        ui.update::<view::Browser>(|b| {
            b.command = false;
            b.site_menu = false;
            b.loading = false;
        });
        ui.settle(view::W, view::H, DT, 60);
    }
    assert!(ui.read::<view::Browser>().log.iter().any(|l| l == "split"), "the buttons still act");
    let (x, y) = ui.find_label("Copy link").unwrap();
    assert_eq!(answers(&mut ui, x, y), (Yes, No), "Copy link");
    assert!(ui.read::<view::Browser>().copied.is_some(), "and it copied, as it went down");
    let reload = ui.rect_of(node(&ui, "Reload")["path"].as_str().unwrap()).unwrap();
    let bar = ui.rect_of(node(&ui, "Navigation")["path"].as_str().unwrap()).unwrap();
    let gap = (reload[0] + reload[2] + 40.0, bar[1] + bar[3] / 2.0);
    assert!(ui.window_drag_at(gap.0, gap.1), "the strip's gap moves the window");
    assert_eq!(answers(&mut ui, gap.0, gap.1), (No, No), "the strip's gap");
    let gutter = (bar[0] + bar[2] / 2.0, bar[1] - WINDOW_INSET / 2.0);
    assert!(ui.window_drag_at(gutter.0, gutter.1), "the gutter moves the window");
    assert_eq!(answers(&mut ui, gutter.0, gutter.1), (No, No), "the gutter");
    // Bare sidebar: between the favourites and the space's name.
    let tiles = ui.rect_of(node(&ui, "Favorites")["path"].as_str().unwrap()).unwrap();
    let bare = (tiles[0] + 20.0, tiles[1] + tiles[3] + secant_kit::chrome::spacing::SECTION_GAP / 2.0);
    assert_eq!(answers(&mut ui, bare.0, bare.1), (No, No), "bare sidebar");
    assert_eq!(focused(&ui), "Sidebar", "and it focused the sidebar");
}

/// Reload turns to Stop as one button: focus stays on it. "Copied" adds no
/// accessible node. A ⌘-press on a favourite never drags it.
#[test]
fn reload_keeps_focus_as_it_stops_and_copied_is_silent() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    focus_as(&mut ui, "Reload", "button");
    key(&mut ui, Key::Enter, false, view::W, view::H);
    ui.settle(view::W, view::H, DT, 80);
    assert!(ui.read::<view::Browser>().loading);
    assert!(ui.find_label("Stop").is_some(), "it turned to Stop");
    assert_eq!(focused(&ui), "Stop", "and kept the focus");
    let (x, y) = ui.find_label("Copy link").unwrap();
    answers(&mut ui, x, y);
    assert!(ui.read::<view::Browser>().copied.is_some());
    ui.frame(view::W, view::H, DT);
    // What a screen reader is given: nothing says "Copied".
    let tree = secant::a11y::Bridge::new().full(&ui);
    let loud: Vec<_> = tree.nodes.iter().filter(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|s| s.contains("Copied"))).collect();
    assert!(loud.is_empty(), "no accessible Copied: {loud:?}");
    // ⌘-press on a favourite and move far: no drag.
    let (x, y) = ui.find_label("Calendar").unwrap();
    let cmd = Modifiers { cmd: true, ..Modifiers::NONE };
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerButton { x, y, button: Button::Primary, down: true, clicks: 1, modifiers: cmd });
    ui.frame(view::W, view::H, DT);
    for dy in [10.0, 30.0, 60.0, 120.0] {
        ui.input(Input::PointerMove { x, y: y + dy });
        ui.frame(view::W, view::H, DT);
    }
    assert!(!ui.press_on_drag_source(), "a ⌘-press is not a drag");
    assert!(ui.rect_of("root/__drag").is_none(), "no ghost");
    ui.input(Input::PointerButton { x, y: y + 120.0, button: Button::Primary, down: false, clicks: 1, modifiers: cmd });
    ui.frame(view::W, view::H, DT);
}

/// Mid-drag: the rect of the first node whose path ends with `tail`, or
/// starts with it for the ghost.
fn rect_ending(ui: &Ui, tail: &str) -> Option<[f32; 4]> {
    nodes(ui).iter().map(|n| n["path"].as_str().unwrap().to_string()).find(|p| p.ends_with(tail)).and_then(|p| ui.rect_of(&p))
}

/// The ghost where it is drawn: its box moved by its transform.
fn ghost_rect(ui: &Ui) -> Option<[f32; 4]> {
    ui.rect_of("root/__drag")
}

/// The kit's layout spring (response 0.265 s, damping 0.91) from 0 to
/// `to` after `t` seconds.
fn layout_spring(to: f32, t: f32) -> f32 {
    let w = std::f32::consts::TAU / 0.265;
    let z: f32 = 0.91;
    let wd = w * (1.0 - z * z).sqrt();
    to * (1.0 - (-z * w * t).exp() * ((wd * t).cos() + z * w / wd * (wd * t).sin()))
}

/// Lift "Late night radio, live" and hold it over "Loading a page"'s
/// lower half (the slot after it).
fn lift_radio_over_loading(ui: &mut Ui) -> (f32, f32) {
    let from = ui.find_label("Late night radio, live").unwrap();
    let below = ui.find_label("Loading a page").unwrap();
    let to = (from.0 + 20.0, below.1 + 6.0);
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(view::W, view::H, DT);
    to
}

/// While a tab is dragged, the slot it would land in opens a room one
/// pitch tall (a row and its gap) on the layout spring, and the
/// lifted row's seat folds shut on the same spring; the ghost is the row,
/// lifted 2% over 120 ms, pinned to the rows' left edge while it follows
/// the pointer down.
#[test]
fn a_dragged_row_opens_a_room_and_folds_its_seat() {
    let pitch = secant_kit::chrome::spacing::ROW_HEIGHT + secant_kit::chrome::spacing::ROW_GAP;
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let to = lift_radio_over_loading(&mut ui);
    let mut rooms = Vec::new();
    for _ in 0..40 {
        ui.input(Input::PointerMove { x: to.0, y: to.1 });
        ui.frame(view::W, view::H, DT);
        rooms.push((rect_ending(&ui, "/today/room-3").map_or(0.0, |r| r[3]), rect_ending(&ui, "/today/holding-5").map_or(-1.0, |r| r[3])));
    }
    for (i, &(room, _)) in rooms.iter().enumerate().skip(2) {
        let want = layout_spring(pitch, (i + 1) as f32 * DT);
        assert!((room - want).abs() < 2.5, "frame {i}: the room is {room}, the spring {want}: {rooms:?}");
    }
    assert!(rooms.iter().all(|r| r.0 <= pitch + 0.1), "no overshoot to speak of: {rooms:?}");
    assert!((rooms.last().unwrap().0 - pitch).abs() < 0.01, "open one pitch: {rooms:?}");
    assert!(rooms.last().unwrap().1.abs() < 0.01, "the seat folded: {rooms:?}");
    assert!(rooms[3].1 > 4.0 && rooms[3].1 < 30.0, "folding, not gone at once: {rooms:?}");
    let ghost = ghost_rect(&ui).expect("a ghost");
    assert!((ghost[2] / 184.0 - 1.02).abs() < 0.002, "lifted 2%: {ghost:?}");
    assert!((ghost[0] + ghost[2] / 2.0 - (8.0 + 92.0)).abs() < 0.01, "on the rows, not under the pointer across: {ghost:?}");
    assert!((ghost[1] + ghost[3] / 2.0 - to.1).abs() < 0.5, "following the pointer down: {ghost:?} at {to:?}");
    // Let go: the list shows the move at once, so the room gives way to
    // the row in the same frame, and the ghost lands on it: it springs
    // from where it was let go onto the row (still hidden under it), and
    // the two swap in one frame.
    ui.input(Input::PointerUp { x: to.0, y: to.1 });
    ui.frame(view::W, view::H, DT);
    assert!(rect_ending(&ui, "/today/room-3").is_none(), "the room gave way at once");
    let today: Vec<u32> = ui.read::<view::Browser>().today.iter().map(|t| t.id).collect();
    assert_eq!(today, [4, 6, 5, 7], "landed after Loading a page");
    assert!(ghost_rect(&ui).is_some(), "its ghost stays to land");
    let opacity = |ui: &Ui| nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/today/holding-5/5")).and_then(|n| n["opacity"].as_f64()).unwrap_or(1.0);
    assert!(opacity(&ui) < 0.01, "the row waits under it");
    let mut last = None;
    for _ in 0..120 {
        match ghost_rect(&ui) {
            Some(g) => last = Some(g),
            None => break,
        }
        ui.frame(view::W, view::H, DT);
    }
    let (ghost, row) = (last.expect("it landed"), rect_ending(&ui, "/today/holding-5").unwrap());
    assert!(ghost_rect(&ui).is_none(), "and goes once there");
    assert!((ghost[1] - row[1]).abs() < 0.5 && (ghost[0] - row[0]).abs() < 0.5, "on the row: {ghost:?} {row:?}");
    assert!((ghost[2] - row[2]).abs() < 0.5, "set down, no longer lifted: {ghost:?} {row:?}");
    assert!(opacity(&ui) > 0.99, "and the row shows");
}

/// A drag let go of nowhere (Escape) springs back: the room closes and
/// the seat opens again, on the spring, not at once; nothing moves.
#[test]
fn a_cancelled_drag_reopens_the_seat() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let to = lift_radio_over_loading(&mut ui);
    for _ in 0..40 {
        ui.input(Input::PointerMove { x: to.0, y: to.1 });
        ui.frame(view::W, view::H, DT);
    }
    ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
    let mut seat = Vec::new();
    for _ in 0..40 {
        ui.frame(view::W, view::H, DT);
        seat.push(rect_ending(&ui, "/today/holding-5").map_or(32.0, |r| r[3]));
    }
    assert!(seat[1] < 20.0, "reopening on the spring: {seat:?}");
    assert!((seat.last().unwrap() - 32.0).abs() < 0.01, "open again: {seat:?}");
    assert!(rect_ending(&ui, "/today/room-3").is_none_or(|r| r[3] < 0.01), "the room closed");
    assert_eq!(ui.read::<view::Browser>().today.iter().map(|t| t.id).collect::<Vec<_>>(), [4, 5, 6, 7]);
}

/// Over the favourites the ghost becomes a tile (54 by 44, lifted) centred
/// on the pointer, its title gone, over 120 ms; back over the rows it is a
/// row again. Under Reduce Motion it changes at once and the rooms jump.
#[test]
fn the_ghost_becomes_a_tile_over_the_favorites() {
    for still in [false, true] {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        ui.set_reduced_motion(still);
        let to = lift_radio_over_loading(&mut ui);
        ui.input(Input::PointerMove { x: to.0, y: to.1 });
        ui.frame(view::W, view::H, DT);
        let tile = ui.find_label("Calendar").unwrap();
        let mut widths = Vec::new();
        for _ in 0..20 {
            ui.input(Input::PointerMove { x: tile.0, y: tile.1 });
            ui.frame(view::W, view::H, DT);
            widths.push(ghost_rect(&ui).unwrap()[2]);
        }
        let g = ghost_rect(&ui).unwrap();
        assert!((g[2] - 54.0 * 1.02).abs() < 0.01 && (g[3] - 44.0 * 1.02).abs() < 0.01, "a lifted tile: {g:?}");
        assert!((g[0] + g[2] / 2.0 - tile.0).abs() < 0.5 && (g[1] + g[3] / 2.0 - tile.1).abs() < 0.5, "centred on the pointer: {g:?} {tile:?}");
        assert!(!nodes(&ui).iter().any(|n| n["path"].as_str().unwrap().starts_with("root/__drag") && n["text"].is_string()), "its title gone");
        if still {
            assert!((widths[0] - 54.0 * 1.02).abs() < 0.01, "at once under Reduce Motion: {widths:?}");
        } else {
            assert!(widths[1] > 60.0 && widths[1] < 180.0, "morphing over 120 ms: {widths:?}");
            assert!((widths[8] - 54.0 * 1.02).abs() < 0.01, "a tile by 120 ms: {widths:?}");
        }
        // (Two frames: the first finds the target, the second lays out.)
        for _ in 0..if still { 2 } else { 20 } {
            ui.input(Input::PointerMove { x: to.0, y: to.1 });
            ui.frame(view::W, view::H, DT);
        }
        assert!((ghost_rect(&ui).unwrap()[2] - 184.0 * 1.02).abs() < 0.01, "a row again over the rows");
        if still {
            let rooms: Vec<f32> = nodes(&ui)
                .iter()
                .filter(|n| n["path"].as_str().unwrap().contains("/today/room-"))
                .filter_map(|n| ui.rect_of(n["path"].as_str().unwrap()).map(|r| r[3]))
                .collect();
            assert!(rooms.iter().any(|h| (h - 36.0).abs() < 0.01) && rooms.iter().all(|h| (h - 36.0).abs() < 0.01 || *h < 0.01), "a room jumps open: {rooms:?}");
        }
        ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
        ui.frame(view::W, view::H, DT);
    }
}

/// Drag from `from` onto the point `frac` of the way down the element
/// labelled `label` (in `role`), aiming each frame at where it is now.
fn drag_onto_band(ui: &mut Ui, from: (f32, f32), label: &str, role: &str, frac: f32) {
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(view::W, view::H, DT);
    let mut at = from;
    for i in 1..=60 {
        let r = ui.rect_of(node_as(ui, label, role)["path"].as_str().unwrap()).unwrap();
        let to = (r[0] + r[2] / 2.0, r[1] + r[3] * frac);
        let t = (i as f32 / 8.0).min(1.0);
        at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.frame(view::W, view::H, DT);
    }
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.frame(view::W, view::H, DT);
    ui.settle(view::W, view::H, DT, 120);
}

/// A closed folder keeps the rows the app still gives it: they stand still as
/// the others fold away around them, and the folder reads closed.
#[test]
fn a_closed_folder_keeps_the_rows_it_is_given() {
    let mut ui = Ui::new(PALETTES[2].spec(Appearance::Light), |cx| {
        let open = cx.read::<Open>().0;
        let mut folder = folder_row(cx, "F", open).key("f").keep_rows();
        for name in ["One", "Two", "Three", "Four"] {
            if open || name == "Three" {
                folder = folder.child(tab_row(cx, name).key(name).indent(1));
            }
        }
        let folder = cx.scope("f", |cx| El::from(folder.motion(cx)));
        column().width(300.0).gap(4.0).child(folder).child(tab_row(cx, "Under").key("under"))
    });
    ui.provide(Open(true));
    ui.settle(300.0, 400.0, DT, 120);
    let y = |ui: &Ui, label: &str| ui.find_label(label).map(|at| at.1);
    let (three, under) = (y(&ui, "Three").unwrap(), y(&ui, "Under").unwrap());
    ui.update::<Open>(|open| open.0 = false);
    let mut last = (three, under);
    for _ in 0..60 {
        ui.frame(300.0, 400.0, DT);
        let now = (y(&ui, "Three").expect("never leaves"), y(&ui, "Under").unwrap());
        assert!(now.0 <= last.0 + 0.01 && last.0 - now.0 < 20.0 && last.1 - now.1 < 30.0, "{last:?} to {now:?}");
        last = now;
    }
    assert_eq!(node(&ui, "F")["expanded"], false);
    assert!(y(&ui, "One").is_none() && y(&ui, "Four").is_none());
    assert!((three - last.0 - 72.0).abs() < 0.01, "the two above it folded: {three} to {}", last.0);
    assert!((under - last.1 - 108.0).abs() < 0.01, "and all three over the next row: {under} to {}", last.1);
    ui.update::<Open>(|open| open.0 = true);
    ui.settle(300.0, 400.0, DT, 120);
    assert_eq!((y(&ui, "Three"), y(&ui, "Under")), (Some(three), Some(under)));
}

/// Pointed at, a closed folder that keeps a row in sight has the card an open
/// one has: around its own row and the kept one, wherever in it the pointer
/// is. Opening and closing don't move the kept row, and with the last kept row
/// the card goes too.
#[test]
fn a_closed_folder_has_its_card_around_the_rows_it_keeps() {
    #[derive(Clone, Default)]
    struct Kept(bool);
    for appearance in [Appearance::Light, Appearance::Dark] {
        let mut ui = Ui::new(PALETTES[2].spec(appearance), |cx| {
            let (open, kept) = (cx.read::<Open>().0, cx.read::<Kept>().0);
            let mut folder = folder_row(cx, "F", open).key("f").folder_style(FolderStyle::Clean).keep_rows();
            for name in ["One", "Two"] {
                if open || (kept && name == "One") {
                    folder = folder.child(tab_row(cx, name).key(name).indent(1));
                }
            }
            let height = folder.rest_height();
            let folder = cx.scope("f", |cx| El::from(folder.motion(cx)));
            column().width(300.0).padding(10.0).gap(4.0).child(folder).child(el().key("rest").size(1.0, height))
        });
        ui.provide(Open(false));
        ui.provide(Kept(true));
        ui.settle(300.0, 400.0, DT, 120);
        let card = |ui: &Ui| nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap_or("").ends_with("/folder-hover-card"));
        let filled = |ui: &Ui| card(ui).is_some_and(|n| !n["fill"].is_null());
        let point = |ui: &mut Ui, x: f32, y: f32| {
            ui.input(Input::PointerMove { x, y });
            ui.settle(300.0, 400.0, DT, 60);
        };
        assert!(!filled(&ui), "nothing at rest");
        let folder = ui.rect_of_key("f").unwrap();
        let one = ui.rect_of_key("One").unwrap();
        assert_eq!(folder[3], ui.rect_of_key("rest").unwrap()[3], "as high as the list is told");
        for (what, y) in [("its row", folder[1] + 12.0), ("the gap", one[1] - 1.0), ("the kept row", one[1] + 12.0)] {
            point(&mut ui, 60.0, y);
            assert!(filled(&ui), "{appearance:?}: the card is there with the pointer on {what}");
            let r = ui.rect_of(card(&ui).unwrap()["path"].as_str().unwrap()).unwrap();
            assert!(r[1] <= folder[1] && r[1] + r[3] >= one[1] + one[3] + 2.0, "{r:?} goes around {folder:?} and {one:?}");
        }
        for open in [true, false] {
            ui.update::<Open>(|now| now.0 = open);
            for _ in 0..60 {
                ui.frame(300.0, 400.0, DT);
                assert_eq!(ui.rect_of_key("One").unwrap()[1], one[1], "the kept row stands still");
                assert!(filled(&ui), "and the card stays");
            }
        }
        point(&mut ui, 60.0, folder[1] + 12.0);
        ui.update::<Kept>(|kept| kept.0 = false);
        ui.settle(300.0, 400.0, DT, 120);
        assert!(card(&ui).is_none(), "without a kept row, a closed folder is its row alone");
        point(&mut ui, 60.0, 390.0);
    }
}

fn ids_of(tabs: &[view::Tab]) -> Vec<u32> {
    tabs.iter().map(|t| t.id).collect()
}

/// A tab dropped on the space's header is saved at the top, the Saved
/// room opening there while it is over the header (hovering the header
/// inserts at slot 0).
#[test]
fn a_tab_dropped_on_the_space_header_is_saved_at_the_top() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let from = ui.find_label("Late night radio, live").unwrap();
    let header = ui.find_label("Personal").unwrap();
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(view::W, view::H, DT);
    for _ in 0..40 {
        ui.input(Input::PointerMove { x: header.0, y: header.1 });
        ui.frame(view::W, view::H, DT);
    }
    let room = rect_ending(&ui, "/saved/room-0").map_or(0.0, |r| r[3]);
    assert!((room - 36.0).abs() < 0.01, "the Saved room opens at the top: {room}");
    ui.input(Input::PointerUp { x: header.0, y: header.1 });
    ui.settle(view::W, view::H, DT, 120);
    let b = ui.read::<view::Browser>();
    assert_eq!(ids_of(&b.saved), [5, 1, 8], "saved, at the top");
    assert!(!b.today.iter().any(|t| t.id == 5));
}

/// Over a folder's own row: the top lands before the folder, the middle
/// goes into it (at its end), below the middle the top of the open folder
/// (the middle is 30% to 70%).
#[test]
fn a_folder_row_takes_drops_by_band() {
    for (frac, saved, folder, what) in [
        (0.15, vec![1, 8], vec![2, 3], "before the folder"),
        (0.5, vec![1], vec![2, 3, 8], "into it, at the end"),
        (0.85, vec![1], vec![8, 2, 3], "at the top of the open folder"),
    ] {
        let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
        let from = ui.find_label("Field notes").unwrap();
        drag_onto_band(&mut ui, from, "Reading", "button", frac);
        let b = ui.read::<view::Browser>();
        assert_eq!((ids_of(&b.saved), ids_of(&b.folder)), (saved, folder), "at {frac}: {what}");
    }
}

/// Without `on_drop_into` for its type, a drop on a folder's row splits at
/// the middle: above, before the folder; below, the top of the open folder.
#[test]
fn a_folder_row_without_into_splits_at_its_middle() {
    #[derive(Clone)]
    struct Card;
    #[derive(Clone, Default)]
    struct Got(Vec<(&'static str, usize)>);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column().width(300.0).padding(20.0).gap(20.0).child(el().size(100.0, 30.0).label("card").fill(Tok::Raised).draggable(Card)).child(
            row_list(cx, "L")
                .child(tab_row(cx, "Before"))
                .child(folder_row(cx, "F", true).child(tab_row(cx, "Inside")).on_drop::<Card>(|act, _, slot| act.update::<Got>(|g| g.0.push(("folder", slot)))))
                .on_drop::<Card>(|act, _, slot| act.update::<Got>(|g| g.0.push(("list", slot)))),
        )
    });
    ui.provide(Got::default());
    ui.frame(300.0, 400.0, 0.0);
    for (frac, want) in [(0.4, ("list", 1)), (0.6, ("folder", 0))] {
        let r = ui.rect_of(node_as(&ui, "F", "button")["path"].as_str().unwrap()).unwrap();
        let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] * frac);
        let from = ui.find_label("card").unwrap();
        ui.input(Input::PointerMove { x: from.0, y: from.1 });
        ui.input(Input::PointerDown { x: from.0, y: from.1 });
        ui.frame(300.0, 400.0, DT);
        ui.input(Input::PointerMove { x, y });
        ui.frame(300.0, 400.0, DT);
        ui.input(Input::PointerMove { x, y: y + 0.1 });
        ui.frame(300.0, 400.0, DT);
        ui.input(Input::PointerUp { x, y: y + 0.1 });
        ui.frame(300.0, 400.0, DT);
        assert_eq!(ui.read::<Got>().0.last(), Some(&want), "at {frac}");
    }
}

/// What the top bar test's host knows and what it heard.
#[derive(Clone, Default)]
struct Bar {
    zoom: i32,
    surface: StripSurface,
    recede: f32,
    notice_at: Option<f64>,
    heard: Vec<String>,
}

const BAR_W: f32 = 900.0;
const BAR_H: f32 = 160.0;

fn bar_ui(reduced: bool) -> Ui {
    let view = |cx: &mut Cx| -> El {
        let b = cx.read::<Bar>().clone();
        let hear = |what: String| move |act: &mut Act| act.update::<Bar>(|b| b.heard.push(what.clone()));
        let bar = top_bar(cx)
            .on_back(|_| {})
            .on_reload(|_| {})
            .address(url_pill(cx, "example.com").marker(Some(SiteMarker::NotSecure)).on_page_info(|act, a| act.update::<Bar>(|b| b.heard.push(format!("info {a:?}")))))
            .site_settings(false, hear("site".into()))
            .zoom(b.zoom, hear("zoom".into()))
            .pinned(pinned_action("Notes", |act, right| act.update::<Bar>(|b| b.heard.push(format!("run {right}")))).badge("3").on_context_menu(hear("menu".into())))
            .notice("Not supported", b.notice_at)
            .surface(b.surface)
            .recede(b.recede)
            .motion(cx);
        column().size(BAR_W, BAR_H).child(page_card(cx).toolbar(bar).pane(1.0, column().grow())).into()
    };
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), view);
    ui.set_reduced_motion(reduced);
    ui.provide(Bar { zoom: 150, ..Bar::default() });
    ui.frame(BAR_W, BAR_H, 0.0);
    ui.frame(BAR_W, BAR_H, DT);
    ui
}

fn bar_press(ui: &mut Ui, x: f32, y: f32, button: Button) -> (Handled, Handled) {
    ui.input(Input::PointerMove { x, y });
    let down = ui.input(Input::PointerButton { x, y, button, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(BAR_W, BAR_H, DT);
    let up = ui.input(Input::PointerButton { x, y, button, down: false, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(BAR_W, BAR_H, DT);
    (down, up)
}

fn heard(ui: &mut Ui) -> Vec<String> {
    let h = ui.read::<Bar>().heard.clone();
    ui.update::<Bar>(|b| b.heard.clear());
    h
}

/// The top bar's own parts: the site marker opens page info from an
/// 18-point box at the pointer and keeps its press; the zoom chip (only
/// off 100%) resets as it goes down and leaves the press; a pinned action
/// runs with its right edge at the pointer plus half its width, keeps the
/// press, wears its badge and opens its menu on a right press. They sit
/// zoom, actions, Site settings, in that order.
#[test]
fn the_top_bar_has_a_marker_zoom_and_pinned_actions() {
    use Handled::{No, Yes};
    let mut ui = bar_ui(false);
    assert_eq!(node(&ui, "Notes")["opacity"].as_f64().unwrap_or(1.0), 1.0, "top bar pins remain visible at rest");
    let marker = rect_ending(&ui, "/marker").expect("the marker chip");
    let (x, y) = (marker[0] + 5.3, marker[1] + 7.6);
    assert_eq!(bar_press(&mut ui, x, y, Button::Primary), (Yes, No), "the marker keeps its down");
    assert_eq!(heard(&mut ui), vec![format!("info {:?}", [(x - 9.0).round(), (y - 9.0).round(), 18.0, 18.0])]);
    let zoom = node(&ui, "Zoom 150%, reset");
    assert_eq!(zoom["role"], "button");
    let (zx, zy) = ui.find_label("Zoom 150%, reset").unwrap();
    assert_eq!(bar_press(&mut ui, zx, zy, Button::Primary), (No, No), "zoom leaves the press");
    assert_eq!(heard(&mut ui), vec!["zoom"]);
    let (px, py) = ui.find_label("Notes").unwrap();
    let tree = secant::a11y::Bridge::new().full(&ui);
    assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("Notes") && n.description() == Some("3")), "the badge is said");
    assert!(rect_ending(&ui, "/badge").is_some(), "and shown");
    assert_eq!(bar_press(&mut ui, px, py, Button::Primary), (Yes, No), "an action keeps its down");
    assert_eq!(heard(&mut ui), vec![format!("run {}", (px + 14.0).round())]);
    bar_press(&mut ui, px, py, Button::Secondary);
    assert_eq!(heard(&mut ui), vec!["menu"]);
    let (sx, _) = ui.find_label("Site settings").unwrap();
    assert!(zx < px && px < sx, "zoom, actions, Site settings");
    // Keys reset the zoom too; at 100% the chip goes.
    focus_as(&mut ui, "Zoom 150%, reset", "button");
    key(&mut ui, Key::Enter, false, BAR_W, BAR_H);
    assert_eq!(heard(&mut ui), vec!["zoom"]);
    ui.update::<Bar>(|b| b.zoom = 100);
    ui.frame(BAR_W, BAR_H, DT);
    assert!(nodes(&ui).iter().all(|n| !n["label"].as_str().unwrap_or("").starts_with("Zoom")), "no chip at 100%");
}

fn notice_look(ui: &Ui) -> Option<(f32, f32)> {
    let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/notice"))?;
    let r = ui.rect_of(n["path"].as_str().unwrap())?;
    Some((n["opacity"].as_f64().unwrap_or(1.0) as f32, r[1]))
}

/// The notice rises 6 points in over 160 ms, holds to 5.9 s, goes over
/// 100 ms, sitting 10 points under the strip at the card's right.
#[test]
fn a_notice_rises_in_holds_and_goes() {
    let mut ui = bar_ui(false);
    assert!(notice_look(&ui).is_none());
    let now = ui.now();
    ui.update::<Bar>(|b| b.notice_at = Some(now));
    ui.frame(BAR_W, BAR_H, 0.0);
    let strip = rect_ending(&ui, "/strip").or_else(|| ui.rect_of(node(&ui, "Navigation")["path"].as_str().unwrap())).unwrap();
    let rest = strip[1] + TOOLBAR_HEIGHT + 10.0;
    let (o, y) = notice_look(&ui).expect("shown");
    assert!(o < 0.05 && (y - (rest - 6.0)).abs() < 0.5, "it starts clear, 6 up: {o} {y} vs {rest}");
    for _ in 0..12 {
        ui.frame(BAR_W, BAR_H, DT);
    }
    let (o, y) = notice_look(&ui).unwrap();
    assert!(o > 0.99 && (y - rest).abs() < 0.2, "in by 200 ms: {o} {y}");
    let r = rect_ending(&ui, "/notice").unwrap();
    let card = ui.rect_of(node(&ui, "Navigation")["path"].as_str().unwrap()).unwrap();
    assert!((card[0] + card[2] - (r[0] + r[2]) - 12.0).abs() < 0.5, "12 from the card's right");
    while ui.now() - now < 5.6 {
        ui.frame(BAR_W, BAR_H, 0.25);
    }
    while ui.now() - now < 5.85 {
        ui.frame(BAR_W, BAR_H, DT);
    }
    assert!(notice_look(&ui).unwrap().0 > 0.99, "held at 5.85 s");
    while ui.now() - now < 6.05 {
        ui.frame(BAR_W, BAR_H, DT);
    }
    assert!(notice_look(&ui).is_none(), "gone by 6.05 s");

    // Under Reduce Motion it shows in place, whole, on its first frame, and
    // goes as a cut.
    let mut ui = bar_ui(false);
    ui.set_reduced_motion(true);
    let now = ui.now();
    ui.update::<Bar>(|b| b.notice_at = Some(now));
    ui.frame(BAR_W, BAR_H, 0.0);
    let (o, y) = notice_look(&ui).expect("shown");
    assert!(o > 0.99 && (y - rest).abs() < 0.2, "in place at once: {o} {y} vs {rest}");
    while ui.now() - now < 5.85 {
        ui.frame(BAR_W, BAR_H, 0.25_f32.min((5.85 - (ui.now() - now)) as f32).max(DT));
    }
    assert!(notice_look(&ui).unwrap().0 > 0.99, "held at 5.85 s");
    while ui.now() - now < 5.92 {
        ui.frame(BAR_W, BAR_H, DT);
    }
    assert!(notice_look(&ui).is_none(), "cut at its hold's end");
}

/// An empty space's strip is the frame's lighter plate, without reload,
/// the address or Site settings (zoom and actions stay); a draft has no
/// strip at all, just the gutter; a Peek's recede drops the strip 9 points
/// and fades its controls but not the address.
#[test]
fn landing_draft_and_peek_recede_change_the_strip() {
    let mut ui = bar_ui(false);
    let base = ui.rect_of(node(&ui, "Navigation")["path"].as_str().unwrap()).unwrap();
    ui.update::<Bar>(|b| b.surface = StripSurface::Landing);
    ui.frame(BAR_W, BAR_H, DT);
    for gone in ["Reload", "Address", "Site settings"] {
        assert!(ui.find_label(gone).is_none(), "landing: no {gone}");
    }
    for kept in ["Back", "Zoom 150%, reset", "Notes"] {
        assert!(ui.find_label(kept).is_some(), "landing: {kept} stays");
    }
    let plate = node(&ui, "Navigation")["fill"].clone();
    assert!(!plate.is_null(), "the landing strip is filled");
    ui.update::<Bar>(|b| b.surface = StripSurface::Page);
    ui.frame(BAR_W, BAR_H, DT);
    assert_ne!(node(&ui, "Navigation")["fill"], plate, "a page's strip is not the plate");
    ui.update::<Bar>(|b| b.surface = StripSurface::Draft);
    ui.frame(BAR_W, BAR_H, DT);
    assert!(ui.find_label("Back").is_none() && ui.find_label("Navigation").is_none(), "a draft has no strip");
    ui.update::<Bar>(|b| {
        b.surface = StripSurface::Page;
        b.recede = 0.5;
    });
    ui.frame(BAR_W, BAR_H, DT);
    let r = ui.rect_of(node(&ui, "Navigation")["path"].as_str().unwrap()).unwrap();
    assert!((r[1] - base[1] - PEEK_RECEDE_INSET * 0.5).abs() < 0.01, "drops 4.5: {} vs {}", r[1], base[1]);
    let opacity = |ui: &Ui, key: &str| nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(key)).map(|n| n["opacity"].as_f64().unwrap_or(1.0)).unwrap();
    assert!((opacity(&ui, "/start") - 0.5).abs() < 0.01 && (opacity(&ui, "/end") - 0.5).abs() < 0.01, "the clusters fade");
    assert!((opacity(&ui, "/middle") - 1.0).abs() < 0.01, "the address does not");
}

/// The sidebar paints in the active space's theme, so its rows, plates and
/// inks travel with the frame through a switch (the whole theme is
/// interpolated): on Work the selected row's plate is Work's,
/// and halfway there it is neither space's.
#[test]
fn the_sidebar_rows_travel_with_the_space_theme() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let selected_plate = |ui: &Ui| -> String {
        // A row in the list, not a favourite (a selected one wears its
        // icon's colours) nor the space rail.
        let tiles = format!("{}/", node(ui, "Favorites")["path"].as_str().unwrap());
        let row = nodes(ui)
            .into_iter()
            .find(|n| n["role"] == "tab" && n["selected"] == true && n["path"].as_str().is_some_and(|p| !p.starts_with(&tiles) && !p.contains("space-rail")))
            .expect("a selected tab row");
        let path = row["path"].as_str().unwrap().to_string();
        // The row's plate: the row itself or the first painted box in it.
        nodes(ui)
            .into_iter()
            .find(|n| n["path"].as_str().is_some_and(|p| p.starts_with(&path)) && n.get("fill").is_some())
            .map(|n| n["fill"].as_str().unwrap().to_string())
            .expect("the selected row has a plate")
    };
    let on_home = selected_plate(&ui);
    let ctrl = |ui: &mut Ui, c| ui.input(Input::KeyDown { key: Key::Char(c), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    ctrl(&mut ui, '3');
    for _ in 0..4 {
        ui.frame(view::W, view::H, DT);
    }
    let halfway = selected_plate(&ui);
    ui.settle(view::W, view::H, DT, 60);
    let on_third = selected_plate(&ui);
    assert_ne!(on_home, on_third, "the plate is the space's own colour");
    assert!(halfway != on_home && halfway != on_third, "mid-switch it travels: {on_home} {halfway} {on_third}");
}

/// The page card travels too: the whole window's theme is interpolated
/// through a switch, so the top bar's strip and inks move with the frame.
#[test]
fn the_top_bar_travels_with_the_space_theme() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let strip = |ui: &Ui| node(ui, "Navigation")["fill"].as_str().map(str::to_string);
    let home = strip(&ui).expect("the strip is painted");
    ui.input(Input::KeyDown { key: Key::Char('3'), modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, repeat: false });
    for _ in 0..4 {
        ui.frame(view::W, view::H, DT);
    }
    let halfway = strip(&ui).unwrap();
    ui.settle(view::W, view::H, DT, 60);
    let third = strip(&ui).unwrap();
    assert_ne!(home, third, "the strip is the space's");
    assert!(halfway != home && halfway != third, "mid-switch it travels: {home} {halfway} {third}");
}

#[derive(Clone)]
struct Parcel;

#[derive(Clone, Default)]
struct DragLog {
    feels: Vec<DragFeel>,
    lifted: bool,
    slot: Option<usize>,
}

/// The drag rules of a row list: a drop exactly on a row's middle lands
/// before it; the drag lifts silently and taps the host at each new slot
/// (no tap to lift or land); its
/// moves and drop leave the pointer to the host; and the list is no named
/// group.
#[test]
fn row_drags_land_before_a_middle_tap_and_leave_the_pointer() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column()
            .width(300.0)
            .gap(40.0)
            .child(el().size(80.0, 30.0).label("parcel").fill(Tok::Raised).draggable(Parcel).on_lift(|act| act.update::<DragLog>(|l| l.lifted = true)))
            .child(
                row_list(cx, "L")
                    .child(tab_row(cx, "A").on_press(|_, _| {}))
                    .child(tab_row(cx, "B").on_press(|_, _| {}))
                    .child(tab_row(cx, "C").on_press(|_, _| {}))
                    .on_drop::<Parcel>(|act, _, slot| act.update::<DragLog>(|l| l.slot = Some(slot))),
            )
    });
    ui.provide(DragLog::default());
    ui.provide(DragHaptics::new(|act, feel| {
        if feel == DragFeel::Align {
            act.update::<DragLog>(|l| l.feels.push(feel))
        }
    }));
    ui.frame(300.0, 300.0, 0.0);
    ui.frame(300.0, 300.0, DT);
    assert!(nodes(&ui).iter().all(|n| !(n["role"] == "group" && n["label"] == "L")), "the list is no named group");
    let b = ui.rect_of(node_as(&ui, "B", "tab")["path"].as_str().unwrap()).unwrap();
    let middle = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
    ui.input(Input::PointerMove { x: 40.0, y: 15.0 });
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    ui.frame(300.0, 300.0, DT);
    let lift = ui.input(Input::PointerMove { x: 40.0, y: 40.0 });
    ui.frame(300.0, 300.0, DT);
    assert!(ui.read::<DragLog>().lifted, "it lifts");
    assert_eq!(ui.read::<DragLog>().feels, vec![], "silently");
    let over = ui.input(Input::PointerMove { x: middle.0, y: middle.1 });
    let lower = ui.input(Input::PointerMove { x: middle.0, y: middle.1 - 3.0 });
    ui.input(Input::PointerMove { x: middle.0, y: middle.1 });
    let up = ui.input(Input::PointerUp { x: middle.0, y: middle.1 });
    ui.frame(300.0, 300.0, DT);
    assert_eq!(ui.read::<DragLog>().feels, vec![DragFeel::Align], "one tap for the slot, none for the same slot again, none to land");
    assert_eq!(ui.read::<DragLog>().slot, Some(1), "on B's middle: before B");
    assert_eq!((lift, over, lower, up), (Handled::No, Handled::No, Handled::No, Handled::No), "a drag leaves the pointer to the host");
}

/// A ⌘-press on a favourite: a bound tile demotes and never drags;
/// an unbound one still drags. The sidebar toggle is no focus stop, and
/// pressing it focuses the sidebar.
#[test]
fn a_cmd_press_demotes_only_a_bound_tile_and_the_toggle_focuses_the_sidebar() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    ui.provide(DragLog::default());
    ui.provide(DragHaptics::new(|act, feel| act.update::<DragLog>(|l| l.feels.push(feel))));
    let cmd = Modifiers { cmd: true, ..Modifiers::NONE };
    let cmd_drag = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerButton { x, y, button: Button::Primary, down: true, clicks: 1, modifiers: cmd });
        ui.frame(view::W, view::H, DT);
        for dy in [10.0, 30.0, 60.0] {
            ui.input(Input::PointerMove { x, y: y + dy });
            ui.frame(view::W, view::H, DT);
        }
        let dragging = ui.press_on_drag_source();
        ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
        ui.input(Input::PointerButton { x, y: y + 60.0, button: Button::Primary, down: false, clicks: 1, modifiers: cmd });
        ui.settle(view::W, view::H, DT, 60);
        dragging
    };
    assert!(!cmd_drag(&mut ui, "Calendar"), "a bound tile's ⌘-press never drags");
    assert!(ui.read::<view::Browser>().log.iter().any(|l| l == "demote 0"), "it demotes");
    assert!(ui.read::<DragLog>().feels.is_empty(), "no drag, no tap");
    assert!(cmd_drag(&mut ui, "Notes"), "an unbound tile's ⌘-press still drags");
    let toggle = node(&ui, "Toggle Sidebar");
    assert!(toggle["focusable"].is_null() || toggle["focusable"] == false, "no focus stop: {toggle}");
    click(&mut ui, "Toggle Sidebar", view::W, view::H);
    assert_eq!(focused(&ui), "Sidebar", "pressing it focuses the sidebar");
    assert!(ui.read::<view::Browser>().log.iter().any(|l| l == "toggle sidebar"), "and it acts");
}

/// Pressing the address opens the command bar on it, all of it selected:
/// typing replaces it.
#[test]
fn the_address_opens_the_bar_selected() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    click(&mut ui, "Address", view::W, view::H);
    ui.frame(view::W, view::H, DT);
    assert!(ui.read::<view::Browser>().command);
    assert_eq!(ui.input(Input::Commit { text: "example.org".into() }), Handled::Yes);
    ui.frame(view::W, view::H, DT);
    let field = node(&ui, "Search or enter address");
    assert_eq!(field["full_text"].as_str().or(field["text"].as_str()), Some("example.org"), "typing replaced the address: {field}");
}

/// The site menu: four page keys, the extensions and "+", "this
/// site"'s rows (the host's, then zoom), and the connection and Site
/// Settings, in its words and order; each control reports to the host and
/// changes nothing itself; a press inside stays in it, Escape and a press
/// outside close it; its glass is keyed for the host's blur, under a beak.
#[test]
fn the_site_menu_reports_to_the_host() {
    #[derive(Clone, Default)]
    struct Facts {
        bare: bool,
        log: Vec<String>,
    }
    fn say(act: &mut Act, said: String) {
        act.update::<Facts>(|f| f.log.push(said));
    }
    let build = |cx: &mut Cx| {
        let bare = cx.read::<Facts>().bare;
        let mut menu = site_menu(cx)
            .tip(250.0)
            .on_key(|act, k| say(act, format!("key {}", k.label())))
            .on_extension(|act, id| say(act, format!("run {id}")))
            .on_extension_menu(|act, id, _| say(act, format!("menu {id}")))
            .on_pin(|act, id| say(act, format!("pin {id}")))
            .on_add_extensions(|act| say(act, "add".into()))
            .on_manage(|act| say(act, "manage".into()))
            .on_toggle(|act, id| say(act, format!("toggle {id}")))
            .on_zoom(|act, z| say(act, format!("zoom {z:?}")))
            .on_security(|act| say(act, "security".into()))
            .on_settings(|act| say(act, "settings".into()))
            .on_dismiss(|act| say(act, "dismiss".into()));
        if !bare {
            menu = menu
                .site("example.com")
                .extension(site_extension("blocker", "Content Blocker").badge("3").pinned(true))
                .extension(site_extension("notes", "Notes"))
                .setting(site_setting("site-permission-0", Glyph::Camera, "Camera", "Allowed").switch(true).in_use(HUE_CAMERA))
                .setting(site_setting("site-permission-1", Glyph::Mic, "Microphone", "Ask"))
                .setting(site_setting("site-cookies", Glyph::Cookie, "Third-Party Cookies", "Blocked").switch(false))
                .zoom(110)
                .security(SiteSecurity::Warning);
        }
        // A layer around it that hears presses (a host's backdrop).
        column()
            .width(1200.0)
            .height(800.0)
            .padding_sides([0.0, 40.0, 40.0, 0.0])
            .align(Align::End)
            .on_pointer_down(|act, _| say(act, "around".into()))
            .child(El::from(menu))
    };
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), build);
    ui.provide(Facts::default());
    ui.frame(1200.0, 800.0, 0.0);
    ui.settle(1200.0, 800.0, DT, 60);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
    // The glass: the panel, SITE_MENU_WIDTH wide, under the 9-point beak.
    let glass = ui.rect_of_key(SITE_MENU_GLASS).expect("the glass is keyed");
    let menu = ui.rect_of_key("site-menu").unwrap();
    assert_eq!(glass[2], SITE_MENU_WIDTH);
    assert_eq!(glass[1], menu[1] + 9.0, "the beak above it");
    let beak = ui.rect_of_key("beak").unwrap();
    assert_eq!(beak[3], 9.0);
    // Words and order.
    let labels: Vec<String> = nodes(&ui).into_iter().filter(|n| n["path"].as_str().unwrap().contains("site-menu") && !n["label"].is_null() && n["role"] != "text").map(|n| n["label"].as_str().unwrap().to_string()).collect();
    let want = [
        "Copy Link", "Find in Page", "Print", "Developer Tools", "Manage", "Content Blocker", "Unpin", "Notes", "Pin", "Add Extensions",
        "Camera", "Microphone", "Third-Party Cookies", "Zoom", "Zoom Out", "Reset", "Zoom In", "Not secure", "Site Settings",
    ];
    let mut at = 0;
    for w in want {
        let found = labels[at..].iter().position(|l| l == w).unwrap_or_else(|| panic!("{w} after {:?} in {labels:?}", &labels[..at]));
        at += found + 1;
    }
    assert!(ui.find_label("example.com").is_some(), "the site heads its rows");
    let camera = nodes(&ui).into_iter().find(|n| n["label"] == "Camera").unwrap();
    assert_eq!((camera["role"].as_str(), camera["selected"].as_bool()), (Some("switch"), Some(true)));
    let mic = nodes(&ui).into_iter().find(|n| n["label"] == "Microphone").unwrap();
    assert_ne!(mic["role"], "switch", "not settable: no switch");
    // Each control reports, and only that.
    let click = |ui: &mut Ui, label: &str| {
        let (x, y) = ui.find_label(label).unwrap_or_else(|| panic!("{label}"));
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(1200.0, 800.0, DT);
    };
    for (label, said) in [
        ("Copy Link", "key Copy Link"),
        ("Find in Page", "key Find in Page"),
        ("Print", "key Print"),
        ("Developer Tools", "key Developer Tools"),
        ("Notes", "run notes"),
        ("Unpin", "pin blocker"),
        ("Add Extensions", "add"),
        ("Manage", "manage"),
        ("Camera", "toggle site-permission-0"),
        ("Third-Party Cookies", "toggle site-cookies"),
        ("Zoom Out", "zoom Out"),
        ("Reset", "zoom Reset"),
        ("Zoom In", "zoom In"),
        ("Not secure", "security"),
        ("Site Settings", "settings"),
    ] {
        ui.update::<Facts>(|f| f.log.clear());
        click(&mut ui, label);
        assert_eq!(ui.read::<Facts>().log, [said], "{label}");
    }
    // An extension's own menu, on a secondary press.
    ui.update::<Facts>(|f| f.log.clear());
    let (x, y) = ui.find_label("Notes").unwrap();
    ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::NONE });
    ui.input(Input::PointerButton { x, y, button: Button::Secondary, down: false, clicks: 1, modifiers: Modifiers::NONE });
    ui.frame(1200.0, 800.0, DT);
    assert_eq!(ui.read::<Facts>().log, ["menu notes"]);
    // A press on the panel's bare edge stays in it; one outside closes it.
    ui.update::<Facts>(|f| f.log.clear());
    let (x, y) = (glass[0] + 4.0, glass[1] + glass[3] * 0.5);
    click_at(&mut ui, x, y);
    assert!(ui.read::<Facts>().log.is_empty(), "inside: {:?}", ui.read::<Facts>().log);
    click_at(&mut ui, 100.0, 700.0);
    let log = ui.read::<Facts>().log.clone();
    assert!(log.contains(&"dismiss".to_string()) && log.contains(&"around".to_string()), "outside: {log:?}");
    ui.update::<Facts>(|f| f.log.clear());
    ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(1200.0, 800.0, DT);
    assert_eq!(ui.read::<Facts>().log, ["dismiss"], "Escape");
    // Before the host's facts: "This site", zoom at Default with no
    // Reset, no connection pill.
    ui.update::<Facts>(|f| f.bare = true);
    ui.settle(1200.0, 800.0, DT, 60);
    assert!(ui.find_label("This site").is_some());
    assert!(ui.find_label("Reset").is_none() && ui.find_label("Connection").is_none() && ui.find_label("Not secure").is_none());
    assert!(ui.find_label("Default").is_some());
}

fn click_at(ui: &mut Ui, x: f32, y: f32) {
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(1200.0, 800.0, DT);
}

/// The beak is one piece with the panel: the panel's lit top edge runs to
/// the beak's sides and stops there, with no line across the beak's base
/// and no seam between the beak's glass and the panel's.
#[test]
fn the_site_menus_beak_has_no_seam() {
    let scale = 2.0;
    let image = {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
            let page = Paint::Raw(Oklch::from_hex("#6a7488").unwrap(), 1.0);
            stack().fill_width().fill_height().fill(page).child(El::from(site_menu(cx).tip(150.0).site("example.com")).offset(20.0, 20.0))
        });
        ui.frame(400.0, 200.0, 0.0);
        ui.settle(400.0, 200.0, DT, 60);
        secant::gpu::snapshot(ui.scene(), 400.0, 200.0, scale).expect("a GPU is available")
    };
    // The panel's top edge: 9 points (the beak) under the menu's top.
    let edge = ((20.0 + 9.0) * scale) as u32;
    let lum = |x: f32, y: u32| {
        let p = image.pixel((x * scale) as u32, y);
        (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0
    };
    let below = edge + 4;
    // Away from the beak the edge is lit: this is the line the check sees.
    let lit = lum(20.0 + 60.0, edge) - lum(20.0 + 60.0, below);
    assert!(lit > 12.0, "the panel's top edge is lit away from the beak: {lit}");
    // Across the beak's base (18 wide at x 150), nothing.
    for dx in [-6.0f32, -3.0, 0.0, 3.0, 6.0] {
        let x = 20.0 + 150.0 + dx;
        let across = (lum(x, edge) - lum(x, below)).abs();
        assert!(across < 6.0, "a line across the beak's base at {dx}: {across}");
        let join = (lum(x, edge - 2) - lum(x, below)).abs();
        assert!(join < 6.0, "the beak's glass and the panel's meet unseen at {dx}: {join}");
    }
}

/// In the window: the sliders button opens the site menu with its right
/// edge 8 points in from the window's and its beak at the button (the
/// host's reading of where the button is); the button again closes it
/// rather than closing and reopening it; a page key closes it too.
#[test]
fn the_site_menu_hangs_from_its_button() {
    let click_at = |ui: &mut Ui, x: f32, y: f32| {
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerDown { x, y });
        ui.input(Input::PointerUp { x, y });
        ui.frame(view::W, view::H, DT);
    };
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    let button = ui.rect_of_key("site-settings").unwrap();
    let centre = button[0] + button[2] / 2.0;
    ui.update::<view::Browser>(|b| b.site_tip = Some(centre));
    let (x, y) = (centre, button[1] + button[3] / 2.0);
    click_at(&mut ui, x, y);
    ui.settle(view::W, view::H, DT, 60);
    assert!(ui.read::<view::Browser>().site_menu, "the button opens it");
    let glass = ui.rect_of_key(SITE_MENU_GLASS).expect("open");
    assert!((glass[0] + glass[2] - (view::W - 8.0)).abs() < 0.5, "its right edge 8 in ({glass:?})");
    let beak = ui.rect_of_key_in("beak", "#0").or_else(|| {
        let n = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().contains("/beak/"))?;
        ui.rect_of(n["path"].as_str().unwrap())
    }).unwrap();
    assert!((beak[0] + beak[2] / 2.0 - centre).abs() < 0.5, "the beak at the button ({beak:?}, button centre {centre})");
    click_at(&mut ui, x, y);
    ui.settle(view::W, view::H, DT, 60);
    assert!(!ui.read::<view::Browser>().site_menu, "the button again closes it");
    click_at(&mut ui, x, y);
    ui.settle(view::W, view::H, DT, 60);
    let (kx, ky) = ui.find_label("Print").unwrap();
    click_at(&mut ui, kx, ky);
    assert!(!ui.read::<view::Browser>().site_menu, "a page key closes it");
    assert!(ui.read::<view::Browser>().log.iter().any(|l| l == "site key Print"));
}


#[derive(Clone, Copy, Default)]
struct Card(bool);

/// A bar that moves to another card (a split's shown pane changing) lands
/// there whole in that frame: its buttons and its address ease how they
/// look, never where they are or how wide, so nothing flies across the gap.
#[test]
fn a_moved_bar_lands_at_once() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let (left, width) = if cx.read::<Card>().0 { (620.0, 360.0) } else { (0.0, 600.0) };
        let bar = top_bar(cx).on_back(|_| {}).on_forward(|_| {}).on_reload(|_| {}).address(url_pill(cx, "example.org").on_copy(|_| {})).site_settings(false, |_| {});
        stack().fill_width().fill_height().child(El::from(bar).key("bar").left(left).top(0.0).width(width))
    });
    ui.provide(Card(false));
    for _ in 0..30 {
        ui.frame(1000.0, 200.0, DT);
    }
    let place = |ui: &Ui| {
        let rect = |end: &str| {
            let n = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(end)).unwrap_or_else(|| panic!("{end}"));
            ui.rect_of(n["path"].as_str().unwrap()).unwrap()
        };
        [rect("/start/back"), rect("/start/reload"), rect("/middle/#0"), rect("/copy"), rect("/site-settings")]
    };
    let before = place(&ui);
    ui.update::<Card>(|c| c.0 = true);
    ui.frame(1000.0, 200.0, DT);
    let first = place(&ui);
    for _ in 0..60 {
        ui.frame(1000.0, 200.0, DT);
    }
    let settled = place(&ui);
    assert_ne!(before, settled, "the bar moved");
    assert_eq!(first, settled, "in the first frame on the new card, every control is where it settles");
}

/// The top bar's spacing: its buttons 8 in from the card's edges, its
/// three groups 4 apart, the zoom chip padded 6 either side
/// of its words.
#[test]
fn the_top_bar_keeps_its_padding() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let bar = top_bar(cx).on_back(|_| {}).on_forward(|_| {}).on_reload(|_| {}).address(url_pill(cx, "example.org")).site_settings(false, |_| {}).zoom(110, |_| {});
        column().width(1400.0).child(El::from(bar))
    });
    for _ in 0..3 {
        ui.frame(1400.0, 300.0, DT);
    }
    let rect = |end: &str| {
        let n = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(end)).unwrap_or_else(|| panic!("{end}"));
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()
    };
    let (back, site, start, middle, end) = (rect("/start/back"), rect("/site-settings"), rect("/toolbar/start"), rect("/toolbar/middle"), rect("/toolbar/end"));
    assert_eq!(back[0], 8.0, "Back, 8 from the edge");
    assert_eq!(site[0] + site[2], 1392.0, "Site settings, 8 from the edge");
    assert_eq!(middle[0] - (start[0] + start[2]), 4.0, "nav to address");
    assert_eq!(end[0] - (middle[0] + middle[2]), 4.0, "address to the right cluster");
    let center = middle[0] + middle[2] / 2.0;
    assert!((center - 700.0).abs() <= 1.0, "address pill sits dead-centre on the strip: {center}");
    let (zoom, words) = (rect("/end/zoom"), rect("/end/zoom/#0"));
    assert_eq!(zoom[2], words[2] + 12.0, "the zoom chip: its words and 6 either side");
}

/// On a squeezed bar (such as a narrow split pane), the address pill shrinks
/// smoothly instead of pushing trailing buttons like Close past the bar's edge.
#[test]
fn a_squeezed_top_bar_never_overflows_its_trailing_controls() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let bar = top_bar(cx)
            .on_back(|_| {})
            .on_forward(|_| {})
            .on_reload(|_| {})
            .address(url_pill(cx, "a-very-long-subdomain.example.com").secure(true).on_copy(|_| {}))
            .site_settings(false, |_| {})
            .trailing(toolbar_button(cx, Glyph::Split, "Split View Options").key("split"))
            .trailing(toolbar_button(cx, Glyph::Close, "Close Tab").key("close"));
        column().width(320.0).child(El::from(bar))
    });
    for _ in 0..3 {
        ui.frame(320.0, 120.0, DT);
    }
    let rect = |end: &str| {
        let n = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(end)).unwrap_or_else(|| panic!("{end}"));
        ui.rect_of(n["path"].as_str().unwrap()).unwrap()
    };
    let (toolbar, start, middle, end, close) = (
        rect("/toolbar"),
        rect("/toolbar/start"),
        rect("/toolbar/middle"),
        rect("/toolbar/end"),
        rect("/close"),
    );
    assert!(close[0] + close[2] <= toolbar[0] + toolbar[2] - 7.5, "close button stays 8pt inside bar right edge: close={close:?}, toolbar={toolbar:?}");
    assert!(end[0] + end[2] <= toolbar[0] + toolbar[2], "end cluster never overflows bar: end={end:?}, toolbar={toolbar:?}");
    assert!(middle[0] >= start[0] + start[2] - 0.5, "middle does not overlap start: start={start:?}, middle={middle:?}");
    assert!(middle[0] + middle[2] <= end[0] + 0.5, "middle does not overlap end: middle={middle:?}, end={end:?}");
}

/// The command bar's and the site menu's arrival: by the kit's clock
/// (`motion`), or by the host's progress (`arrival`), eased alike.
#[test]
fn arrivals_run_on_the_kits_clock_or_the_hosts_progress() {
    #[derive(Clone, Default)]
    struct Drive(Option<f32>);
    for part in ["palette", "site-menu"] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let drive = cx.read::<Drive>().0;
            let el: El = if part == "palette" {
                let q = cx.state("q", String::new);
                let bar = command_bar(cx, q).window_width(1200.0).on_pick(|_, _| {});
                El::from(match drive {
                    Some(p) => bar.arrival(p),
                    None => bar.motion(cx),
                })
            } else {
                let menu = site_menu(cx).site("example.com").tip(150.0);
                El::from(match drive {
                    Some(p) => menu.arrival(p),
                    None => menu.motion(cx),
                })
            };
            column().width(1200.0).height(800.0).child(el)
        });
        let opacity = |ui: &Ui| nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(&format!("/{part}"))).expect(part)["opacity"].as_f64().unwrap_or(1.0);
        // The kit's clock: from nothing to all there within 160 ms.
        ui.provide(Drive(None));
        ui.frame(1200.0, 800.0, 0.0);
        assert!(opacity(&ui) < 0.05, "{part}: arriving ({})", opacity(&ui));
        for _ in 0..12 {
            ui.frame(1200.0, 800.0, DT);
        }
        assert_eq!(opacity(&ui), 1.0, "{part}: arrived");
        // The host's progress, eased as the clock's is; the clock is not read.
        for (p, want) in [(0.0, 0.0), (0.5, 0.875), (1.0, 1.0)] {
            ui.update::<Drive>(|d| d.0 = Some(p));
            ui.frame(1200.0, 800.0, 1.0);
            assert!((opacity(&ui) - want).abs() < 0.01, "{part} at {p}: {}", opacity(&ui));
        }
    }
}

fn node_ending(ui: &Ui, end: &str) -> Option<Value> {
    nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with(end))
}

/// The rail's draft chip: after the spaces, taking a place in the run,
/// with its active dot; the other spaces dimmed; it only shows (no press,
/// not a tab). Without a draft, nothing is dimmed.
#[test]
fn the_rail_previews_a_draft_and_dims_the_rest() {
    #[derive(Clone, Default)]
    struct Draft(bool, Vec<usize>);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let draft = cx.read::<Draft>().0;
        let mut rail = space_rail(cx, "rail", 260.0)
            .space("Personal", SpaceIcon::Phosphor("house".into()), Seed::new(0.6, 0.5, 30.0))
            .space("Work", SpaceIcon::Emoji("💼".into()), Seed::new(0.6, 0.5, 200.0))
            .on_pick(|act, i| act.update::<Draft>(|d| d.1.push(i)));
        if draft {
            rail = rail.draft(SpaceIcon::Phosphor("books".into()), Seed::new(0.6, 0.6, 120.0));
        }
        column().width(260.0).child(rail.build(cx))
    });
    ui.provide(Draft::default());
    ui.frame(260.0, 100.0, DT);
    assert!(node_ending(&ui, "/space-draft").is_none());
    assert!(node_ending(&ui, "/space-0").unwrap()["opacity"].is_null(), "nothing dimmed");
    let before = ui.rect_of(node_ending(&ui, "/space-0").unwrap()["path"].as_str().unwrap()).unwrap();
    ui.update::<Draft>(|d| d.0 = true);
    ui.settle(260.0, 100.0, DT, 40);
    for i in 0..2 {
        let o = node_ending(&ui, &format!("/space-{i}")).unwrap()["opacity"].as_f64().unwrap_or(1.0);
        assert!((o - RAIL_DRAFT_DIM as f64).abs() < 1e-4, "space {i} dimmed ({o})");
    }
    let chip = node_ending(&ui, "/space-draft").expect("the draft's chip");
    let chip_rect = ui.rect_of(chip["path"].as_str().unwrap()).unwrap();
    let after = ui.rect_of(node_ending(&ui, "/space-0").unwrap()["path"].as_str().unwrap()).unwrap();
    assert!(after[0] < before[0], "the run made room for it ({before:?} -> {after:?})");
    assert!(chip_rect[0] > after[0], "after the spaces");
    assert!(node_ending(&ui, "/space-draft/#0/dot/#0").is_some() || nodes(&ui).iter().any(|n| n["path"].as_str().unwrap().contains("/space-draft/") && n["path"].as_str().unwrap().ends_with("/dot")), "its active dot");
    assert_ne!(chip["role"], "tab");
    let (x, y) = (chip_rect[0] + chip_rect[2] / 2.0, chip_rect[1] + chip_rect[3] / 2.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(260.0, 100.0, DT);
    assert!(ui.read::<Draft>().1.is_empty(), "the chip takes no press");
}

/// The drawn alpha of each icon in paint order.
fn icon_alphas(ui: &Ui) -> Vec<f32> {
    ui.scene().prims.iter().filter_map(|p| if let secant::scene::Prim::Vector(v) = p { Some(v.color[3]) } else { None }).collect()
}

/// The rail separates spaces by alpha, the same on dark and light frames:
/// inactive marks (and Downloads and New Space) at 42%, an inactive emoji
/// at 45%, the active space whole.
#[test]
fn the_rail_marks_only_the_active_space_on_dark_and_light() {
    for palette in PALETTES {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let mut ui = Ui::new(palette.spec(appearance), |cx| {
                let seed = cx.theme().seed();
                let rail = space_rail(cx, "rail", 300.0)
                    .space("Home", SpaceIcon::Phosphor("house".into()), seed)
                    .space("Books", SpaceIcon::Phosphor("books".into()), seed)
                    .space("Leaf", SpaceIcon::Emoji("🌿".into()), seed)
                    .active(1)
                    .on_downloads(|_| {})
                    .on_add(|_| {})
                    .build(cx);
                column().width(300.0).child(rail)
            });
            ui.frame(300.0, 60.0, DT);
            let a = icon_alphas(&ui);
            assert_eq!(a.len(), 7, "Downloads tray (4 layers), two spaces, New Space: {a:?}");
            for (i, want) in [
                (0, RAIL_INK_REST * 0.68),
                (1, RAIL_INK_REST),
                (2, RAIL_INK_REST),
                (3, RAIL_INK_REST),
                (4, RAIL_INK_REST),
                (5, 1.0),
                (6, RAIL_INK_REST),
            ] {
                assert!((a[i] - want).abs() < 0.01, "{} {appearance:?}: icon {i} at {} (want {want})", palette.name, a[i]);
            }
            let emoji = nodes(&ui).into_iter().find(|n| n["text"] == "🌿").unwrap();
            assert!((emoji["opacity"].as_f64().unwrap() - RAIL_EMOJI_REST_OPACITY as f64).abs() < 0.01, "{emoji}");
        }
    }
}

fn plate_rail(active: usize, swipe: Option<(usize, f32)>, count: usize, width: f32) -> Ui {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
        let seed = cx.theme().seed();
        let mut rail = space_rail(cx, "rail", width).active(active).swipe(swipe);
        for i in 0..count {
            rail = rail.space(format!("S{i}"), SpaceIcon::Phosphor("house".into()), seed);
        }
        let rail = rail.build(cx);
        column().width(width).child(rail)
    });
    ui.frame(width, 60.0, DT);
    ui
}

fn centre_x(ui: &Ui, end: &str) -> Option<f32> {
    let path = node_ending(ui, end)?["path"].as_str()?.to_string();
    ui.rect_of(&path).map(|r| r[0] + r[2] / 2.0)
}

/// The active space's plate: 28 square under its icon, sliding between the
/// anchor and its neighbour with a swipe, and gone when spaces are dots.
#[test]
fn the_rails_active_plate_follows_the_swipe() {
    let ui = plate_rail(1, None, 3, 300.0);
    let plate = node_ending(&ui, "/active-plate").expect("a plate");
    let r = ui.rect_of(plate["path"].as_str().unwrap()).unwrap();
    assert_eq!((r[2], r[3]), (RAIL_PLATE, RAIL_PLATE));
    assert!((centre_x(&ui, "/active-plate").unwrap() - centre_x(&ui, "/space-1").unwrap()).abs() < 0.01, "on the active space");
    assert!(plate["role"].is_null(), "decorative");

    for (p, from, to) in [(0.25f32, 0, 1), (0.5, 0, 1), (-0.5, 1, 0)] {
        let anchor = from;
        let ui = plate_rail(anchor, Some((anchor, p)), 3, 300.0);
        let (a, b) = (centre_x(&ui, &format!("/space-{from}")).unwrap(), centre_x(&ui, &format!("/space-{to}")).unwrap());
        let want = a + (b - a) * p.abs();
        assert!((centre_x(&ui, "/active-plate").unwrap() - want).abs() < 0.01, "at {p}");
    }
    // Past the rail's end there is no neighbour to go to.
    let ui = plate_rail(0, Some((0, -0.2)), 3, 300.0);
    assert!((centre_x(&ui, "/active-plate").unwrap() - centre_x(&ui, "/space-0").unwrap()).abs() < 0.01, "held at the end");

    let cramped = plate_rail(0, None, 30, 200.0);
    assert!(node_ending(&cramped, "/active-plate").is_none(), "no plate over dots");
}

/// Squeezed, the plate shrinks with its entry and never covers a neighbour.
#[test]
fn the_rails_plate_fits_a_squeezed_entry() {
    let width = 185.0;
    let count = 5;
    let layout = rail_layout(rail_available(width), count);
    assert!(matches!(layout.tier, RailTier::Tight { .. }), "{layout:?}");
    let ui = plate_rail(2, None, count, width);
    let plate = node_ending(&ui, "/active-plate").unwrap();
    let r = ui.rect_of(plate["path"].as_str().unwrap()).unwrap();
    assert!((r[2] - layout.item).abs() < 0.01 && (r[3] - layout.item).abs() < 0.01, "{r:?} in {layout:?}");
}

/// Narrow sidebars break into dots (one crisp active icon + compact
/// dots that shrink progressively with available space) and ALWAYS keep at
/// least `RAIL_FLANK_GAP` between Downloads / New Space and the space run.
#[test]
fn narrow_rail_collapses_into_dots_with_clear_flanks() {
    for (width, count) in [(140.0_f32, 4usize), (160.0, 6), (180.0, 8), (210.0, 8)] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let seed = cx.theme().seed();
            let mut rail = space_rail(cx, "rail", width)
                .active(0)
                .on_downloads(|_| {})
                .on_add(|_| {});
            for i in 0..count {
                rail = rail.space(format!("S{i}"), SpaceIcon::Phosphor("house".into()), seed);
            }
            column().width(width).child(rail.build(cx))
        });
        ui.frame(width, 60.0, DT);
        let dl = ui.rect_of(node_ending(&ui, "/downloads").unwrap()["path"].as_str().unwrap()).unwrap();
        let add = ui.rect_of(node_ending(&ui, "/new-space").unwrap()["path"].as_str().unwrap()).unwrap();
        let first = ui.rect_of(node_ending(&ui, "/space-0").unwrap()["path"].as_str().unwrap()).unwrap();
        let last = ui.rect_of(node_ending(&ui, &format!("/space-{}", count - 1)).unwrap()["path"].as_str().unwrap()).unwrap();
        let left_gap = first[0] - (dl[0] + dl[2]);
        let right_gap = add[0] - (last[0] + last[2]);
        assert!(left_gap >= RAIL_FLANK_GAP - 0.1, "w={width} n={count}: left gap {left_gap} < {RAIL_FLANK_GAP} (dl={dl:?}, first={first:?})");
        assert!(right_gap >= RAIL_FLANK_GAP - 0.1, "w={width} n={count}: right gap {right_gap} < {RAIL_FLANK_GAP} (last={last:?}, add={add:?})");
        assert!(node_ending(&ui, "/active-plate").is_none(), "w={width} n={count}: cramped rail collapses to dots without overlapping plate");
        assert!(first[2] > last[2], "w={width} n={count}: active icon slot ({}) wider than inactive dot slot ({})", first[2], last[2]);
    }
}

/// Favorites in rows that fill the grid: every count from one to five, at
/// the default width, runs edge to edge.
#[test]
fn favorite_rows_fill_the_width_for_every_count() {
    for (count, rows) in [(1, vec![1]), (2, vec![2]), (3, vec![3]), (4, vec![2, 2]), (5, vec![3, 2])] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let tiles: Vec<_> = (0..count).map(|i| favorite(cx, format!("t{i}"))).collect();
            column().child(favorites(cx).width(186.0).tiles(tiles))
        });
        ui.frame(300.0, 200.0, 0.0);
        let mut at = 0;
        for (line, &n) in rows.iter().enumerate() {
            let cells: Vec<[f32; 4]> = (at..at + n).map(|i| ui.rect_of_key(&format!("t{i}")).unwrap()).collect();
            at += n;
            assert_eq!(cells[0][0], 0.0, "{count}: row {line} starts at the edge");
            let last = cells[n - 1];
            assert!((last[0] + last[2] - 186.0).abs() < 0.01, "{count}: row {line} ends at the edge: {cells:?}");
            assert!(cells.iter().all(|c| c[1] == line as f32 * 52.0 && c[3] == 44.0), "{count}: {cells:?}");
        }
    }
}

/// A tab dropped on the last tile's far half lands after it: with every
/// row full, that is where appending is.
#[test]
fn a_drop_on_the_last_tiles_far_half_appends() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column().padding(10.0).child(
            favorites(cx)
                .width(186.0)
                .tile(favorite(cx, "One").drag(0usize))
                .tile(favorite(cx, "Two").drag(1usize))
                .tile(favorite(cx, "Three").drag(2usize))
                .on_drop::<usize>(|act, from, slot| act.update::<Moved>(|m| m.0 = Some((from, slot)))),
        )
    });
    ui.provide(Moved(None));
    ui.frame(400.0, 200.0, 0.0);
    let last = ui.rect_of_key("Three").unwrap();
    let one = ui.find_label("One").unwrap();
    drag(&mut ui, one, (last[0] + last[2] - 4.0, last[1] + 20.0), 400.0, 200.0);
    assert_eq!(ui.read::<Moved>().0, Some((0, 3)));
}

/// An empty list takes no height, at rest or while a drag is on (its catch
/// lies over what follows, so nothing moves as a drag starts), with or
/// without its motion.
#[test]
fn an_empty_list_holds_room_only_during_a_drag() {
    for moving in [false, true] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let list = row_list(cx, "L").on_drop::<usize>(|_, _, _| {});
            let list = if moving { list.motion(cx) } else { list };
            column().width(200.0).child(tab_row(cx, "T").key("t").drag(1usize)).child(El::from(list).key("empty"))
        });
        ui.frame(200.0, 200.0, DT);
        assert_eq!(ui.rect_of_key("empty").unwrap()[3], 0.0, "at rest (motion {moving})");
        let (x, y) = ui.find_label("T").unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerDown { x, y });
        ui.frame(200.0, 200.0, DT);
        ui.input(Input::PointerMove { x: x + 4.0, y: y + 30.0 });
        ui.frame(200.0, 200.0, DT);
        ui.frame(200.0, 200.0, DT);
        assert_eq!(ui.rect_of_key("empty").unwrap()[3], 0.0, "during a drag (motion {moving})");
        assert_eq!(rect_ending(&ui, "/empty-drop").map(|r| r[3]), Some(16.0), "its catch, half a row (motion {moving})");
        ui.input(Input::PointerUp { x: x + 4.0, y: y + 30.0 });
        ui.settle(200.0, 200.0, DT, 120);
        assert_eq!(ui.rect_of_key("empty").unwrap()[3], 0.0, "after it (motion {moving})");
    }
}

const FITS: &str = "Quarterly planning notes";

/// The title's shaped width and a row just wide enough for it, so the
/// title fits its box and reaches under where the close button floats.
fn snug_row_width() -> f32 {
    let mut probe = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| column().width(400.0).child(tab_row(cx, FITS)));
    probe.frame(400.0, 60.0, DT);
    let width = probe.scene().prims.iter().find_map(|p| if let secant::scene::Prim::Text(t) = p { Some(t.shaped.width) } else { None }).unwrap();
    (8.0 + 16.0 + 8.0 + width + 10.0 + 4.0).ceil()
}

fn one_tab(width: f32, selected: bool) -> Ui {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| column().width(width).child(tab_row(cx, FITS).selected(selected).on_close(|_| {})));
    ui.frame(width + 40.0, 60.0, DT);
    ui
}

fn drawn_fade(ui: &Ui) -> Option<[f32; 2]> {
    ui.scene().prims.iter().find_map(|p| if let secant::scene::Prim::Text(t) = p { t.fade } else { None })
}

/// Under the pointer a title that fits its row but reaches under the close
/// button is gone 4 points before the button.
#[test]
fn a_tab_title_clears_its_floating_close() {
    let width = snug_row_width();
    let mut ui = one_tab(width, false);
    assert_eq!(drawn_fade(&ui), None, "it fits at rest");
    let (x, y) = ui.find_label(FITS).unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(width + 40.0, 60.0, DT);
    let [start, end] = drawn_fade(&ui).expect("it fades under the pointer");
    let close = ui.rect_of(node(&ui, &format!("Close {FITS}"))["path"].as_str().unwrap()).unwrap();
    assert!((end - (close[0] - 4.0)).abs() < 0.01, "gone 4 before the button: {end} vs {close:?}");
    assert!((end - start - 16.0).abs() < 0.01, "over 16 points");
}

/// Selecting a row moves neither its × nor its title's letters.
#[test]
fn selecting_a_tab_moves_neither_its_close_nor_its_letters() {
    let width = snug_row_width();
    let (rest, on) = (one_tab(width, false), one_tab(width, true));
    let close_of = |ui: &Ui| ui.rect_of(node(ui, &format!("Close {FITS}"))["path"].as_str().unwrap()).unwrap();
    assert_eq!(close_of(&rest), close_of(&on), "the × stays on its pixel");
    let shaped = |ui: &Ui| ui.scene().prims.iter().find_map(|p| if let secant::scene::Prim::Text(t) = p { Some(t.shaped.width) } else { None }).unwrap();
    assert_eq!(shaped(&rest), shaped(&on), "one weight in both states");
}

/// The row's wash and its × come at once under the pointer and leave over
/// the state's fade.
#[test]
fn a_tab_rows_hover_comes_at_once_and_fades_out() {
    let width = snug_row_width();
    let mut ui = one_tab(width, false);
    let holder = |ui: &Ui| {
        let path = node(ui, &format!("Close {FITS}"))["path"].as_str().unwrap().rsplit_once('/').unwrap().0.to_string();
        nodes(ui).into_iter().find(|n| n["path"] == path.as_str()).unwrap()["opacity"].as_f64().unwrap_or(1.0)
    };
    assert_eq!(holder(&ui), 0.0);
    let (x, y) = ui.find_label(FITS).unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(width + 40.0, 60.0, DT);
    assert_eq!(holder(&ui), 1.0, "in one frame");
    ui.input(Input::PointerMove { x: width + 30.0, y: 50.0 });
    ui.frame(width + 40.0, 60.0, DT);
    assert_eq!(holder(&ui), 0.0, "leaves at once with no hover fadeout");
}

/// The selected row wears a favorite tile's rim and contact shadow.
#[test]
fn a_selected_row_and_a_tile_share_their_finish() {
    let edges = |selected_row: bool| {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let part: El = if selected_row { tab_row(cx, "Row").selected(true).into() } else { favorites(cx).width(200.0).columns(1).tile(favorite(cx, "Row")).into() };
            column().width(200.0).child(part)
        });
        ui.frame(240.0, 80.0, 0.0);
        let scene = ui.scene();
        scene.prims.iter().find_map(|p| match p {
            secant::scene::Prim::Quad(q) if q.border_gradient.is_some() => {
                let stops = q.border_gradient.unwrap().stops;
                let colors: Vec<_> = scene.stops[stops.range()].iter().map(|s| (s.at, s.alpha)).collect();
                let shadow = scene.shadows[q.shadows.range()].first().map(|s| (s.offset, s.sigma, s.color));
                Some((colors, shadow))
            }
            _ => None,
        }).expect("a rimmed part")
    };
    assert_eq!(edges(true), edges(false));
}

/// The space's header: one row high, its icon of any kind on the favicon
/// column in the space's own hue.
#[test]
fn the_space_pill_shows_any_icon_in_its_hue() {
    let pill = |icon: Option<SpaceIcon>, h: f32| {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let mut p = space_pill(cx, "Work").seed(Seed::new(0.6, 0.8, h)).on_menu(|_, _| {});
            if let Some(icon) = icon.clone() {
                p = p.icon(icon);
            }
            column().width(200.0).child(p)
        });
        ui.frame(200.0, 60.0, DT);
        ui
    };
    let ui = pill(Some(SpaceIcon::Phosphor("house".into())), 30.0);
    let header = ui.rect_of_key("space-header").unwrap();
    assert_eq!(header[3], ROW, "one row high");
    let tinted = |ui: &Ui| ui.scene().prims.iter().find_map(|p| if let secant::scene::Prim::Vector(v) = p { Some((v.rect, v.color)) } else { None }).unwrap();
    let (rect, warm) = tinted(&ui);
    assert_eq!((rect[0], rect[2]), (8.0, 16.0), "on the rows' 16-point icon column");
    let (_, cool) = tinted(&pill(Some(SpaceIcon::Glyph(Glyph::Globe)), 220.0));
    assert!(warm[0] > warm[2] && cool[2] > cool[0], "each in its own hue: {warm:?} {cool:?}");
    let emoji = pill(Some(SpaceIcon::Emoji("🌿".into())), 30.0);
    assert!(nodes(&emoji).iter().any(|n| n["text"] == "🌿"), "an emoji");
    let title = nodes(&ui).into_iter().find(|n| n["text"] == "Work").unwrap();
    assert_eq!(ui.rect_of(title["path"].as_str().unwrap()).unwrap()[0], 32.0, "the name on the rows' title column");
    // The string form reads stored values.
    let mut stored = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| column().width(200.0).child(space_pill(cx, "Work").mark("phosphor:house")));
    stored.frame(200.0, 60.0, DT);
    assert!(stored.scene().prims.iter().any(|p| matches!(p, secant::scene::Prim::Vector(_))), "a stored Phosphor icon");
}

/// On a light frame the glaze is a fixed step of lightness above the frame,
/// whatever the frame's own lightness; dark themes use fixed washes.
#[test]
fn the_light_glaze_steps_lightness_and_dark_is_fixed() {
    let alpha = |p: Paint| if let Paint::Raw(_, a) = p { a } else { panic!("{p:?}") };
    for palette in PALETTES {
        let ui = Ui::new(palette.spec(Appearance::Light), |_| el());
        let theme = ui.theme().clone();
        let g = glaze(&theme);
        let (lo, hi) = secant_kit::host_band(false);
        let cover = 1.0 - 0.6 * 0.46;
        let l = theme.surface.l * cover + (lo + hi) * 0.5 * (1.0 - cover);
        for (paint, step) in [(g.row_press, 0.025), (g.row_hover, 0.04), (g.tile, 0.07), (g.tile_hover, 0.10), (g.row_selected, 0.13)] {
            let want = (step / (1.0 - l)).min(0.9);
            assert!((alpha(paint) - want).abs() < 1e-4, "{}: step {step} on L {l}: {} (want {want})", palette.name, alpha(paint));
        }
        assert!(alpha(g.row_press) < alpha(g.row_hover) && alpha(g.row_hover) < alpha(g.tile), "{}: the hierarchy holds", palette.name);
        let dark = Ui::new(palette.spec(Appearance::Dark), |_| el());
        let g = glaze(dark.theme());
        assert_eq!((alpha(g.tile), alpha(g.tile_hover), alpha(g.row_hover), alpha(g.row_press), alpha(g.row_selected)), (0.10, 0.14, 0.07, 0.05, 0.14), "{}", palette.name);
    }
}

/// The Phosphor space icons: every one offered parses, a name that is not
/// offered is none, and stored values parse.
#[test]
fn phosphor_space_icons_are_kit_icons() {
    let names: Vec<&str> = phosphor_names().collect();
    assert_eq!(names.len(), 1512);
    assert!(names.windows(2).all(|w| w[0] < w[1]), "sorted, for lookup");
    for name in &names {
        let icon = phosphor(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(icon.view(), [0.0, 0.0, 256.0, 256.0]);
        assert!(!icon.shapes().is_empty(), "{name}");
    }
    assert_eq!(phosphor("file-video").unwrap().shapes().len(), 5, "its strokes and shapes kept");
    assert!(phosphor("no-such-icon").is_none());
    assert_eq!(SpaceIcon::parse("phosphor:house"), Some(SpaceIcon::Phosphor("house".into())));
    assert_eq!(SpaceIcon::parse("🏠"), Some(SpaceIcon::Emoji("🏠".into())));
    assert_eq!(SpaceIcon::parse("lucide:globe"), None);
    assert_eq!(SpaceIcon::parse("  "), None);
}

/// Lucide's user-round and palette, as the sheet's lead glyphs.
#[test]
fn the_sheet_lead_glyphs_are_lucides() {
    assert_eq!(glyph(Glyph::UserRound).shapes().len(), 2, "head and shoulders");
    assert_eq!(glyph(Glyph::Palette).shapes().len(), 5, "the palette and its four wells");
}

/// A menu's items can be choices (the chosen one selected and checked),
/// and a menu can be as wide as what holds it.
#[test]
fn menu_rows_check_and_menus_span_their_anchor() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column()
            .width(300.0)
            .child(El::from(secant_kit::menu(cx).item("Personal", None, |_| {}).checked(true).item("Work", None, |_| {}).checked(false).separator().item("New Profile…", None, |_| {}).anchor_width()).key("wide"))
            .child(El::from(secant_kit::menu(cx).item("Copy", None, |_| {})).key("fixed"))
    });
    ui.frame(400.0, 400.0, DT);
    let personal = node(&ui, "Personal");
    assert_eq!(personal["selected"], true);
    assert!(nodes(&ui).iter().any(|n| n["path"].as_str().unwrap().starts_with(personal["path"].as_str().unwrap()) && n["role"] == "image"), "its check");
    let work = node(&ui, "Work");
    assert_eq!(work["selected"], false);
    assert!(!nodes(&ui).iter().any(|n| n["path"].as_str().unwrap().starts_with(&format!("{}/", work["path"].as_str().unwrap())) && n["role"] == "image"), "no check");
    assert_eq!(ui.rect_of_key("wide").unwrap()[2], 300.0, "as wide as its holder");
    assert_eq!(ui.rect_of_key("fixed").unwrap()[2], 220.0);
}

/// The field row: 34 high, an icon button that acts as it goes down, a
/// bare field that edits and submits; disabled, neither takes input.
#[test]
fn the_field_row_is_an_icon_button_and_a_bare_field() {
    #[derive(Clone, Default)]
    struct Log(Vec<String>, bool);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let off = cx.read::<Log>().1;
        let value = cx.state("name", String::new);
        let shows = secant::icon(&phosphor("house").unwrap()).size(13.0, 13.0);
        column().width(260.0).child(El::from(
            field_row(cx, "space-name", value)
                .icon(shows, "Choose Icon", |act| act.update::<Log>(|l| l.0.push("icon".into())))
                .placeholder("Space name…")
                .on_edit(|act, t| act.update::<Log>(|l| l.0.push(format!("edit {t}"))))
                .on_submit(|act| act.update::<Log>(|l| l.0.push("submit".into())))
                .disabled(off),
        ))
    });
    ui.provide(Log::default());
    ui.frame(300.0, 200.0, DT);
    assert_eq!(ui.rect_of_key("space-name-row").unwrap()[3], SHEET_ROW_HEIGHT);
    let (x, y) = ui.find_label("Choose Icon").unwrap();
    assert_eq!(ui.input(Input::PointerDown { x, y }), Handled::Yes);
    ui.input(Input::PointerUp { x, y });
    ui.frame(300.0, 200.0, DT);
    assert!(ui.focus_key("space-name"));
    ui.frame(300.0, 200.0, DT);
    ui.input(Input::Commit { text: "Work".into() });
    ui.frame(300.0, 200.0, DT);
    ui.input(Input::KeyDown { key: Key::Enter, modifiers: Modifiers::NONE, repeat: false });
    ui.frame(300.0, 200.0, DT);
    assert_eq!(ui.read::<Log>().0, ["icon", "edit Work", "submit"]);
    ui.update::<Log>(|l| {
        l.0.clear();
        l.1 = true;
    });
    ui.frame(300.0, 200.0, DT);
    ui.input(Input::PointerDown { x, y });
    ui.input(Input::PointerUp { x, y });
    ui.frame(300.0, 200.0, DT);
    assert!(ui.read::<Log>().0.is_empty(), "disabled");
}

/// The hover note: hidden until its control is under the pointer, then
/// over the row, edge to edge, `above` from its bottom.
#[test]
fn a_hover_note_hangs_over_its_row_while_its_control_is_hovered() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let note = hover_note(cx, "profile-info", "Profiles keep browsing data separate.", SHEET_ROW_HEIGHT + 4.0);
        let control = note.on(el().key("info").size(20.0, 20.0).label("About Profiles").on_press(|_| {}));
        column().width(260.0).padding_sides([0.0, 120.0, 0.0, 0.0]).child(
            stack().key("holder").fill_width().height(SHEET_ROW_HEIGHT).child(row().fill_width().fill_height().justify(Justify::End).child(control)).children(note.note()),
        )
    });
    ui.frame(300.0, 300.0, DT);
    assert!(node_ending(&ui, "/note").is_none(), "hidden at rest");
    let (x, y) = ui.find_label("About Profiles").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(300.0, 300.0, DT);
    assert!(node_ending(&ui, "/note").is_some(), "shown while hovered");
    let holder = ui.rect_of_key("holder").unwrap();
    let rect = ui.rect_of_key("note").unwrap();
    assert_eq!((rect[0], rect[2]), (holder[0], holder[2]), "edge to edge");
    assert_eq!(rect[1] + rect[3], holder[1] + holder[3] - (SHEET_ROW_HEIGHT + 4.0), "above the row");
    ui.input(Input::PointerMove { x: 5.0, y: 290.0 });
    ui.frame(300.0, 300.0, DT);
    assert!(node_ending(&ui, "/note").is_none(), "gone as the pointer leaves");
}

/// Tab goes from the address to its Copy link button, and Enter there
/// copies.
#[test]
fn copy_link_is_a_keyboard_stop() {
    let mut ui = browser(PALETTES[0].spec(Appearance::Dark));
    focus_as(&mut ui, "Address", "textfield");
    key(&mut ui, Key::Tab, false, view::W, view::H);
    assert_eq!(focused(&ui), "Copy link", "the stop right after the address");
    assert!(ui.read::<view::Browser>().copied.is_none());
    key(&mut ui, Key::Enter, false, view::W, view::H);
    assert!(ui.read::<view::Browser>().copied.is_some(), "Enter copies");
}

/// Aimed at a row's top half, the room opens above the row and pushes it
/// out from under the pointer, so the room itself becomes the target with
/// no pointer move. It keeps the drag, stays open, taps once, and takes
/// the drop.
#[test]
fn a_room_opening_under_a_still_pointer_keeps_the_drag() {
    let pitch = secant_kit::chrome::spacing::ROW_HEIGHT + secant_kit::chrome::spacing::ROW_GAP;
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        column()
            .width(300.0)
            .gap(40.0)
            .child(el().size(80.0, 30.0).label("parcel").fill(Tok::Raised).draggable(Parcel).on_lift(|act| act.update::<DragLog>(|l| l.lifted = true)))
            .child(
                row_list(cx, "L")
                    .child(tab_row(cx, "A").key("a").on_press(|_, _| {}))
                    .child(tab_row(cx, "B").key("b").on_press(|_, _| {}))
                    .child(tab_row(cx, "C").key("c").on_press(|_, _| {}))
                    .on_drop::<Parcel>(|act, _, slot| act.update::<DragLog>(|l| l.slot = Some(slot)))
                    .motion(cx),
            )
    });
    ui.provide(DragLog::default());
    ui.provide(DragHaptics::new(|act, feel| {
        if feel == DragFeel::Align {
            act.update::<DragLog>(|l| l.feels.push(feel))
        }
    }));
    ui.frame(300.0, 300.0, 0.0);
    ui.frame(300.0, 300.0, DT);
    let b = ui.rect_of(node_as(&ui, "B", "tab")["path"].as_str().unwrap()).unwrap();
    let aim = (b[0] + b[2] / 2.0, b[1] + 4.0);
    ui.input(Input::PointerMove { x: 40.0, y: 15.0 });
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    ui.frame(300.0, 300.0, DT);
    ui.input(Input::PointerMove { x: 40.0, y: 40.0 });
    ui.frame(300.0, 300.0, DT);
    // The only move onto the row: from here the pointer is still.
    ui.input(Input::PointerMove { x: aim.0, y: aim.1 });
    let mut heights = Vec::new();
    for _ in 0..90 {
        ui.frame(300.0, 300.0, DT);
        heights.push(rect_ending(&ui, "/room-1").map_or(0.0, |r| r[3]));
    }
    assert!((heights.last().unwrap() - pitch).abs() < 0.01, "the room stays open one pitch: {heights:?}");
    assert!(heights.windows(2).all(|h| h[1] >= h[0] - 0.01), "and never starts closing: {heights:?}");
    assert_eq!(ui.read::<DragLog>().feels, vec![DragFeel::Align], "one tap for the slot, however the target changed");
    ui.input(Input::PointerUp { x: aim.0, y: aim.1 });
    ui.frame(300.0, 300.0, DT);
    assert_eq!(ui.read::<DragLog>().slot, Some(1), "it lands in the room");
}

/// Under Reduce Motion nothing else runs frames through a load's first
/// 0.56 s, so the bar asks for the one that turns Reload to Stop: a host
/// running frames only when `wake_in` says still gets the turn on time,
/// then rests. A load that ends first cancels the wake.
#[test]
fn reload_wakes_itself_to_turn_to_stop() {
    #[derive(Clone, Default)]
    struct Load(bool);
    const W: f32 = 800.0;
    const H: f32 = 60.0;
    let shows = |ui: &Ui, label: &str| nodes(ui).iter().any(|n| n["label"] == label && n["role"] == "button");
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let loading = cx.read::<Load>().0;
        top_bar(cx).loading(loading).on_reload(|_| {}).on_stop(|_| {}).address(url_pill(cx, "example.com")).motion(cx).into()
    });
    ui.provide(Load::default());
    ui.set_reduced_motion(true);
    ui.frame(W, H, 0.0);
    ui.settle(W, H, DT, 240);
    assert_eq!(ui.wake_in(), None, "an idle bar asks for nothing");
    ui.update::<Load>(|l| l.0 = true);
    ui.frame(W, H, DT);
    let start = ui.now();
    assert!(shows(&ui, "Reload"), "an arrow at first");
    let mut frames = 0;
    while let Some(wait) = ui.wake_in() {
        if shows(&ui, "Reload") && wait > 0.0 {
            let left = (0.184 - (ui.now() - start)) as f32;
            assert!((wait - left).abs() < 0.001, "reports what is left of the delay: {wait} of {left}");
        }
        ui.frame(W, H, wait.max(DT));
        frames += 1;
        assert!(frames < 120, "a settling bar stops asking");
    }
    assert!(shows(&ui, "Stop"), "the wake turned it to Stop");
    assert!(ui.now() - start >= 0.184 && ui.now() - start < 0.184 + 4.0 * DT as f64, "on time: {}", ui.now() - start);
    assert_eq!(ui.wake_in(), None, "and it rests, the load still running");
    // A load that ends inside the delay takes its wake with it.
    ui.update::<Load>(|l| l.0 = false);
    ui.settle(W, H, DT, 240);
    ui.update::<Load>(|l| l.0 = true);
    ui.frame(W, H, DT);
    // Past the glint's delay, the last thing asking for frames.
    let start = ui.now();
    while ui.now() - start < 0.15 {
        ui.frame(W, H, DT);
    }
    ui.frame(W, H, DT);
    assert!(ui.wake_in().is_some_and(|w| w > 0.0), "armed for the turn: {:?}", ui.wake_in());
    ui.update::<Load>(|l| l.0 = false);
    ui.settle(W, H, DT, 240);
    assert_eq!(ui.wake_in(), None, "nothing left to wake for");
}

/// An external reload pulse (`⌘R` / `⌘⇧R`) triggers a ~78° clockwise
/// flick-and-return and holds Reload upright through the settle beat before
/// turning to Stop.
#[test]
fn reload_pulse_triggers_spin_and_waits_before_stop() {
    #[derive(Clone, Default)]
    struct State {
        loading: bool,
        pulse: u64,
    }
    const W: f32 = 800.0;
    const H: f32 = 60.0;
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let s = cx.read::<State>();
        top_bar(cx)
            .loading(s.loading)
            .reload_pulse(s.pulse)
            .on_reload(|_| {})
            .on_stop(|_| {})
            .address(url_pill(cx, "example.com"))
            .motion(cx)
            .into()
    });
    ui.provide(State::default());
    ui.frame(W, H, 0.0);
    ui.settle(W, H, DT, 240);
    // Simulate Cmd+R: host reports loading=true and bumps reload_pulse.
    ui.update::<State>(|s| {
        s.loading = true;
        s.pulse = 1;
    });
    ui.frame(W, H, DT);
    let t0 = ui.now();
    let mut samples = Vec::new();
    for _ in 0..30 {
        ui.frame(W, H, DT);
        let label = if nodes(&ui).iter().any(|n| n["label"] == "Reload" && n["role"] == "button") { "Reload" } else { "Stop" };
        samples.push((ui.now() - t0, glyph_motion(&ui, label).1, label));
    }
    let max_pos = samples.iter().map(|t| t.1).fold(f32::MIN, f32::max);
    let min_neg = samples.iter().map(|t| t.1).fold(f32::MAX, f32::min);
    assert!(max_pos > 65.0 && max_pos < 85.0 && min_neg >= -0.01, "⌘R pulse flicks near 78° and returns upright: max={max_pos} min={min_neg} samples={samples:?}");
    assert!(samples.iter().filter(|t| t.0 < 0.28).all(|t| t.2 == "Reload"), "stays Reload until flick + settle finishes: {samples:?}");
    assert!(samples.iter().filter(|t| t.0 > 0.34).all(|t| t.2 == "Stop"), "then flips to Stop while still loading: {samples:?}");
}

/// Haptics are sparing: a drag taps only as it snaps to a new place.
/// Held over the space's header, or over a folder's middle (a drop into
/// it), moving on it any number of times taps once at most, however many
/// targets hand the drag over beneath it; leaving for nowhere and coming
/// back is silent, and so is letting go.
#[test]
fn a_held_place_taps_at_most_once_however_the_pointer_moves() {
    let mut ui = browser(PALETTES[2].spec(Appearance::Dark));
    ui.provide(DragLog::default());
    ui.provide(DragHaptics::new(|act, feel| act.update::<DragLog>(|l| l.feels.push(feel))));
    let taps = |ui: &mut Ui| ui.read::<DragLog>().feels.len();
    let from = ui.find_label("Release notes").unwrap();
    ui.input(Input::PointerMove { x: from.0, y: from.1 });
    ui.input(Input::PointerDown { x: from.0, y: from.1 });
    ui.frame(view::W, view::H, DT);
    ui.input(Input::PointerMove { x: from.0, y: from.1 + 6.0 });
    ui.frame(view::W, view::H, DT);
    assert_eq!(taps(&mut ui), 0, "lifting is silent");
    // Onto the header, then wiggle on it.
    let header = |ui: &Ui| {
        let r = ui.rect_of(node_as(ui, "Personal", "button")["path"].as_str().unwrap()).unwrap();
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    };
    for _ in 0..30 {
        let at = header(&ui);
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.frame(view::W, view::H, DT);
    }
    let before = taps(&mut ui);
    for i in 0..60 {
        let at = header(&ui);
        let wiggle = if i % 2 == 0 { 3.0 } else { -3.0 };
        ui.input(Input::PointerMove { x: at.0 + wiggle * 4.0, y: at.1 + wiggle });
        ui.frame(view::W, view::H, DT);
    }
    let on_header = taps(&mut ui) - before;
    assert!(on_header <= 1, "over the header, 60 moves tapped {on_header} times");
    // Onto a folder's middle, then wiggle on it.
    let folder = |ui: &Ui| {
        let r = ui.rect_of(node(ui, "Reading")["path"].as_str().unwrap()).unwrap();
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    };
    for _ in 0..30 {
        let at = folder(&ui);
        ui.input(Input::PointerMove { x: at.0, y: at.1 });
        ui.frame(view::W, view::H, DT);
    }
    let before = taps(&mut ui);
    for i in 0..60 {
        let at = folder(&ui);
        let wiggle = if i % 2 == 0 { 1.5 } else { -1.5 };
        ui.input(Input::PointerMove { x: at.0 + wiggle * 6.0, y: at.1 + wiggle });
        ui.frame(view::W, view::H, DT);
    }
    let on_folder = taps(&mut ui) - before;
    assert!(on_folder <= 1, "over the folder, 60 moves tapped {on_folder} times");
    assert!(node(&ui, "Reading")["fill"].as_str().is_some_and(|f| f != "#ffffff"), "and it is lit: a drop goes into it");
    // Letting go is silent.
    let before = taps(&mut ui);
    let at = folder(&ui);
    ui.input(Input::PointerUp { x: at.0, y: at.1 });
    ui.settle(view::W, view::H, DT, 60);
    assert_eq!(taps(&mut ui), before, "landing is silent");
}

/// Dragging the last Today row into the empty space below Today stays on its
/// own canonical home hole (no bogus tap), drops immediately at full height
/// with no 0->30 downward clip-wipe, and smoothly fades `drag-plate` into the
/// steady-state look as the ghost lands.
#[test]
fn dropping_the_last_row_below_the_list_morphs_cleanly_with_no_clip_wipe() {
    #[derive(Clone, Default)]
    struct Taps(usize);
    let mut ui = browser(PALETTES[0].spec(Appearance::Light));
    ui.provide(Taps::default());
    ui.provide(DragHaptics::new(|act, _| act.update::<Taps>(|t| t.0 += 1)));
    ui.settle(view::W, view::H, DT, 10);
    let last_title = ui.read::<view::Browser>().today.last().unwrap().title;
    let last_id = ui.read::<view::Browser>().today.last().unwrap().id;
    let r = ui.rect_of(node(&ui, last_title)["path"].as_str().unwrap()).unwrap();
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    ui.input(Input::PointerMove { x, y });
    ui.input(Input::PointerDown { x, y });
    let before = ui.read::<Taps>().0;
    // Drag into the empty Today space below the last row (above the space rail).
    for step in 1..=10 {
        ui.input(Input::PointerMove { x, y: y + step as f32 * 4.5 });
        ui.frame(view::W, view::H, DT);
    }
    assert_eq!(ui.read::<Taps>().0, before, "empty space below the last row is still its own home hole");
    ui.input(Input::PointerUp { x, y: y + 45.0 });
    ui.frame(view::W, view::H, DT);
    // Immediately after drop, the row's holder is already full height (no 0->30 clip wipe)
    // while the landing ghost's drag-plate smoothly fades out.
    let holder_suffix = format!("/today/holding-{last_id}");
    let mut saw_mid_fade = false;
    for _ in 0..30 {
        ui.frame(view::W, view::H, DT);
        if let Some(hr) = rect_ending(&ui, &holder_suffix) {
            assert!((hr[3] - ROW).abs() < 0.5, "holder never clip-wipes from 0 to ROW on drop: {hr:?}");
        }
        if let Some(plate) = nodes(&ui).into_iter().find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/drag-plate"))) {
            let op = plate["opacity"].as_f64().unwrap_or(1.0);
            if op > 0.05 && op < 0.95 {
                saw_mid_fade = true;
            }
        }
    }
    assert!(saw_mid_fade, "drag-plate smoothly faded toward steady-state look during landing");
}

/// On a split-folder header (`folder_look` + `on_disclose`), the collapsed
/// count and disclosure chevron stay visible at rest AND on hover identically
/// for Today (`RowEnd::Unsplit`) and Saved (`RowEnd::Unload` / `RowEnd::Remove`)
/// splits, whether selected or not, while the hover-only action floats cleanly
/// to the left of the disclosure pill with zero overlap.
#[test]
fn split_header_keeps_count_and_disclosure_visible_on_hover_beside_action() {
    use secant_kit::chrome::{RowEnd, folder_row, tab_row};
    for (selected, end) in [(true, RowEnd::Unsplit), (false, RowEnd::Unsplit), (true, RowEnd::Unload), (false, RowEnd::Unload)] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Light), move |cx| {
            column()
                .width(220.0)
                .padding(8.0)
                .child(
                    tab_row(cx, "Mail · Encyclopedia")
                        .name("Mail")
                        .key("split-head")
                        .folder_look(false)
                        .selected(selected)
                        .count(2)
                        .on_disclose(|_| {})
                        .end(end, |_| {}),
                )
                .child(folder_row(cx, "Regular Folder", false).key("reg-folder"))
        });
        ui.settle(240.0, 120.0, DT, 20);
        let row_r = ui.rect_of_key("split-head").expect("split-head rect");
        let count_op = |ui: &Ui| {
            nodes(ui)
                .into_iter()
                .find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/count")))
                .and_then(|n| n["opacity"].as_f64())
                .unwrap_or(1.0)
        };
        let end_op = |ui: &Ui| {
            nodes(ui)
                .into_iter()
                .find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/close")))
                .and_then(|n| n["opacity"].as_f64())
                .unwrap_or(1.0)
        };
        // At rest: count is visible, hover action is hidden (even when selected!).
        assert!((count_op(&ui) - 1.0).abs() < 0.01, "at rest count visible ({selected}, {end:?})");
        assert!(end_op(&ui) < 0.01, "at rest split action hidden ({selected}, {end:?})");

        // Hover the row: count STAYS visible and action fades in beside it without overlap.
        ui.input(Input::PointerMove { x: row_r[0] + 60.0, y: row_r[1] + row_r[3] / 2.0 });
        ui.settle(240.0, 120.0, DT, 40);
        assert!((count_op(&ui) - 1.0).abs() < 0.01, "on hover count stays visible ({selected}, {end:?}): {}", count_op(&ui));
        assert!((end_op(&ui) - 1.0).abs() < 0.01, "on hover action fades in ({selected}, {end:?}): {}", end_op(&ui));
        let close_r = ui.rect_of_key("close").expect("close rect");
        let pill_r = ui.rect_of_key("disclosure").expect("disclosure rect");
        assert!(
            close_r[0] + close_r[2] <= pill_r[0] + 0.5,
            "hover action ({close_r:?}) must sit strictly left of disclosure pill ({pill_r:?})"
        );
        // Pill's right edge reaches the row's trailing edge.
        assert!(
            ((pill_r[0] + pill_r[2]) - (row_r[0] + row_r[2])).abs() < 1.0,
            "pill right edge aligns with row trailing edge: pill={pill_r:?} row={row_r:?}"
        );
    }
}

/// Clicking the disclosure pill toggles fold ONLY (never activating the split),
/// while clicking the icon/title/empty row activates ONLY (never toggling fold).
/// Double-clicking the title text starts rename, whereas double-clicking the
/// icon, empty trailing space past a short title, or the disclosure pill does not.
#[test]
fn split_header_interactions_separate_activate_toggle_and_title_rename() {
    use std::cell::Cell;
    use std::rc::Rc;
    use secant_kit::chrome::{RowEnd, tab_row};
    let activated = Rc::new(Cell::new(0usize));
    let toggled = Rc::new(Cell::new(0usize));
    let renamed = Rc::new(Cell::new(0usize));
    let menued = Rc::new(Cell::new(0usize));

    let (a, t, r, m) = (activated.clone(), toggled.clone(), renamed.clone(), menued.clone());
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
        let (a, t, r, m) = (a.clone(), t.clone(), r.clone(), m.clone());
        column().width(232.0).padding(8.0).child(
            tab_row(cx, "Hi")
                .name("Hi")
                .key("split-head")
                .folder_look(false)
                .count(2)
                .on_press(move |_, _| a.set(a.get() + 1))
                .on_disclose(move |_| t.set(t.get() + 1))
                .on_title_double_click(move |_, _| r.set(r.get() + 1))
                .on_context_menu(move |_, _| m.set(m.get() + 1))
                .end(RowEnd::Unsplit, |_| {}),
        )
    });
    ui.settle(240.0, 80.0, DT, 20);
    let row_r = ui.rect_of_key("split-head").expect("row rect");
    let icon_r = ui.rect_of_key("favicon").expect("favicon rect");
    let slot_r = ui.rect_of_key("title-slot").expect("title-slot rect");
    let text_r = ui.rect_of_key("title-text").expect("title-text rect");
    let hit_r = ui.rect_of_key("title-hit").expect("title-hit rect");
    let pill_r = ui.rect_of_key("disclosure").expect("disclosure rect");

    // Visible title text must keep the full slot width so `fade_end_inset` on
    // hover never cuts into a short title like "Hi" or "bbye · hello", while
    // `title-hit` stays tight around the painted glyphs.
    assert!(
        (text_r[2] - slot_r[2]).abs() < 1.0,
        "title-text ({text_r:?}) must span full title-slot ({slot_r:?}) so short titles never fade on hover"
    );
    assert!(
        hit_r[2] < slot_r[2] - 40.0,
        "title-hit ({hit_r:?}) must stay tight to short title text inside slot ({slot_r:?})"
    );

    // 1. Click disclosure pill: toggles ONLY, never activates.
    let (px, py) = (pill_r[0] + pill_r[2] / 2.0, pill_r[1] + pill_r[3] / 2.0);
    ui.input(Input::PointerButton { x: px, y: py, button: Button::Primary, down: true, clicks: 1, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    ui.input(Input::PointerButton { x: px, y: py, button: Button::Primary, down: false, clicks: 1, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    assert_eq!((activated.get(), toggled.get(), renamed.get()), (0, 1, 0), "pill click only toggles");

    // 2. Right-click disclosure pill: forwards split context menu.
    ui.input(Input::PointerButton { x: px, y: py, button: Button::Secondary, down: true, clicks: 1, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    assert_eq!(menued.get(), 1, "right-clicking pill opens split menu");

    // 3. Single-click icon: activates ONLY, never toggles.
    let (ix, iy) = (icon_r[0] + icon_r[2] / 2.0, icon_r[1] + icon_r[3] / 2.0);
    ui.input(Input::PointerButton { x: ix, y: iy, button: Button::Primary, down: true, clicks: 1, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    ui.input(Input::PointerButton { x: ix, y: iy, button: Button::Primary, down: false, clicks: 1, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    assert_eq!((activated.get(), toggled.get(), renamed.get()), (1, 1, 0), "icon click activates only");

    // 4. Double-click icon: NEVER renames.
    ui.input(Input::PointerButton { x: ix, y: iy, button: Button::Primary, down: true, clicks: 2, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    ui.input(Input::PointerButton { x: ix, y: iy, button: Button::Primary, down: false, clicks: 2, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    assert_eq!(renamed.get(), 0, "double-clicking icon must not rename");

    // 5. Double-click empty trailing space past the short title "Hi": NEVER renames.
    let empty_x = hit_r[0] + hit_r[2] + 24.0;
    assert!(empty_x < pill_r[0] - 4.0, "short title leaves empty space before pill: hit={hit_r:?} pill={pill_r:?}");
    ui.input(Input::PointerButton { x: empty_x, y: row_r[1] + row_r[3] / 2.0, button: Button::Primary, down: true, clicks: 2, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    ui.input(Input::PointerButton { x: empty_x, y: row_r[1] + row_r[3] / 2.0, button: Button::Primary, down: false, clicks: 2, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    assert_eq!(renamed.get(), 0, "double-clicking empty space past short title must not rename");

    // 6. Double-click the title text itself: starts rename!
    let (tx, ty) = (hit_r[0] + 6.0, hit_r[1] + hit_r[3] / 2.0);
    ui.input(Input::PointerButton { x: tx, y: ty, button: Button::Primary, down: true, clicks: 2, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    ui.input(Input::PointerButton { x: tx, y: ty, button: Button::Primary, down: false, clicks: 2, modifiers: Modifiers::default() });
    ui.frame(240.0, 80.0, DT);
    assert_eq!(renamed.get(), 1, "double-clicking title text renames");
}

/// An arriving tile can rebalance every row. The target follows the final
/// cells immediately, even before the holder has finished growing.
#[test]
fn favorites_accept_an_incoming_tab_on_the_new_row_during_motion() {
    for (columns, first_in_third) in [(2, 4), (3, 5), (4, 6), (5, 8)] {
        let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
            let mut grid = favorites(cx).width(306.0).columns(columns);
            for i in 0..2 * columns {
                grid = grid.tile(favorite(cx, format!("Fav {i}")));
            }
            let mut grid = grid
                .on_drop::<usize>(|act, from, slot| act.update::<Moved>(|m| m.0 = Some((from, slot))))
                .motion(cx);
            let catch = cx.drag_source().map(|_| grid.drop_zone(0.0, grid.drop_height()).left(0.0).top(0.0));
            stack().size(306.0, 280.0)
                .child(grid)
                .child(El::from(tab_row(cx, "Incoming").drag(42usize)).top(220.0).left(0.0).width(306.0))
                .children(catch)
        });
        ui.provide(Moved(None));
        ui.frame(306.0, 280.0, DT);
        let (x, y) = ui.find_label("Incoming").unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.input(Input::PointerDown { x, y });
        for (x, y) in [(x, y - 12.0), (10.0, 70.0), (10.0, 71.0), (10.0, 126.0)] {
            ui.input(Input::PointerMove { x, y });
            ui.frame(306.0, 280.0, DT);
        }
        ui.input(Input::PointerUp { x: 10.0, y: 126.0 });
        ui.frame(306.0, 280.0, DT);
        assert_eq!(ui.read::<Moved>().0, Some((42, first_in_third)), "columns={columns}");
    }
}

/// Narrowing the sidebar across a favorites column breakpoint (e.g. 7 tiles
/// reflowing from 4 columns / 2 rows to 3 columns / 3 rows) must immediately
/// snap the favorites grid holder height so the space header below never
/// overlaps the newly formed 3rd row of favorite tiles.
#[test]
fn favorites_reflow_on_sidebar_resize_never_overlaps_following_section() {
    use secant_kit::chrome::{favorite, favorites};
    #[derive(Clone, Default)]
    struct Width(f32);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Light), |cx| {
        let w = cx.read::<Width>().0;
        let mut grid = favorites(cx).width(w).trailing_gap(8.0);
        for i in 0..7 {
            grid = grid.tile(favorite(cx, format!("Fav {i}")).key(format!("fav-{i}")));
        }
        column()
            .width(w)
            .child(grid.motion(cx))
            .child(el().key("space-head").height(24.0).fill_width().label("Personal"))
    });
    // Wide sidebar: 240pt fits 4 columns -> 2 rows of tiles.
    ui.provide(Width(240.0));
    ui.settle(260.0, 400.0, DT, 20);
    let last_wide = ui.rect_of_key("fav-6").expect("fav-6 wide");
    let head_wide = ui.rect_of_key("space-head").expect("space-head wide");
    assert!(head_wide[1] >= last_wide[1] + last_wide[3], "wide layout has no overlap: fav={last_wide:?} head={head_wide:?}");

    // Narrow across the 4->3 column breakpoint in a single resize frame (with
    // live sidebar resize calling `instantly()` and even without it).
    for use_instant in [true, false] {
        ui.provide(Width(240.0));
        ui.settle(260.0, 400.0, DT, 10);
        ui.provide(Width(180.0));
        if use_instant {
            ui.instantly();
        }
        ui.frame(260.0, 400.0, DT);
        let last_narrow = ui.rect_of_key("fav-6").expect("fav-6 narrow");
        let head_narrow = ui.rect_of_key("space-head").expect("space-head narrow");
        assert!(
            head_narrow[1] >= last_narrow[1] + last_narrow[3] - 0.01,
            "narrowing 4->3 cols (instant={use_instant}) must not overlap row 3: fav={last_narrow:?} head={head_narrow:?}"
        );
    }
}

/// The command bar's search glyph and result row icons share the exact same
/// vertical centerline (x = 24pt from panel left), and the search input's
/// 16pt line is vertically centered with the search glyph.
#[test]
fn command_bar_search_icon_aligns_with_input_and_result_icons() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Light), |cx| {
        let q = cx.state("q", String::new);
        command_bar(cx, q)
            .window_width(1200.0)
            .row(command_row(cx, CommandKind::Tab, "Field notes").key("row-0"))
            .row(command_row(cx, CommandKind::Action, "New Space").key("row-1"))
            .into()
    });
    ui.settle(1200.0, 800.0, DT, 10);
    let search = rect_ending(&ui, "/palette-search-icon").expect("search icon");
    let row0_icon = rect_ending(&ui, "/row-0/row-icon").expect("row 0 icon");
    let search_cx = search[0] + search[2] * 0.5;
    let row0_cx = row0_icon[0] + row0_icon[2] * 0.5;
    assert!((search_cx - row0_cx).abs() < 0.5, "search icon and row icon share x axis: search={search:?} row0={row0_icon:?}");
    let input = ui.rect_of_key("palette-production-input").expect("input");
    let search_cy = search[1] + search[3] * 0.5;
    let text_cy = input[1] + 16.0 + 17.0 * 1.3 * 0.5;
    assert!((search_cy - text_cy).abs() < 0.5, "search icon and input text share y center: search_cy={search_cy} text_cy={text_cy}");
}

/// Pressing Down past the visible Command Bar rows scrolls the results list to
/// keep the selected row in view, even if the pointer sits stationary over the
/// list; pressing Up back to row 0 scrolls cleanly back to the top; and
/// selecting a row causes zero horizontal layout shift on its title/detail.
#[test]
fn command_bar_keyboard_scrolls_selected_row_and_keeps_text_steady() {
    #[derive(Clone, Default)]
    struct Sel(Option<usize>);

    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let sel = cx.read::<Sel>().0;
        let q = cx.state("q", String::new);
        let rows = (0..20).map(|i| {
            command_row(cx, CommandKind::Tab, format!("Long Tab Title Number {i} — Checking Steady Layout On Hover"))
                .detail("example.com")
                .key(format!("result-{i}"))
        });
        column()
            .width(1200.0)
            .padding_sides([0.0, 96.0, 0.0, 0.0])
            .align(Align::Center)
            .child(
                command_bar(cx, q)
                    .window_width(1200.0)
                    .rows(rows)
                    .selected(sel)
                    .on_select(|act, next| act.update::<Sel>(|s| s.0 = next)),
            )
    });
    ui.provide(Sel(Some(0)));
    ui.settle(1200.0, 900.0, DT, 10);
    assert!(ui.focus_key("palette-production-input"));
    ui.frame(1200.0, 900.0, DT);

    // Park the pointer over row 1, then select row 1 and verify row 0 & row 1
    // keep identical geometry (no weight/tag width jump).
    let row0_before = ui.rect_of_key("result-0").expect("row 0");
    let row1_before = ui.rect_of_key("result-1").expect("row 1");
    ui.input(Input::PointerMove { x: row1_before[0] + 40.0, y: row1_before[1] + 18.0 });
    ui.settle(1200.0, 900.0, DT, 5);
    assert_eq!(ui.read::<Sel>().0, Some(1), "moving pointer selects row 1");
    assert_eq!(ui.rect_of_key("result-0").unwrap(), row0_before);
    assert_eq!(ui.rect_of_key("result-1").unwrap(), row1_before);

    // Arrow down past the 7-row viewport while the pointer remains parked.
    for _ in 0..12 {
        ui.input(Input::KeyDown { key: Key::Down, modifiers: Modifiers::NONE, repeat: false });
        ui.frame(1200.0, 900.0, DT);
    }
    ui.settle(1200.0, 900.0, DT, 30);
    assert_eq!(ui.read::<Sel>().0, Some(13), "stationary pointer must not hijack keyboard selection");

    let scroll_y = |ui: &Ui| {
        nodes(ui)
            .into_iter()
            .find(|n| n["path"].as_str().unwrap().ends_with("/palette-results"))
            .unwrap()["scroll"]["offset"][1]
            .as_f64()
            .unwrap() as f32
    };
    let scrolled_down = scroll_y(&ui);
    assert!(scrolled_down > 100.0, "palette-results should scroll down to show row 13, got {scrolled_down}");

    // Arrow back up to row 0: scroll returns to the very top (0.0).
    for _ in 0..13 {
        ui.input(Input::KeyDown { key: Key::Up, modifiers: Modifiers::NONE, repeat: false });
        ui.frame(1200.0, 900.0, DT);
    }
    ui.settle(1200.0, 900.0, DT, 40);
    assert_eq!(ui.read::<Sel>().0, Some(0));
    let scrolled_top = scroll_y(&ui);
    assert!(scrolled_top < 1.0, "returning to row 0 should scroll back to top, got {scrolled_top}");

    // Up once more: the last row, and the list shows it.
    ui.input(Input::KeyDown { key: Key::Up, modifiers: Modifiers::NONE, repeat: false });
    ui.settle(1200.0, 900.0, DT, 40);
    let last = ui.read::<Sel>().0.expect("a row is armed");
    assert!(last > 13, "Up from row 0 arms the last row, got {last}");
    let results = nodes(&ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/palette-results")).unwrap();
    let rect = ui.rect_of_key(&format!("result-{last}")).expect("the last row");
    let y = results["rect"][1].as_f64().unwrap() as f32;
    let h = results["rect"][3].as_f64().unwrap() as f32;
    assert!(rect[1] >= y - 1.0 && rect[1] + rect[3] <= y + h + 1.0, "the last row is in view: {rect:?} in {y}..{}", y + h);
}

/// Regression: when a hovered split-folder header toggles open/closed (or any
/// sibling nodes mount/unmount in the tree), hover must hold on the very first
/// rebuild frame so neither the row background nor the collapsed count badge
/// ("2") flickers for 1 frame.
#[test]
fn hover_survives_tree_rebuild_without_one_frame_flicker() {
    #[derive(Clone, Default)]
    struct SplitState {
        open: bool,
        extra_nodes: usize,
    }

    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let state = cx.read::<SplitState>().clone();
        let mut head = tab_row(cx, "Example · Docs")
            .key("split-head")
            .folder_look(state.open)
            .end(RowEnd::Unsplit, |_| {})
            .on_press(|act, _| act.update::<SplitState>(|s| s.open = !s.open));
        if !state.open {
            head = head.count(2);
        }
        let mut col = column().width(240.0).padding(8.0).gap(2.0).child(head);
        if state.open {
            col = col
                .child(tab_row(cx, "Pane A").key("pane-a"))
                .child(tab_row(cx, "Pane B").key("pane-b"));
        }
        for i in 0..state.extra_nodes {
            col = col.child(text(format!("extra-{i}")).key(format!("extra-{i}")));
        }
        col
    });
    ui.provide(SplitState { open: true, extra_nodes: 0 });
    ui.settle(320.0, 400.0, DT, 5);

    let head_rect = ui.rect_of_key("split-head").expect("split-head rect");
    let (hx, hy) = (head_rect[0] + head_rect[2] * 0.4, head_rect[1] + head_rect[3] * 0.5);
    ui.input(Input::PointerMove { x: hx, y: hy });
    ui.frame(320.0, 400.0, DT);

    let find_node = |ui: &Ui, suffix: &str| {
        nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap_or("").ends_with(suffix))
    };
    assert!(!find_node(&ui, "/split-head").unwrap()["fill"].is_null(), "hovered header has hover fill");

    // 1. Click to collapse (changes node count: removes 2 panes, adds count badge "2").
    // On the VERY FIRST rebuild frame, hover must hold: row fill stays painted
    // and the hover-only Unsplit button stays at opacity 1.0 (zero 1-frame flicker).
    ui.input(Input::PointerDown { x: hx, y: hy });
    ui.frame(320.0, 400.0, DT);
    ui.input(Input::PointerUp { x: hx, y: hy });
    ui.frame(320.0, 400.0, DT);
    assert!(!ui.read::<SplitState>().open, "split collapsed on click");
    assert!(!find_node(&ui, "/split-head").unwrap()["fill"].is_null(), "row background must not flicker clear on collapse frame");
    let close_op = find_node(&ui, "/close").expect("close control mounted")["opacity"].as_f64().unwrap_or(1.0);
    assert!((close_op - 1.0).abs() < 0.01, "hover action must stay visible on collapse frame, got opacity {close_op}");

    // 2. While still collapsed & hovered, mutate node count elsewhere in the
    // tree (analogous to closing_rows unmounting or a tooltip mounting).
    ui.update::<SplitState>(|s| s.extra_nodes = 3);
    ui.frame(320.0, 400.0, DT);
    assert!(!find_node(&ui, "/split-head").unwrap()["fill"].is_null(), "row background must not flicker on sibling mount");
    let close_op = find_node(&ui, "/close").unwrap()["opacity"].as_f64().unwrap_or(1.0);
    assert!((close_op - 1.0).abs() < 0.01, "hover action must stay visible on sibling mount, got opacity {close_op}");

    ui.update::<SplitState>(|s| s.extra_nodes = 0);
    ui.frame(320.0, 400.0, DT);
    assert!(!find_node(&ui, "/split-head").unwrap()["fill"].is_null(), "row background must not flicker on sibling unmount");
    let close_op = find_node(&ui, "/close").unwrap()["opacity"].as_f64().unwrap_or(1.0);
    assert!((close_op - 1.0).abs() < 0.01, "hover action must stay visible on sibling unmount, got opacity {close_op}");

    // 3. Move pointer away: hover action cleanly hides at opacity 0.0.
    ui.input(Input::PointerMove { x: 300.0, y: 380.0 });
    ui.frame(320.0, 400.0, DT);
    let close_op = find_node(&ui, "/close").unwrap()["opacity"].as_f64().unwrap_or(1.0);
    assert!(close_op < 0.01, "hover action should hide once unhovered, got opacity {close_op}");
}

/// Regression: a `.group(...)` folder container (like Clean folders and split
/// folders) must keep `folder-hover-card` continuously hovered across every
/// interior pixel—including the 2px gaps between rows and the left indent
/// gutter beside child rows—with zero hover dead zones.
#[test]
fn folder_group_hover_has_no_gap_or_gutter_dead_zones() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let folder = folder_row(cx, "Work", true)
            .key("folder")
            .folder_style(FolderStyle::Clean)
            .children([
                El::from(tab_row(cx, "Pane A").key("pane-a").indent(1)),
                El::from(tab_row(cx, "Pane B").key("pane-b").indent(1)),
            ])
            .motion(cx);
        let split_folder = column()
            .key("split-folder")
            .fill_width()
            .padding_sides([0.0, 0.0, 0.0, 2.0])
            .group("test-split-group")
            .child(
                el().key("split-hover-card")
                    .inset(0.0)
                    .fill(Paint::Clear)
                    .group_hover("test-split-group", |s| s.fill(Paint::white(0.05)))
                    .pass_through()
                    .decorative(),
            )
            .child(tab_row(cx, "bbye · hello").key("split-head").folder_look(true))
            .child(
                column()
                    .fill_width()
                    .margin_sides([0.0, 2.0, 0.0, 0.0])
                    .padding_sides([16.0, 0.0, 0.0, 0.0])
                    .gap(2.0)
                    .child(tab_row(cx, "bbye").key("split-a"))
                    .child(tab_row(cx, "hello").key("split-b")),
            );
        column().width(240.0).padding(12.0).gap(12.0).child(folder).child(split_folder)
    });
    ui.settle(320.0, 400.0, DT, 10);

    let lit = |ui: &Ui, suffix: &str| {
        nodes(ui)
            .into_iter()
            .find(|n| n["path"].as_str().unwrap_or("").ends_with(suffix))
            .is_some_and(|n| !n["fill"].is_null())
    };

    // 1. Clean FolderRow: row gap + header gap + bottom padding.
    let folder_r = ui.rect_of_key("folder").expect("folder rect");
    let pane_a = ui.rect_of_key("pane-a").expect("pane-a rect");
    let pane_b = ui.rect_of_key("pane-b").expect("pane-b rect");
    assert!(pane_b[1] > pane_a[1] + pane_a[3], "there is a real gap between folder rows");
    for (label, x, y) in [
        ("folder pane-a", pane_a[0] + 20.0, pane_a[1] + pane_a[3] * 0.5),
        ("folder gap between rows", pane_a[0] + 20.0, (pane_a[1] + pane_a[3] + pane_b[1]) * 0.5),
        ("folder gap below header", pane_a[0] + 20.0, pane_a[1] - 1.0),
        ("folder bottom padding", pane_b[0] + 20.0, folder_r[1] + folder_r[3] - 1.0),
    ] {
        ui.input(Input::PointerMove { x, y });
        ui.frame(320.0, 400.0, DT);
        assert!(lit(&ui, "/folder-hover-card"), "folder-hover-card must stay lit on {label} ({x:.1}, {y:.1})");
    }

    // 2. Indented split folder: row gap + header gap + left indent gutter + bottom padding.
    let split_r = ui.rect_of_key("split-folder").expect("split-folder rect");
    let split_a = ui.rect_of_key("split-a").expect("split-a rect");
    let split_b = ui.rect_of_key("split-b").expect("split-b rect");
    assert!(split_a[0] >= split_r[0] + 15.0, "split rows are indented past the left gutter");
    for (label, x, y) in [
        ("split pane-a", split_a[0] + 20.0, split_a[1] + split_a[3] * 0.5),
        ("split 2px row gap", split_a[0] + 20.0, (split_a[1] + split_a[3] + split_b[1]) * 0.5),
        ("split 2px header gap", split_a[0] + 20.0, split_a[1] - 1.0),
        ("split left indent gutter", split_r[0] + 4.0, split_a[1] + split_a[3] * 0.5),
        ("split left gutter at row gap", split_r[0] + 4.0, (split_a[1] + split_a[3] + split_b[1]) * 0.5),
        ("split bottom padding", split_b[0] + 20.0, split_r[1] + split_r[3] - 1.0),
    ] {
        ui.input(Input::PointerMove { x, y });
        ui.frame(320.0, 400.0, DT);
        assert!(lit(&ui, "/split-hover-card"), "split-hover-card must stay lit on {label} ({x:.1}, {y:.1})");
    }

    // Outside both folders: both hover cards clear.
    ui.input(Input::PointerMove { x: 300.0, y: 380.0 });
    ui.frame(320.0, 400.0, DT);
    assert!(!lit(&ui, "/folder-hover-card"));
    assert!(!lit(&ui, "/split-hover-card"));
}

/// Hovering onto the Downloads tray button must spring the peeking shapes IN
/// smoothly across frames (not snap instantaneously on enter and only animate out).
#[test]
fn downloads_tray_icon_animates_smoothly_on_hover_in_and_out() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let seed = cx.theme().seed();
        let rail = space_rail(cx, "rail", 220.0)
            .dock_capsule(true)
            .space("Home", SpaceIcon::Phosphor("house".into()), seed)
            .active(0)
            .on_downloads(|_| {})
            .on_add(|_| {})
            .build(cx);
        column().width(220.0).child(rail)
    });
    ui.frame(220.0, 56.0, 0.0);
    ui.frame(220.0, 56.0, DT);
    assert!(ui.focus_key("downloads"));
    ui.blur();
    let glow_opacity = |ui: &Ui| {
        nodes(ui)
            .into_iter()
            .find(|n| n["path"].as_str().is_some_and(|p| p.ends_with("/tray-glow")))
            .and_then(|n| n["opacity"].as_f64())
            .unwrap_or(1.0)
    };
    assert!(glow_opacity(&ui) < 0.05, "glow starts off at rest");

    // Hover in: frame 1 must be mid-spring (strictly between 0 and 1), not snapped to 1.0.
    let (x, y) = ui.find_label("Downloads").unwrap();
    ui.input(Input::PointerMove { x, y });
    ui.frame(220.0, 56.0, DT);
    let mid_in = glow_opacity(&ui);
    assert!(mid_in > 0.01 && mid_in < 0.85, "hover-in must animate smoothly, got {mid_in}");
    for _ in 0..30 {
        ui.frame(220.0, 56.0, DT);
    }
    assert!(glow_opacity(&ui) > 0.95, "hover-in settles to full glow");

    // Hover out: frame 1 must also be mid-spring (strictly between 1 and 0).
    ui.input(Input::PointerMove { x: 210.0, y: 50.0 });
    ui.frame(220.0, 56.0, DT);
    let mid_out = glow_opacity(&ui);
    assert!(mid_out > 0.15 && mid_out < 0.99, "hover-out must animate smoothly, got {mid_out}");
}

#[test]
fn sidebar_pins_reveal_over_the_address_without_moving_controls() {
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let pins = [pinned_action("Vault", |_, _| {}).badge("2"), pinned_action("Notes", |_, _| {})];
        column().group("sidebar").width(280.0).fill_height().padding(8.0).child(
            sidebar_url_bar(cx, "a-long-host-name-for-testing-the-address-fade.example.org")
                .pin_hover_group("sidebar")
                .marker(Some(SiteMarker::Secure))
                .on_copy(|_| {})
                .site_menu(false, |_| {})
                .pinned_actions(264.0, pins.into_iter()),
        )
    });
    let opacity = |ui: &Ui| {
        let group = nodes(ui).into_iter().find(|n| n["path"].as_str().unwrap().ends_with("/sidebar-pins")).unwrap();
        group["opacity"].as_f64().unwrap_or(1.0)
    };
    let move_to = |ui: &mut Ui, (x, y)| {
        ui.input(Input::PointerMove { x, y });
        ui.settle(300.0, 100.0, DT, 60);
    };
    ui.frame(300.0, 100.0, DT);
    let shown = ui.rect_of_key("shown").unwrap();
    let copy = ui.find_label("Copy link").unwrap();
    let site = ui.find_label("Site settings").unwrap();
    let first = ui.rect_of_key("pinned-0").unwrap();
    assert_eq!(opacity(&ui), 0.0);
    assert!((drawn_fade(&ui).unwrap()[1] - shown[0] - shown[2]).abs() < 0.01);
    move_to(&mut ui, (150.0, 75.0)); // Inside the sidebar, below the address.
    assert_eq!(opacity(&ui), 1.0);
    assert!((drawn_fade(&ui).unwrap()[1] - (first[0] - 4.0)).abs() < 0.01);
    for target in [(shown[0] + 5.0, shown[1] + 5.0), ui.find_label("Vault").unwrap(), ui.find_label("Notes").unwrap(), copy, site] {
        move_to(&mut ui, target);
        assert_eq!(opacity(&ui), 1.0);
        assert_eq!(ui.rect_of_key("shown"), Some(shown));
        assert_eq!(ui.find_label("Copy link"), Some(copy));
        assert_eq!(ui.find_label("Site settings"), Some(site));
    }
    move_to(&mut ui, (290.0, 75.0));
    assert_eq!(opacity(&ui), 0.0);
    assert!((drawn_fade(&ui).unwrap()[1] - shown[0] - shown[2]).abs() < 0.01);
}

#[test]
fn sidebar_url_bar_actions_do_not_bleed_into_address_press() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let log_build = log.clone();
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |cx| {
        let (a, b, c, d) = (log_build.clone(), log_build.clone(), log_build.clone(), log_build.clone());
        let run = log_build.clone();
        let menu = log_build.clone();
        let pins = [
            pinned_action("Vault", move |_, _| run.borrow_mut().push("vault"))
                .badge("2").on_context_menu(move |_| menu.borrow_mut().push("context")),
            pinned_action("Overflow", |_, _| panic!("outside the available width")),
        ];
        column().width(240.0).padding(8.0).child(
            sidebar_url_bar(cx, "shop.example.in")
                .marker(Some(SiteMarker::Secure))
                .on_page_info(move |_, _| a.borrow_mut().push("info"))
                .on_press(move |_| b.borrow_mut().push("address"))
                .on_copy(move |_| c.borrow_mut().push("copy"))
                .site_menu(false, move |_| d.borrow_mut().push("site"))
                .pinned_actions(224.0, pins.into_iter()),
        )
    });
    ui.frame(240.0, 60.0, DT);

    assert!(ui.find_label("Overflow").is_none());
    assert!(ui.rect_of_key("shown").unwrap()[2] >= 88.0);
    click(&mut ui, "Vault", 240.0, 60.0);
    assert_eq!(*log.borrow(), ["vault"]);
    let (x, y) = ui.find_label("Vault").unwrap();
    for down in [true, false] {
        ui.input(Input::PointerButton { x, y, button: Button::Secondary, down, clicks: 1, modifiers: Modifiers::NONE });
        ui.frame(240.0, 60.0, DT);
    }
    assert_eq!(*log.borrow(), ["vault", "context"]);
    log.borrow_mut().clear();

    // Clicking the lock opens site info without opening the address editor.
    click(&mut ui, "Site information", 240.0, 60.0);
    assert_eq!(*log.borrow(), ["info"]);

    // Clicking copy copies without opening the address editor.
    log.borrow_mut().clear();
    click(&mut ui, "Copy link", 240.0, 60.0);
    assert_eq!(*log.borrow(), ["copy"]);

    // The sliders open site settings without opening the address editor.
    log.borrow_mut().clear();
    click(&mut ui, "Site settings", 240.0, 60.0);
    assert_eq!(*log.borrow(), ["site"]);

    // Clicking the middle text area opens the address editor.
    log.borrow_mut().clear();
    let r = ui.rect_of_key("shown").expect("host text rect");
    let (mx, my) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    ui.input(Input::PointerMove { x: mx, y: my });
    ui.input(Input::PointerDown { x: mx, y: my });
    ui.input(Input::PointerUp { x: mx, y: my });
    ui.frame(240.0, 60.0, DT);
    assert_eq!(*log.borrow(), ["address"]);
}

/// The command bar set into a page ([`CommandBar::inline`]): keyed as the
/// page asks, as wide as its slot, its results hanging under a head that
/// does not move. A press on the head's glyph brings the keyboard to the
/// field, a press on a result leaves it there, and the hint shows the keys
/// it is given.
#[test]
fn inline_command_bar_hangs_its_results_from_a_still_head() {
    #[derive(Clone, Default)]
    struct Page {
        rows: usize,
        picked: Option<usize>,
    }

    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Light), |cx| {
        let rows = cx.read::<Page>().rows;
        let q = cx.state("q", String::new);
        let mut bar = command_bar(cx, q)
            .inline(cx, "page-field", "page-bar")
            .rows((0..rows).map(|i| command_row(cx, CommandKind::Search, format!("result {i}")).key(format!("result-{i}"))))
            .on_pick(|act, index| act.update::<Page>(|page| page.picked = index));
        if rows == 0 {
            bar = bar.hint("⌘T");
        }
        column()
            .width(900.0)
            .height(700.0)
            .align(Align::Center)
            .child(el().height(120.0))
            .child(el().fill_width().max_width(640.0).height(CommandBar::HEAD).z(1).child(El::from(bar).left(0.0).right(0.0).top(0.0)))
            .child(el().key("below").size(200.0, 30.0))
    });
    ui.provide(Page::default());
    ui.settle(900.0, 700.0, DT, 10);
    let rest = ui.rect_of_key("page-bar").expect("the bar");
    let below = ui.rect_of_key("below").expect("what is under it");
    assert_eq!((rest[2], rest[3]), (640.0, CommandBar::HEAD), "as wide as its slot, one head tall");
    assert!(ui.find_label("Command T").is_some(), "the hint shows the keys it was given");
    assert!(nodes(&ui).iter().all(|n| n["role"] != "dialog"), "it is the page's field, not a dialog over it");

    // A press on the glyph, beside the words, brings the keyboard in.
    let glyph = rect_ending(&ui, "/palette-search-icon").expect("the glyph");
    let (gx, gy) = (glyph[0] + glyph[2] * 0.5, glyph[1] + glyph[3] * 0.5);
    ui.input(Input::PointerDown { x: gx, y: gy });
    ui.input(Input::PointerUp { x: gx, y: gy });
    ui.settle(900.0, 700.0, DT, 5);
    assert_eq!(ui.focused_key().as_deref(), Some("page-field"));

    // Results hang under the head: nothing else moves.
    ui.update::<Page>(|page| page.rows = 4);
    ui.settle(900.0, 700.0, DT, 10);
    let open = ui.rect_of_key("page-bar").expect("the bar with results");
    assert_eq!(open[..3], rest[..3]);
    assert!(open[3] > rest[3] + 150.0, "{open:?}");
    assert_eq!(ui.rect_of_key("below"), Some(below));
    assert_eq!(ui.rect_of_key("page-field").map(|r| r[1]), Some(rest[1]), "the field sits at the head's top");
    assert!(ui.find_label("⌘T").is_none(), "no hint once it is not passed");

    // A press on a result picks it and leaves the keyboard in the field.
    let row = ui.rect_of_key("result-2").expect("a result");
    let (rx, ry) = (row[0] + 60.0, row[1] + row[3] * 0.5);
    ui.input(Input::PointerMove { x: rx, y: ry });
    ui.input(Input::PointerDown { x: rx, y: ry });
    ui.input(Input::PointerUp { x: rx, y: ry });
    ui.settle(900.0, 700.0, DT, 5);
    assert_eq!(ui.read::<Page>().picked, Some(2));
    assert_eq!(ui.focused_key().as_deref(), Some("page-field"));
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

#[test]
fn tab_pressure_survives_selection_and_yields_to_a_drag() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        let mut ui = Ui::new(PALETTES[0].spec(appearance), |cx| {
            let active = cx.state("active", || false);
            column().width(240.0).child(
                tab_row(cx, "Work")
                    .key("work")
                    .selected(active.get(cx))
                    .press_on(PressOn::Down)
                    .on_press(move |act, _| active.set(act, true))
                    .drag(1usize),
            )
        });
        let frame = |ui: &mut Ui| { ui.frame(240.0, 100.0, DT); };
        let plate = |ui: &Ui| {
            let q = ui.scene().quads().find(|q| q.rect[2] == 240.0 && q.rect[3] == ROW).expect("tab plate");
            (q.xf.0[0], q.color)
        };
        frame(&mut ui);
        let rect = ui.rect_of_key("work");
        let (x, y) = ui.find_label("Work").unwrap();
        ui.input(Input::PointerDown { x, y });
        frame(&mut ui);
        assert_eq!(node_as(&ui, "Work", "tab")["selected"], true);
        assert_eq!(ui.rect_of_key("work"), rect);
        let (scale, pressed) = plate(&ui);
        assert_eq!(scale, 0.98);
        ui.input(Input::PointerUp { x, y });
        frame(&mut ui);
        assert!(plate(&ui).0 > scale && plate(&ui).0 < 1.0);
        ui.settle(240.0, 100.0, DT, 40);
        assert_eq!(plate(&ui).0, 1.0);
        assert_ne!(plate(&ui).1, pressed);
        ui.input(Input::PointerDown { x, y });
        frame(&mut ui);
        assert_eq!(plate(&ui), (scale, pressed), "the selected tab still responds");
        ui.input(Input::PointerMove { x: x + 18.0, y });
        frame(&mut ui);
        assert_eq!(plate(&ui).0, 1.0, "a drag lifts at full size");
    }
}

#[test]
fn folder_children_and_tray_have_distinct_hover_targets() {
    #[derive(Clone, Default)]
    struct Over(bool, bool);
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), |cx| {
        let folder = folder_row(cx, "Folder", true)
            .on_header_hover(|act, over| act.update::<Over>(|s| s.0 = over))
            .child(tab_row(cx, "Child").on_press(|_, _| {}));
        let rail = space_rail(cx, "rail", 240.0)
            .on_downloads(|_| {})
            .on_downloads_hover(|act, over| act.update::<Over>(|s| s.1 = over))
            .build(cx);
        column().width(240.0).child(folder).child(rail)
    });
    ui.frame(240.0, 200.0, 0.0);
    for (label, expected) in [("Folder", (true, false)), ("Child", (false, false)), ("Downloads", (false, true))] {
        let (x, y) = ui.find_label(label).unwrap();
        ui.input(Input::PointerMove { x, y });
        ui.frame(240.0, 200.0, DT);
        let over = ui.read::<Over>();
        assert_eq!((over.0, over.1), expected, "{label}");
    }
}
