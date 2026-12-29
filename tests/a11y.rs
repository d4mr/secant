//! The accessibility tree: its shape, focus, action requests, fields, and
//! how little each update carries. Every update is applied to
//! `accesskit_consumer`'s tree, as a platform adapter would, so an update
//! a screen reader would reject fails here.

use std::collections::HashMap;

use accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role as Kind, ScrollUnit, TextPosition, TextSelection, TreeId, TreeUpdate};
use secant::a11y::Bridge;
use secant::prelude::*;

const DT: f32 = 1.0 / 120.0;
const W: f32 = 360.0;
const H: f32 = 300.0;

fn theme() -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }
}

/// What a screen reader holds: the consumer's tree, plus a plain copy of
/// every node for reading properties directly.
struct Reader {
    tree: accesskit_consumer::Tree,
    nodes: HashMap<NodeId, Node>,
    focus: NodeId,
    root: NodeId,
}

struct Quiet;
impl accesskit_consumer::TreeChangeHandler for Quiet {
    fn node_added(&mut self, _: &accesskit_consumer::Node) {}
    fn node_updated(&mut self, _: &accesskit_consumer::Node, _: &accesskit_consumer::Node) {}
    fn focus_moved(&mut self, _: Option<&accesskit_consumer::Node>, _: Option<&accesskit_consumer::Node>) {}
    fn node_removed(&mut self, _: &accesskit_consumer::Node) {}
}

impl Reader {
    fn new(full: TreeUpdate) -> Reader {
        let root = full.tree.as_ref().expect("a full tree").root;
        let nodes = full.nodes.iter().cloned().collect();
        let focus = full.focus;
        Reader { tree: accesskit_consumer::Tree::new(full, true), nodes, focus, root }
    }

    fn apply(&mut self, update: TreeUpdate) {
        for (id, node) in &update.nodes {
            self.nodes.insert(*id, node.clone());
        }
        self.focus = update.focus;
        self.tree.update_and_process_changes(update, &mut Quiet);
        // Keep only what is still reachable from the root.
        let mut live = std::collections::HashSet::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            if live.insert(id) {
                stack.extend(self.nodes[&id].children().iter().copied());
            }
        }
        self.nodes.retain(|id, _| live.contains(id));
    }

    fn consumer(&self, id: NodeId) -> accesskit_consumer::Node<'_> {
        self.tree.state().node_by_tree_local_id(id, TreeId::ROOT).expect("node in the consumer's tree")
    }

    /// What a screen reader calls it: its label, or a text's words.
    fn name(&self, id: NodeId) -> Option<String> {
        let consumer = self.consumer(id);
        if consumer.label_comes_from_value() { consumer.value() } else { consumer.label() }
    }

    /// The one node with this name (label, or a text's words).
    fn named(&self, name: &str) -> NodeId {
        let found: Vec<NodeId> = self
            .nodes
            .keys()
            .copied()
            .filter(|&id| self.name(id).as_deref() == Some(name))
            .collect();
        assert_eq!(found.len(), 1, "expected one node named {name:?}, found {}: {:#?}", found.len(), self.outline());
        found[0]
    }

    fn has_named(&self, name: &str) -> bool {
        self.nodes.keys().any(|&id| self.name(id).as_deref() == Some(name))
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[&id]
    }

    /// `role "name"` per node, indented by depth.
    fn outline(&self) -> String {
        let mut out = String::new();
        let mut stack = vec![(self.root, 0)];
        while let Some((id, depth)) = stack.pop() {
            out += &format!("{}{:?} {:?}\n", "  ".repeat(depth), self.nodes[&id].role(), self.name(id).unwrap_or_default());
            for child in self.nodes[&id].children().iter().rev() {
                stack.push((*child, depth + 1));
            }
        }
        out
    }

    fn children(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[&id].children().to_vec()
    }
}

fn request(id: NodeId, action: Action, data: Option<ActionData>) -> ActionRequest {
    ActionRequest { action, target_tree: TreeId::ROOT, target_node: id, data }
}

#[derive(Clone, Default)]
struct App {
    presses: u32,
    items: Vec<u32>,
    title: String,
    menu: bool,
}

