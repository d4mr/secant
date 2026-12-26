//! Keyboard focus and key dispatch.
//!
//! Focus is a path, like hover. Tab order is tree order. A `.focus_scope()`
//! traps Tab; the topmost one on screen is the active trap. A key press
//! goes, in order, to:
//!
//! 1. `.on_key(..)` handlers from the focused element up to the root;
//! 2. the focused field's editing commands;
//! 3. `.shortcut(..)`s from the focused element up to the root (with
//!    nothing focused: from the active trap, or the root);
//! 4. Tab traversal, and Enter or Space on a focused pressable;
//!
//! and back to the host if none of them wanted it.

use crate::input::{Handled, Key, KeyPress, Modifiers};
use crate::store::Act;
use crate::ui::{Queued, Ui};

/// Whether a key moves, selects, deletes or edits in a text field.
fn edits_text(press: &KeyPress) -> bool {
    let m = press.modifiers;
    match press.key.folded() {
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End | Key::Backspace | Key::Delete | Key::Enter => true,
        Key::Char(c) if m.cmd && !m.ctrl && !m.alt => matches!(c, 'a' | 'c' | 'x' | 'v' | 'z'),
        Key::Char(c) if m.ctrl && !m.cmd && !m.alt => "aebfpndhky".contains(c),
        Key::Char(_) => !m.cmd && !m.ctrl,
        _ => false,
    }
}

impl Ui {
    /// Whether `inner` is `outer` or inside it.
    fn within(&self, inner: usize, outer: usize) -> bool {
        inner >= outer && inner < self.nodes[outer].end
    }

    pub(crate) fn focused_index(&self) -> Option<usize> {
        self.focused.as_deref().and_then(|path| self.index_of(path))
    }

    /// The focus trap Tab is confined to, if any: the topmost (last) trap
    /// that is not inside another, or the innermost one inside it that
    /// holds the focus.
    fn active_trap(&self) -> Option<usize> {
        let mut top: Option<usize> = None;
        for (index, node) in self.nodes.iter().enumerate() {
            if node.focus_scope {
                let nested = self.nodes.iter().enumerate().any(|(other, scope)| {
                    scope.focus_scope && other != index && self.within(index, other)
                });
                if !nested {
                    top = Some(index);
                }
            }
        }
        let top = top?;
        let focused = self.focused_index().filter(|&focused| self.within(focused, top));
        let Some(focused) = focused else { return Some(top) };
        let mut at = Some(focused);
        while let Some(index) = at {
            if self.nodes[index].focus_scope {
                return Some(index);
            }
            at = self.nodes[index].parent;
        }
        Some(top)
    }

    /// The elements a key press bubbles through, innermost first.
    fn key_chain(&self) -> Vec<usize> {
        let start = self.focused_index().or_else(|| self.active_trap()).or((!self.nodes.is_empty()).then_some(0));
        let mut chain = Vec::new();
        let mut at = start;
        while let Some(index) = at {
            chain.push(index);
            at = self.nodes[index].parent;
        }
        chain
    }

    /// A key going up: `.on_key_up(..)` handlers from the focused element
    /// up to the root, until one handles it.
    pub(crate) fn key_up(&mut self, press: KeyPress) -> Handled {
        self.run_handlers();
        for index in self.key_chain() {
            let Some(handler) = self.nodes[index].on_key_up.clone() else { continue };
            let mut act = Act { store: &mut self.store };
            if handler(&mut act, press).yes() {
                return Handled::Yes;
            }
        }
        Handled::No
    }

