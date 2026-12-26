//! The tree as one list in reading order, for a platform whose assistive
//! technology takes elements and not a tree (UIKit): each with everything
//! it says of itself, and nothing about the boxes around it.

use std::collections::HashMap;

use accesskit::{Action, ActionData, ActionRequest, Live, Node, NodeId, Role as Kind, ScrollUnit, Toggled, TreeId};

use super::{Bridge, ROOT, Target};
use crate::input::{Handled, Input, Key, Modifiers};
use crate::ui::Ui;

/// What an [`Element`] is and does, as a set. The names are UIKit's traits'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traits(u32);

impl Traits {
    pub const BUTTON: Traits = Traits(1);
    pub const LINK: Traits = Traits(1 << 1);
    pub const HEADER: Traits = Traits(1 << 2);
    pub const IMAGE: Traits = Traits(1 << 3);
    /// Words, and nothing to do with them.
    pub const STATIC_TEXT: Traits = Traits(1 << 4);
    /// Takes [`Action::Increment`] and [`Action::Decrement`].
    pub const ADJUSTABLE: Traits = Traits(1 << 5);
    /// A switch or a checkbox: its value is `"1"` or `"0"`.
    pub const TOGGLE: Traits = Traits(1 << 6);
    pub const SELECTED: Traits = Traits(1 << 7);
    pub const DISABLED: Traits = Traits(1 << 8);
    /// Text is typed here.
    pub const FIELD: Traits = Traits(1 << 9);
    pub const SEARCH_FIELD: Traits = Traits(1 << 10);
    /// Its value changes on its own (a progress bar): not each change is
    /// news.
    pub const UPDATES_OFTEN: Traits = Traits(1 << 11);
    /// Has keyboard focus.
    pub const FOCUSED: Traits = Traits(1 << 12);

    pub fn has(self, trait_: Traits) -> bool {
        self.0 & trait_.0 == trait_.0
    }

    fn add(&mut self, trait_: Traits, on: bool) {
        if on {
            self.0 |= trait_.0;
        }
    }
}

/// One thing a screen reader stops on.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Lasts as long as the element does. Requests for it go to
    /// [`Bridge::act`] under this id.
    pub id: NodeId,
    pub label: String,
    pub value: Option<String>,
    /// What it does (`.description(..)`).
    pub hint: Option<String>,
    /// Points on the surface; what shows of it, or all of it while it is
    /// scrolled out of sight.
    pub frame: [f32; 4],
    pub traits: Traits,
    /// A heading's level, from 1.
    pub level: Option<usize>,
    pub expanded: Option<bool>,
    /// A press does something ([`Action::Click`]).
    pub presses: bool,
    /// It has a menu ([`Action::ShowContextMenu`]).
    pub menu: bool,
    /// Scrolled out of sight: ask [`Action::ScrollIntoView`] of it when the
    /// reader's cursor lands on it.
    pub away: bool,
    /// Its other actions, by name: the place in this list is the id
    /// [`Action::CustomAction`] takes.
    pub actions: Vec<String>,
    /// The innermost group it is in ([`Bridge::group`]).
    pub group: Option<NodeId>,
    /// Not an element itself but the place of a view of the host's in the
    /// reading order: the name the hole [reports](crate::El::report).
    pub hole: Option<String>,
    /// For tests ([`El::identifier`](crate::El::identifier)).
    pub identifier: Option<String>,
    /// What else Voice Control may hear ([`El::spoken_as`](crate::El::spoken_as)).
    pub spoken: Vec<String>,
    /// The language of its words ([`El::lang`](crate::El::lang)).
    pub lang: Option<String>,
    /// The rotors it is in ([`El::rotor`](crate::El::rotor)).
    pub rotors: Vec<String>,
}

impl Element {
    /// Whether a person can do something with it: what Switch Control and
    /// Full Keyboard Access stop on.
    pub fn interactive(&self) -> bool {
        !self.traits.has(Traits::DISABLED)
            && (self.presses || self.menu || !self.actions.is_empty() || self.traits.has(Traits::ADJUSTABLE) || self.traits.has(Traits::FIELD))
    }
}