fn app(cx: &mut Cx) -> El {
    let model = cx.read::<App>();
    let query = cx.state("query", || "hello".to_string());
    let note = cx.state("note", String::new);
    let secret = cx.state("secret", || "hunter2".to_string());
    let items = each(cx, model.items.clone(), |i| *i, |_, i| {
        row().height(40.0).role(Role::ListItem).label(format!("Item {i}")).focusable()
            .child(text(format!("Item {i}")))
            .child(text("detail"))
    });
    let mut menu_button = el().key("menu").size(60.0, 24.0).role(Role::Button).label("More").expanded(model.menu)
        .focusable().on_press(|act| act.update::<App>(|a| a.menu = !a.menu));
    if model.menu {
        menu_button = menu_button.child(
            column().layer(secant::layer::Place::MENU).width(120.0).role(Role::Menu)
                .child(el().key("copy").height(20.0).role(Role::MenuItem).on_press(|_| {}).child(text("Copy"))),
        );
    }
    column()
        .fill_width()
        .fill_height()
        .gap(4.0)
        .child(text(model.title.clone()))
        .child(
            row().key("bar").gap(4.0)
                .child(
                    el().key("go").size(60.0, 24.0).role(Role::Button).focusable()
                        .description("Runs the search")
                        .on_press(|act| act.update::<App>(|a| a.presses += 1))
                        .child(text("Go"))
                        .child(icon(&Icon::from_svg(r#"<svg viewBox="0 0 8 8"><path d="M0 0h8v8z"/></svg>"#).unwrap()).decorative()),
                )
                .child(menu_button),
        )
        .child(field(query).key("query").label("Search").placeholder("Search tabs"))
        .child(field(note).key("note").label("Note").multiline())
        .child(field(secret).key("secret").label("Password").secure())
        .child(el().key("meter").size(100.0, 6.0).role(Role::ProgressBar).label("Upload").range(0.4, 0.0, 1.0).value("40%"))
        .child(column().key("list").height(100.0).role(Role::List).label("Results").scroll().children(items))
}

fn start(items: u32) -> (Ui, Bridge, Reader) {
    let mut ui = Ui::new(theme(), app);
    ui.provide(App { items: (0..items).collect(), title: "Tabs".into(), ..App::default() });
    ui.settle(W, H, DT, 200);
    let mut bridge = Bridge::new();
    bridge.set_scale(2.0);
    let full = bridge.update(&ui).expect("the first update is the whole tree");
    assert!(full.tree.is_some(), "the first update carries the tree");
    let reader = Reader::new(full);
    (ui, bridge, reader)
}

#[test]
fn shape_of_a_representative_view() {
    let (ui, _bridge, reader) = start(5);
    let root = reader.node(reader.root);
    assert_eq!(root.role(), Kind::Window);
    assert!(root.transform().is_some(), "the root carries the scale factor");

    // Layout boxes (the column, the row) are not nodes: what they hold
    // joins the root.
    let top: Vec<String> = reader
        .children(reader.root)
        .into_iter()
        .map(|id| reader.name(id).unwrap_or_default())
        .collect();
    assert_eq!(top, ["Tabs", "Go", "More", "Search", "Note", "Password", "Upload", "Results"], "{}", reader.outline());

    let title = reader.named("Tabs");
    assert_eq!(reader.node(title).role(), Kind::Label);
    assert_eq!(reader.node(title).value(), Some("Tabs"));

    // A button named by the words inside it: they are its name, not nodes;
    // the decorative icon is nothing.
    let go = reader.named("Go");
    assert_eq!(reader.node(go).role(), Kind::Button);
    assert!(reader.children(go).is_empty(), "{}", reader.outline());
    assert_eq!(reader.node(go).description(), Some("Runs the search"));
    assert!(reader.node(go).supports_action(Action::Click));
    assert!(reader.node(go).supports_action(Action::Focus));
    let bounds = reader.node(go).bounds().expect("bounds");
    let rect = ui.find_label("Go").expect("on screen");
    assert!(bounds.x0 <= rect.0 as f64 && rect.0 as f64 <= bounds.x1 && bounds.y0 <= rect.1 as f64 && rect.1 as f64 <= bounds.y1);

    let more = reader.named("More");
    assert_eq!(reader.node(more).is_expanded(), Some(false));
    assert!(reader.node(more).supports_action(Action::Expand));

    let search = reader.named("Search");
    assert_eq!(reader.node(search).role(), Kind::TextInput);
    assert_eq!(reader.node(search).placeholder(), Some("Search tabs"));
    assert_eq!(reader.consumer(search).value().as_deref(), Some("hello"));
    assert_eq!(reader.node(reader.named("Note")).role(), Kind::MultilineTextInput);
    assert_eq!(reader.node(reader.named("Password")).role(), Kind::PasswordInput);

    let meter = reader.named("Upload");
    assert_eq!(reader.node(meter).role(), Kind::ProgressIndicator);
    assert_eq!(reader.node(meter).numeric_value(), Some(0.4));
    assert_eq!(reader.node(meter).max_numeric_value(), Some(1.0));
    assert_eq!(reader.node(meter).value(), Some("40%"));

    // A list that scrolls: items with their detail text, the repeated title
    // left out.
    let list = reader.named("Results");
    assert_eq!(reader.node(list).role(), Kind::List);
    assert_eq!(reader.node(list).scroll_y_max(), Some(5.0 * 40.0 - 100.0));
    assert!(reader.node(list).supports_action(Action::ScrollDown));
    let items = reader.children(list);
    assert_eq!(items.len(), 5);
    let first = items[0];
    assert_eq!(reader.node(first).role(), Kind::ListItem);
    assert_eq!(reader.consumer(first).label().as_deref(), Some("Item 0"));
    let inside: Vec<_> = reader.children(first).into_iter().map(|id| reader.node(id).value().unwrap_or_default().to_string()).collect();
    assert_eq!(inside, ["detail"]);
    assert!(reader.node(first).supports_action(Action::ScrollIntoView));
}

#[test]
fn layers_belong_to_their_owner() {
    let (mut ui, mut bridge, mut reader) = start(1);
    let more = reader.named("More");
    assert!(bridge.act(&mut ui, &request(more, Action::Expand, None)).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("the menu opened"));
    assert_eq!(reader.node(more).is_expanded(), Some(true));
    let menu = reader.children(more);
    assert_eq!(menu.len(), 1, "{}", reader.outline());
    assert_eq!(reader.node(menu[0]).role(), Kind::Menu);
    let copy = reader.children(menu[0]);
    assert_eq!(reader.node(copy[0]).role(), Kind::MenuItem);
    assert_eq!(reader.consumer(copy[0]).label().as_deref(), Some("Copy"));
    // Expanding what is open does nothing.
    assert!(!bridge.act(&mut ui, &request(more, Action::Expand, None)).yes());
}

#[test]
fn focus_follows_the_ui() {
    let (mut ui, mut bridge, mut reader) = start(3);
    assert_eq!(reader.focus, reader.root, "nothing focused: the root");
    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.settle(W, H, DT, 200);
    let update = bridge.update(&ui).expect("focus moved");
    reader.apply(update);
    assert_eq!(reader.focus, reader.named("Go"));
    assert!(reader.consumer(reader.named("Go")).is_focused());

    ui.input(Input::KeyDown { key: Key::Tab, modifiers: Modifiers::NONE, repeat: false });
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("focus moved"));
    assert_eq!(reader.focus, reader.named("More"));

    // A focus request from assistive technology lands in the UI.
    let search = reader.named("Search");
    assert!(bridge.act(&mut ui, &request(search, Action::Focus, None)).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("focus moved"));
    assert_eq!(reader.focus, search);
    assert_eq!(ui.tree_json()["focused"], "root/query");

    assert!(bridge.act(&mut ui, &request(search, Action::Blur, None)).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("focus left"));
    assert_eq!(reader.focus, reader.root);
}

#[test]
fn actions_round_trip() {
    let (mut ui, mut bridge, mut reader) = start(8);

    // Click runs the press handler, between frames like a click.
    let go = reader.named("Go");
    assert!(bridge.act(&mut ui, &request(go, Action::Click, None)).yes());
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<App>().presses, 1);

    // Set value writes the field's state; the tree reads it back.
    let search = reader.named("Search");
    assert!(bridge.act(&mut ui, &request(search, Action::SetValue, Some(ActionData::Value("new\ntabs".into())))).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("value changed"));
    assert_eq!(reader.consumer(search).value().as_deref(), Some("new tabs"), "one line: the break became a space");

    // Scroll down by a page, then to an offset, then into view.
    let list = reader.named("Results");
    assert!(bridge.act(&mut ui, &request(list, Action::ScrollDown, Some(ActionData::ScrollUnit(ScrollUnit::Page)))).yes());
    ui.settle(W, H, DT, 400);
    reader.apply(bridge.update(&ui).expect("scrolled"));
    let paged = reader.node(list).scroll_y().unwrap();
    assert!((paged - (100.0 - 32.0)).abs() < 0.5, "a page keeps a line: {paged}");
    assert!(bridge.act(&mut ui, &request(list, Action::SetScrollOffset, Some(ActionData::SetScrollOffset(accesskit::Point::new(0.0, 1e6))))).yes());
    ui.settle(W, H, DT, 400);
    reader.apply(bridge.update(&ui).expect("scrolled"));
    assert!((reader.node(list).scroll_y().unwrap() - 220.0).abs() < 0.5, "clamped to the end");
    let first = reader.children(list)[0];
    assert!(bridge.act(&mut ui, &request(first, Action::ScrollIntoView, None)).yes());
    ui.settle(W, H, DT, 400);
    reader.apply(bridge.update(&ui).expect("scrolled"));
    assert!(reader.node(list).scroll_y().unwrap().abs() < 0.5);
    // Already at the start: scrolling up does nothing.
    assert!(!bridge.act(&mut ui, &request(list, Action::ScrollUp, None)).yes());

    // Requests for nodes that are gone, or that a node does not do, are refused.
    assert!(!bridge.act(&mut ui, &request(NodeId(999_999), Action::Click, None)).yes());
    let title = reader.named("Tabs");
    assert!(!bridge.act(&mut ui, &request(title, Action::Click, None)).yes());
    assert!(!bridge.act(&mut ui, &request(title, Action::Focus, None)).yes());
    let password = reader.named("Password");
    assert!(!bridge.act(&mut ui, &request(go, Action::SetValue, Some(ActionData::Value("x".into())))).yes());
    let _ = password;
}

#[test]
fn field_text_and_selection() {
    let (mut ui, mut bridge, mut reader) = start(1);
    let search = reader.named("Search");
    let runs = reader.children(search);
    assert_eq!(runs.len(), 1);
    assert_eq!(reader.node(runs[0]).role(), Kind::TextRun);
    assert_eq!(reader.node(runs[0]).value(), Some("hello"));
    assert_eq!(reader.node(runs[0]).character_lengths(), [1, 1, 1, 1, 1]);

    // Select "ell" from assistive technology: the field takes focus and
    // the selection; the tree reports it back.
    let at = |i| TextPosition { node: runs[0], character_index: i };
    let selection = TextSelection { anchor: at(1), focus: at(4) };
    assert!(bridge.act(&mut ui, &request(search, Action::SetTextSelection, Some(ActionData::SetTextSelection(selection)))).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("selection moved"));
    assert_eq!(reader.focus, search);
    assert_eq!(reader.node(search).text_selection(), Some(&selection));
    assert_eq!(reader.consumer(search).text_selection().map(|r| r.text()).as_deref(), Some("ell"));

    // Typing replaces it, through the field's own editing.
    ui.input(Input::Commit { text: "ö".into() });
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("typed"));
    let runs = reader.children(search);
    assert_eq!(reader.node(runs[0]).value(), Some("höo"));
    assert_eq!(reader.node(runs[0]).character_lengths(), [1, 2, 1], "lengths are UTF-8 bytes per character");
    let caret = reader.node(search).text_selection().unwrap();
    assert_eq!((caret.anchor.character_index, caret.focus.character_index), (2, 2), "the caret after the ö");

    // Replace selected text, as dictation does.
    assert!(bridge.act(&mut ui, &request(search, Action::ReplaceSelectedText, Some(ActionData::Value("!".into())))).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("typed"));
    assert_eq!(reader.consumer(search).value().as_deref(), Some("hö!o"));

    // A multiline field: one run per line, the caret on the empty last line.
    let note = reader.named("Note");
    assert!(bridge.act(&mut ui, &request(note, Action::SetValue, Some(ActionData::Value("one\ntwo\n".into())))).yes());
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("value changed"));
    let lines: Vec<_> = reader.children(note).into_iter().map(|id| reader.node(id).value().unwrap().to_string()).collect();
    assert_eq!(lines, ["one\n", "two\n", ""]);
    let caret = reader.node(note).text_selection().unwrap();
    assert_eq!(caret.focus.node, reader.children(note)[2], "a handler's value puts the caret at the end");

    // A secure field never carries its value.
    let password = reader.named("Password");
    let shown = reader.consumer(password).value().unwrap_or_default();
    assert_eq!(shown.chars().count(), 7);
    assert!(!shown.contains("hunter"), "{shown:?}");
    let run = reader.children(password)[0];
    assert!(!reader.node(run).value().unwrap().contains("hunter"));
}