    pub(crate) fn key_down(&mut self, press: KeyPress) -> Handled {
        // Pointer handlers queued before this key must see the state first.
        self.run_handlers();
        let chain = self.key_chain();
        if self.heard_key(&chain, press) {
            return Handled::Yes;
        }
        // A field's editing keys come before shortcuts declared around it,
        // but a shortcut declared on the field itself is the app taking that
        // key back (Up and Down to move through a list of results).
        let own = chain.first().filter(|&&i| self.nodes[i].field.is_some());
        let claimed = own.is_some_and(|&i| self.nodes[i].shortcuts.iter().any(|(chord, _, _)| chord.matches(&press)));
        if !claimed && let Some(handled) = self.field_key(press) {
            return handled;
        }
        if let Some(handled) = self.run_shortcut(&chain, &press) {
            return handled;
        }
        if let Some(handler) = self.focused_index().and_then(|i| self.nodes[i].a11y_adjust())
            && press.modifiers == Modifiers::NONE
        {
            let adjust = match press.key {
                Key::Right | Key::Up => Some(crate::el::Adjust::Increment),
                Key::Left | Key::Down => Some(crate::el::Adjust::Decrement),
                _ => None,
            };
            if let Some(adjust) = adjust {
                self.queue.push(Queued::Adjust(handler, adjust, true));
                return Handled::Yes;
            }
        }
        if let Some(handled) = self.page_key(press) {
            return handled;
        }
        let m = press.modifiers;
        if press.key == Key::Tab && !m.cmd && !m.ctrl && !m.alt {
            return if self.traverse(m.shift) { Handled::Yes } else { Handled::No };
        }
        let activates = matches!(press.key.folded(), Key::Enter | Key::Char(' ')) && m == Modifiers::NONE;
        if activates {
            let focused = self.focused_index().filter(|&i| self.nodes[i].field.is_none());
            if let Some(handler) = focused.and_then(|i| self.nodes[i].on_press.clone()) {
                if !press.repeat {
                    self.queue.push(Queued::KeyPress(handler));
                }
                return Handled::Yes;
            }
        }
        Handled::No
    }

    /// Offer a key to the app before the platform's own text system has it,
    /// with a field focused: `.on_key(..)` handlers, Escape for what can be
    /// dismissed, and shortcuts, but none of the field's own editing. What
    /// comes back [`Handled::No`] is the platform's: it moves the caret,
    /// repeats and pastes without asking the person, and edits through
    /// [`Input::Commit`](crate::Input::Commit) and the queries for UTF-16
    /// ranges. As everywhere, a key that edits text comes before a shortcut
    /// around the field, and after one on the field itself.
    pub fn offer_key(&mut self, press: KeyPress) -> Handled {
        self.run_handlers();
        let chain = self.key_chain();
        if self.heard_key(&chain, press) {
            return Handled::Yes;
        }
        let field = self.focused_index().is_some_and(|index| self.nodes[index].field.is_some());
        let reach = if field && edits_text(&press) { 1 } else { chain.len() };
        self.run_shortcut(&chain[..reach.min(chain.len())], &press).unwrap_or(Handled::No)
    }

    /// `.on_key(..)` handlers, and Escape on the topmost element that can be
    /// dismissed.
    fn heard_key(&mut self, chain: &[usize], press: KeyPress) -> bool {
        for &index in chain {
            let Some(handler) = self.nodes[index].on_key.clone() else { continue };
            let mut act = Act { store: &mut self.store };
            if handler(&mut act, press).yes() {
                return true;
            }
        }
        if press.key != Key::Escape || press.modifiers != Modifiers::NONE {
            return false;
        }
        let dismiss = self.nodes.iter().rev().find_map(|node| node.pointer.dismiss.clone());
        let Some(handler) = dismiss else { return false };
        self.queue.push(Queued::Press(handler));
        true
    }

    /// The first shortcut along `chain` for this key.
    fn run_shortcut(&mut self, chain: &[usize], press: &KeyPress) -> Option<Handled> {
        let found = chain.iter().find_map(|&index| self.nodes[index].shortcuts.iter().find(|(chord, _, _)| chord.matches(press)));
        let (handler, through) = found.map(|(_, handler, through)| (handler.clone(), *through))?;
        handler(&mut Act { store: &mut self.store });
        Some(if through { Handled::No } else { Handled::Yes })
    }

    /// Focus the first Tab stop, as Tab from nothing would (inside the
    /// open focus trap, if there is one): a host handing the UI the
    /// keyboard. Focus shows, and a field's whole text is selected. False,
    /// and focus unchanged, when there is no stop.
    pub fn focus_first(&mut self) -> bool {
        let range = match self.active_trap() {
            Some(trap) => trap..self.nodes[trap].end,
            None => 0..self.nodes.len(),
        };
        let Some(first) = range.into_iter().find(|&index| self.nodes[index].focusable && !self.nodes[index].off_walk) else {
            return false;
        };
        self.set_focus(Some(first), true, true);
        self.scroll_into_view(first);
        true
    }

    /// Let go of keyboard focus, from outside any handler: a host taking
    /// the keyboard back (Escape out of the chrome). Keys then bubble from
    /// the root, and those nothing there wants are the host's.
    pub fn blur(&mut self) {
        self.set_focus(None, false, false);
    }

    /// Focus the element at a key path ([`Ui::focused_path`],
    /// [`Fillable`](crate::Fillable)). False if nothing there takes focus.
    pub fn focus_path(&mut self, path: &str) -> bool {
        let Some(index) = self.index_of(path).filter(|&index| self.nodes[index].takes_focus()) else { return false };
        self.set_focus(Some(index), true, false);
        self.scroll_into_view(index);
        true
    }