/// Elements that belong together: a reader says when its cursor comes into
/// them, and can jump over them.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: NodeId,
    /// The one it is in itself.
    pub parent: Option<NodeId>,
    pub kind: GroupKind,
    pub label: String,
    pub frame: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// Its first and last are said to be.
    List,
    /// A part of the screen to jump to: a toolbar, navigation, searching.
    Landmark,
    /// Tabs, each said with its number.
    Tabs,
    /// Anything with a name around its parts.
    Named,
}

/// A screen inside the surface, by [`El::screen`](crate::El::screen) or
/// because it is modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub id: NodeId,
    /// Empty for a modal that has no name.
    pub name: String,
    /// Where a reader starts.
    pub first: Option<NodeId>,
}

/// Which way to show more of a scroll area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    Up,
    Down,
    Left,
    Right,
}

/// What the list was of when it was last asked for.
#[derive(Default)]
pub(super) struct Flat {
    /// The modal it was the inside of.
    modal: Option<NodeId>,
    /// The words in each live part.
    live: HashMap<NodeId, String>,
    /// A list has been asked for: live parts new since are news.
    listed: bool,
    news: Vec<News>,
    groups: Vec<Group>,
    screen: Option<Screen>,
    /// The elements of the list by path, in its order.
    paths: Vec<(String, NodeId)>,
}

/// Something to read out without being asked ([`Bridge::take_news`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    pub text: String,
    /// Cuts off what is being said.
    pub urgent: bool,
}

/// What an element passes down to those inside it.
#[derive(Clone, Copy)]
struct Around {
    clip: Option<[f32; 4]>,
    /// Inside something pressed as a whole, whose words are its name.
    named: bool,
    search: bool,
    group: Option<NodeId>,
}

/// What is found on the way through the tree.
#[derive(Default)]
struct Walked {
    out: Vec<Element>,
    groups: Vec<Group>,
    /// Each screen's node, and how many elements come before it.
    screens: Vec<(NodeId, usize)>,
}

impl Bridge {
    /// The tree as one list in reading order. While something modal is
    /// open the list is only what is in it. What is to be read out without
    /// being asked is in [`Bridge::take_news`] after each call.
    ///
    /// A bridge serves this list or AccessKit's updates, not both: each
    /// call takes the place of a [`Bridge::full`].
    pub fn elements(&mut self, ui: &Ui) -> Vec<Element> {
        let heard = self.said;
        let update = self.full(ui);
        let said = ui.announcements().iter().filter(|said| said.number > heard);
        self.flat.news.extend(said.map(|said| News { text: said.text.clone(), urgent: said.urgent }));
        let nodes: HashMap<NodeId, &Node> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
        // The last modal in the tree is the one on top.
        let top = update.nodes.iter().rev().find(|(_, node)| node.is_modal()).map_or(ROOT, |(id, _)| *id);
        let mut walked = Walked::default();
        let from = Around { clip: None, named: false, search: false, group: None };
        let about = |id: NodeId| match self.targets.get(&id) {
            Some(Target::Element(path)) => ui.index_of(path).map(|index| &ui.nodes[index]),
            _ => None,
        };
        walk(&nodes, &about, top, update.focus, from, &mut walked);
        let Walked { mut out, groups, screens } = walked;
        let mut paths = Vec::with_capacity(out.len());
        for element in &mut out {
            let Some(node) = about(element.id) else { continue };
            paths.push((node.path.clone(), element.id));
            if let Some(extra) = node.a11y.as_deref() {
                element.identifier = extra.identifier.clone();
                element.spoken = extra.spoken.clone();
                element.lang = extra.lang.as_deref().map(str::to_string);
                element.rotors = extra.rotors.iter().map(|name| name.to_string()).collect();
            }
        }
        // The last screen in the tree is the one in front.
        let screen = screens.last().map(|&(id, before)| Screen {
            id,
            name: about(id).and_then(|node| node.a11y.as_deref().and_then(|extra| extra.screen.clone()).or(node.label.clone())).unwrap_or_default(),
            first: out.get(before..).and_then(|rest| rest.iter().find(|e| e.hole.is_none())).map(|e| e.id),
        });
        let mut live = HashMap::new();
        for (id, node) in &update.nodes {
            // The announcements are among the news already.
            let urgent = match node.live() {
                Some(Live::Polite) if node.role() != Kind::Label => false,
                Some(Live::Assertive) if node.role() != Kind::Label => true,
                _ => continue,
            };
            let mut words: Vec<String> = [node.label(), node.value()].into_iter().flatten().filter(|w| !w.is_empty()).map(str::to_string).collect();
            if words.is_empty() {
                inside(&nodes, *id, &mut words);
            }
            let words = words.join(", ");
            if self.flat.listed && !words.is_empty() && self.flat.live.get(id).is_none_or(|before| *before != words) {
                self.flat.news.push(News { text: words.clone(), urgent });
            }
            live.insert(*id, words);
        }
        self.flat.live = live;
        (self.flat.groups, self.flat.screen, self.flat.paths) = (groups, screen, paths);
        self.flat.listed = true;
        self.flat.modal = (top != ROOT).then_some(top);
        out
    }

