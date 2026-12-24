//! Accessibility: the built tree as an [AccessKit](accesskit) tree, and
//! AccessKit's action requests routed back into Secant's own input paths.
//!
//! ```
//! use secant::a11y::Bridge;
//! use secant::prelude::*;
//!
//! fn app(cx: &mut Cx) -> El {
//!     let query = cx.state("query", String::new);
//!     column().gap(8.0)
//!         .child(field(query).label("Search"))
//!         .child(el().size(80.0, 28.0).role(Role::Button).label("Go").on_press(|_| {}))
//! }
//!
//! let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark };
//! let mut ui = Ui::new(theme, app);
//! let mut a11y = Bridge::new();
//! ui.frame(320.0, 200.0, 0.0);
//! let first = a11y.update(&ui).expect("the first update is the whole tree");
//! assert!(first.tree.is_some());
//! ui.frame(320.0, 200.0, 0.0);
//! assert!(a11y.update(&ui).is_none(), "nothing changed, nothing to send");
//! ```
//!
//! * The host owns the platform adapter. After each frame it hands
//!   [`Bridge::update`] to the adapter; when the adapter asks for the whole
//!   tree it hands it [`Bridge::full`]. An update carries only the nodes
//!   that changed since the last one.
//! * Requests from assistive technology go to [`Bridge::act`] between
//!   frames, like input: a press queues the element's `on_press`, focus and
//!   selection move as a click or `act.focus(..)` would, a new value is
//!   written to the field's state.
//! * Not every element is a node. An element is one when it has a role, a
//!   name (`.label(..)`, or a text's words), something it does (a press,
//!   focus, a field, scrolling) or something to say (`.description(..)`,
//!   `.value(..)`, `.range(..)`). Layout boxes between them are left out
//!   and their children joined to the nearest node around them.
//! * Inside a named button, tab, menu item, checkbox, switch, radio,
//!   progress bar or image, the words are its name, not nodes of their own
//!   (`.label(..)`, or the words inside it joined). Elsewhere a text that
//!   repeats the name of the node around it is left out.
//! * A layer (a menu, a tooltip) belongs to the element it was written in,
//!   wherever it is drawn.
//! * Text fields expose their text as AccessKit text runs, one per line,
//!   with the selection; a secure field exposes only its bullets.
//!
//! Bounds are logical pixels of the surface; the root carries the scale
//! factor ([`Bridge::set_scale`]) that turns them into the physical pixels
//! AccessKit works in.

use std::collections::HashMap;

use accesskit::{
    Action, ActionData, ActionRequest, Affine, Live, Node, NodeId, Rect, Role as Kind, ScrollUnit, TextPosition,
    TextSelection, Toggled, Tree, TreeId, TreeUpdate,
};

use crate::el::Role;
use crate::input::Handled;
use crate::scroll::Axis;
use crate::ui::{Queued, Ui};

/// The AccessKit version Secant builds against, so a host names the same
/// types without depending on it separately.
pub use accesskit;

#[cfg(all(target_os = "macos", feature = "macos-embed"))]
pub mod macos;

/// What an element says to assistive technology besides its role and
/// label: `.description(..)`, `.value(..)`, `.range(..)`, `.decorative()`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Extra {
    pub(crate) description: Option<String>,
    pub(crate) value: Option<String>,
    pub(crate) range: Option<(f64, f64, f64)>,
    pub(crate) decorative: bool,
    /// Where the caret is in `value`, a byte offset (`El::a11y_caret`).
    pub(crate) caret: Option<usize>,
}

/// The root: the surface itself.
const ROOT: NodeId = NodeId(0);
const TOOLKIT: &str = "Secant";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Element(String),
    /// A field's line, by index.
    Line(String, usize),
}

/// What a node id stands for, for routing requests back.
#[derive(Clone, Debug)]
enum Target {
    Element(String),
    /// A field's line: the field's path and how many characters precede it.
    Line(String, usize),
}

/// Turns a [`Ui`]'s tree into AccessKit tree updates and carries
/// AccessKit's action requests back into it. One per surface; it keeps the
/// last tree it sent, so it must see every update it makes reach the
/// adapter (or be followed by a [`Bridge::full`]).
pub struct Bridge {
    ids: HashMap<Key, NodeId>,
    targets: HashMap<NodeId, Target>,
    next: u64,
    sent: HashMap<NodeId, Node>,
    focus: NodeId,
    scale: f64,
    started: bool,
}