#[test]
fn updates_carry_only_what_changed() {
    let (mut ui, mut bridge, mut reader) = start(4);
    // Nothing changed: nothing to send.
    ui.frame(W, H, DT);
    assert!(bridge.update(&ui).is_none());
    ui.update::<App>(|a| a.presses += 1);
    ui.settle(W, H, DT, 200);
    assert!(bridge.update(&ui).is_none(), "a rebuild that changes nothing sends nothing");

    // One text changes: one node.
    ui.update::<App>(|a| a.title = "Windows".into());
    ui.settle(W, H, DT, 200);
    let update = bridge.update(&ui).expect("the title changed");
    assert_eq!(update.nodes.len(), 1, "{:?}", update.nodes);
    assert!(update.tree.is_none());
    reader.apply(update);
    assert!(reader.has_named("Windows") && !reader.has_named("Tabs"));

    // An item removed: its list changes (its children lose it), and the
    // item below moves up (its bounds and its detail's); the items above
    // are not sent.
    let list = reader.named("Results");
    let below = reader.named("Item 3");
    let mut moved = vec![list, below, reader.children(below)[0]];
    ui.update::<App>(|a| a.items.retain(|&i| i != 2));
    ui.settle(W, H, DT, 200);
    let update = bridge.update(&ui).expect("an item left");
    let mut ids: Vec<NodeId> = update.nodes.iter().map(|(id, _)| *id).collect();
    ids.sort();
    moved.sort();
    assert_eq!(ids, moved, "{}", reader.outline());
    reader.apply(update);
    assert_eq!(reader.children(list).len(), 3);
    assert!(!reader.has_named("Item 2"));

    // Added back: a new node and its list.
    ui.update::<App>(|a| a.items.push(9));
    ui.settle(W, H, DT, 200);
    let update = bridge.update(&ui).expect("an item came");
    assert_eq!(update.nodes.len(), 3, "the list, the item and its detail text: {:?}", update.nodes);
    reader.apply(update);
    assert!(reader.has_named("Item 9"));

    // A new scale: only the root.
    bridge.set_scale(1.0);
    let update = bridge.update(&ui).expect("the scale changed");
    assert_eq!(update.nodes.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [reader.root]);
    reader.apply(update);

    // A full tree again, as an adapter that restarts asks: the reader
    // starts over from it and stays in step with later updates.
    let mut fresh = Reader::new(bridge.full(&ui));
    assert_eq!(fresh.outline(), reader.outline());
    ui.update::<App>(|a| a.title = "Again".into());
    ui.settle(W, H, DT, 200);
    fresh.apply(bridge.update(&ui).expect("changed"));
    assert!(fresh.has_named("Again"));
}

