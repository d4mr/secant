//! A finger, a wheel or a trackpad on text that is longer than its field
//! scrolls it, with the momentum and the rubber band of any other content:
//! the field has a scroller of its own, by its path.
//!
//! The text's own `scroll` is what is drawn and what the caret is measured
//! with. It leads when the caret moved it into view, and follows otherwise.

use crate::scroll::Axis;
use crate::ui::{Node, Ui};

impl Node {
    /// The axis its content scrolls along: a scroll container's, or that of
    /// a field's own text.
    pub(crate) fn scrolls_along(&self) -> Option<Axis> {
        let text = || self.field.as_ref().map(|field| if field.multiline { Axis::Y } else { Axis::X });
        self.scroll.or_else(text)
    }
}

impl Ui {
    /// After a build: a scroller for every field whose text does not fit.
    pub(crate) fn sync_text_scrollers(&mut self) {
        for (path, editor) in &mut self.editors {
            let (axis, view, extent) = editor.span();
            if extent - view <= 0.5 || view <= 0.0 {
                self.scrolls.remove(path);
                continue;
            }
            let along = if axis == 0 { Axis::X } else { Axis::Y };
            let (mut viewport, mut content) = ([editor.width, editor.height], [editor.width, editor.height]);
            viewport[axis] = view;
            content[axis] = extent;
            let build = self.store.build;
            if self.scrolls.get(path).is_none_or(|scroller| scroller.axis != along) {
                editor.led = true;
            }
            crate::scroll::Scroller::fit(&mut self.scrolls, path, along, viewport, content, build);
        }
    }

    /// Each frame, after scrolling: the text goes where its scroller has it,
    /// or the scroller where the caret took the text.
    pub(crate) fn scroll_texts(&mut self) {
        for (path, editor) in &mut self.editors {
            let led = std::mem::take(&mut editor.led);
            let Some(scroller) = self.scrolls.get_mut(path) else { continue };
            let axis = editor.span().0;
            if led {
                scroller.put(editor.scroll[axis]);
            } else if editor.scroll[axis] != scroller.offset.value {
                editor.scroll[axis] = scroller.offset.value;
                self.repaint = true;
            }
        }
    }
}