impl Default for Bridge {
    fn default() -> Self {
        Bridge::new()
    }
}

impl Bridge {
    pub fn new() -> Bridge {
        Bridge {
            ids: HashMap::new(),
            targets: HashMap::new(),
            next: 1,
            sent: HashMap::new(),
            focus: ROOT,
            scale: 1.0,
            started: false,
        }
    }

    /// Device pixels per logical pixel. AccessKit works in device pixels;
    /// the root carries this scale, so a change resends only the root.
    pub fn set_scale(&mut self, scale: f64) {
        if scale.is_finite() && scale > 0.0 {
            self.scale = scale;
        }
    }

    /// Whether a whole tree has been sent ([`Bridge::full`], or the first
    /// [`Bridge::update`]). A host can skip updates until an adapter asks.
    pub fn started(&self) -> bool {
        self.started
    }

    /// The whole tree, as an adapter asks for it when it starts. Later
    /// updates are relative to this one.
    pub fn full(&mut self, ui: &Ui) -> TreeUpdate {
        let (nodes, focus) = self.snapshot(ui);
        self.started = true;
        self.focus = focus;
        self.sent = nodes.iter().cloned().collect();
        TreeUpdate { nodes, tree: Some(tree()), tree_id: TreeId::ROOT, focus }
    }

    /// What changed since the last tree sent: the nodes that are new or
    /// different (a parent whose children changed is different), and the
    /// focus. `None` when nothing did. The first call is the whole tree.
    pub fn update(&mut self, ui: &Ui) -> Option<TreeUpdate> {
        if !self.started {
            return Some(self.full(ui));
        }
        let (nodes, focus) = self.snapshot(ui);
        let changed: Vec<(NodeId, Node)> =
            nodes.iter().filter(|(id, node)| self.sent.get(id) != Some(node)).cloned().collect();
        let moved = focus != self.focus;
        self.sent = nodes.into_iter().collect();
        self.focus = focus;
        if changed.is_empty() && !moved {
            return None;
        }
        Some(TreeUpdate { nodes: changed, tree: None, tree_id: TreeId::ROOT, focus })
    }

    /// Carry out a request from assistive technology, as the matching input
    /// would. Run a frame after it. `Handled::No` when the node is gone or
    /// does not do that.
    pub fn act(&mut self, ui: &mut Ui, request: &ActionRequest) -> Handled {
        if request.target_tree != TreeId::ROOT {
            return Handled::No;
        }
        let done = match self.targets.get(&request.target_node) {
            Some(Target::Element(path) | Target::Line(path, _)) => {
                ui.a11y_act(path, request.action, request.data.as_ref(), &self.lines(path))
            }
            None => false,
        };
        if done { Handled::Yes } else { Handled::No }
    }

    /// A field's line ids, each with the characters before it, to read
    /// text positions against. Empty for anything else.
    fn lines(&self, path: &str) -> Vec<(NodeId, usize)> {
        let mut lines: Vec<(NodeId, usize)> = self
            .targets
            .iter()
            .filter_map(|(id, target)| match target {
                Target::Line(p, before) if p == path => Some((*id, *before)),
                _ => None,
            })
            .collect();
        lines.sort_by_key(|&(_, before)| before);
        lines
    }

    fn id(&mut self, key: Key) -> NodeId {
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let id = NodeId(self.next);
        self.next += 1;
        self.ids.insert(key, id);
        id
    }