#[test]
fn kit_controls_name_themselves() {
    fn view(cx: &mut Cx) -> El {
        column()
            .gap(6.0)
            .child(secant_kit::checkbox(cx, "Wrap lines", true, |_, _| {}))
            .child(secant_kit::toggle(cx, "Sync", false, |_, _| {}))
            .child(secant_kit::progress(cx, "Download", 0.25))
            .child(secant_kit::menu(cx).item("Copy", Some("⌘C"), |_| {}).separator().item("Paste", None, |_| {}))
            .child(secant_kit::toast(cx, "Saved", Some("All tabs")))
            .child(secant_kit::spinner(cx))
            .child(secant_kit::scroll_thumb(cx, 0.5, 0.0))
    }
    let mut ui = Ui::new(theme(), view);
    ui.settle(W, 600.0, DT, 200);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.full(&ui));
    let wrap = reader.named("Wrap lines");
    assert_eq!(reader.node(wrap).role(), Kind::CheckBox, "{}", reader.outline());
    assert_eq!(reader.node(wrap).toggled(), Some(accesskit::Toggled::True));
    assert!(reader.children(wrap).is_empty(), "the check mark and the words are its name");
    let sync = reader.named("Sync");
    assert_eq!(reader.node(sync).role(), Kind::Switch);
    assert_eq!(reader.node(sync).toggled(), Some(accesskit::Toggled::False));
    let download = reader.named("Download");
    assert_eq!(reader.node(download).role(), Kind::ProgressIndicator);
    assert_eq!(reader.node(download).numeric_value(), Some(0.25));
    let copy = reader.named("Copy");
    assert_eq!(reader.node(copy).role(), Kind::MenuItem);
    assert_eq!(reader.node(copy).description(), Some("⌘C"), "the shortcut hint is its description");
    let menu = reader.nodes.iter().find(|(_, n)| n.children().contains(&copy)).map(|(_, n)| n.role());
    assert_eq!(menu, Some(Kind::Menu));
    let saved = reader.named("Saved");
    assert_eq!(reader.node(saved).role(), Kind::Status);
    assert_eq!(reader.node(saved).live(), Some(accesskit::Live::Polite));
    assert_eq!(reader.node(reader.named("Loading")).role(), Kind::ProgressIndicator);
    assert!(!reader.has_named("Scroll position"), "the scroll thumb is decoration");
}

