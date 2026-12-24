//! A walk through the whole browser mock as a user would take it, in a
//! real AppKit window on the off-screen display: every press, drag, wheel
//! notch and key goes through the script's pointer and keyboard, and after
//! each the app's model (or the tree) says whether anything happened.
//!
//! Hover, tab close and mute, selecting (and command-selecting) a tab,
//! dragging a Today tab and a favorite, folder toggle and its menu, the tab
//! menu and its submenu, the command bar (open, type, arrows, Enter,
//! Escape), editing the address, space switching and its menu, scrolling a
//! long tab list, find, downloads, the toolbar, saved rows, the update
//! notice, and both resize handles.
//!
//! `harness = false` (AppKit runs on the main thread). Needs
//! `SECANT_OFFSCREEN_DISPLAY`; without it the test fails and says so.

#[cfg(target_os = "macos")]
#[path = "../../kit/examples/common/chrome_view.rs"]
#[allow(dead_code)]
mod view;

#[cfg(target_os = "macos")]
fn main() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use secant::prelude::*;
    use secant::serde_json::Value;
    use secant_kit::chrome::{Audio, PALETTES};
    use secant_kit::host_band;
    use secant_shell::{Script, Shell, Titlebar, Translucency, Window};

    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!("chrome walk: SECANT_OFFSCREEN_DISPLAY is not set (tools/vdisplay/ensure.sh), so there is nowhere to open a window.");
        std::process::exit(1);
    }
    let spec = PALETTES[0].spec(Appearance::Dark);

    type Fact = Box<dyn Fn(&mut Ui) -> Result<(), String>>;
    let results: Rc<RefCell<Vec<(String, Result<(), String>)>>> = Rc::default();
    let check = |script: Script, what: &str, fact: Fact| -> Script {
        let results = results.clone();
        let what = what.to_string();
        script.with(move |host| {
            let got = fact(host.ui());
            results.borrow_mut().push((what.clone(), got));
        })
    };
    fn model(ui: &mut Ui) -> Rc<view::Browser> {
        ui.read::<view::Browser>()
    }
    fn node(ui: &Ui, role: &str, label: &str) -> Option<Value> {
        ui.tree_json()["nodes"].as_array()?.iter().find(|n| n["role"] == role && n["label"] == label).cloned()
    }
    fn is(ok: bool, otherwise: impl Into<String>) -> Result<(), String> {
        if ok { Ok(()) } else { Err(otherwise.into()) }
    }
    /// How a node is painted: its fill, alpha and shadows.
    fn look(ui: &Ui, role: &str, label: &str) -> String {
        node(ui, role, label).map_or("missing".into(), |n| format!("{} {} {}", n["fill"], n["alpha"], n["shadows"]))
    }
    type Looks = Rc<RefCell<Vec<(&'static str, &'static str, String)>>>;
    fn hovered(rest: &Looks, role: &'static str, label: &'static str) -> Fact {
        let rest = rest.clone();
        Box::new(move |ui| {
            let was = rest.borrow().iter().find(|(r, l, _)| *r == role && *l == label).map(|(_, _, look)| look.clone()).unwrap_or_default();
            let now = look(ui, role, label);
            is(now != was && now != "missing", format!("{label} looks the same under the pointer ({now})"))
        })
    }
    fn logged(entry: &'static str) -> Fact {
        Box::new(move |ui| {
            let log = model(ui).log.clone();
            is(log.iter().any(|l| l == entry), format!("{entry:?} not in the log {log:?}"))
        })
    }
    fn today(ui: &mut Ui) -> Vec<u32> {
        model(ui).today.iter().map(|t| t.id).collect()
    }
    fn field_text(ui: &Ui, label: &str) -> Option<String> {
        ui.tree_json()["nodes"].as_array()?.iter().find(|n| n["role"] == "textfield" && n["label"] == label).and_then(|n| n["full_text"].as_str().or(n["text"].as_str()).map(str::to_string))
    }

    let dir = std::env::temp_dir().join(format!("secant-chrome-walk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let window = Window::new("Chrome walk")
        .size(view::W as f64, view::H as f64)
        .at(20.0, 20.0)
        .titlebar(Titlebar::Transparent)
        .traffic_lights_centered(secant_kit::chrome::TRAFFIC_LIGHTS_X as f64, secant_kit::chrome::CONTROL_AXIS as f64)
        .translucent(Translucency::SystemBlur)
        .host_band(host_band)
        .setup(|ui| ui.provide(view::Browser::default()));

    let mut s = Script::new().stage().timeout(Duration::from_secs(240)).frames(5);

    // Hover: each part looks different under the pointer than at rest.
    let lit: [(&str, &'static str, &'static str); 7] = [
        ("a tab row", "tab", "Loading a page"),
        ("a favorite", "tab", "Calendar"),
        ("a toolbar button", "button", "Back"),
        ("the address", "textfield", "Address"),
        ("a folder", "button", "Reading"),
        ("a download", "listitem", "oklab-notes.pdf"),
        ("New Tab", "button", "New Tab"),
    ];
    let rest: Looks = Rc::default();
    {
        let rest = rest.clone();
        s = s.with(move |host| {
            for (_, role, label) in lit {
                let seen = look(host.ui(), role, label);
                rest.borrow_mut().push((role, label, seen));
            }
        });
    }
    for (what, role, label) in lit {
        s = s.move_over(label, 0.0, 0.0).settle();
        s = check(s, &format!("hovering {what} lights it"), hovered(&rest, role, label));
    }

    // Tab rows: select, command-select, mute, close.
    s = s.click("Loading a page").frames(2);
    s = check(s, "pressing a tab selects it", Box::new(|ui| is(model(ui).tab == 6, format!("selected {}", model(ui).tab))));
    s = s.click_with("Release notes", Button::Primary, 1, Modifiers::CMD).frames(2);
    s = check(s, "command-pressing a tab reports the modifier", logged("select 4 cmd"));
    s = s.click("Mute Late night radio, live").frames(2);
    s = check(s, "the speaker mutes", Box::new(|ui| is(model(ui).today[1].audio == Audio::Muted, format!("{:?}", model(ui).today[1].audio))));
    s = s.move_over("Late night radio, live", 0.0, 0.0).click("Close Late night radio, live").frames(2);
    s = check(s, "the close button closes the tab", Box::new(|ui| is(today(ui) == [4, 6, 7], format!("today {:?}", today(ui)))));

    // Drag a Today tab below the last one.
    s = s.press("Release notes").frames(1).move_over("Release notes", 0.0, 12.0).frames(1);
    s = s.move_over("A title long enough that it has to fade out at the end of its row", 0.0, 10.0).frames(1).release().settle();
    s = check(s, "dragging a tab reorders Today", Box::new(|ui| is(today(ui) == [6, 7, 4], format!("today {:?}", today(ui)))));

    // Drag a favorite onto another's place.
    s = s.press("Calendar").frames(1).move_over("Calendar", 12.0, 0.0).frames(1).move_over("Music", 0.0, 0.0).frames(1).release().settle();
    s = check(
        s,
        "dragging a favorite reorders the grid",
        Box::new(|ui| {
            let order = model(ui).favorites.clone();
            is(order.iter().position(|&f| f == 0) == Some(2), format!("favorites {order:?}"))
        }),
    );
    s = s.click("Notes").frames(2);
    s = check(s, "pressing a favorite selects it", Box::new(|ui| is(model(ui).favorite == Some(1), format!("{:?}", model(ui).favorite))));

    // Folder: toggle, menu.
    s = s.click("Reading").frames(2);
    s = check(s, "pressing the folder closes it", Box::new(|ui| is(!model(ui).folder_open, "still open")));
    s = s.click("Reading").frames(2);
    s = check(s, "pressing it again opens it", Box::new(|ui| is(model(ui).folder_open, "still closed")));
    s = s.right_click("Reading").frames(3);
    s = check(s, "a secondary click on the folder opens its menu", Box::new(|ui| is(matches!(model(ui).menu, Some((view::Menu::Folder, ..))) && ui.find_label("Set icon").is_some(), "no folder menu")));
    s = s.key(Key::Escape, Modifiers::NONE).frames(3);

    // The tab menu, and the space's with its submenu.
    s = s.right_click("Release notes").frames(3);
    s = check(s, "a secondary click on a tab opens its menu", Box::new(|ui| is(matches!(model(ui).menu, Some((view::Menu::Tab { id: 4, favorite: false }, ..))), format!("{:?}", model(ui).menu))));
    s = s.move_over("Copy Link", 0.0, 0.0).frames(2).click("Copy Link").frames(3);
    s = check(s, "a menu item acts", logged("copy link 4"));
    s = check(s, "and the menu closes", Box::new(|ui| is(model(ui).menu.is_none() && ui.find_label("Copy Link").is_none(), "menu still open")));
    s = s.right_click("Release notes").frames(3).key(Key::Escape, Modifiers::NONE).frames(3);
    s = check(s, "Escape closes the menu", Box::new(|ui| is(model(ui).menu.is_none() && ui.find_label("Copy Link").is_none(), "menu still open")));
    s = s.right_click("Personal").frames(3).move_over("Change Profile", 0.0, 0.0).frames(20);
    s = check(s, "the space's menu, its profiles beside it", Box::new(|ui| is(matches!(model(ui).menu, Some((view::Menu::Space(0), ..))) && ui.find_label("Studio").is_some(), "no profile submenu")));
    s = s.key(Key::Escape, Modifiers::NONE).frames(3);

    // Command bar: open from New Tab, type, arrows, Enter.
    s = s.click("New Tab").frames(3);
    s = check(s, "New Tab opens the command bar, empty", Box::new(|ui| is(model(ui).command && field_text(ui, "Search or enter address").as_deref() == Some(""), format!("open {} field {:?}", model(ui).command, field_text(ui, "Search or enter address")))));
    s = s.type_text("okl").frames(2);
    s = check(s, "typing goes to its field", Box::new(|ui| is(field_text(ui, "Search or enter address").as_deref() == Some("okl"), format!("{:?}", field_text(ui, "Search or enter address")))));
    s = check(s, "an edit arms the first row", Box::new(|ui| is(model(ui).command_selected == Some(0), format!("{:?}", model(ui).command_selected))));
    s = s.key(Key::Down, Modifiers::NONE).frames(2);
    s = check(s, "Down selects the next row", Box::new(|ui| is(model(ui).command_selected == Some(1), format!("{:?}", model(ui).command_selected))));
    s = s.key(Key::Up, Modifiers::NONE).key(Key::Up, Modifiers::NONE).frames(2);
    s = check(s, "Up past the first arms none", Box::new(|ui| is(model(ui).command_selected.is_none(), format!("{:?}", model(ui).command_selected))));
    s = s.key(Key::Down, Modifiers::NONE).frames(2);
    s = s.key(Key::Enter, Modifiers::NONE).frames(3);
    s = check(s, "Enter picks it and closes the bar", Box::new(|ui| is(!model(ui).command && model(ui).log.iter().any(|l| l == "pick Some(0)"), format!("{:?}", model(ui).log))));

    // The address: opens the bar holding the address, which edits.
    s = s.click("Address").frames(3);
    s = check(s, "pressing the address opens the bar with it", Box::new(|ui| is(model(ui).command && field_text(ui, "Search or enter address").as_deref() == Some("example.com"), format!("{:?}", field_text(ui, "Search or enter address")))));
    s = s.type_text("example.org").frames(2);
    s = check(s, "the address opens selected: typing replaces it", Box::new(|ui| is(field_text(ui, "Search or enter address").as_deref() == Some("example.org"), format!("{:?}", field_text(ui, "Search or enter address")))));
    s = s.key(Key::Escape, Modifiers::NONE).frames(3).click("Address").frames(3).key(Key::Right, Modifiers::NONE).type_text("/notes").frames(2);
    s = check(s, "and edits it", Box::new(|ui| is(field_text(ui, "Search or enter address").as_deref() == Some("example.com/notes"), format!("{:?}", field_text(ui, "Search or enter address")))));
    s = s.key(Key::Escape, Modifiers::NONE).frames(3);
    s = check(s, "Escape dismisses the bar", Box::new(|ui| is(!model(ui).command, "still open")));

    // Spaces.
    s = s.click("Personal").frames(2);
    s = check(s, "pressing the space's header folds its saved rows", Box::new(|ui| is(model(ui).saved_collapsed, "not folded")));
    s = s.click("Personal").frames(2);
    s = check(s, "and again unfolds them", Box::new(|ui| is(!model(ui).saved_collapsed, "still folded")));
    s = s.click("Work").frames(3);
    s = check(s, "pressing a space dot switches space", Box::new(|ui| is(model(ui).space == 1 && node(ui, "button", "Work").is_some(), format!("space {}", model(ui).space))));
    s = s.right_click("Research").frames(2);
    s = check(s, "a secondary click on a space opens its menu", Box::new(|ui| is(matches!(model(ui).menu, Some((view::Menu::Space(2), ..))), format!("{:?}", model(ui).menu))));
    s = s.key(Key::Escape, Modifiers::NONE).frames(3);
    s = s.click("New Space").frames(2);
    s = check(s, "New Space acts", logged("new space"));
    s = s.key(Key::Char('1'), Modifiers { ctrl: true, ..Modifiers::NONE }).settle();
    s = check(s, "Ctrl+1 goes back to the first space", Box::new(|ui| is(model(ui).space == 0 && node(ui, "button", "Personal").is_some(), format!("space {}", model(ui).space))));

    // A long Today list scrolls.
    s = s.with(|host| {
        host.ui().update::<view::Browser>(|b| {
            for i in 0..30 {
                let site = i % view::SITES.len();
                b.today.push(view::Tab { id: 200 + i as u32, title: view::SITES[site].name, site, audio: Audio::Silent, loading: false, loaded: false });
            }
        })
    });
    s = s.frames(3);
    fn offset(ui: &Ui) -> f64 {
        node(ui, "scrollarea", "Tabs").and_then(|n| n["scroll"]["offset"][1].as_f64()).unwrap_or(f64::NAN)
    }
    s = check(s, "the tab list starts at the top, with room to scroll", Box::new(|ui| {
        let max = node(ui, "scrollarea", "Tabs").and_then(|n| n["scroll"]["max"].as_f64()).unwrap_or(0.0);
        is(offset(ui) == 0.0 && max > 500.0, format!("offset {} max {max}", offset(ui)))
    }));
    s = s.wheel("Release notes", -120.0).settle();
    s = check(s, "a wheel notch scrolls it down", Box::new(|ui| is(offset(ui) > 60.0, format!("offset {}", offset(ui)))));
    let after_wheel: Rc<RefCell<f64>> = Rc::default();
    {
        let after_wheel = after_wheel.clone();
        s = s.with(move |host| *after_wheel.borrow_mut() = offset(host.ui()));
    }
    s = s.flick("Tabs", 20.0).settle();
    s = check(s, "a trackpad flick scrolls it back up", Box::new(move |ui| {
        let was = *after_wheel.borrow();
        is(offset(ui) < was - 30.0, format!("offset {was} -> {}", offset(ui)))
    }));
    s = s.wheel("Tabs", 2000.0).settle();
    s = check(s, "and the wheel takes it to the top", Box::new(|ui| is(offset(ui) == 0.0, format!("offset {}", offset(ui)))));

    // Find.
    s = s.click("Next match").frames(2);
    s = check(s, "Next match advances", Box::new(|ui| is(model(ui).found == 4, format!("{}", model(ui).found))));
    s = s.click("Previous match").frames(2);
    s = check(s, "Previous match goes back", Box::new(|ui| is(model(ui).found == 3, format!("{}", model(ui).found))));
    s = s.click("Close find").frames(2);
    s = check(s, "Close find closes it", Box::new(|ui| is(!model(ui).find && ui.find_label("Next match").is_none(), "still there")));

    // Downloads.
    s = s.click("Cancel secant-0.4.dmg").frames(2);
    s = check(s, "Cancel acts", logged("cancel"));
    s = s.click("Show oklab-notes.pdf in folder").frames(2);
    s = check(s, "Show in folder acts", logged("reveal"));
    s = s.click("oklab-notes.pdf").frames(2);
    s = check(s, "pressing a finished download opens it", logged("open"));
    s = s.click("Retry dataset.zip").frames(2);
    s = check(s, "Retry acts", logged("retry"));

    // Toolbar.
    s = s.click("Back").frames(2);
    s = check(s, "Back acts", logged("back"));
    s = s.click("Reload").frames(2);
    s = check(s, "Reload starts loading", Box::new(|ui| is(model(ui).loading, "not loading")));
    // Reload stays an arrow while its twirl can run (560 ms), then stops.
    s = s.frames(40);
    s = s.click("Stop").frames(2);
    s = check(s, "Stop ends it", Box::new(|ui| is(!model(ui).loading, "still loading")));
    s = s.click("Copy link").frames(2);
    s = check(s, "Copy link acts", logged("copy link"));
    s = check(s, "and does not open the bar", Box::new(|ui| is(!model(ui).command, "the bar opened")));
    for (label, entry) in [("Split View", "split"), ("More", "more")] {
        s = s.click(label).frames(2);
        s = check(s, &format!("{label} acts"), logged(entry));
    }
    s = s.click("Downloads").frames(2);
    s = check(s, "Downloads acts", logged("downloads"));

    // Saved rows: unload, then remove.
    s = s.click("Unload Secant \u{00B7} a line that cuts a circle").frames(2);
    s = check(s, "Unload unloads the saved tab", Box::new(|ui| is(!model(ui).saved[0].loaded, "still loaded")));
    s = s.click("Remove Secant \u{00B7} a line that cuts a circle").frames(2);
    s = check(s, "Remove removes it", Box::new(|ui| is(model(ui).saved.iter().all(|t| t.id != 1), "still saved")));

    // The update notice opens, and its checkbox toggles.
    s = s.click("New Version Available").settle();
    s = s.click("Automatic Updates").frames(2);
    s = check(s, "the notice opens and its checkbox toggles", Box::new(|ui| match node(ui, "checkbox", "Automatic Updates") {
        Some(n) => is(n["selected"] == true, format!("{n}")),
        None => Err("no checkbox".into()),
    }));

    // Both resize handles.
    s = s.press("Resize sidebar").frames(1).move_over("Resize sidebar", 60.0, 0.0).frames(1).release().frames(2);
    s = check(
        s,
        "the sidebar edge resizes the sidebar",
        Box::new(|ui| {
            let want = view::SidebarWidth::default().0 + 60.0;
            is((ui.read::<view::SidebarWidth>().0 - want).abs() < 1.5, format!("{} (want {want})", ui.read::<view::SidebarWidth>().0))
        }),
    );
    s = s.press("Resize split").frames(1).move_over("Resize split", -80.0, 0.0).frames(1).release().frames(2);
    s = check(s, "the split divider drags", Box::new(|ui| is(model(ui).split < 0.58, format!("{}", model(ui).split))));
    s = s.double_click("Resize split").frames(2);
    s = check(s, "double-clicking it resets the split", Box::new(|ui| is((model(ui).split - 0.62).abs() < 1e-4, format!("{}", model(ui).split))));

    // Clear Today, last.
    s = s.click("Clear Today").frames(2);
    s = check(s, "Clear empties Today", Box::new(|ui| is(today(ui).is_empty(), format!("today {:?}", today(ui)))));
    s = s.capture_window(dir.join("end.png"));

    let outcome = match Shell::new().window(window, spec, view::browser).script(s).run() {
        Ok(outcome) => outcome,
        Err(problem) => {
            eprintln!("chrome walk: {problem}");
            for (what, got) in results.borrow().iter() {
                println!("{} {what}{}", if got.is_ok() { "ok  " } else { "FAIL" }, got.as_ref().err().map(|e| format!(": {e}")).unwrap_or_default());
            }
            std::process::exit(1);
        }
    };
    let mut failed = 0;
    if outcome.backend != "appkit" {
        println!("FAIL ran on {}, not appkit", outcome.backend);
        failed += 1;
    }
    if !outcome.window_moves.is_empty() {
        println!("FAIL presses moved the window: {:?}", outcome.window_moves);
        failed += 1;
    }
    for (what, got) in results.borrow().iter() {
        println!("{} {what}{}", if got.is_ok() { "ok  " } else { "FAIL" }, got.as_ref().err().map(|e| format!(": {e}")).unwrap_or_default());
        failed += got.is_err() as usize;
    }
    if failed == 0 {
        println!("chrome walk: passed ({} checks)", results.borrow().len());
    } else {
        eprintln!("chrome walk: {failed} failed");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("chrome walk: no windowed backend on this platform yet");
}
