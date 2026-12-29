//! Text an input method has not settled: how its parts show, what becomes of
//! a suggestion nobody took, and what a phone's system does to a field.

use std::ops::Range;
use std::rc::Rc;

use super::spans::SpansOf;
use super::{EditKind, FieldEditor, rect};
use crate::macos_input::utf16_to_bytes;
use crate::text::{Span, TextSystem};
use crate::theme::Ink;
use crate::ui::Ui;

/// How a part of a composition shows
/// ([`Ui::compose_styled`](crate::Ui::compose_styled)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComposeStyle {
    /// Being typed: a thin line under it.
    #[default]
    Marked,
    /// The clause being converted: a heavier line.
    Chosen,
    /// What the keyboard thinks comes next, faint and with no line. It is
    /// not typed: it goes when anything but a commit ends the composition.
    Suggested,
}

/// A field's spans with those of a suggestion, kept while both are the same:
/// spans are asked again when their function is another one.
pub(super) struct Ghosted {
    of: Option<SpansOf>,
    range: Range<usize>,
    with: SpansOf,
}

impl FieldEditor {
    /// The suggested parts of the composition, in bytes of the raw text.
    fn suggested(&self) -> impl DoubleEndedIterator<Item = Range<usize>> {
        let start = self.editor.raw_compose().as_ref().map(|range| range.start);
        let parts = self.parts.iter().filter(|(range, style)| *style == ComposeStyle::Suggested && !range.is_empty());
        parts.filter_map(move |(range, _)| Some(start? + range.start..start? + range.end))
    }

    /// End the composition: what was typed stays, what was suggested goes.
    pub(super) fn settle(&mut self, ts: &mut TextSystem) {
        let Some(composed) = self.editor.raw_compose().clone() else { return };
        let mut kept = self.editor.raw_text()[composed.clone()].to_string();
        let mut dropped = false;
        for gone in self.suggested().collect::<Vec<_>>().into_iter().rev() {
            kept.replace_range(gone.start - composed.start..gone.end - composed.start, "");
            dropped = true;
        }
        self.parts.clear();
        let mut driver = self.driver(ts);
        if kept.is_empty() {
            driver.clear_compose();
            return;
        }
        if dropped {
            let end = kept.len();
            driver.set_compose(&kept, Some((end, end)));
        }
        driver.finish_compose();
    }

    /// The field's spans, and over them the ink of a suggestion.
    pub(super) fn dressing(&mut self, of: &Option<SpansOf>) -> Option<SpansOf> {
        let Some(range) = self.suggested().next() else {
            self.ghosted = None;
            return of.clone();
        };
        let same = |a: &Option<SpansOf>| match (a, of) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if let Some(had) = self.ghosted.as_ref().filter(|had| had.range == range && same(&had.of)) {
            return Some(had.with.clone());
        }
        let (inner, faint) = (of.clone(), range.clone());
        let with: SpansOf = Rc::new(move |text| {
            let mut spans = inner.as_ref().map(|of| of(text)).unwrap_or_default();
            spans.push(Span::new(faint.clone()).ink(Ink::Faint));
            spans
        });
        self.ghosted = Some(Ghosted { of: of.clone(), range, with: with.clone() });
        Some(with)
    }

    /// Where the lines under the composition go.
    pub(super) fn measure_composing(&mut self) {
        let composed = self.editor.raw_compose().clone();
        if composed.is_none() {
            self.parts.clear();
        }
        let mut lines = Vec::new();
        if let Some(composed) = composed
            && let Some(layout) = self.layout()
        {
            // What no part covers is marked.
            let mut pieces: Vec<(Range<usize>, ComposeStyle)> = Vec::new();
            let mut at = 0;
            let mut parts = self.parts.clone();
            parts.sort_by_key(|(range, _)| range.start);
            for (range, style) in parts {
                let range = range.start.max(at)..range.end.min(composed.len());
                if range.is_empty() {
                    continue;
                }
                pieces.push((at..range.start, ComposeStyle::Marked));
                at = range.end;
                pieces.push((range, style));
            }
            pieces.push((at..composed.len(), ComposeStyle::Marked));
            for (piece, style) in pieces.into_iter().filter(|(piece, _)| !piece.is_empty()) {
                let selection = parley::Selection::new(
                    parley::Cursor::from_byte_index(layout, composed.start + piece.start, parley::Affinity::Downstream),
                    parley::Cursor::from_byte_index(layout, composed.start + piece.end, parley::Affinity::Upstream),
                );
                selection.geometry_with(layout, |b, _| lines.push((rect(b), style)));
            }
        }
        self.composing = lines;
    }
}