/// A browser chrome's landmarks: a toolbar holding navigation and a
/// search region around the address field, and a tab list.
#[test]
fn browser_chrome_roles_reach_the_tree() {
    let mut ui = Ui::new(theme(), |cx| {
        let address = cx.state("address", String::new);
        column()
            .child(
                row().key("bar").role(Role::Toolbar).label("Top bar")
                    .child(row().key("nav").role(Role::Navigation).label("History").child(el().size(20.0, 20.0).role(Role::Button).label("Back").on_press(|_| {})))
                    .child(row().key("search").role(Role::Search).label("Address").child(field(address).label("Address field"))),
            )
            .child(row().key("tabs").role(Role::TabList).label("Tabs").child(el().size(60.0, 20.0).role(Role::Tab).label("Docs").on_press(|_| {})))
    });
    ui.settle(W, H, DT, 50);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.update(&ui).expect("a tree"));
    for (name, kind) in [("Top bar", Kind::Toolbar), ("History", Kind::Navigation), ("Address", Kind::Search), ("Tabs", Kind::TabList), ("Docs", Kind::Tab)] {
        assert_eq!(reader.node(reader.named(name)).role(), kind, "{name}");
    }
    let roles: Vec<String> = ui.tree_json()["nodes"].as_array().unwrap().iter().filter_map(|n| n["role"].as_str().map(str::to_string)).collect();
    for role in ["toolbar", "navigation", "search"] {
        assert!(roles.iter().any(|r| r == role), "{role} in {roles:?}");
    }
}

/// A link is pressed like a button (a click, Enter, Space) but reads as a
/// link: in AccessKit (AXLink on macOS) and as "link" in the tree an agent
/// queries, never as a button.
#[test]
fn a_link_presses_like_a_button_and_reads_as_a_link() {
    #[derive(Clone, Default)]
    struct Opened(u32);
    let mut ui = Ui::new(theme(), |cx| {
        let opened = cx.read::<Opened>().0;
        column().child(el().key("more").size(80.0, 20.0).role(Role::Link).focusable().on_press(|act| act.update::<Opened>(|o| o.0 += 1)).child(text("Learn more"))).child(text(format!("opened {opened}")))
    });
    ui.provide(Opened::default());
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let link = reader.named("Learn more");
    assert_eq!(reader.node(link).role(), Kind::Link, "{}", reader.outline());
    assert!(reader.children(link).is_empty(), "named by its words, which are not nodes: {}", reader.outline());
    assert!(reader.node(link).supports_action(Action::Click) && reader.node(link).supports_action(Action::Focus));
    let roles: Vec<String> = ui.tree_json()["nodes"].as_array().unwrap().iter().filter_map(|n| n["role"].as_str().map(str::to_string)).collect();
    assert!(roles.contains(&"link".to_string()) && !roles.contains(&"button".to_string()), "{roles:?}");
    // A click from assistive technology, then Enter and Space on focus.
    assert!(bridge.act(&mut ui, &request(link, Action::Click, None)).yes());
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<Opened>().0, 1);
    assert!(bridge.act(&mut ui, &request(link, Action::Focus, None)).yes());
    ui.frame(W, H, DT);
    for key in [Key::Enter, Key::Char(' ')] {
        ui.input(Input::Key(KeyPress::new(key, Modifiers::NONE)));
        ui.frame(W, H, DT);
    }
    assert_eq!(ui.read::<Opened>().0, 3);
}

/// A terminal's screen reads as a read-only text area, line by line, with
/// its cursor as the caret.
#[test]
fn a_terminal_is_a_read_only_text_area_with_a_caret() {
    let screen = "$ ls\nsrc  tests\n$ é";
    let caret = screen.len() - "é".len();
    let mut ui = Ui::new(theme(), move |_| {
        el().key("term").size(300.0, 100.0).focusable().role(Role::Terminal).label("Terminal").value(screen).a11y_caret(caret)
    });
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let term = reader.named("Terminal");
    let node = reader.node(term);
    assert_eq!(node.role(), Kind::MultilineTextInput);
    assert!(node.is_read_only());
    assert_eq!(node.value(), Some(screen));
    let runs: Vec<String> = reader.children(term).into_iter().map(|id| reader.node(id).value().unwrap_or_default().to_string()).collect();
    assert_eq!(runs, ["$ ls\n", "src  tests\n", "$ é"]);
    let selection = node.text_selection().expect("a caret");
    let last = reader.children(term)[2];
    assert_eq!((selection.anchor.node, selection.anchor.character_index), (last, 2));
    assert_eq!(selection.anchor, selection.focus, "collapsed");
    assert!(!node.supports_action(Action::SetValue));
    assert_eq!(ui.tree_json()["nodes"].as_array().unwrap().iter().filter(|n| n["role"] == "terminal").count(), 1);
}

/// A screen reader's press is not the pointer's (`act.by_pointer()` is
/// false), so a control that acts on the pointer's down still answers it.
#[test]
fn a_screen_readers_press_is_not_the_pointers() {
    #[derive(Clone, Default)]
    struct Seen(Vec<bool>);
    let mut ui = Ui::new(theme(), |_| {
        column().child(el().size(80.0, 30.0).role(Role::Button).label("Go").on_press(|act| {
            let by_pointer = act.by_pointer();
            act.update::<Seen>(|s| s.0.push(by_pointer))
        }))
    });
    ui.provide(Seen::default());
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.update(&ui).expect("the whole tree"));
    assert!(bridge.act(&mut ui, &request(reader.named("Go"), Action::Click, None)).yes());
    ui.frame(W, H, DT);
    ui.input(Input::PointerDown { x: 40.0, y: 15.0 });
    ui.input(Input::PointerUp { x: 40.0, y: 15.0 });
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<Seen>().0, [false, true], "the screen reader's, then the pointer's");
}

