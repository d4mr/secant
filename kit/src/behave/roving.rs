//! One arrow-key walk through a row or column of items.
//!
//! Every kit part that moves a highlight or a selection with the arrows
//! (context menus, segmented controls, the space dots) asks [`Roving`] where
//! a key goes from where it is, and moves there by key, never by title: two
//! items with the same title are still two places to stop.

use secant::prelude::*;

/// Which arrows walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    /// Up and Down (a menu).
    Vertical,
    /// Left and Right (the space dots).
    Horizontal,
    /// Either pair (a segmented control: Left and Up go back).
    Both,
}

/// What an arrow does past the first or last item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// Round to the other end (a menu).
    Wrap,
    /// Stay put and take the key (a segmented control).
    Hold,
    /// Stay put and leave the key to whatever is around (the space dots).
    Leave,
}

/// Where a key goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rove {
    /// To the item at this index.
    To(usize),
    /// Nowhere, but the key is taken (an end that holds).
    Held,
    /// Not a walking key here: leave it.
    Not,
}

/// An arrow-key walk: which arrows, what the ends do, and whether Home and
/// End jump to them. Modified arrows are never a walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roving {
    pub walk: Walk,
    pub ends: Ends,
    pub home_end: bool,
}

impl Roving {
    /// A menu's: Up and Down, wrapping.
    pub const MENU: Roving = Roving { walk: Walk::Vertical, ends: Ends::Wrap, home_end: false };
    /// A segmented control's: any arrow, holding at the ends, Home and End.
    pub const SEGMENTED: Roving = Roving { walk: Walk::Both, ends: Ends::Hold, home_end: true };
    /// A tab strip's (the space dots): Left and Right, leaving the key at
    /// the ends.
    pub const TABS: Roving = Roving { walk: Walk::Horizontal, ends: Ends::Leave, home_end: false };

    /// Where `press` goes from item `at` of `count`.
    pub fn rove(&self, press: &KeyPress, at: usize, count: usize) -> Rove {
        if !press.modifiers.is_empty() || count == 0 {
            return Rove::Not;
        }
        let at = at.min(count - 1);
        let (vertical, horizontal) = match self.walk {
            Walk::Vertical => (true, false),
            Walk::Horizontal => (false, true),
            Walk::Both => (true, true),
        };
        let step: isize = match press.key {
            Key::Up if vertical => -1,
            Key::Down if vertical => 1,
            Key::Left if horizontal => -1,
            Key::Right if horizontal => 1,
            Key::Home if self.home_end => return if at == 0 { Rove::Held } else { Rove::To(0) },
            Key::End if self.home_end => return if at + 1 == count { Rove::Held } else { Rove::To(count - 1) },
            _ => return Rove::Not,
        };
        let to = at as isize + step;
        if (0..count as isize).contains(&to) {
            return Rove::To(to as usize);
        }
        match self.ends {
            Ends::Wrap => Rove::To(to.rem_euclid(count as isize) as usize),
            Ends::Hold => Rove::Held,
            Ends::Leave => Rove::Not,
        }
    }

    /// Answer `press` from item `at` of `count`: on a move, at once (the
    /// highlight left behind drops in the same frame) call `go` with where
    /// it lands.
    pub fn key(&self, act: &mut Act, press: &KeyPress, at: usize, count: usize, go: impl FnOnce(&mut Act, usize)) -> Handled {
        match self.rove(press, at, count) {
            Rove::To(to) => {
                act.at_once();
                go(act, to);
                Handled::Yes
            }
            Rove::Held => Handled::Yes,
            Rove::Not => Handled::No,
        }
    }

    /// [`Roving::key`] through items keyed `keys`, from the one keyed `me`:
    /// focus moves to the key it lands on, after `go` runs.
    pub fn focus(&self, act: &mut Act, press: &KeyPress, keys: &[String], me: &str, go: impl FnOnce(&mut Act, usize)) -> Handled {
        let at = keys.iter().position(|k| k == me).unwrap_or(0);
        self.key(act, press, at, keys.len(), |act, to| {
            go(act, to);
            act.focus_key(&keys[to]);
        })
    }
}