    /// What to read out since this was last asked, oldest first: what
    /// handlers announced ([`Act::announce`](crate::Act::announce)), and the
    /// words of an alert or a status that came or changed.
    pub fn take_news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.flat.news)
    }

    /// The modal the last list was the inside of. Another one, or none, is
    /// another screen to a reader's user.
    pub fn modal(&self) -> Option<NodeId> {
        self.flat.modal
    }

    /// A group of the last list.
    pub fn group(&self, id: NodeId) -> Option<&Group> {
        self.flat.groups.iter().find(|group| group.id == id)
    }

    /// The screen in front when the list was last asked for. Another one, or
    /// another name, is news to a reader's user.
    pub fn screen(&self) -> Option<&Screen> {
        self.flat.screen.as_ref()
    }

    /// The element of the last list at a path, or the first one inside it.
    pub fn found(&self, path: &str) -> Option<NodeId> {
        let inside = |at: &str| at.strip_prefix(path).is_some_and(|rest| rest.starts_with('/'));
        let exact = self.flat.paths.iter().find(|(at, _)| at == path);
        exact.or_else(|| self.flat.paths.iter().find(|(at, _)| inside(at))).map(|(_, id)| *id)
    }

    /// The element of the last list a touch at this point would act on, by
    /// what is on top there; `None` where nothing listed is.
    pub fn element_at(&self, ui: &Ui, x: f32, y: f32) -> Option<NodeId> {
        let chain = ui.chain_at(x, y);
        chain.into_iter().find_map(|index| {
            let path = &ui.nodes[index].path;
            self.flat.paths.iter().find(|(at, _)| at == path).map(|(_, id)| *id)
        })
    }

    /// Show the next page of the innermost area around `id` (itself
    /// included) that scrolls `toward` there and is not at its end. The page
    /// it goes to and how many there are, from 1; `None` if nothing moves.
    pub fn scroll_page(&mut self, ui: &mut Ui, id: NodeId, toward: Toward) -> Option<(u32, u32)> {
        let parents: HashMap<NodeId, NodeId> =
            self.sent.iter().flat_map(|(id, node)| node.children().iter().map(|child| (*child, *id))).collect();
        let action = match toward {
            Toward::Up => Action::ScrollUp,
            Toward::Down => Action::ScrollDown,
            Toward::Left => Action::ScrollLeft,
            Toward::Right => Action::ScrollRight,
        };
        let back = matches!(toward, Toward::Up | Toward::Left);
        let mut at = Some(id);
        while let Some(id) = at {
            at = parents.get(&id).copied();
            let Some(node) = self.sent.get(&id).filter(|node| node.supports_action(action)) else { continue };
            let Some(bounds) = node.bounds() else { continue };
            let (offset, end, page) = match toward {
                Toward::Up | Toward::Down => (node.scroll_y(), node.scroll_y_max(), bounds.height()),
                Toward::Left | Toward::Right => (node.scroll_x(), node.scroll_x_max(), bounds.width()),
            };
            let (offset, end, page) = (offset.unwrap_or(0.0), end.unwrap_or(0.0), page.max(1.0));
            if if back { offset <= 0.5 } else { offset >= end - 0.5 } {
                continue;
            }
            let data = Some(ActionData::ScrollUnit(ScrollUnit::Page));
            if self.act(ui, &ActionRequest { action, target_tree: TreeId::ROOT, target_node: id, data }).yes() {
                let to = (if back { offset - page } else { offset + page }).clamp(0.0, end);
                let pages = (end / page).ceil() as u32 + 1;
                return Some((((to / page).round() as u32 + 1).min(pages), pages));
            }
        }
        None
    }

    /// The gesture for "back out of this" (VoiceOver's two-finger scrub):
    /// what Escape does.
    pub fn escape(&mut self, ui: &mut Ui) -> Handled {
        ui.input(Input::KeyDown { key: Key::Escape, modifiers: Modifiers::NONE, repeat: false })
    }
}