/// An un-keyed control keeps its node id when a sibling arrives before it:
/// a host's press on the id it read before runs that control, not the one
/// that took its place in the row.
#[test]
fn an_unkeyed_controls_id_survives_a_sibling_arriving() {
    #[derive(Clone, Default)]
    struct Card {
        status: bool,
        heard: Vec<&'static str>,
    }
    fn say(act: &mut Act, what: &'static str) {
        act.update::<Card>(|c| c.heard.push(what));
    }
    let mut ui = Ui::new(theme(), |cx| {
        let status = cx.read::<Card>().status;
        let mut card = row().gap(4.0);
        if status {
            card = card.child(el().size(40.0, 24.0).label("Options").on_press(|act| say(act, "options")));
        }
        card.child(el().size(40.0, 24.0).label("Previous match").on_press(|act| say(act, "previous")))
            .child(el().size(40.0, 24.0).label("Next match").on_press(|act| say(act, "next")))
            .child(el().size(40.0, 24.0).label("Dismiss").on_press(|act| say(act, "dismiss")))
    });
    ui.provide(Card::default());
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let mut reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let next = reader.named("Next match");
    ui.update::<Card>(|c| c.status = true);
    ui.settle(W, H, DT, 20);
    reader.apply(bridge.update(&ui).expect("Options arrived"));
    assert_eq!(reader.named("Next match"), next, "the same node");
    assert!(bridge.act(&mut ui, &request(next, Action::Click, None)).yes());
    ui.frame(W, H, DT);
    assert_eq!(ui.read::<Card>().heard, ["next"]);
}

/// A role on a bare text reaches the tree: a link that is only words.
#[test]
fn a_role_on_bare_text_reaches_the_tree() {
    let mut ui = Ui::new(theme(), |_| column().child(text("Learn more").role(Role::Link).on_press(|_| {})).child(text("Plain words")));
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let link = reader.named("Learn more");
    assert_eq!(reader.node(link).role(), Kind::Link, "{}", reader.outline());
    let roles: Vec<String> = ui.tree_json()["nodes"].as_array().unwrap().iter().filter_map(|n| n["role"].as_str().map(str::to_string)).collect();
    assert!(roles.contains(&"link".to_string()), "{roles:?}");
}

/// Every character of a field, where a reader's cursor would be drawn, is
/// where the field itself says that character is: wrapped, right-to-left,
/// both on one line, scrolled, and in a scaled part of the surface.
#[test]
fn a_readers_cursor_stands_on_the_character() {
    let long = "supercalifragilistic ".repeat(30);
    let cases = [
        "one line",
        "The quick brown fox jumps over the lazy dog, twice\n\nand once more\n",
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}",
        "abc \u{5e9}\u{5dc}\u{5d5}\u{5dd} def \u{5e2}\u{5d5}\u{5dc}\u{5dd} (12) ghi and enough to wrap it",
        "fi ffl e\u{301} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} end",
        long.as_str(),
    ];
    for multiline in [false, true] {
        for scale in [1.0, 0.5] {
            for text in cases {
                if !multiline && text.contains('\n') {
                    continue;
                }
                let given = text.to_string();
                let mut ui = Ui::new(theme(), move |cx| {
                    let words = cx.state("words", || given.clone());
                    let field = field(words).key("words").width(180.0).padding(7.0).font_size(15.0);
                    let field = if multiline { field.multiline().height(60.0) } else { field };
                    column().padding(20.0).scale(scale).child(field)
                });
                ui.settle(W, H, DT, 50);
                assert!(ui.focus_first());
                ui.settle(W, H, DT, 50);
                ui.input(Input::KeyDown { key: Key::Right, modifiers: Modifiers::NONE, repeat: false });
                ui.settle(W, H, DT, 200);
                let mut bridge = Bridge::new();
                let reader = Reader::new(bridge.update(&ui).expect("a tree"));
                let node = reader.consumer(reader.focus);
                assert_eq!(node.document_range().text(), text);
                let mut at = node.document_start();
                let (mut unit, mut seen) = (0, 0);
                while !at.biased_to_start().is_document_end() {
                    let next = at.forward_to_character_end();
                    let mut range = at.to_degenerate_range();
                    range.set_end(next);
                    let character = range.text();
                    let units = character.encode_utf16().count();
                    if character != "\n" {
                        let boxes = range.bounding_boxes();
                        assert_eq!(boxes.len(), 1, "{character:?} of {text:?}");
                        let want = ui.focused_field_rects_utf16(unit, units);
                        let near = |a: f64, b: f32| (a - b as f64).abs() < 0.05;
                        assert!(
                            want.iter().any(|w| near(boxes[0].x0, w[0]) && near(boxes[0].y0, w[1]) && near(boxes[0].x1, w[0] + w[2]) && near(boxes[0].y1, w[1] + w[3])),
                            "{character:?} at {unit} of {text:?} (multiline {multiline}, scale {scale}): {:?}, the field has {want:?}",
                            boxes[0],
                        );
                        seen += 1;
                    }
                    unit += units;
                    at = next;
                }
                assert!(seen >= 8, "{text:?}");
                // The words are the field's own (Option and an arrow key).
                assert!(reader.children(reader.focus).iter().any(|&run| !reader.node(run).word_starts().is_empty()));
            }
        }
    }
}