    /// Whether an element holds keyboard focus.
    pub fn has_focus(&self) -> bool {
        self.focused_index().is_some()
    }

    /// The key of the element holding keyboard focus; `None` when nothing
    /// does or it has no key of its own.
    pub fn focused_key(&self) -> Option<&str> {
        let index = self.focused_index()?;
        let last = self.nodes[index].path.rsplit('/').next()?;
        (!last.starts_with('#')).then_some(last)
    }

    /// The full key path of the element holding keyboard focus: an identity
    /// a host can compare to tell that focus moved, where two elements in
    /// different parts may share a [`focused_key`](Ui::focused_key).
    pub fn focused_path(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    /// Move focus to the next (or previous) focusable element in tree order,
    /// within the active trap, wrapping around. False if there is none.
    fn traverse(&mut self, back: bool) -> bool {
        let range = match self.active_trap() {
            Some(trap) => trap..self.nodes[trap].end,
            None => 0..self.nodes.len(),
        };
        let order: Vec<usize> = range.filter(|&index| self.nodes[index].focusable && !self.nodes[index].off_walk && !self.out_of_reach(index)).collect();
        if order.is_empty() {
            return false;
        }
        let focused = self.focused_index();
        let at = focused.and_then(|focused| order.iter().position(|&index| index == focused));
        // Focus Tab passes by (a row a press focused) goes on from where it
        // sits in tree order.
        let after = focused.filter(|_| at.is_none()).map(|focused| order.partition_point(|&index| index <= focused));
        let next = match (at, after, back) {
            (Some(at), _, false) => order[(at + 1) % order.len()],
            (Some(at), _, true) => order[(at + order.len() - 1) % order.len()],
            (None, Some(after), false) => order[after % order.len()],
            (None, Some(after), true) => order[(after + order.len() - 1) % order.len()],
            (None, None, false) => order[0],
            (None, None, true) => order[order.len() - 1],
        };
        self.set_focus(Some(next), true, true);
        self.scroll_into_view(next);
        true
    }

    /// Focus the next field (or the one before), as a software keyboard's
    /// Next key does: past anything that is not a field and those nobody can
    /// type in, within the active trap. Its text is not selected. False, and
    /// focus unchanged, after the last one.
    pub fn focus_next_field(&mut self, back: bool) -> bool {
        let range = match self.active_trap() {
            Some(trap) => trap..self.nodes[trap].end,
            None => 0..self.nodes.len(),
        };
        let at = self.focused_index();
        let field = |index: &usize| {
            let node = &self.nodes[*index];
            node.focusable && node.field.as_ref().is_some_and(|field| !field.options.read_only) && !self.out_of_reach(*index)
        };
        let next = if back {
            range.rev().filter(|&index| at.is_none_or(|at| index < at)).find(field)
        } else {
            range.into_iter().filter(|&index| at.is_none_or(|at| index > at)).find(field)
        };
        let Some(next) = next else { return false };
        self.set_focus(Some(next), true, false);
        self.scroll_into_view(next);
        true
    }

    /// Before a build: Tab's order around the focused element, if it is in a
    /// box that keeps focus inside. The build may take the element away.
    pub(crate) fn remember_stops(&mut self) {
        self.stops.clear();
        let mut at = self.focused_index();
        let mut outer = None;
        while let Some(index) = at {
            if self.nodes[index].keeps_focus_inside {
                outer = Some(index);
            }
            at = self.nodes[index].parent;
        }
        if let Some(outer) = outer {
            let inside = &self.nodes[outer..self.nodes[outer].end];
            self.stops.extend(inside.iter().filter(|node| node.takes_focus()).map(|node| node.path.clone()));
        }
    }

    /// The Tab stop inside `within` that came next after `gone` before it
    /// left, or else the nearest before it. Not a field, unless focus shows.
    pub(crate) fn stop_beside(&self, gone: &str, within: usize) -> Option<usize> {
        let at = self.stops.iter().position(|path| path == gone)?;
        // A row that moved up may have another path; its control's key is the same.
        let name = |path: &str| path.rsplit('/').next().filter(|name| !name.starts_with('#')).map(str::to_string);
        let same = |now: &str, before: &str| now == before || (name(now).is_some() && name(now) == name(before));
        let here = |path: &String| {
            let inside = within..self.nodes[within].end;
            inside.into_iter().find(|&index| {
                let node = &self.nodes[index];
                same(&node.path, path) && node.takes_focus() && (self.focus_visible || node.field.is_none())
            })
        };
        self.stops[at + 1..].iter().find_map(here).or_else(|| self.stops[..at].iter().rev().find_map(here))
    }

    /// Tell subtrees focus left or entered: `on_focus_leave` and
    /// `on_focus_change(false)` innermost first, then `on_focus_change(true)`
    /// outermost first. `old` may have left the tree already: then the
    /// elements around it are the ones whose paths contain it.
    fn focus_moved(&mut self, old: Option<String>, new: Option<usize>) {
        let old_index = old.as_deref().and_then(|path| self.index_of(path));
        let within = |nodes: &[crate::ui::Node], i: usize, j: usize| j >= i && j < nodes[i].end;
        let held_old = |nodes: &[crate::ui::Node], i: usize| match (old_index, old.as_deref()) {
            (Some(o), _) => within(nodes, i, o),
            (None, Some(path)) => path.strip_prefix(nodes[i].path.as_str()).is_some_and(|rest| rest.starts_with('/')),
            (None, None) => false,
        };
        let mut left = Vec::new();
        let mut entered = Vec::new();
        for i in 0..self.nodes.len() {
            let was = held_old(&self.nodes, i);
            let is = new.is_some_and(|n| within(&self.nodes, i, n));
            if was && !is {
                left.push(i);
            } else if is && !was {
                entered.push(i);
            }
        }
        for &i in left.iter().rev() {
            if let Some(handler) = self.nodes[i].pointer.focus_leave.clone() {
                self.queue.push(crate::ui::Queued::Press(handler));
            }
            if let Some(handler) = self.nodes[i].pointer.focus_change.clone() {
                self.queue.push(crate::ui::Queued::Hover(handler, false));
            }
        }
        for i in entered {
            if let Some(handler) = self.nodes[i].pointer.focus_change.clone() {
                self.queue.push(crate::ui::Queued::Hover(handler, true));
            }
        }
    }

    /// Focus is in `scope` now: views that read it with `cx.focused()` build
    /// again, those whose answer is another.
    pub(crate) fn set_focus_scope(&mut self, scope: Option<String>) {
        let moved = crate::store::focus_moved(self.store.focus_scope.as_deref(), scope.as_deref());
        self.store.focus_scope = scope;
        self.store.dirty = true;
        self.store.changed.extend(moved);
    }

    /// Change focus. `visible` shows the focus ring on elements that are not
    /// fields (keyboard and programmatic focus do, pointer focus does not);
    /// `select_all` selects a field's whole text.
    pub(crate) fn set_focus(&mut self, index: Option<usize>, visible: bool, select_all: bool) {
        let path = index.map(|index| self.nodes[index].path.clone());
        if path != self.focused {
            if let Some(old) = self.focused.clone() {
                self.finish_composing(&old);
            }
            self.focus_moved(self.focused.clone(), index);
            self.focused = path.clone();
            self.set_focus_scope(index.map(|index| self.nodes[index].scope.to_string()));
        }
        self.focus_visible = visible && path.is_some();
        self.store.focus_visible = self.focus_visible;
        if let Some(path) = path {
            if select_all {
                self.select_all_in(&path);
            }
            if let Some(editor) = self.editors.get_mut(&path) {
                editor.blink = 0.0;
            }
        }
    }

    /// A pointer press focuses the nearest focusable element at or around
    /// what it lands on, and takes focus away from everything else.
    pub(crate) fn press_focus(&mut self, x: f32, y: f32, primary: bool) {
        let mut at = self.hit(x, y, |_, _| true);
        if at.is_none() && self.nodes.iter().any(|node| node.modal) {
            // A press a modal layer blocks does not take focus out of it.
            return;
        }
        while let Some(index) = at {
            if self.nodes[index].press_keeps_focus {
                // A push button's press: focus stays where it was.
                return;
            }
            if self.nodes[index].focusable {
                break;
            }
            at = self.nodes[index].parent;
        }
        if !primary && at.is_none() {
            // A secondary press on nothing focusable leaves focus be.
            return;
        }
        let before = self.focused.clone();
        self.set_focus(at, false, false);
        if let Some(index) = at.filter(|&index| primary && self.nodes[index].field.is_some()) {
            let arrived = before.as_deref() != Some(self.nodes[index].path.as_str());
            if arrived && self.nodes[index].field.as_ref().is_some_and(|field| field.options.select_on_focus) {
                let path = self.nodes[index].path.clone();
                self.select_all_in(&path);
            } else {
                self.field_press(index, x, y);
            }
        }
    }
}
