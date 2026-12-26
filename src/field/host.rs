//! The focused field as a platform's text system sees it: positions in
//! UTF-16 units, boxes on the surface, edits by range. What `UITextInput`
//! asks for beyond `NSTextInputClient`.
//!
//! Like the queries in `field.rs`, everything counts in the text *as
//! shown*: any composition in place, and a `.secure()` field's bullets.

use super::{CARET, content_rect, utf16_range};
use crate::device::TextTraits;
use crate::macos_input::{bytes_to_utf16, utf16_to_bytes};
use crate::theme::Theme;
use crate::ui::Ui;

impl Ui {
    /// The text area of the focused field in layout space, and its node.
    fn focused_area(&self) -> Option<(usize, [f32; 4])> {
        let index = self.index_of(self.focused.as_ref()?)?;
        let painted = self.painted.get(index)?;
        Some((index, content_rect(painted.rect, self.nodes[index].padding)))
    }

    /// The focused field's length in UTF-16 units. `None` with no field
    /// focused, as for every query here.
    pub fn focused_field_len_utf16(&self) -> Option<usize> {
        Some(self.focused_document()?.editor.raw_text().encode_utf16().count())
    }

    /// The box the focused field shows its text in, on the surface (inside
    /// its padding). Text scrolled out of it is clipped.
    pub fn focused_field_text_rect(&self) -> Option<[f32; 4]> {
        self.focused_document()?;
        let (index, area) = self.focused_area()?;
        Some(self.painted[index].to_surface(area))
    }

    /// The focused field's whole box on the surface, padding included.
    pub fn focused_field_rect(&self) -> Option<[f32; 4]> {
        self.focused_document()?;
        Some(self.painted[self.focused_area()?.0].on_screen())
    }

    /// Whether the topmost thing at this point is the focused field, and
    /// not a menu or a button over it.
    pub fn focused_field_at(&self, x: f32, y: f32) -> bool {
        self.focused_document().is_some() && self.hit(x, y, |_, _| true).is_some_and(|i| Some(&self.nodes[i].path) == self.focused.as_ref())
    }

    /// A number that differs whenever the focused field's text differs from
    /// what it was: a host compares it, with the selection, to tell an input
    /// method about changes that did not come from it.
    pub fn focused_field_revision(&self) -> Option<u64> {
        Some(self.focused_document()?.revision)
    }

    /// How a software keyboard should treat the focused field.
    pub fn focused_field_traits(&self) -> Option<TextTraits> {
        self.focused_document()?;
        self.field_traits(self.index_of(self.focused.as_ref()?)?)
    }

    pub(super) fn field_traits(&self, index: usize) -> Option<TextTraits> {
        let field = self.nodes[index].field.as_ref()?;
        let options = field.options;
        Some(TextTraits { secure: options.secure, multiline: field.multiline, read_only: options.read_only, ..options.traits })
    }

    /// The theme the focused field is painted in: its own scope's
    /// ([`El::theme`](crate::El::theme)), or the `Ui`'s. The system's
    /// keyboard and caret follow it.
    pub fn focused_field_theme(&self) -> &Theme {
        let mut at = self.focused.as_ref().and_then(|path| self.index_of(path));
        while let Some(index) = at {
            let node = &self.nodes[index];
            if let Some(theme) = &node.theme {
                return theme;
            }
            at = node.parent;
        }
        self.theme()
    }

    /// The point size and weight of the focused field's text, for a
    /// host that shows its own copy of it (a loupe, a dictation preview).
    pub fn focused_field_font(&self) -> Option<(f32, f32)> {
        let style = self.focused_document()?.style;
        Some((style.size, style.weight))
    }

    /// Where the caret stands before the character at `offset`, on the
    /// surface. An offset past the end is the end.
    pub fn focused_field_caret_utf16(&self, offset: usize) -> Option<[f32; 4]> {
        self.focused_field_caret_beside_utf16(offset, false)
    }

    /// The same, and with `upstream` after the character before it: at the
    /// end of a line that wraps there, or at that character's own end where
    /// the direction of the text changes.
    pub fn focused_field_caret_beside_utf16(&self, offset: usize, upstream: bool) -> Option<[f32; 4]> {
        let editor = self.focused_document()?;
        let (index, area) = self.focused_area()?;
        let text = editor.editor.raw_text();
        let byte = utf16_to_bytes(text, offset, 0).map_or(text.len(), |(at, _)| at);
        let layout = editor.editor.try_layout()?;
        // After the last character of a line the caret belongs to that line,
        // not to the start of the next: except after a line break.
        let upstream = upstream || (byte == text.len() && !text.ends_with('\n'));
        let affinity = if upstream { parley::Affinity::Upstream } else { parley::Affinity::Downstream };
        let caret = super::rect(parley::Cursor::from_byte_index(layout, byte, affinity).geometry(layout, CARET));
        if text.is_empty() && editor.reads_rtl() {
            let at = [area[0] + area[2] - CARET, area[1] - editor.scroll[1] + caret[1], CARET, caret[3]];
            return Some(self.painted[index].to_surface(at));
        }
        let at = [area[0] - editor.scroll[0] + caret[0], area[1] - editor.scroll[1] + caret[1], caret[2].max(CARET), caret[3]];
        Some(self.painted[index].to_surface(at))
    }