/// A position the reader hands back selects the same characters, in text
/// that wraps, in a line longer than AccessKit counts, and behind bullets.
#[test]
fn a_selection_from_a_reader_lands_on_its_characters() {
    #[derive(Clone, Default)]
    struct Typed(String);
    let mut ui = Ui::new(theme(), |cx| {
        let long = cx.state("long", || "0123456789".repeat(60));
        let secret = cx.state("secret", || String::from("p\u{e4}ssw\u{f6}rd"));
        column().child(field(long).label("Long").width(200.0)).child(
            field(secret).label("Secret").secure().width(200.0).on_edit(|act, text| {
                let text = text.to_string();
                act.update::<Typed>(|t| t.0 = text)
            }),
        )
    });
    ui.provide(Typed::default());
    ui.settle(W, H, DT, 50);
    let mut bridge = Bridge::new();
    let mut reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let long = reader.named("Long");
    let runs = reader.children(long);
    assert_eq!(runs.iter().map(|&id| reader.node(id).character_lengths().len()).collect::<Vec<_>>(), [255, 255, 90]);
    assert_eq!(reader.node(runs[0]).next_on_line(), Some(runs[1]));
    assert_eq!(reader.node(runs[1]).previous_on_line(), Some(runs[0]));
    let selection = TextSelection { anchor: TextPosition { node: runs[0], character_index: 253 }, focus: TextPosition { node: runs[1], character_index: 4 } };
    let ask = request(long, Action::SetTextSelection, Some(ActionData::SetTextSelection(selection)));
    assert!(bridge.act(&mut ui, &ask).yes());
    ui.settle(W, H, DT, 200);
    assert_eq!(ui.focused_field_selection_utf16(), Some((253, 6)));
    let secret = reader.named("Secret");
    let run = reader.children(secret)[0];
    let selection = TextSelection { anchor: TextPosition { node: run, character_index: 2 }, focus: TextPosition { node: run, character_index: 6 } };
    let ask = request(secret, Action::SetTextSelection, Some(ActionData::SetTextSelection(selection)));
    assert!(bridge.act(&mut ui, &ask).yes());
    ui.settle(W, H, DT, 200);
    ui.input(Input::Commit { text: "x".into() });
    ui.settle(W, H, DT, 200);
    reader.apply(bridge.update(&ui).expect("typed"));
    assert_eq!(reader.consumer(secret).value().unwrap_or_default().chars().count(), 5, "pä, x, rd");
    assert_eq!(ui.read::<Typed>().0, "p\u{e4}xrd");
}

/// Headings carry their level, a slider its value and its steps, and an
/// element its other actions, each doing what its handler does.
#[test]
fn headings_sliders_and_actions() {
    #[derive(Clone, Default)]
    struct Said(Vec<String>);
    let mut ui = Ui::new(theme(), |cx| {
        let level = cx.state("level", || 0.5f64);
        let now = level.get(cx);
        column()
            .child(text("Library").heading(1))
            .child(row().heading(2).child(text("Recent")).child(text("today")))
            .child(
                el().key("volume").size(100.0, 20.0).focusable().label("Volume").range(now, 0.0, 1.0).value(format!("{:.0}%", now * 100.0)).on_adjust(
                    move |act, adjust| {
                        level.set(act, match adjust {
                            Adjust::Increment => (now + 0.1).min(1.0),
                            Adjust::Decrement => (now - 0.1).max(0.0),
                            Adjust::To(value) => value,
                        })
                    },
                ),
            )
            .child(
                el().size(100.0, 20.0)
                    .role(Role::Tab)
                    .label("Wikipedia")
                    .on_press(|_| {})
                    .action("Close tab", |act| act.update::<Said>(|s| s.0.push("close".into())))
                    .action("Pin tab", |act| act.update::<Said>(|s| s.0.push("pin".into())))
                    .on_context_menu(|act, p| act.update::<Said>(|s| s.0.push(format!("menu {} {}", p.x, p.local.0)))),
            )
            .child(el().size(100.0, 20.0).label("Off").on_adjust(|_, _| panic!("disabled")).action("No", |_| panic!("disabled")).disabled(true))
    });
    ui.provide(Said::default());
    ui.settle(W, H, DT, 50);
    let mut bridge = Bridge::new();
    let mut reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let (title, part) = (reader.named("Library"), reader.named("Recent today"));
    assert_eq!((reader.node(title).role(), reader.node(title).level()), (Kind::Heading, Some(1)));
    assert_eq!((reader.node(part).role(), reader.node(part).level()), (Kind::Heading, Some(2)));
    assert_eq!(reader.node(title).value(), None, "its words are its name, not read twice");
    let volume = reader.named("Volume");
    assert_eq!(reader.node(volume).role(), Kind::Slider);
    assert_eq!((reader.node(volume).value(), reader.node(volume).numeric_value()), (Some("50%"), Some(0.5)));
    let mut now = |ui: &mut Ui, bridge: &mut Bridge| {
        ui.settle(W, H, DT, 200);
        reader.apply(bridge.update(ui).expect("the value moved"));
        reader.node(volume).numeric_value().map(|v| (v * 100.0).round())
    };
    assert!(bridge.act(&mut ui, &request(volume, Action::Increment, None)).yes());
    assert_eq!(now(&mut ui, &mut bridge), Some(60.0));
    assert!(bridge.act(&mut ui, &request(volume, Action::Decrement, None)).yes());
    assert_eq!(now(&mut ui, &mut bridge), Some(50.0));
    assert!(bridge.act(&mut ui, &request(volume, Action::SetValue, Some(ActionData::NumericValue(7.0)))).yes());
    assert_eq!(now(&mut ui, &mut bridge), Some(100.0), "kept inside its range");
    // The arrow keys do the same with focus on it.
    assert!(bridge.act(&mut ui, &request(volume, Action::Focus, None)).yes());
    assert_eq!(now(&mut ui, &mut bridge), Some(100.0));
    assert!(ui.input(Input::KeyDown { key: Key::Left, modifiers: Modifiers::NONE, repeat: false }).yes());
    assert_eq!(now(&mut ui, &mut bridge), Some(90.0));

    let tab = reader.named("Wikipedia");
    let names: Vec<String> = reader.node(tab).custom_actions().iter().map(|a| a.description.to_string()).collect();
    assert_eq!(names, ["Close tab", "Pin tab"]);
    assert!(bridge.act(&mut ui, &request(tab, Action::CustomAction, Some(ActionData::CustomAction(1)))).yes());
    assert!(bridge.act(&mut ui, &request(tab, Action::CustomAction, Some(ActionData::CustomAction(0)))).yes());
    assert!(!bridge.act(&mut ui, &request(tab, Action::CustomAction, Some(ActionData::CustomAction(2)))).yes());
    assert!(bridge.act(&mut ui, &request(tab, Action::ShowContextMenu, None)).yes());
    ui.frame(W, H, DT);
    let bounds = reader.node(tab).bounds().unwrap();
    let middle = (bounds.x0 + bounds.x1) / 2.0;
    assert_eq!(ui.read::<Said>().0, ["pin", "close", &format!("menu {middle} 50")]);
    let off = reader.named("Off");
    for (action, data) in [(Action::Increment, None), (Action::CustomAction, Some(ActionData::CustomAction(0)))] {
        assert!(!reader.node(off).supports_action(action));
        assert!(!bridge.act(&mut ui, &request(off, action, data)).yes());
    }
}

