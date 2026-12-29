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
//! * Text fields expose their text as AccessKit text runs, line by line as
//!   it wraps, with where each character stands and where words start, and
//!   the selection; a secure field exposes only its bullets.
//! * What a handler says with [`Act::announce`](crate::Act::announce) is in
//!   the next update as a live node of its own, and out of the one after.
//! * [`Bridge::elements`] is the same tree as the flat list UIKit wants.
//!
//! Bounds are logical pixels of the surface; the root carries the scale
//! factor ([`Bridge::set_scale`]) that turns them into the physical pixels
//! AccessKit works in.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use accesskit::{
    Action, ActionData, ActionRequest, Affine, CustomAction, Live, Node, NodeId, Rect, Role as Kind, ScrollUnit,
    TextDirection, TextPosition, TextSelection, Toggled, Tree, TreeId, TreeUpdate,
};

use crate::el::{Adjust, AdjustHandler, PressHandler, Role};
use crate::input::Handled;
use crate::scroll::Axis;
use crate::ui::{Queued, Ui};

/// The AccessKit version Secant builds against, so a host names the same
/// types without depending on it separately.
pub use accesskit;

mod flat;
mod reach;
pub(crate) mod runs;

#[cfg(all(target_os = "macos", feature = "macos-embed"))]
pub mod macos;

pub use flat::{Element, Group, GroupKind, News, Screen, Toward, Traits};
pub use reach::Large;

use runs::TextRun;

/// What an element says to assistive technology besides its role and
/// label: `.description(..)`, `.value(..)`, `.range(..)`, `.heading(..)`,
/// `.on_adjust(..)`, `.action(..)`, `.decorative()`.
#[derive(Clone, Default)]
pub(crate) struct Extra {
    pub(crate) description: Option<String>,
    pub(crate) value: Option<String>,
    pub(crate) range: Option<(f64, f64, f64)>,
    pub(crate) decorative: bool,
    /// What is selected of `value`: anchor and focus, byte offsets
    /// (`El::a11y_caret`, `El::a11y_selection`).
    pub(crate) selection: Option<(usize, usize)>,
    /// Where the characters of `value` stand (`El::a11y_cells`).
    pub(crate) cells: Option<TextCells>,
    /// How deep a heading is.
    pub(crate) level: Option<u8>,
    pub(crate) adjust: Option<AdjustHandler>,
    pub(crate) actions: Vec<(String, PressHandler)>,
    pub(crate) identifier: Option<String>,
    /// Other names it is called by when spoken to.
    pub(crate) spoken: Vec<String>,
    pub(crate) lang: Option<Rc<str>>,
    pub(crate) rotors: Vec<Rc<str>>,
    pub(crate) screen: Option<String>,
    pub(crate) magic_tap: Option<PressHandler>,
    /// Shown large while a finger rests on it, for text that can't grow.
    pub(crate) large: bool,
}

/// Where the characters of text an app draws itself stand (a
/// [`Role::Terminal`]'s, a code editor's): lines of equal height, each a run
/// of cells ([`El::a11y_cells`](crate::El::a11y_cells)).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextCells {
    /// The first cell's top-left, from the element's.
    pub origin: [f32; 2],
    /// A line's height.
    pub line: f32,
    /// How wide each character (`char`) of the text is: 0 for a mark on the
    /// one before it and for a line break.
    pub widths: Vec<f32>,
}

/// Something a handler asked to be read out ([`Act::announce`](crate::Act::announce)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    pub text: String,
    /// Cuts off what is being said.
    pub urgent: bool,
    /// Counts up over the life of the `Ui`: a host that has read up to one
    /// number knows a new one.
    pub number: u64,
}

/// The root: the surface itself.
const ROOT: NodeId = NodeId(0);
const TOOLKIT: &str = "Secant";