/// Kinds that hold others and are not themselves something to stop on,
/// unless they do something.
fn holds(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::GenericContainer
            | Kind::Group
            | Kind::List
            | Kind::ListItem
            | Kind::TabList
            | Kind::RadioGroup
            | Kind::Toolbar
            | Kind::Navigation
            | Kind::Search
            | Kind::Dialog
            | Kind::Menu
            | Kind::ScrollView
            | Kind::Window
            | Kind::Tooltip
            | Kind::Alert
            | Kind::Status
    )
}

fn meet(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (w, h) = ((a[0] + a[2]).min(b[0] + b[2]) - x, (a[1] + a[3]).min(b[1] + b[3]) - y);
    (w > 0.0 && h > 0.0).then_some([x, y, w, h])
}

fn group_kind(kind: Kind, named: bool) -> Option<GroupKind> {
    Some(match kind {
        Kind::List | Kind::Menu => GroupKind::List,
        Kind::TabList => GroupKind::Tabs,
        Kind::Toolbar | Kind::Navigation | Kind::Search => GroupKind::Landmark,
        Kind::Group | Kind::RadioGroup | Kind::Dialog | Kind::GenericContainer if named => GroupKind::Named,
        _ => return None,
    })
}

fn walk<'a>(
    nodes: &HashMap<NodeId, &Node>,
    about: &impl Fn(NodeId) -> Option<&'a crate::ui::Node>,
    id: NodeId,
    focus: NodeId,
    mut around: Around,
    walked: &mut Walked,
) {
    let Some(node) = nodes.get(&id) else { return };
    let kind = node.role();
    if kind == Kind::TextRun || node.live().is_some() && kind == Kind::Label {
        // An announcement is said, not shown.
        return;
    }
    let live = about(id);
    if id != ROOT && (node.is_modal() || live.and_then(|node| node.a11y.as_deref()).is_some_and(|extra| extra.screen.is_some())) {
        walked.screens.push((id, walked.out.len()));
    }
    let hole = live.filter(|node| node.is_hole()).and_then(|node| node.pointer.report.as_deref());
    if let Some(name) = hole {
        walked.out.push(Element { hole: Some(name.to_string()), ..element(node, id, focus, around) });
    }
    // A group without a name that can be pressed answers for its bare parts,
    // as a page does that puts the keyboard away: not something to stop on.
    let bare = kind == Kind::Group && node.label().is_none();
    let does = [Action::Click, Action::Increment, Action::CustomAction].iter().any(|&a| node.supports_action(a) && !(bare && a == Action::Click));
    let place = walked.out.len();
    let stops = !holds(kind) || does;
    if stops && !(around.named && kind == Kind::Label && !does) {
        walked.out.push(element(node, id, focus, around));
    }
    if let Some(b) = node.bounds()
        && node.clips_children()
    {
        let own = [b.x0 as f32, b.y0 as f32, b.width() as f32, b.height() as f32];
        // Nothing shows through clips that do not meet.
        around.clip = Some(around.clip.map_or(own, |clip| meet(own, clip).unwrap_or([own[0], own[1], 0.0, 0.0])));
    }
    around.search |= kind == Kind::Search;
    around.named |= does && holds(kind);
    let name = node.label().unwrap_or("");
    if !stops
        && hole.is_none()
        && id != ROOT
        && let Some(kind) = group_kind(kind, !name.is_empty())
    {
        let frame = element(node, id, focus, around).frame;
        walked.groups.push(Group { id, parent: around.group, kind, label: name.to_string(), frame });
        around.group = Some(id);
    }
    for &child in node.children() {
        walk(nodes, about, child, focus, around, walked);
    }
    let out = &mut walked.out;
    if stops && does && holds(kind) && out[place].label.is_empty() {
        // Pressed as a whole and not named: its words are its name.
        let mut words: Vec<String> = Vec::new();
        inside(nodes, id, &mut words);
        out[place].label = words.join(", ");
    }
    if !stops && hole.is_none() && out.len() == place && id != ROOT {
        // An empty group that says something, or that keys work on.
        let element = element(node, id, focus, around);
        if !element.label.is_empty() || element.value.is_some() || element.hint.is_some() {
            out.push(element);
        }
    }
}