impl Ui {
    /// Whether there is something to undo and to redo in the focused field.
    pub fn focused_field_undoes(&self) -> (bool, bool) {
        let able = self.focused_document().filter(|editor| !editor.read_only);
        able.map_or((false, false), |editor| (!editor.undo.is_empty(), !editor.redo.is_empty()))
    }

    /// Undo the last step in the focused field, or do it again.
    pub fn focused_field_undo(&mut self, redo: bool) {
        self.finish_focused_composition();
        self.undo_redo(!redo);
    }

    /// Move the selection as the person does, by touch or keyboard. Inside
    /// a composition it goes on; anywhere else it is accepted first, and a
    /// suggestion goes. `upstream` puts a caret that stands where a line
    /// wraps at that line's end rather than at the next one's start. False,
    /// changing nothing, for a range that is not in the text.
    pub fn focused_field_move_utf16(&mut self, location: usize, length: usize, upstream: bool) -> bool {
        let Some(editor) = self.focused_document() else { return false };
        let raw = editor.editor.raw_text();
        let Some((mut start, mut end)) = utf16_to_bytes(raw, location, length) else { return false };
        if let Some(composed) = editor.editor.raw_compose().clone() {
            let selection = editor.editor.raw_selection();
            if selection.text_range() == (start..end) {
                return true;
            }
            let suggested: Vec<_> = editor.suggested().collect();
            if suggested.is_empty() && composed.start <= start && end <= composed.end {
                let (text, parts) = (raw[composed.clone()].to_string(), editor.parts.clone());
                let within = (start - composed.start, end - composed.start);
                return self.edit_focused(None, |editor, ts, _| {
                    editor.driver(ts).set_compose(&text, Some(within));
                    editor.parts = parts;
                });
            }
            let without = |at: usize| at - suggested.iter().map(|gone| at.clamp(gone.start, gone.end) - gone.start).sum::<usize>();
            (start, end) = (without(start), without(end));
            self.finish_focused_composition();
        }
        self.edit_focused(None, |editor, ts, _| {
            if start == end
                && upstream
                && let Some(layout) = editor.layout()
            {
                let caret = parley::Cursor::from_byte_index(layout, start, parley::Affinity::Upstream);
                editor.driver(ts).set_selection(parley::Selection::new(caret, caret));
            } else {
                editor.driver(ts).select_byte_range(start, end);
            }
        })
    }

    /// Fields the system can fill in for the person (a saved address, a
    /// name and its password), besides the one with focus: those that say
    /// what they hold with [`content`](crate::El::content), can be edited
    /// and are on screen.
    pub fn fillable_fields(&self) -> Vec<Fillable> {
        let floor = self.nodes.iter().rposition(|node| node.modal).unwrap_or(0);
        let mut out = Vec::new();
        for (index, node) in self.nodes.iter().enumerate().skip(floor) {
            let Some(field) = &node.field else { continue };
            let Some(painted) = self.painted.get(index).filter(|painted| painted.visible() && !painted.unreachable) else { continue };
            let editable = !field.options.read_only && node.focusable && field.options.traits.content.is_some();
            if !editable || self.focused.as_deref() == Some(node.path.as_str()) {
                continue;
            }
            out.push(Fillable {
                path: node.path.clone(),
                rect: painted.on_screen(),
                traits: self.field_traits(index).unwrap_or_default(),
                empty: self.editors.get(&node.path).is_none_or(|editor| editor.editor.raw_text().is_empty()),
            });
        }
        out
    }

    /// What the field at `path` holds, a `.secure()` one's secret too: for a
    /// host to hand to the system's password manager and nobody else. Every
    /// other query answers in bullets.
    pub fn field_value(&self, path: &str) -> Option<String> {
        Some(self.editors.get(path)?.value_text())
    }

    /// Put `text` in the field at `path` ([`Fillable`]) in place of what it
    /// holds, as typing would: its `on_edit` hears, and undo takes it back.
    pub fn fill_field(&mut self, path: &str, text: &str) -> bool {
        let Some(editor) = self.editors.get(path).filter(|editor| !editor.read_only) else { return false };
        let text = super::clean(text, editor.multiline);
        self.edit_in(path, Some(EditKind::Other), |editor, ts, _| {
            editor.settle(ts);
            editor.driver(ts).select_all();
            if text.is_empty() {
                editor.driver(ts).delete_selection();
            } else {
                editor.insert(ts, &text);
            }
        })
    }
}

/// A field the system may fill in ([`Ui::fillable_fields`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Fillable {
    pub path: String,
    /// On the surface.
    pub rect: [f32; 4],
    pub traits: crate::device::TextTraits,
    pub empty: bool,
}
