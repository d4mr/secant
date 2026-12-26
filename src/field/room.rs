//! Room for the software keyboard: the field being typed in is never under
//! it.
//!
//! The scroll containers around the focused field get as much room at their
//! end as the keyboard covers of them, so that what is last can still be
//! scrolled into view, and scroll by what it takes to keep the caret above
//! it: with the keyboard while it rises, and by a spring when the caret
//! moves later. A finger that scrolls the field away is left alone.

use crate::scroll::Axis;
use crate::ui::Ui;

/// Left between the caret's line and the keyboard, so that the field's edge
/// shows too.
const MARGIN: f32 = 14.0;

/// What the containers last made room for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Roomed {
    keyboard: f32,
    /// The caret's line, from the top of the field.
    line: (f32, f32),
}

impl Ui {
    /// Each frame, before scrolling.
    pub(crate) fn make_room(&mut self) {
        let keyboard = self.store.device.keyboard;
        let field = self.focused_field_rect().filter(|_| keyboard > 0.0);
        let containers = field.map(|_| self.containers_around_focus()).unwrap_or_default();
        let bottom = self.size.1 - keyboard;
        for (path, scroller) in &mut self.scrolls {
            // Of the ones around one another the outermost makes the room.
            let room = match containers.last().filter(|(outer, _)| outer == path) {
                Some((_, end)) => (end - bottom).max(0.0),
                None => 0.0,
            };
            if scroller.room != room {
                scroller.make_room(room);
            }
        }
        let Some(field) = field else {
            self.roomed = None;
            return;
        };
        let caret = self.focused_field_selection_utf16().and_then(|(at, len)| self.focused_field_caret_utf16(at + len));
        let Some(caret) = caret else { return };
        let line = (caret[1] - field[1], caret[3]);
        let path = self.focused.clone();
        let (before, was) = (self.roomed.take(), self.roomed_for.take());
        let now = Roomed { keyboard, line };
        self.roomed = Some(now);
        let same = was == path;
        self.roomed_for = path;
        if before == Some(now) && same {
            return;
        }
        // The caret's line, or the whole field if there is room for it.
        let mut below = (caret[1] + caret[3] + MARGIN).max((field[1] + field[3]).min(caret[1] + caret[3] + 3.0 * MARGIN));
        let rising = before.is_none_or(|before| before.keyboard != keyboard);
        for (path, end) in containers {
            let Some(scroller) = self.scrolls.get_mut(&path) else { continue };
            let hidden = below - bottom.min(end);
            if hidden > 0.0 {
                let moved = scroller.reveal(hidden, rising);
                below -= moved;
                self.animating = true;
            }
        }
    }

    /// The containers around the focused field that scroll up and down,
    /// innermost first, and where their view ends on the surface.
    fn containers_around_focus(&self) -> Vec<(String, f32)> {
        let mut out = Vec::new();
        let mut at = self.focused_index().and_then(|index| self.nodes[index].parent);
        while let Some(index) = at {
            let node = &self.nodes[index];
            if node.scroll == Some(Axis::Y)
                && let Some(painted) = self.painted.get(index)
            {
                let [_, y, _, h] = painted.on_screen();
                out.push((node.path.clone(), y + h));
            }
            if node.layer.is_some() {
                break;
            }
            at = node.parent;
        }
        out
    }
}