thread_local! {
    /// Node ids, shared by the bridges of a thread. Each tree is still its
    /// own; an id is only looked up inside it. A platform adapter that has
    /// to patch an element it was handed (`a11y::macos`) can then find the
    /// node it stands for by its id alone.
    static NEXT_NODE: Cell<u64> = const { Cell::new(1) };
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Element(String),
    /// A field's text run, by index.
    Run(String, usize),
    /// An announcement, by number.
    Said(u64),
}

/// What a node id stands for, for routing requests back.
#[derive(Clone, Debug)]
enum Target {
    Element(String),
    /// A field's text run: the field's path, the run's first byte and each
    /// character's bytes.
    Run(String, usize, Vec<u8>),
}

/// Turns a [`Ui`]'s tree into AccessKit tree updates and carries
/// AccessKit's action requests back into it. One per surface; it keeps the
/// last tree it sent, so it must see every update it makes reach the
/// adapter (or be followed by a [`Bridge::full`]).
pub struct Bridge {
    ids: HashMap<Key, NodeId>,
    targets: HashMap<NodeId, Target>,
    sent: HashMap<NodeId, Node>,
    focus: NodeId,
    scale: f64,
    started: bool,
    /// The last announcement passed on.
    said: u64,
    /// What [`Bridge::elements`] works out besides its list.
    flat: flat::Flat,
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
            sent: HashMap::new(),
            focus: ROOT,
            scale: 1.0,
            started: false,
            said: 0,
            flat: Default::default(),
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
            Some(Target::Element(path) | Target::Run(path, ..)) => {
                let selection = match &request.data {
                    Some(ActionData::SetTextSelection(s)) => self.byte(path, s.anchor).zip(self.byte(path, s.focus)),
                    _ => None,
                };
                ui.a11y_act(path, request.action, request.data.as_ref(), selection)
            }
            None => false,
        };
        if done { Handled::Yes } else { Handled::No }
    }

    /// The byte of the shown text of the field at `path` a position in one
    /// of its runs is at.
    fn byte(&self, path: &str, position: TextPosition) -> Option<usize> {
        match self.targets.get(&position.node)? {
            Target::Run(of, start, lengths) if of == path => {
                Some(start + lengths.iter().take(position.character_index).map(|&l| l as usize).sum::<usize>())
            }
            _ => None,
        }
    }

    fn id(&mut self, key: Key) -> NodeId {
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let id = NodeId(NEXT_NODE.with(|next| {
            let id = next.get();
            next.set(id + 1);
            id
        }));
        self.ids.insert(key, id);
        id
    }

    /// A node's own actions (`.action(..)`) and whether it has a context
    /// menu, from the last tree sent. The macOS adapter cannot read either
    /// from AccessKit, so it asks for them here.
    #[cfg(all(target_os = "macos", feature = "macos-embed"))]
    pub(crate) fn node_actions(&self, id: NodeId) -> Option<(Vec<String>, bool)> {
        let node = self.sent.get(&id)?;
        let actions: Vec<String> = node.custom_actions().iter().map(|action| action.description.to_string()).collect();
        let menu = node.supports_action(Action::ShowContextMenu);
        (!actions.is_empty() || menu).then_some((actions, menu))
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
        let mut around: Vec<Around> = vec![top.clone(); nodes.len()];
        let mut focus = ROOT;
        let identity = identities(ui);

        for index in as_written(nodes) {
            let node = &nodes[index];
            let logical = node.layer.map(|layer| layer.owner).or(node.parent);
            let mut outer = logical.and_then(|p| around.get(p)).cloned().unwrap_or_else(|| top.clone());
            if node.layer.is_some() {
                // A menu or a tooltip is content of its own, even when it
                // belongs to a button.
                outer.presentational = false;
            }
            let extra = node.a11y.as_deref();
            let hidden = outer.hidden || ui.out_of_reach(index) || node.a11y_leaving() || extra.is_some_and(|e| e.decorative);
            let acts = node.on_press.is_some() || node.on_press_down.is_some() || node.focusable || node.field.is_some() || node.scroll.is_some();
            let role = node.a11y_role();
            let acts = acts || extra.is_some_and(|e| e.adjust.is_some() || !e.actions.is_empty());
            let says = extra.is_some_and(|e| e.description.is_some() || e.value.is_some() || e.range.is_some());
            let text = node.a11y_text();
            // A hole a view of the host's shows through has a place in the
            // reading order.
            let hole = node.is_hole();
            let mut include = !hidden && (acts || role.is_some() || node.label.is_some() || says || node.modal || hole || extra.is_some_and(|e| e.screen.is_some()));
            if include && !acts && !hole && outer.presentational {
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
                around[index] = Around { hidden, ..outer };
                continue;
            }

            let id = self.id(Key::Element(identity[index].clone()));
            live_keys.push(Key::Element(identity[index].clone()));
            targets.insert(id, Target::Element(node.path.clone()));
            let own_text = role == Some(Role::Terminal) || role == Some(Role::TextField) && extra.is_some_and(|e| e.cells.is_some());
            let kind = if own_text { Kind::MultilineTextInput } else { kind(node, role) };
            let atomic = matches!(
                role,
                Some(Role::Button | Role::Link | Role::Tab | Role::MenuItem | Role::Checkbox | Role::Radio | Role::Switch)
                    | Some(Role::ProgressBar | Role::Image | Role::Separator | Role::Heading | Role::Slider)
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
            // A heading or a slider made of a text is named by it: its words
            // are not also its value.
            if let Some(text) = text
                && !matches!(role, Some(Role::Heading | Role::Slider))
            {
                out_node.set_value(text.to_string());
            }
            if let Some(extra) = extra {
                if let Some(identifier) = &extra.identifier {
                    out_node.set_author_id(identifier.clone());
                }
                if let Some(lang) = &extra.lang {
                    out_node.set_language(lang.to_string());
                }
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
                if let Some(level) = extra.level {
                    out_node.set_level(level as usize);
                }
                if node.a11y_adjust().is_some() {
                    out_node.add_action(Action::Increment);
                    out_node.add_action(Action::Decrement);
                    if extra.range.is_some() {
                        out_node.add_action(Action::SetValue);
                    }
                }
                if !extra.actions.is_empty() && !node.a11y_disabled() {
                    out_node.add_action(Action::CustomAction);
                    for (id, (name, _)) in extra.actions.iter().enumerate() {
                        out_node.push_custom_action(CustomAction { id: id as i32, description: name.as_str().into() });
                    }
                }
            }
            if node.a11y_has_menu() {
                out_node.add_action(Action::ShowContextMenu);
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

            // A field's text, or the text an app draws itself, in runs, and
            // the selection.
            let mut children: Vec<(NodeId, Node)> = Vec::new();
            // The text, its runs, where they stand from the element's
            // top-left, and the selection: anchor and focus bytes.
            type Shown<'a> = (&'a str, Rc<[TextRun]>, [f32; 2], Option<(usize, usize)>);
            let text_area: Option<Shown> = if let Some(field) = &node.field {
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
                Some(match ui.editors.get(&node.path) {
                    Some(editor) => {
                        let (shown, anchor, focus) = editor.a11y_shown();
                        let at = [node.padding[0] - editor.scroll[0], node.padding[1] - editor.scroll[1]];
                        (shown, editor.a11y_runs(), at, Some((anchor, focus)))
                    }
                    None => ("", runs::plain_runs("").into(), [0.0; 2], Some((0, 0))),
                })
            } else if own_text {
                if role == Some(Role::Terminal) {
                    out_node.set_read_only();
                }
                let shown = extra.and_then(|e| e.value.as_deref()).unwrap_or("");
                let selection = extra.and_then(|e| e.selection).map(|(a, b)| (a.min(shown.len()), b.min(shown.len())));
                let cells = extra.and_then(|e| e.cells.as_ref());
                let runs = cells.map_or_else(|| runs::plain_runs(shown), |cells| runs::cell_runs(shown, cells));
                Some((shown, runs.into(), cells.map_or([0.0; 2], |cells| cells.origin), selection))
            } else {
                None
            };
            if let Some((shown, runs, at, selection)) = text_area {
                out_node.set_value(shown.to_string());
                let ids: Vec<NodeId> = (0..runs.len()).map(|i| self.id(Key::Run(identity[index].clone(), i))).collect();
                for (i, run) in runs.iter().enumerate() {
                    live_keys.push(Key::Run(identity[index].clone(), i));
                    targets.insert(ids[i], Target::Run(node.path.clone(), run.start, run.lengths.clone()));
                    let mut child = Node::new(Kind::TextRun);
                    child.set_value(shown.get(run.start..run.end()).unwrap_or(""));
                    child.set_character_lengths(run.lengths.clone());
                    child.set_word_starts(run.words.clone());
                    child.set_text_direction(if run.rtl { TextDirection::RightToLeft } else { TextDirection::LeftToRight });
                    if run.continues {
                        child.set_next_on_line(ids[i + 1]);
                    }
                    if i > 0 && runs[i - 1].continues {
                        child.set_previous_on_line(ids[i - 1]);
                    }
                    if let Some(painted) = painted.map(|p| &p[index]) {
                        let from = painted.rect;
                        let placed = run.positions.len() == run.lengths.len();
                        let [x, y, w, h] = if placed { run.rect } else { [0.0, 0.0, from[2], from[3]] };
                        let [x, y, w, h] = painted.to_surface([from[0] + at[0] + x, from[1] + at[1] + y, w, h]);
                        child.set_bounds(Rect::new(x as f64, y as f64, (x + w) as f64, (y + h) as f64));
                        // A point across, on the surface.
                        let across = painted.to_surface([0.0, 0.0, 1.0, 0.0])[2];
                        let along = |v: &[f32]| v.iter().map(|v| v * across).collect::<Vec<f32>>();
                        if placed {
                            child.set_character_positions(along(&run.positions));
                            child.set_character_widths(along(&run.widths));
                        }
                    }
                    out_node.push_child(ids[i]);
                    children.push((ids[i], child));
                }
                let position = |byte: usize| {
                    // The end of the text is the last run's end.
                    let i = runs.iter().position(|run| byte < run.end()).unwrap_or(runs.len() - 1);
                    TextPosition { node: ids[i], character_index: runs[i].character(byte) }
                };
                if let Some((anchor, focus_at)) = selection {
                    out_node.set_text_selection(TextSelection { anchor: position(anchor), focus: position(focus_at) });
                }
            }

            let parent_slot = slot[&outer.node];
            out[parent_slot].1.push_child(id);
            slot.insert(id, out.len());
            out.push((id, out_node));
            out.extend(children);
            around[index] = Around {
                node: id,
                name: name.or_else(|| text.map(str::to_string)),
                // Its text is its value: what it draws inside is not read
                // again.
                hidden: own_text,
                presentational: outer.presentational || (atomic && named),
                in_scroll: outer.in_scroll || node.scroll.is_some(),
            };
        }
        let heard = self.said;
        for said in ui.announcements().iter().filter(|said| said.number > heard) {
            let id = self.id(Key::Said(said.number));
            live_keys.push(Key::Said(said.number));
            let mut node = Node::new(Kind::Label);
            node.set_value(said.text.clone());
            node.set_live(if said.urgent { Live::Assertive } else { Live::Polite });
            out[0].1.push_child(id);
            out.push((id, node));
        }
        // The next tree is without them.
        self.said = ui.announcements().last().map_or(self.said, |said| said.number);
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

/// The tree as AccessKit's macOS adapter takes it, which `a11y::macos`
/// sends in place of the bridge's own:
///
/// * AccessKit gives `Role::Heading` the role `Heading`, which is not an
///   accessibility role (`AXHeading` is), and leaves its level to the
///   platform. A heading becomes `Role::DocSubtitle` (which AccessKit maps
///   to `AXHeading`), with its level as its value, as WebKit exposes one
///   before macOS 26.
///
/// The node keeps its level; only the role and the value change.
pub fn for_macos(mut update: TreeUpdate) -> TreeUpdate {
    for (_, node) in &mut update.nodes {
        if node.role() != Kind::Heading {
            continue;
        }
        node.set_role(Kind::DocSubtitle);
        if let Some(level) = node.level()
            && node.value().is_none()
            && node.numeric_value().is_none()
        {
            node.set_numeric_value(level as f64);
        }
    }
    update
}

/// The nodes in the order they were written, each before what is in it. A
/// `z` only says what is drawn over what.
fn as_written(nodes: &[crate::ui::Node]) -> Vec<usize> {
    let siblings = |from: usize, end: usize| {
        let next = move |&at: &usize| Some(nodes[at].end).filter(|&at| at < end);
        std::iter::successors(Some(from).filter(|&at| at < end), next).collect::<Vec<_>>()
    };
    let mut order = Vec::with_capacity(nodes.len());
    let mut waiting = siblings(0, nodes.len());
    waiting.reverse();
    while let Some(index) = waiting.pop() {
        order.push(index);
        let mut inside = siblings(index + 1, nodes[index].end);
        inside.sort_by_key(|&at| nodes[at].written);
        waiting.extend(inside.into_iter().rev());
    }
    order
}

/// The words inside an element, joined: the name of a control that has no
/// label of its own.
fn words_inside(ui: &Ui, index: usize) -> Option<String> {
    let node = &ui.nodes[index];
    let words: Vec<&str> = (index + 1..node.end)
        .filter(|&i| !ui.out_of_reach(i) && !ui.nodes[i].a11y.as_deref().is_some_and(|e| e.decorative))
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
        Some(Role::Heading) => Kind::Heading,
        Some(Role::Slider) => Kind::Slider,
        None if node.a11y.as_deref().is_some_and(|e| e.adjust.is_some()) => Kind::Slider,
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
    /// One AccessKit request on the element at `path` (or one of its text
    /// runs). `selection` is the anchor and focus a selection asked for, as
    /// bytes of the text as shown. True if it did something.
    pub(crate) fn a11y_act(&mut self, path: &str, action: Action, data: Option<&ActionData>, selection: Option<(usize, usize)>) -> bool {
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
            Action::Increment | Action::Decrement => {
                let Some(handler) = node.a11y_adjust() else { return false };
                let adjust = if action == Action::Increment { Adjust::Increment } else { Adjust::Decrement };
                self.queue.push(Queued::Adjust(handler, adjust, false));
                true
            }
            Action::CustomAction => {
                let Some(ActionData::CustomAction(id)) = data else { return false };
                let found = node.a11y.as_deref().and_then(|e| e.actions.get(usize::try_from(*id).ok()?));
                let Some((_, handler)) = found.filter(|_| !node.a11y_disabled()) else { return false };
                self.queue.push(Queued::Press(handler.clone()));
                true
            }
            Action::ShowContextMenu => self.a11y_menu(index),
            Action::SetValue if node.field.is_none() => {
                let range = node.a11y.as_deref().and_then(|e| e.range);
                let (Some(handler), Some((_, min, max))) = (node.a11y_adjust(), range) else { return false };
                let Some(ActionData::NumericValue(value)) = data else { return false };
                if !value.is_finite() {
                    return false;
                }
                self.queue.push(Queued::Adjust(handler, Adjust::To(value.clamp(min, max)), false));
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
                let Some((anchor, focus)) = selection else { return false };
                let Some(editor) = self.editors.get(path) else { return false };
                let (anchor, focus) = (editor.a11y_value_byte(anchor), editor.a11y_value_byte(focus));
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