/// The tree's JSON says what the accessibility tree says: a heading's level,
/// and an element's own actions and context menu.
#[test]
fn json_carries_heading_level_and_actions() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(text("Library").heading(1))
            .child(
                el().size(100.0, 20.0).role(Role::Tab).label("Wikipedia").on_press(|_| {})
                    .action("Close tab", |_| {}).action("Pin tab", |_| {}).on_context_menu(|_, _| {}),
            )
            .child(el().size(100.0, 20.0).label("Off").action("No", |_| {}).disabled(true))
    });
    ui.settle(W, H, DT, 20);
    let tree = ui.tree_json();
    let nodes = tree["nodes"].as_array().unwrap();
    let find = |label: &str| {
        nodes.iter().find(|n| n["label"] == label || n["text"] == label).unwrap_or_else(|| panic!("no {label} in {tree}"))
    };
    assert_eq!(find("Library")["heading"], 1);
    let tab = find("Wikipedia");
    assert_eq!(tab["actions"], serde_json::json!(["Close tab", "Pin tab"]));
    assert_eq!(tab["menu"], true);
    assert!(find("Off").get("actions").is_none(), "a disabled element offers none");
}

/// What the macOS adapter is given: AccessKit has no heading level there and
/// maps `Role::Heading` to a role that is not `AXHeading`, so a heading
/// goes as `Role::DocSubtitle` with its level as its value, as WebKit does
/// before macOS 26. The node keeps its level.
#[test]
fn macos_tree_gives_a_heading_its_level() {
    let mut ui = Ui::new(theme(), |_| {
        column().child(text("Library").heading(2)).child(el().size(80.0, 20.0).label("Plain"))
    });
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let mac = secant::a11y::for_macos(bridge.update(&ui).expect("a tree"));
    let heading = mac.nodes.iter().find(|(_, node)| node.label() == Some("Library")).expect("the heading");
    assert_eq!(heading.1.role(), Kind::DocSubtitle);
    assert_eq!(heading.1.level(), Some(2), "the level is still there");
    assert_eq!(heading.1.numeric_value(), Some(2.0));
    let plain = mac.nodes.iter().find(|(_, node)| node.label() == Some("Plain")).expect("the plain element");
    assert_ne!(plain.1.role(), Kind::DocSubtitle);
}

/// What a handler announces reaches the reader once, as a live node of its
/// own that the next update takes away.
#[test]
fn announcements_are_said_once() {
    let mut ui = Ui::new(theme(), |_| {
        column()
            .child(el().size(80.0, 30.0).label("Copy").on_press(|act| {
                act.announce("Copied");
                act.announce_now("Disk full");
            }))
            .child(el().role(Role::Status).child(text("3 results")))
    });
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let mut reader = Reader::new(bridge.update(&ui).expect("a tree"));
    assert!(!ui.animating());
    let copy = reader.named("Copy");
    assert!(bridge.act(&mut ui, &request(copy, Action::Click, None)).yes());
    ui.frame(W, H, DT);
    let said: Vec<(String, bool)> = ui.announcements().iter().map(|a| (a.text.clone(), a.urgent)).collect();
    assert_eq!(said, [("Copied".to_string(), false), ("Disk full".to_string(), true)]);
    reader.apply(bridge.update(&ui).expect("news"));
    use accesskit::Live;
    // What a platform adapter needs to say it: a value, and a live setting.
    for (words, live) in [("Copied", Live::Polite), ("Disk full", Live::Assertive), ("3 results", Live::Polite)] {
        let node = reader.consumer(reader.named(words));
        assert_eq!((node.value().as_deref(), node.live()), (Some(words), live));
    }
    assert!(ui.animating(), "a frame more, to take them away");
    ui.frame(W, H, DT);
    assert!(ui.announcements().is_empty());
    reader.apply(bridge.update(&ui).expect("taken away"));
    assert!(!reader.has_named("Copied") && !reader.has_named("Disk full"));
    assert!(!ui.animating());
    assert!(bridge.update(&ui).is_none());
}

/// A terminal that says where its cells are gets its characters placed,
/// wide ones two cells wide.
#[test]
fn a_terminals_characters_stand_in_its_cells() {
    use secant::a11y::TextCells;
    let screen = "a\u{6f22}b\nno";
    let mut ui = Ui::new(theme(), move |_| {
        let cells = TextCells { origin: [4.0, 6.0], line: 16.0, widths: vec![8.0, 16.0, 8.0, 0.0, 8.0, 8.0] };
        el().size(300.0, 100.0).focusable().role(Role::Terminal).label("Terminal").value(screen).a11y_caret(5).a11y_cells(cells)
    });
    ui.settle(W, H, DT, 20);
    let mut bridge = Bridge::new();
    let reader = Reader::new(bridge.update(&ui).expect("a tree"));
    let term = reader.named("Terminal");
    let from = reader.node(term).bounds().unwrap();
    let runs = reader.children(term);
    assert_eq!(reader.node(runs[0]).character_positions(), Some(&[0.0, 8.0, 24.0, 32.0][..]));
    assert_eq!(reader.node(runs[0]).character_widths(), Some(&[8.0, 16.0, 8.0, 0.0][..]));
    let second = reader.node(runs[1]).bounds().unwrap();
    assert_eq!((second.x0 - from.x0, second.y0 - from.y0, second.width(), second.height()), (4.0, 22.0, 16.0, 16.0));
}