    /// The boxes the characters in a range cover, one or more a line, on
    /// the surface. Empty for a range that is not in the text.
    pub fn focused_field_rects_utf16(&self, location: usize, length: usize) -> Vec<[f32; 4]> {
        let mut rects = Vec::new();
        if let Some(editor) = self.focused_document()
            && let Some((index, area)) = self.focused_area()
            && let Some((start, end)) = utf16_to_bytes(editor.editor.raw_text(), location, length)
            && start < end
            && let Some(layout) = editor.editor.try_layout()
        {
            let selection = parley::Selection::new(
                parley::Cursor::from_byte_index(layout, start, parley::Affinity::Downstream),
                parley::Cursor::from_byte_index(layout, end, parley::Affinity::Upstream),
            );
            let painted = &self.painted[index];
            selection.geometry_with(layout, |b, _| {
                let r = super::rect(b);
                rects.push(painted.to_surface([area[0] - editor.scroll[0] + r[0], area[1] - editor.scroll[1] + r[1], r[2], r[3]]));
            });
        }
        rects
    }

    /// The offset of the caret position nearest a point on the surface.
    pub fn focused_field_offset_at(&self, x: f32, y: f32) -> Option<usize> {
        Some(self.focused_field_place_at(x, y)?.0)
    }

    /// The same, and whether the caret belongs to the character before it:
    /// the point is past the end of a line that wraps.
    pub fn focused_field_place_at(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let editor = self.focused_document()?;
        let (index, area) = self.focused_area()?;
        let [x, y] = self.painted[index].local(x, y);
        let (lx, ly) = editor.local(area, x, y);
        let layout = editor.editor.try_layout()?;
        let text = editor.editor.raw_text();
        let caret = parley::Cursor::from_point(layout, lx, ly);
        let byte = caret.index().min(text.len());
        Some((bytes_to_utf16(text, byte), caret.affinity() == parley::Affinity::Upstream))
    }