    /// Every node of the current tree, root first, and the focused node.
    fn snapshot(&mut self, ui: &Ui) -> (Vec<(NodeId, Node)>, NodeId) {
        let nodes = &ui.nodes;
        let painted = (ui.painted.len() == nodes.len()).then_some(&ui.painted);
        let mut out: Vec<(NodeId, Node)> = Vec::with_capacity(nodes.len() / 2 + 1);
        let mut targets = HashMap::new();
        let mut live_keys: Vec<Key> = Vec::new();

        let (w, h) = ui.a11y_size();
        let mut root = Node::new(Kind::Window);
        root.set_bounds(Rect::new(0.0, 0.0, w as f64, h as f64));
        if self.scale != 1.0 {
            root.set_transform(Affine::scale(self.scale));
        }
        out.push((ROOT, root));
        let mut slot: HashMap<NodeId, usize> = HashMap::from([(ROOT, 0)]);

        // Per element: what it passes to the elements inside it.
        #[derive(Clone)]
        struct Around {
            /// The node children join, and its name.
            node: NodeId,
            name: Option<String>,
            hidden: bool,
            /// Inside a named atomic control: only what acts is a node.
            presentational: bool,
            in_scroll: bool,
        }
        let top = Around { node: ROOT, name: None, hidden: false, presentational: false, in_scroll: false };
        let mut around: Vec<Around> = Vec::with_capacity(nodes.len());
        let mut focus = ROOT;
        let identity = identities(ui);

        for (index, node) in nodes.iter().enumerate() {
            let logical = node.layer.map(|layer| layer.owner).or(node.parent);
            let mut outer = logical.and_then(|p| around.get(p)).cloned().unwrap_or_else(|| top.clone());
            if node.layer.is_some() {
                // A menu or a tooltip is content of its own, even when it
                // belongs to a button.
                outer.presentational = false;
            }
            let extra = node.a11y.as_deref();
            let hidden = outer.hidden || node.a11y_leaving() || extra.is_some_and(|e| e.decorative);
            let acts = node.on_press.is_some() || node.on_press_down.is_some() || node.focusable || node.field.is_some() || node.scroll.is_some();
            let role = node.a11y_role();
            let says = extra.is_some_and(|e| e.description.is_some() || e.value.is_some() || e.range.is_some());
            let text = node.a11y_text();
            let mut include = !hidden && (acts || role.is_some() || node.label.is_some() || says || node.modal);
            if include && !acts && outer.presentational {
                include = false;
            }
            if include && !acts && role.is_none() && !says && text.is_some() && text == outer.name.as_deref() {
                // A text repeating the name of the node around it.
                include = false;
            }
            if include && role == Some(Role::Image) && node.label.is_none() && !acts && !says {
                // An unnamed picture says nothing.
                include = false;
            }
            if !include {
                around.push(Around { hidden, ..outer });
                continue;
            }

            let id = self.id(Key::Element(identity[index].clone()));
            live_keys.push(Key::Element(identity[index].clone()));
            targets.insert(id, Target::Element(node.path.clone()));
            let kind = kind(node, role);
            let atomic = matches!(
                role,
                Some(Role::Button | Role::Link | Role::Tab | Role::MenuItem | Role::Checkbox | Role::Radio | Role::Switch)
                    | Some(Role::ProgressBar | Role::Image | Role::Separator)
            ) || (role.is_none() && node.on_press.is_some());
            let name = match (&node.label, text) {
                // A text's label is its words: carried as its value, unless
                // it is a control that is only words (a link that is a
                // text), named by them.
                (Some(label), Some(text)) if label == text => atomic.then(|| text.to_string()),
                (Some(label), _) => Some(label.clone()),
                (None, _) if atomic => words_inside(ui, index),
                (None, _) => None,
            };
            let named = name.is_some();
            let mut out_node = Node::new(kind);
            if let Some(name) = &name {
                out_node.set_label(name.clone());
            }
            if let Some(text) = text {
                out_node.set_value(text.to_string());
            }
            if let Some(extra) = extra {
                if let Some(description) = &extra.description {
                    out_node.set_description(description.clone());
                }
                if let Some(value) = &extra.value {
                    out_node.set_value(value.clone());
                }
                if let Some((value, min, max)) = extra.range {
                    out_node.set_numeric_value(value);
                    out_node.set_min_numeric_value(min);
                    out_node.set_max_numeric_value(max);
                }
            }
            if let Some(painted) = painted {
                let [x, y, w, h] = painted[index].a11y_bounds();
                out_node.set_bounds(Rect::new(x as f64, y as f64, (x + w) as f64, (y + h) as f64));
            }
            if node.a11y_disabled() {
                out_node.set_disabled();
            }
            if let Some(selected) = node.a11y_selected() {
                match role {
                    Some(Role::Checkbox | Role::Switch | Role::Radio) => {
                        out_node.set_toggled(if selected { Toggled::True } else { Toggled::False })
                    }
                    _ => out_node.set_selected(selected),
                }
            }
            if let Some(expanded) = node.expanded {
                out_node.set_expanded(expanded);
                if node.on_press.is_some() {
                    out_node.add_action(if expanded { Action::Collapse } else { Action::Expand });
                }
            }
            match role {
                Some(Role::Alert) => out_node.set_live(Live::Assertive),
                Some(Role::Status) => out_node.set_live(Live::Polite),
                _ => {}
            }
            if node.modal {
                out_node.set_modal();
            }
            if node.clip {
                out_node.set_clips_children();
            }
            if node.on_press.is_some() || node.field.is_some() {
                out_node.add_action(Action::Click);
            }
            if node.focusable {
                out_node.add_action(Action::Focus);
            }
            if outer.in_scroll {
                out_node.add_action(Action::ScrollIntoView);
            }
            if let Some((axis, offset, max)) = ui.a11y_scroll_extent(&node.path) {
                let (offset, max) = (offset.clamp(0.0, max) as f64, max as f64);
                match axis {
                    Axis::Y => {
                        out_node.set_scroll_y(offset);
                        out_node.set_scroll_y_min(0.0);
                        out_node.set_scroll_y_max(max);
                        out_node.add_action(Action::ScrollUp);
                        out_node.add_action(Action::ScrollDown);
                    }
                    Axis::X => {
                        out_node.set_scroll_x(offset);
                        out_node.set_scroll_x_min(0.0);
                        out_node.set_scroll_x_max(max);
                        out_node.add_action(Action::ScrollLeft);
                        out_node.add_action(Action::ScrollRight);
                    }
                }
                out_node.add_action(Action::SetScrollOffset);
            }
            if ui.focused.as_deref() == Some(node.path.as_str()) {
                focus = id;
            }

            // A field's text, or a terminal's screen: one run per line, and
            // the selection (a terminal's is its caret).
            let mut lines: Vec<(NodeId, Node)> = Vec::new();
            // The text, and the selection: anchor and focus bytes.
            let text_area: Option<(&str, Option<(usize, usize)>)> = if let Some(field) = &node.field {
                if !field.placeholder.is_empty() {
                    out_node.set_placeholder(field.placeholder.clone());
                }
                if field.options.read_only {
                    out_node.set_read_only();
                } else if !node.a11y_disabled() {
                    out_node.add_action(Action::SetValue);
                    out_node.add_action(Action::ReplaceSelectedText);
                }
                out_node.add_action(Action::SetTextSelection);
                let (shown, anchor, focus) = ui.editors.get(&node.path).map_or(("", 0, 0), |editor| editor.a11y_shown());
                Some((shown, Some((anchor, focus))))
            } else if role == Some(Role::Terminal) {
                out_node.set_read_only();
                let shown = extra.and_then(|e| e.value.as_deref()).unwrap_or("");
                // No caret while the cursor is hidden or scrolled away.
                let caret = extra.and_then(|e| e.caret).map(|c| c.min(shown.len()));
                Some((shown, caret.map(|c| (c, c))))
            } else {
                None
            };
            if let Some((shown, selection)) = text_area {
                out_node.set_value(shown.to_string());
                let content = painted.map(|p| {
                    let [x, y, w, h] = p[index].a11y_bounds();
                    let pad = node.padding;
                    Rect::new((x + pad[0]) as f64, (y + pad[1]) as f64, (x + w - pad[2]) as f64, (y + h - pad[3]) as f64)
                });
                let mut before = 0;
                let mut ends: Vec<(NodeId, usize, usize, usize)> = Vec::new(); // id, start byte, end byte, chars before
                let mut start = 0;
                for (i, line) in split_lines(shown).into_iter().enumerate() {
                    let line_id = self.id(Key::Line(identity[index].clone(), i));
                    live_keys.push(Key::Line(identity[index].clone(), i));
                    targets.insert(line_id, Target::Line(node.path.clone(), before));
                    let mut run = Node::new(Kind::TextRun);
                    run.set_value(line.to_string());
                    run.set_character_lengths(line.chars().map(|c| c.len_utf8() as u8).collect::<Vec<u8>>());
                    if let Some(content) = content {
                        run.set_bounds(content);
                    }
                    ends.push((line_id, start, start + line.len(), before));
                    before += line.chars().count();
                    start += line.len();
                    out_node.push_child(line_id);
                    lines.push((line_id, run));
                }
                let position = |byte: usize| {
                    let byte = byte.min(shown.len());
                    // The line holding `byte`; the end of text is the last line's end.
                    let &(line, from, _, _) =
                        ends.iter().find(|&&(_, from, to, _)| byte >= from && byte < to).unwrap_or_else(|| ends.last().expect("one line at least"));
                    let character_index = shown[from..floor(shown, byte.max(from))].chars().count();
                    TextPosition { node: line, character_index }
                };
                if let Some((anchor, focus_at)) = selection {
                    out_node.set_text_selection(TextSelection { anchor: position(anchor), focus: position(focus_at) });
                }
            }

            let parent_slot = slot[&outer.node];
            out[parent_slot].1.push_child(id);
            slot.insert(id, out.len());
            out.push((id, out_node));
            out.extend(lines);
            around.push(Around {
                node: id,
                name: name.or_else(|| text.map(str::to_string)),
                // A terminal's text is its value: what it draws inside is
                // not read again.
                hidden: role == Some(Role::Terminal),
                presentational: outer.presentational || (atomic && named),
                in_scroll: outer.in_scroll || node.scroll.is_some(),
            });
        }
        // Forget elements that are gone: a path that comes back is new.
        let live: std::collections::HashSet<Key> = live_keys.into_iter().collect();
        self.ids.retain(|key, _| live.contains(key));
        self.targets = targets;
        (out, focus)
    }
}

