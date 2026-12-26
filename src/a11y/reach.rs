//! What assistive technology does besides reading the list: the magic tap,
//! names shown large, a reader sent somewhere, and what a view forgot.

use super::words_inside;
use crate::el::Role;
use crate::input::Handled;
use crate::ui::{Queued, Ui};

/// A control's name to show large ([`Ui::large_content_at`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Large {
    pub title: String,
    /// Which control, for [`Ui::press_large`].
    pub path: String,
}

impl Ui {
    /// Do what the topmost [`El::on_magic_tap`](crate::El::on_magic_tap)
    /// says.
    pub fn magic_tap(&mut self) -> Handled {
        let floor = self.modal_floor();
        let found = (floor..self.nodes.len()).rev().filter(|&i| !self.out_of_reach(i)).find_map(|i| self.nodes[i].a11y.as_ref()?.magic_tap.clone());
        let Some(handler) = found else { return Handled::No };
        self.queue.push(Queued::Press(handler));
        Handled::Yes
    }

    /// The control at a point whose bar is
    /// [`large_content`](crate::El::large_content), by name. Not one that
    /// does something when it is held: it would never get to.
    pub fn large_content_at(&self, x: f32, y: f32) -> Option<Large> {
        let chain = self.chain_at(x, y);
        let bar = chain.iter().position(|&i| self.nodes[i].a11y.as_ref().is_some_and(|extra| extra.large))?;
        let held = |i: &usize| self.nodes[*i].pointer.gestures.iter().any(|g| matches!(g.kind, crate::gesture::Kind::LongPress(..)));
        if chain[..=bar].iter().any(held) {
            return None;
        }
        let control = chain[..=bar].iter().copied().find(|&i| self.nodes[i].on_press.is_some() || self.nodes[i].on_press_down.is_some())?;
        let title = self.a11y_name(control)?;
        Some(Large { title, path: self.nodes[control].path.clone() })
    }

    /// Whether anything asks for its name to be shown large.
    pub fn has_large_content(&self) -> bool {
        self.nodes.iter().any(|node| node.a11y.as_ref().is_some_and(|extra| extra.large))
    }

    /// Press the control whose name was shown large, as a tap would.
    pub fn press_large(&mut self, large: &Large) -> Handled {
        if self.a11y_act(&large.path, accesskit::Action::Click, None, None) { Handled::Yes } else { Handled::No }
    }

    /// Where a handler asked a screen reader's cursor to go
    /// ([`Act::read_from`](crate::Act::read_from)) since this was last
    /// asked: a path. [`Bridge::found`](super::Bridge::found) has its
    /// element.
    pub fn take_read_from(&mut self) -> Option<String> {
        let target = self.store.read_from.take()?;
        self.find_target(&target).map(|index| self.nodes[index].path.clone())
    }

    /// What an element is called: its label, or the words in it.
    fn a11y_name(&self, index: usize) -> Option<String> {
        let node = &self.nodes[index];
        let own = node.label.as_deref().or(node.a11y_text()).map(str::trim).filter(|name| !name.is_empty());
        own.map(str::to_string).or_else(|| words_inside(self, index))
    }

    /// The controls that say nothing of what they are, with what to do about
    /// each: a button that is only an icon, a field with neither a label nor
    /// a placeholder, a slider without a name. A host prints these while the
    /// app is developed.
    pub fn unnamed_controls(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let extra = node.a11y.as_deref();
            // Inside something that is left out altogether?
            let silent = extra.is_some_and(|e| e.decorative) || node.a11y_leaving() || self.out_of_reach(index);
            let hidden = silent || std::iter::successors(node.parent, |&p| self.nodes[p].parent).any(|p| self.nodes[p].a11y.as_deref().is_some_and(|e| e.decorative));
            if hidden {
                continue;
            }
            let named = self.a11y_name(index).is_some();
            let what = if let Some(field) = &node.field {
                if named || !field.placeholder.is_empty() {
                    continue;
                }
                "a field"
            } else if node.on_press.is_some() || node.on_press_down.is_some() {
                "a control"
            } else if extra.is_some_and(|e| e.adjust.is_some()) {
                "a slider"
            } else if node.a11y_role() == Some(Role::Image) {
                "a picture"
            } else {
                continue;
            };
            if !named {
                out.push(format!("`{}` is {what} without a name: a screen reader can only say what kind of thing it is. Give it `.label(\"..\")`, or `.decorative()` if something else says it.", node.path));
            }
        }
        out
    }

    fn modal_floor(&self) -> usize {
        self.nodes.iter().rposition(|node| node.modal).unwrap_or(0)
    }
}