    /// The character under a point on the surface, `(location, length)`.
    /// `None` beside the text.
    pub fn focused_field_character_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let editor = self.focused_document()?;
        let (index, area) = self.focused_area()?;
        let [x, y] = self.painted[index].local(x, y);
        let (lx, ly) = editor.local(area, x, y);
        let (cluster, _) = parley::Cluster::from_point_exact(editor.editor.try_layout()?, lx, ly)?;
        let range = cluster.text_range();
        Some(utf16_range(editor.editor.raw_text(), range.start, range.end))
    }

    /// One character to the left or right of a caret as the text is seen,
    /// which in a word that reads from the right is not the way it counts.
    /// `None` at that end of the text.
    pub fn focused_field_step_utf16(&self, offset: usize, upstream: bool, right: bool) -> Option<(usize, bool)> {
        let editor = self.focused_document()?;
        let text = editor.editor.raw_text();
        let layout = editor.editor.try_layout()?;
        let (byte, _) = utf16_to_bytes(text, offset, 0)?;
        let affinity = if upstream { parley::Affinity::Upstream } else { parley::Affinity::Downstream };
        let from = parley::Cursor::from_byte_index(layout, byte, affinity);
        let to = if right { from.next_visual(layout) } else { from.previous_visual(layout) };
        (to != from).then(|| (bytes_to_utf16(text, to.index().min(text.len())), to.affinity() == parley::Affinity::Upstream))
    }

    /// The line around a caret as it wraps, `(location, length)`, without
    /// its line break.
    pub fn focused_field_line_utf16(&self, offset: usize, upstream: bool) -> Option<(usize, usize)> {
        let editor = self.focused_document()?;
        let text = editor.editor.raw_text();
        let layout = editor.editor.try_layout()?;
        let (byte, _) = utf16_to_bytes(text, offset, 0)?;
        let mut last = None;
        for line in layout.lines() {
            let range = line.text_range();
            let end = range.start + text[range.clone()].trim_end_matches('\n').len();
            // The end of a line that wraps is the start of the next one, too.
            if (range.start <= byte && byte < range.end) || (byte == range.end && (upstream || byte == text.len())) {
                last = Some(utf16_range(text, range.start, end));
                if byte < range.end || upstream {
                    break;
                }
            }
        }
        last.or_else(|| text.is_empty().then_some((0, 0)))
    }

    /// Whether the text around the caret reads from right to left. An empty
    /// field reads the way the app does ([`crate::Preferences::right_to_left`]).
    pub fn focused_field_reads_rtl(&self) -> Option<bool> {
        Some(self.focused_document()?.reads_rtl())
    }

    /// Whether the caret belongs to the character before it, which tells the
    /// end of a line that wraps from the start of the next.
    pub fn focused_field_upstream(&self) -> Option<bool> {
        Some(self.focused_document()?.editor.raw_selection().focus().affinity() == parley::Affinity::Upstream)
    }

    /// [`focused_field_rects_utf16`](Ui::focused_field_rects_utf16) with what
    /// a platform needs to put a selection's handles at its ends: in mixed
    /// text those are not the first box and the last.
    pub fn focused_field_boxes_utf16(&self, location: usize, length: usize) -> Vec<SelectedBox> {
        let rects = self.focused_field_rects_utf16(location, length);
        let edges = || {
            let editor = self.focused_document()?;
            let (index, area) = self.focused_area()?;
            let layout = editor.editor.try_layout()?;
            let (start, end) = utf16_to_bytes(editor.editor.raw_text(), location, length)?;
            let edge = |byte: usize, last: bool| {
                let affinity = if last { parley::Affinity::Upstream } else { parley::Affinity::Downstream };
                let cluster = parley::Cluster::from_byte_index(layout, if last { byte.saturating_sub(1) } else { byte })?;
                // At the side of the character, whatever is beside it.
                let geometry = super::rect(parley::Cursor::from_byte_index(layout, byte, affinity).geometry(layout, 0.0));
                let x = cluster.visual_offset().map_or(geometry[0], |x| x + if last != cluster.is_rtl() { cluster.advance() } else { 0.0 });
                let at = self.painted[index].to_surface([area[0] - editor.scroll[0] + x, area[1] - editor.scroll[1] + geometry[1] + geometry[3] / 2.0, 0.0, 0.0]);
                Some((at[0], at[1], cluster.is_rtl()))
            };
            Some((edge(start, false)?, edge(end, true)?, layout.is_rtl()))
        };
        let Some((start, end, rtl)) = edges() else { return Vec::new() };
        // The box whose side the end of the selection is on.
        let at = |(x, y, rtl): (f32, f32, bool), last: bool| {
            let off = |r: &[f32; 4]| {
                let side = if last != rtl { r[0] + r[2] } else { r[0] };
                let line = if y >= r[1] && y <= r[1] + r[3] { 0.0 } else { 1e6 };
                (side - x).abs() + line
            };
            rects.iter().enumerate().min_by(|(_, a), (_, b)| off(a).total_cmp(&off(b))).map(|(i, _)| i)
        };
        let (first, last) = (at(start, false), at(end, true));
        rects
            .iter()
            .enumerate()
            .map(|(i, rect)| {
                let (starts, ends) = (first == Some(i), last == Some(i));
                SelectedBox { rect: *rect, rtl: if starts { start.2 } else if ends { end.2 } else { rtl }, starts, ends }
            })
            .collect()
    }

    /// The word around `offset`, as double-tapping it selects:
    /// `(location, length)`.
    pub fn focused_field_word_utf16(&self, offset: usize) -> Option<(usize, usize)> {
        let editor = self.focused_document()?;
        let caret = {
            let text = editor.editor.raw_text();
            utf16_to_bytes(text, offset, 0).map_or(text.len(), |(at, _)| at)
        };
        let layout = editor.editor.try_layout()?;
        let geometry = parley::Cursor::from_byte_index(layout, caret, parley::Affinity::Downstream).geometry(layout, 0.0);
        let (x, y) = (geometry.x0 as f32 + 0.5, ((geometry.y0 + geometry.y1) / 2.0) as f32);
        let range = parley::Selection::word_from_point(layout, x, y).text_range();
        Some(utf16_range(editor.editor.raw_text(), range.start, range.end))
    }

    /// Put `text` in place of a range: an autocorrection, a prediction, a
    /// dictated phrase swapped for a better one. The caret goes after it.
    /// A composition in progress is accepted first. False, changing
    /// nothing, for a read-only field or a range that is not in the text.
    pub fn focused_field_replace_utf16(&mut self, location: usize, length: usize, text: &str) -> bool {
        self.finish_focused_composition();
        let Some(editor) = self.focused_document() else { return false };
        if editor.read_only || !self.focused_field_select_utf16(location, length) {
            return false;
        }
        if text.is_empty() {
            if length > 0 {
                self.input(crate::Input::KeyDown { key: crate::Key::Backspace, modifiers: crate::Modifiers::NONE, repeat: false });
            }
            return true;
        }
        self.commit(text).yes()
    }

    /// Accept the composition as it stands (`unmarkText`). True if there
    /// was one.
    pub fn finish_focused_composition(&mut self) -> bool {
        if self.focused_document().is_none_or(|editor| !editor.editor.is_composing()) {
            return false;
        }
        let path = self.focused.clone().expect("a field has focus");
        self.finish_composing(&path);
        true
    }

    /// The text the focused field would copy: its selection, or `None`
    /// when nothing is selected or the field is `.secure()`.
    pub fn focused_field_selected_text(&self) -> Option<String> {
        let editor = self.focused_document()?;
        if editor.is_secure() {
            return None;
        }
        editor.editor.selected_text().filter(|text| !text.is_empty()).map(str::to_string)
    }
}

/// A box of a selection ([`Ui::focused_field_boxes_utf16`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectedBox {
    /// On the surface.
    pub rect: [f32; 4],
    /// The text in it reads from right to left.
    pub rtl: bool,
    /// The selection starts at its leading side.
    pub starts: bool,
    /// The selection ends at its trailing side.
    pub ends: bool,
}