/// The words of the texts inside `id` that nothing else says.
fn inside(nodes: &HashMap<NodeId, &Node>, id: NodeId, words: &mut Vec<String>) {
    for child in nodes.get(&id).into_iter().flat_map(|node| node.children()) {
        let Some(node) = nodes.get(child) else { continue };
        if node.role() == Kind::Label && !node.supports_action(Action::Click) {
            words.extend(node.value().or(node.label()).map(|w| w.trim().to_string()).filter(|w| !w.is_empty()));
        }
        if !node.supports_action(Action::Click) {
            inside(nodes, *child, words);
        }
    }
}

fn element(node: &Node, id: NodeId, focus: NodeId, around: Around) -> Element {
    let kind = node.role();
    let field = matches!(kind, Kind::TextInput | Kind::PasswordInput | Kind::MultilineTextInput);
    let presses = node.supports_action(Action::Click);
    let mut traits = Traits::default();
    traits.add(Traits::LINK, kind == Kind::Link);
    traits.add(Traits::IMAGE, kind == Kind::Image);
    traits.add(Traits::HEADER, kind == Kind::Heading);
    traits.add(Traits::ADJUSTABLE, node.supports_action(Action::Increment));
    traits.add(Traits::TOGGLE, matches!(kind, Kind::Switch | Kind::CheckBox));
    traits.add(Traits::FIELD, field && !node.is_read_only());
    traits.add(Traits::SEARCH_FIELD, field && around.search);
    traits.add(Traits::STATIC_TEXT, !presses && (kind == Kind::Label || holds(kind) || field && node.is_read_only()));
    traits.add(Traits::BUTTON, presses && !field && !matches!(kind, Kind::Link | Kind::Switch | Kind::CheckBox));
    traits.add(Traits::SELECTED, node.is_selected() == Some(true));
    traits.add(Traits::DISABLED, node.is_disabled());
    traits.add(Traits::UPDATES_OFTEN, kind == Kind::ProgressIndicator);
    traits.add(Traits::FOCUSED, id == focus);
    let mut value = node.value().filter(|v| !v.is_empty()).map(str::to_string);
    let mut label = node.label().unwrap_or("").to_string();
    if (kind == Kind::Label || holds(kind)) && label.is_empty() {
        label = value.take().unwrap_or_default();
    }
    match node.toggled() {
        // A radio button is one of several: chosen, not switched on.
        Some(on) if kind == Kind::RadioButton => traits.add(Traits::SELECTED, on == Toggled::True),
        Some(on) => value = Some(if on == Toggled::True { "1" } else { "0" }.to_string()),
        None => {}
    }
    if field && let Some(placeholder) = node.placeholder() {
        if label.is_empty() {
            label = placeholder.to_string();
        } else if value.is_none() {
            value = Some(placeholder.to_string());
        }
    }
    if value.is_none()
        && let (Some(now), Some(min), Some(max)) = (node.numeric_value(), node.min_numeric_value(), node.max_numeric_value())
        && max > min
    {
        value = Some(format!("{:.0}%", (now - min) / (max - min) * 100.0));
    }
    let bounds = node.bounds().map_or([0.0; 4], |b| [b.x0 as f32, b.y0 as f32, b.width() as f32, b.height() as f32]);
    let shows = around.clip.map_or(Some(bounds), |clip| meet(bounds, clip));
    Element {
        id,
        label,
        value,
        hint: node.description().map(str::to_string),
        frame: shows.unwrap_or(bounds),
        traits,
        level: node.level().filter(|_| kind == Kind::Heading),
        expanded: node.is_expanded(),
        presses,
        menu: node.supports_action(Action::ShowContextMenu),
        away: shows.is_none(),
        actions: node.custom_actions().iter().map(|action| action.description.to_string()).collect(),
        group: around.group,
        hole: None,
        identifier: None,
        spoken: Vec::new(),
        lang: None,
        rotors: Vec::new(),
    }
}