fn tree() -> Tree {
    Tree { root: ROOT, toolkit_name: Some(TOOLKIT.into()), toolkit_version: Some(env!("CARGO_PKG_VERSION").into()) }
}

/// A field's lines: each keeps its line break; text ending in a break (or
/// no text) ends with an empty line for the caret to sit on.
fn split_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    if text.is_empty() || text.ends_with('\n') {
        lines.push(&text[text.len()..]);
    }
    lines
}

fn floor(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The words inside an element, joined: the name of a control that has no
/// label of its own.
fn words_inside(ui: &Ui, index: usize) -> Option<String> {
    let node = &ui.nodes[index];
    let words: Vec<&str> = (index + 1..node.end)
        .filter(|&i| !ui.nodes[i].a11y.as_deref().is_some_and(|e| e.decorative))
        .filter_map(|i| ui.nodes[i].a11y_text())
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn kind(node: &crate::ui::Node, role: Option<Role>) -> Kind {
    if let Some(field) = &node.field {
        return if field.options.secure {
            Kind::PasswordInput
        } else if field.multiline {
            Kind::MultilineTextInput
        } else {
            Kind::TextInput
        };
    }
    match role {
        Some(Role::Group) => Kind::Group,
        Some(Role::Button) => Kind::Button,
        Some(Role::Link) => Kind::Link,
        Some(Role::Tab) => Kind::Tab,
        Some(Role::TabList) => Kind::TabList,
        Some(Role::List) => Kind::List,
        Some(Role::Image) => Kind::Image,
        Some(Role::TextField) => Kind::TextInput,
        Some(Role::ScrollArea) => Kind::ScrollView,
        Some(Role::ListItem) => Kind::ListItem,
        Some(Role::Switch) => Kind::Switch,
        Some(Role::RadioGroup) => Kind::RadioGroup,
        Some(Role::Radio) => Kind::RadioButton,
        Some(Role::Separator) => Kind::Splitter,
        Some(Role::Checkbox) => Kind::CheckBox,
        Some(Role::Menu) => Kind::Menu,
        Some(Role::MenuItem) => Kind::MenuItem,
        Some(Role::Tooltip) => Kind::Tooltip,
        Some(Role::ProgressBar) => Kind::ProgressIndicator,
        Some(Role::Alert) => Kind::Alert,
        Some(Role::Status) => Kind::Status,
        Some(Role::Dialog) => Kind::Dialog,
        // Read-only, multi-line text with a caret: AXTextArea.
        Some(Role::Terminal) => Kind::MultilineTextInput,
        Some(Role::Navigation) => Kind::Navigation,
        Some(Role::Toolbar) => Kind::Toolbar,
        Some(Role::Search) => Kind::Search,
        None if node.a11y_text().is_some() => Kind::Label,
        None if node.on_press.is_some() => Kind::Button,
        None if node.scroll.is_some() => Kind::ScrollView,
        None => Kind::GenericContainer,
    }
}

/// Each element's lasting identity, for its node id: its key path, with
/// every un-keyed step (`#n`, a place among its siblings) named instead by
/// the element's role and label and which of its siblings alike it is (a
/// changed label is a new node; changed text is not). A
/// sibling arriving before an un-keyed button does not hand the button's
/// id (and a host's press on it) to another element.
fn identities(ui: &Ui) -> Vec<String> {
    let nodes = &ui.nodes;
    let mut out: Vec<String> = Vec::with_capacity(nodes.len());
    let mut alike: HashMap<(usize, String), usize> = HashMap::new();
    for node in nodes {
        let step = node.path.rsplit('/').next().unwrap_or("");
        let parent = node.parent;
        let step = if step.starts_with('#') {
            // Its label, not its text: changing words keep their node.
            let words = node.label.as_deref().filter(|l| Some(*l) != node.a11y_text()).unwrap_or("");
            let sig = format!("~{:?}:{words}", node.a11y_role());
            let n = alike.entry((parent.unwrap_or(usize::MAX), sig.clone())).or_insert(0);
            *n += 1;
            format!("{sig}#{}", *n - 1)
        } else {
            step.to_string()
        };
        out.push(match parent {
            Some(p) => format!("{}/{step}", out[p]),
            None => step,
        });
    }
    out
}

impl Ui {
    /// One AccessKit request on the element at `path` (or one of its
    /// lines). `lines` are a field's line ids and the characters before
    /// each. True if it did something.
    pub(crate) fn a11y_act(&mut self, path: &str, action: Action, data: Option<&ActionData>, lines: &[(NodeId, usize)]) -> bool {
        let Some(index) = self.index_of(path) else { return false };
        let node = &self.nodes[index];
        match action {
            Action::Click | Action::Expand | Action::Collapse => {
                if let Some(expanded) = node.expanded {
                    // Expand on an open element (or Collapse on a closed
                    // one) is already done.
                    if (action == Action::Expand && expanded) || (action == Action::Collapse && !expanded) {
                        return false;
                    }
                } else if action != Action::Click {
                    return false;
                }
                if node.field.is_some() {
                    self.set_focus(Some(index), true, false);
                    return true;
                }
                let Some(handler) = node.on_press.clone() else { return false };
                if node.focusable {
                    self.set_focus(Some(index), true, false);
                }
                self.queue.push(Queued::Press(handler));
                true
            }
            Action::Focus if node.focusable => {
                self.set_focus(Some(index), true, true);
                self.scroll_into_view(index);
                true
            }
            Action::Blur if self.focused.as_deref() == Some(path) => {
                self.set_focus(None, false, false);
                true
            }
            Action::ScrollIntoView => {
                self.scroll_into_view(index);
                true
            }
            Action::SetValue => {
                let Some(field) = &node.field else { return false };
                let Some(ActionData::Value(value)) = data else { return false };
                if field.options.read_only || node.a11y_disabled() {
                    return false;
                }
                let value = crate::field::a11y_clean(value, field.multiline);
                let id = field.value;
                self.store.with_mut::<String>(id, |slot| *slot = value);
                true
            }
            Action::ReplaceSelectedText => {
                let Some(field) = &node.field else { return false };
                let Some(ActionData::Value(text)) = data else { return false };
                if field.options.read_only || node.a11y_disabled() {
                    return false;
                }
                if self.focused.as_deref() != Some(path) {
                    self.set_focus(Some(index), true, false);
                }
                self.commit(text).yes()
            }
            Action::SetTextSelection => {
                if node.field.is_none() {
                    return false;
                }
                let Some(ActionData::SetTextSelection(selection)) = data else { return false };
                let Some(editor) = self.editors.get(path) else { return false };
                let value = editor.value_text();
                let byte = |position: TextPosition| -> Option<usize> {
                    let before = lines.iter().find(|(id, _)| *id == position.node)?.1;
                    let n = before + position.character_index;
                    Some(value.char_indices().nth(n).map_or(value.len(), |(b, _)| b))
                };
                let (Some(anchor), Some(focus)) = (byte(selection.anchor), byte(selection.focus)) else { return false };
                if self.focused.as_deref() != Some(path) {
                    self.set_focus(Some(index), true, false);
                }
                self.select_range_in(path, anchor, focus);
                true
            }
            Action::ScrollUp | Action::ScrollDown | Action::ScrollLeft | Action::ScrollRight => {
                let page = matches!(data, Some(ActionData::ScrollUnit(ScrollUnit::Page)));
                let back = matches!(action, Action::ScrollUp | Action::ScrollLeft);
                self.a11y_scroll_by(index, if back { -1.0 } else { 1.0 }, page)
            }
            Action::SetScrollOffset => {
                let Some(ActionData::SetScrollOffset(point)) = data else { return false };
                let Some((axis, _, _)) = self.a11y_scroll_extent(path) else { return false };
                let offset = if axis == Axis::X { point.x } else { point.y };
                self.a11y_scroll_to(index, offset as f32)
            }
            _ => false,
        }
    }
}
