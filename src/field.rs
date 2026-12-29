//! Text fields: Parley's `PlainEditor` for the caret, selection, word and
//! line movement and IME composition, plus what Secant adds around it: the
//! value living in a `State<String>`, undo, clipboard through the host,
//! macOS key conventions, keeping the caret in view, and the caret blink.
//!
//! The editor is the runtime's, keyed by the field's path like an animated
//! node's springs. Between input and the next frame it holds the text being
//! typed; every edit is written to the field's state at once, so the next
//! build sees it, and a value changed by a handler is adopted on the build
//! after.

pub(crate) mod composing;
pub(crate) mod host;
pub(crate) mod room;
pub(crate) mod scrolled;
pub(crate) mod spans;
pub(crate) mod spell;

use std::ops::Range;
use std::rc::Rc;

use parley::{PlainEditor, PlainEditorDriver};

pub use composing::ComposeStyle;

use crate::a11y::runs::{TextRun, plain_runs, text_runs};
use crate::device::ReturnKey;
use crate::input::{Handled, Key, KeyPress};
use crate::scene::{Affine, Clip, Prim, Quad, Scene, Text, push_line};
use crate::text::{LineStyle, ShapedText, TextStyle, TextSystem, shaped_from_layout, style_properties};
use crate::theme::{Ink, Paint, Resolved, Syntax, Theme, Under};
use crate::ui::{BLINK_HALF, NodeField, Queued, Ui};

/// Width of the caret, logical pixels.
const CARET: f32 = 1.5;
/// Undo steps kept per field.
const UNDO_LIMIT: usize = 200;
/// Seconds within which presses count as one double or triple click.
const MULTI_CLICK: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    Deleting,
    Other,
}

/// What the text was last scrolled to show: the selection's ends, the text
/// and the room there is.
#[derive(Clone, Copy, PartialEq)]
struct Followed {
    anchor: usize,
    focus: usize,
    revision: u64,
    size: [f32; 2],
    focused: bool,
}

#[derive(Clone)]
struct Snap {
    text: String,
    anchor: usize,
    focus: usize,
}

pub(crate) struct FieldEditor {
    editor: PlainEditor<u32>,
    /// The state this editor writes to.
    value: u64,
    style: TextStyle,
    multiline: bool,
    /// The text area: the field's box inside its padding.
    width: f32,
    height: f32,
    /// How far the text is scrolled to keep the caret visible.
    pub(crate) scroll: [f32; 2],
    /// Seconds since the caret last moved.
    pub(crate) blink: f32,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    last: Option<EditKind>,
    /// The glyphs of the raw text (value plus any composition).
    shaped: Rc<ShapedText>,
    shaped_for: Option<(String, Option<f32>)>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    has_fallback: bool,
    /// Geometry in text coordinates, recomputed on change, not per frame.
    selection: Vec<[f32; 4]>,
    caret: Option<[f32; 4]>,
    composing: Vec<([f32; 4], ComposeStyle)>,
    ime: [f32; 4],
    seen: u64,
    /// Its node, as of that build.
    index: usize,
    /// Goes up whenever the text or where it breaks changes.
    revision: u64,
    /// The selection, the text and the size the text was last scrolled for:
    /// a finger may have scrolled it away since.
    followed: Option<Followed>,
    /// The caret moved the text, and its scroller has not heard.
    pub(crate) led: bool,
    /// How the parts of the composition show, in bytes from its start.
    parts: Vec<(Range<usize>, ComposeStyle)>,
    /// The field's own spans with a suggestion's faint ink added.
    ghosted: Option<composing::Ghosted>,
    /// Words the keyboard put other words for.
    /// The app reads from right to left, which an empty field goes by.
    mirrored: bool,
    /// A secure field's value: the editor holds one bullet per character.
    secret: Option<String>,
    /// The text in runs for assistive technology, and the glyphs they were
    /// taken with.
    runs: std::cell::RefCell<Option<(Rc<ShapedText>, Rc<[TextRun]>)>>,
    /// What the edit in progress inserted, for keeping `secret` in step.
    inserted: Option<String>,
    read_only: bool,
    /// Its text as `.spans(..)` styles it.
    styled: Option<spans::Styled>,
    pub(crate) spelling: spell::Spelling,
}

/// What a secure field shows for `text`.
fn mask(text: &str) -> String {
    "\u{2022}".repeat(text.chars().count())
}

/// The byte offset of the `n`th character of `text` (its length past the end).
fn char_byte(text: &str, n: usize) -> usize {
    text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(text.len())
}

fn rect(b: parley::BoundingBox) -> [f32; 4] {
    [b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32]
}

/// Text as a field can hold it: no control characters, and on one line
/// unless the field is multiline.
fn clean(text: &str, multiline: bool) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => Some(if multiline { '\n' } else { ' ' }),
            '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect::<String>()
        .replace("\n\n\n\n", "\n\n\n")
}

fn floor_boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

impl FieldEditor {
    fn new(value: u64, style: TextStyle, multiline: bool, secure: bool, text: &str, ts: &mut TextSystem) -> Self {
        let mut editor = PlainEditor::new(style.size);
        editor.set_quantize(false);
        let mut field = FieldEditor {
            editor,
            value,
            style,
            multiline,
            width: 0.0,
            height: 0.0,
            scroll: [0.0; 2],
            blink: 0.0,
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
            shaped: Rc::new(ShapedText::default()),
            shaped_for: None,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            has_fallback: false,
            selection: Vec::new(),
            caret: None,
            composing: Vec::new(),
            ime: [0.0; 4],
            seen: 0,
            index: 0,
            revision: 0,
            followed: None,
            led: false,
            parts: Vec::new(),
            ghosted: None,
            mirrored: false,
            secret: secure.then(String::new),
            runs: Default::default(),
            inserted: None,
            read_only: false,
            styled: None,
            spelling: Default::default(),
        };
        field.set_style(style);
        field.show(text);
        field.driver(ts).move_to_text_end();
        field
    }

    /// Make `value` the editor's text (masked in a secure field).
    fn show(&mut self, value: &str) {
        match &mut self.secret {
            Some(secret) => {
                *secret = value.to_string();
                self.editor.set_text(&mask(value));
            }
            None => self.editor.set_text(value),
        }
    }

    /// Insert `text` over the selection.
    fn insert(&mut self, ts: &mut TextSystem, text: &str) {
        if self.secret.is_some() {
            self.inserted = Some(text.to_string());
            self.driver(ts).insert_or_replace_selection(&mask(text));
        } else {
            self.driver(ts).insert_or_replace_selection(text);
        }
    }

    /// A secure field's selection in characters, before an edit.
    fn secret_before(&self) -> Option<(usize, usize)> {
        self.secret.as_ref()?;
        let shown = self.editor.text().to_string();
        let selection = self.editor.raw_selection();
        let chars = |byte: usize| shown[..floor_boundary(&shown, byte)].chars().count();
        let (a, b) = (chars(selection.anchor().index()), chars(selection.focus().index()));
        Some((a.min(b), a.max(b)))
    }

    /// Bring a secure field's value in step with the edit just made: what
    /// was inserted replaced the selection; anything else removed
    /// characters starting where the caret ended up.
    fn secret_after(&mut self, before: Option<(usize, usize)>) {
        let inserted = self.inserted.take();
        let (Some((lo, hi)), Some(secret)) = (before, self.secret.as_mut()) else { return };
        let shown = self.editor.text().to_string();
        let now = shown.chars().count();
        let count = secret.chars().count();
        let value = if let Some(text) = inserted {
            format!("{}{}{}", &secret[..char_byte(secret, lo)], text, &secret[char_byte(secret, hi)..])
        } else if now < count {
            // (Undo sets the value itself, and leaves the counts equal.)
            let caret = self.editor.raw_selection().focus().index();
            let at = shown[..floor_boundary(&shown, caret)].chars().count().min(lo);
            let gone = count - now;
            format!("{}{}", &secret[..char_byte(secret, at)], &secret[char_byte(secret, at + gone)..])
        } else {
            if now != count {
                self.editor.set_text(&mask(secret));
            }
            return;
        };
        *secret = value;
        // Whatever happened, the editor shows exactly one bullet a character.
        let masked = mask(secret);
        if masked != shown {
            self.editor.set_text(&masked);
        }
    }

    fn set_style(&mut self, style: TextStyle) {
        self.style = style;
        self.shaped_for = None;
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            self.has_fallback = false;
        }
        let styles = self.editor.edit_styles();
        for property in style_properties(style) {
            styles.insert(property);
        }
    }

    fn driver<'a>(&'a mut self, ts: &'a mut TextSystem) -> PlainEditorDriver<'a, u32> {
        self.editor.driver(&mut ts.fonts, &mut ts.layouts)
    }

    /// The value: the text without any composition in progress.
    pub(crate) fn value_text(&self) -> String {
        match &self.secret {
            Some(secret) => secret.clone(),
            None => self.editor.text().to_string(),
        }
    }

    pub(crate) fn is_secure(&self) -> bool {
        self.secret.is_some()
    }

    fn snap(&self) -> Snap {
        let selection = self.editor.raw_selection();
        Snap { text: self.value_text(), anchor: selection.anchor().index(), focus: selection.focus().index() }
    }

    fn restore(&mut self, snap: &Snap, ts: &mut TextSystem) {
        self.show(&snap.text);
        let shown = self.editor.text().to_string();
        let (anchor, focus) = (floor_boundary(&shown, snap.anchor), floor_boundary(&shown, snap.focus));
        self.driver(ts).select_byte_range(anchor, focus);
    }

    pub(crate) fn caret_shown(&self) -> bool {
        self.caret.is_some()
    }

    fn caret_on(&self) -> bool {
        self.caret.is_some() && self.blink % (2.0 * BLINK_HALF) < BLINK_HALF
    }

    /// Bring glyphs and geometry up to date with the editor, and scroll to
    /// keep the caret in view, or the start of a line nobody types in.
    /// Re-shapes only when the text or the wrap
    /// width changed, never for a caret move.
    fn refresh(&mut self, ts: &mut TextSystem, focused: bool) {
        let width = self.wrap_width();
        let key = (self.editor.raw_text().to_string(), width);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if self.has_fallback && self.shaped_for.as_ref().is_some_and(|old| old.0 != key.0) {
            self.set_style(self.style);
        }
        self.editor.refresh_layout(&mut ts.fonts, &mut ts.layouts);
        if self.shaped_for.as_ref() != Some(&key) {
            // Reflow the editor itself so its caret, selection, IME and
            // scroll geometry use the very same advances as the glyphs.
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let Some(layout) = self.editor.try_layout()
                && let Some(property) = crate::text::field_fallback(&mut ts.fonts, layout, &key.0, self.style.font)
            {
                self.editor.edit_styles().insert(property);
                self.editor.refresh_layout(&mut ts.fonts, &mut ts.layouts);
                self.has_fallback = true;
            }
            if let Some(layout) = self.editor.try_layout() {
                self.shaped = Rc::new(shaped_from_layout(layout, &key.0));
            }
            self.shaped_for = Some(key);
            self.revision += 1;
            ts.shapes += 1;
        }
        if let Some(of) = self.styled.as_ref().map(|styled| styled.of.clone()) {
            let style = self.style;
            spans::Styled::refresh(
                &mut self.styled,
                &of,
                &self.shaped,
                self.editor.try_layout(),
                self.editor.raw_text(),
                style,
                width,
                ts,
            );
        }
        self.refresh_geometry();
        self.follow_caret(focused);
    }

    /// The width a multiline field wraps at; `None` for a single line.
    fn wrap_width(&self) -> Option<f32> {
        self.multiline.then_some(self.width.max(1.0))
    }

    /// The layout the field draws, places its caret and tests hits by: the
    /// spans' faces and weights when they move letters, else the editor's
    /// own.
    pub(crate) fn layout(&self) -> Option<&parley::Layout<u32>> {
        match self.styled.as_ref().and_then(|styled| styled.layout.as_ref()) {
            Some(layout) => Some(layout),
            None => self.editor.try_layout(),
        }
    }

    /// The glyphs drawn, cut or shaped by `.spans(..)`.
    pub(crate) fn display_shaped(&self) -> &Rc<ShapedText> {
        self.styled.as_ref().map_or(&self.shaped, |styled| &styled.shaped)
    }

    /// Where the selection, the caret and the composition's candidate area
    /// are in the layout on screen. Called when the text or spans change.
    fn refresh_geometry(&mut self) {
        let (selection, caret, ime) = {
            let Some(layout) = self.layout() else { return };
            let current = self.editor.raw_selection().refresh(layout);
            let mut rects = Vec::new();
            current.geometry_with(layout, |b, _| rects.push(rect(b)));
            let caret = current.is_collapsed().then(|| rect(current.focus().geometry(layout, CARET)));
            (rects, caret, rect(self.ime_cursor_area(layout)))
        };
        self.selection = selection;
        self.caret = caret;
        self.ime = ime;
        self.measure_composing();
    }

    /// The input method's candidate area on `layout`, as Parley measures
    /// it: the composition, or the selection on the caret's line, with room
    /// around the caret.
    fn ime_cursor_area(&self, layout: &parley::Layout<u32>) -> parley::BoundingBox {
        use parley::{Affinity, BoundingBox, Cursor, Selection};
        let raw = *self.editor.raw_selection();
        let (area, focus) = if let Some(range) = self.editor.raw_compose() {
            let selection = Selection::new(
                Cursor::from_byte_index(layout, range.start, Affinity::Downstream),
                Cursor::from_byte_index(layout, range.end, Affinity::Upstream),
            );
            let mut area: Option<BoundingBox> = None;
            selection.geometry_with(layout, |b, _| {
                let area = area.get_or_insert(b);
                *area = area.union(b);
            });
            (area.unwrap_or_else(|| selection.focus().geometry(layout, 0.0)), selection.focus())
        } else {
            let current = raw.refresh(layout);
            let focus = current.focus().geometry(layout, 0.0);
            let mut area = focus;
            current.geometry_with(layout, |b, _| {
                if b.y0 == focus.y0 {
                    area = area.union(b);
                }
            });
            (area, current.focus())
        };
        let [upstream, downstream] = focus.logical_clusters(layout);
        let font_size = downstream.or(upstream).map(|cluster| cluster.run().font_size()).unwrap_or(self.style.size);
        let inflate = 3.0 * 0.6 * font_size as f64;
        let editor_width = self.wrap_width().map(f64::from).unwrap_or(f64::INFINITY);
        BoundingBox {
            x0: (area.x0 - inflate).max(0.0),
            x1: (area.x1 + inflate).min(editor_width),
            y0: area.y0,
            y1: area.y1,
        }
    }

    /// The selection a press at `(x, y)` asks for. Shift extends from where
    /// the selection is anchored; a double click takes a word, a triple a
    /// hard line in a multiline field and all the text in a single line.
    fn press_selection(&self, x: f32, y: f32, count: u32, multiline: bool, extend: bool) -> Option<parley::Selection> {
        use parley::{Affinity, Cursor, Selection};
        let layout = self.layout()?;
        Some(match count {
            1 if extend => self.editor.raw_selection().extend_to_point(layout, x, y),
            1 => Selection::from_point(layout, x, y),
            2 => Selection::word_from_point(layout, x, y),
            _ if multiline => Selection::hard_line_from_point(layout, x, y),
            _ => Selection::new(
                Cursor::from_byte_index(layout, 0, Affinity::Downstream),
                Cursor::from_byte_index(layout, usize::MAX, Affinity::Downstream),
            ),
        })
    }

    /// The selection a drag to `(x, y)` extends to.
    fn drag_selection(&self, x: f32, y: f32) -> Option<parley::Selection> {
        let layout = self.layout()?;
        Some(self.editor.raw_selection().extend_to_point(layout, x, y))
    }

    /// Move the selection as `f` says against the layout on screen.
    fn select_with(&mut self, ts: &mut TextSystem, f: impl FnOnce(parley::Selection, &parley::Layout<u32>) -> parley::Selection) {
        let selection = self.layout().map(|layout| f(*self.editor.raw_selection(), layout));
        if let Some(selection) = selection {
            self.driver(ts).set_selection(selection);
        }
    }

    /// Scroll the text so that the end of the selection that moved is in
    /// view, or the line's start while the field isn't focused. Nothing moved:
    /// only keep within the text, wherever a finger has scrolled it.
    fn follow_caret(&mut self, focused: bool) {
        if self.layout().is_none() {
            return;
        }
        let selection = *self.editor.raw_selection();
        let now = Followed {
            anchor: selection.anchor().index(),
            focus: selection.focus().index(),
            revision: self.revision,
            size: [self.width, self.height],
            focused,
        };
        let before = self.followed.replace(now);
        // A handle dragged at the start leaves the focus where it was.
        let end = match before {
            Some(was) if was.focus == now.focus && was.anchor != now.anchor => selection.anchor(),
            _ => selection.focus(),
        };
        let (axis, view, extent) = self.span();
        let mut scroll = self.scroll[axis];
        if before != Some(now) && !focused && axis == 0 {
            scroll = if self.reads_rtl() { extent } else { 0.0 };
        } else if before != Some(now) {
            let caret = self
                .layout()
                .map(|layout| rect(end.refresh(layout).geometry(layout, CARET)))
                .unwrap_or([0.0; 4]);
            let (start, size) = if axis == 1 { (caret[1], caret[3]) } else { (caret[0], CARET) };
            if start < scroll {
                scroll = start;
            } else if start + size > scroll + view {
                scroll = start + size - view;
            }
        }
        let (min, max) = self.scroll_range(view, extent);
        let scroll = scroll.clamp(min, max);
        self.led |= self.scroll[axis] != scroll;
        self.scroll[axis] = scroll;
        self.scroll[1 - axis] = 0.0;
    }

    /// The axis the text scrolls along, how much of it shows, and how long
    /// it is.
    fn span(&self) -> (usize, f32, f32) {
        let shaped = self.display_shaped();
        if self.multiline { (1, self.height, shaped.height) } else { (0, self.width, shaped.width + CARET) }
    }

    /// How far the text can be scrolled. One line that reads from the right
    /// and is shorter than the field stands at its right edge, scrolled to
    /// less than nothing.
    fn scroll_range(&self, view: f32, extent: f32) -> (f32, f32) {
        let spare = extent - view;
        if spare < 0.0 && !self.multiline && self.reads_rtl() { (spare, spare) } else { (0.0, spare.max(0.0)) }
    }

    /// Whether the text's lines read from right to left: what its first
    /// letter says, or the app while there is none.
    fn reads_rtl(&self) -> bool {
        let empty = self.editor.raw_text().is_empty();
        if empty { self.mirrored } else { self.layout().is_some_and(|layout| layout.is_rtl()) }
    }

    fn record(&mut self, before: Snap, kind: EditKind) {
        let now = self.value_text();
        if before.text == now {
            return;
        }
        let coalesce = kind != EditKind::Other && self.last == Some(kind);
        if !coalesce {
            self.undo.push(before);
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = Some(kind);
    }

    /// The point in text coordinates under a surface point.
    fn local(&self, content: [f32; 4], x: f32, y: f32) -> (f32, f32) {
        (x - content[0] + self.scroll[0], y - content[1] + self.scroll[1])
    }

    pub(crate) fn json(&self, field: &NodeField, entry: &mut serde_json::Value, ink: Option<Resolved>) {
        use serde_json::json;
        let selection = self.editor.raw_selection();
        // A secure field's value stays out of reports.
        entry["value"] = json!(if self.is_secure() { self.editor.text().to_string() } else { self.value_text() });
        entry["text"] = json!(self.editor.raw_text());
        if self.is_secure() {
            entry["secure"] = json!(true);
        }
        if self.read_only {
            entry["read_only"] = json!(true);
        }
        entry["selection"] = json!([selection.anchor().index(), selection.focus().index()]);
        if let Some(range) = self.editor.raw_compose() {
            entry["composing"] = json!([range.start, range.end]);
        }
        if !field.placeholder.is_empty() {
            entry["placeholder"] = json!(field.placeholder);
        }
        if field.multiline {
            entry["multiline"] = json!(true);
        }
        if self.scroll != [0.0, 0.0] {
            entry["text_scroll"] = json!(self.scroll.map(|v| (v as f64 * 100.0).round() / 100.0));
        }
        if let Some(ink) = ink {
            entry["ink"] = json!(ink.hex());
        }
        entry["caret_visible"] = json!(self.caret_on());
    }
}

/// The byte range `start..end` of `text` as a UTF-16 `(location, length)`.
fn utf16_range(text: &str, start: usize, end: usize) -> (usize, usize) {
    let location = crate::macos_input::bytes_to_utf16(text, start);
    (location, crate::macos_input::bytes_to_utf16(text, end) - location)
}

/// The text area of a field whose box is `rect`.
fn content_rect(rect: [f32; 4], padding: [f32; 4]) -> [f32; 4] {
    [
        rect[0] + padding[0],
        rect[1] + padding[1],
        (rect[2] - padding[0] - padding[2]).max(0.0),
        (rect[3] - padding[1] - padding[3]).max(0.0),
    ]
}

/// Paint a field's selection, text, composition underline and caret over
/// its box. Returns the ink its text was drawn in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint(
    scene: &mut Scene,
    theme: &Theme,
    editor: &FieldEditor,
    field: &NodeField,
    ink: Paint,
    rect: [f32; 4],
    padding: [f32; 4],
    clip: Option<Clip>,
    xf: Affine,
    lit: Under,
    opacity: f32,
    focused: bool,
    fade: Option<[f32; 2]>,
) -> Resolved {
    let content = content_rect(rect, padding);
    // A pixel of slack so a caret at either end is not cut in half.
    let area = Clip::new([content[0] - 1.0, content[1], content[2] + 2.0, content[3]], [0.0; 4], false, xf)
        .within(clip, &mut scene.clips);
    let origin = [content[0] - editor.scroll[0], content[1] - editor.scroll[1]];
    let at = |r: [f32; 4]| [origin[0] + r[0], origin[1] + r[1], r[2], r[3]];
    let faded = |width: f32| fade.and_then(|fade| crate::look::fade_span(content[0], content[2], width - editor.scroll[0], fade));
    let quad = |rect: [f32; 4], color: [f32; 4]| {
        Prim::Quad(Quad { clip: Some(area), xf, ..Quad::new(rect, color) })
    };
    let mut ink = theme.paint_over(ink, lit);
    ink.alpha *= opacity;
    if focused {
        let wash = Resolved::of(theme.accent, 0.32 * opacity).premultiplied();
        for selected in &editor.selection {
            scene.prims.push(quad(at(*selected), wash));
        }
    }
    let empty = editor.editor.raw_text().is_empty();
    if empty && !field.placeholder.is_empty() {
        let mut faint = theme.paint_over(field.placeholder_ink, lit);
        faint.alpha *= opacity;
        scene.prims.push(Prim::Text(Text {
            origin,
            shaped: field.placeholder_shaped.clone(),
            color: faint.premultiplied(),
            clip: Some(area),
            xf,
            inks: Default::default(),
            fade: faded(field.placeholder_shaped.width),
        }));
    } else if !empty {
        let over = |paint: Paint| {
            let mut color = theme.paint_over(paint, lit);
            color.alpha *= opacity;
            color.premultiplied()
        };
        let mut inks = crate::scene::Span { start: scene.inks.len() as u32, len: 0 };
        let styled = editor.styled.as_ref();
        if let Some(styled) = styled {
            for &(i, r) in &styled.backgrounds {
                let Some(paint) = styled.spans[i as usize].background else { continue };
                scene.prims.push(quad(at(r), over(paint)));
            }
            for span in &styled.spans {
                scene.inks.push(span.ink.map_or(ink.premultiplied(), over));
            }
            inks.len = styled.spans.len() as u32;
        }
        scene.prims.push(Prim::Text(Text {
            origin,
            shaped: editor.display_shaped().clone(),
            color: ink.premultiplied(),
            clip: Some(area),
            xf,
            inks,
            fade: faded(editor.display_shaped().width),
        }));
        // Lines go over the glyphs (a strikethrough crosses them).
        for &(i, through, r) in styled.iter().flat_map(|styled| &styled.lines) {
            let span = &styled.expect("it has lines").spans[i as usize];
            let (paint, style) = if through { (span.ink, LineStyle::Single) } else { (span.underline, span.underline_style) };
            push_line(scene, at(r), style, paint.map_or(ink.premultiplied(), over), Some(area), xf);
        }
        if !editor.spelling.marks.is_empty() {
            let wrong = over(Paint::Ink(Ink::Syntax(Syntax::Misspelled)));
            for mark in &editor.spelling.marks {
                push_line(scene, at(*mark), LineStyle::Curly, wrong, Some(area), xf);
            }
        }
    }
    for (composing, style) in &editor.composing {
        let r = at(*composing);
        let line = match style {
            ComposeStyle::Marked => 1.0,
            ComposeStyle::Chosen => 2.0,
            ComposeStyle::Suggested => continue,
        };
        scene.prims.push(quad([r[0], r[1] + r[3] - 0.5 - line, r[2], line], ink.premultiplied()));
    }
    if focused
        && editor.caret_on()
        && let Some(caret) = editor.caret
    {
        scene.prims.push(quad(at(caret), ink.premultiplied()));
    }
    ink
}

impl Ui {
    /// After a build: give every field an editor, adopt values changed by
    /// handlers, and lay the text out at the field's width.
    pub(crate) fn sync_fields(&mut self) {
        let build = self.store.build;
        let mut problems = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let Some(field) = &node.field else { continue };
            let Some(value) = self.store.get_ref::<String>(field.value) else {
                problems.push(format!(
                    "`{}`: the field's state is not declared in this build, so it shows nothing \
                     and edits are lost. Declare it with `cx.state(..)` in the view that builds \
                     the field, every build.",
                    node.path
                ));
                continue;
            };
            let content = content_rect(node.rect, node.padding);
            let secure = field.options.secure;
            let editor = match self.editors.get_mut(&node.path) {
                Some(editor)
                    if editor.value == field.value
                        && editor.multiline == field.multiline
                        && editor.is_secure() == secure =>
                {
                    editor
                }
                _ => {
                    let editor = FieldEditor::new(field.value, field.style, field.multiline, secure, value, &mut self.text);
                    self.editors.insert(node.path.clone(), editor);
                    self.editors.get_mut(&node.path).expect("inserted above")
                }
            };
            editor.seen = build;
            editor.index = index;
            editor.read_only = field.options.read_only;
            editor.mirrored = self.store.device.preferences.right_to_left;
            let style = field.style;
            if editor.style != style {
                editor.set_style(style);
            }
            if (editor.width, editor.height) != (content[2], content[3]) {
                editor.width = content[2];
                editor.height = content[3];
                editor.editor.set_width(field.multiline.then_some(content[2].max(1.0)));
            }
            if editor.value_text() != *value {
                // A handler changed the value: show it, caret at the end.
                editor.show(value);
                editor.driver(&mut self.text).move_to_text_end();
                editor.last = None;
            }
            editor.refresh(&mut self.text, self.focused.as_deref() == Some(node.path.as_str()));
        }
        self.editors.retain(|_, editor| editor.seen == build);
        self.store.diagnostics.extend(problems);
    }

    /// Before a paint: style and check the text the fields have now.
    pub(crate) fn dress_fields(&mut self) {
        let mut editors = std::mem::take(&mut self.editors);
        let mut speller = self.speller.take();
        for (path, editor) in &mut editors {
            let Some(field) = self.nodes.get(editor.index).and_then(|node| node.field.as_ref()) else { continue };
            let width = editor.wrap_width();
            let changed = match &editor.dressing(&field.spans) {
                Some(of) if !editor.is_secure() => spans::Styled::refresh(
                    &mut editor.styled,
                    of,
                    &editor.shaped,
                    editor.editor.try_layout(),
                    editor.editor.raw_text(),
                    editor.style,
                    width,
                    &mut self.text,
                ),
                _ => editor.styled.take().is_some(),
            };
            if changed {
                editor.refresh_geometry();
            }
            let options = field.options;
            let check = options.spell_check.unwrap_or(field.multiline) && !options.read_only && !editor.is_secure();
            if let Some(speller) = speller.as_deref_mut().filter(|_| check) {
                let focused = self.focused.as_deref() == Some(path.as_str());
                let hold = editor.editor.raw_compose().clone().or_else(|| {
                    let caret = editor.editor.raw_selection();
                    let typing = matches!(editor.last, Some(EditKind::Typing | EditKind::Deleting));
                    (focused && typing && caret.is_collapsed()).then(|| caret.focus().index()..caret.focus().index())
                });
                let shaped = editor.display_shaped().clone();
                editor.spelling.refresh(speller, &shaped, editor.editor.raw_text(), focused, hold);
            } else if !editor.spelling.marks.is_empty() {
                editor.spelling.forget();
            }
        }
        self.editors = editors;
        self.speller = speller;
    }

    pub(crate) fn advance_caret(&mut self, dt: f32) {
        if let Some(editor) = self.focused.as_ref().and_then(|path| self.editors.get_mut(path)) {
            editor.blink += dt;
        }
    }

    /// The focused field's path, if a field has focus.
    fn focused_field(&self) -> Option<String> {
        let path = self.focused.as_ref()?;
        self.editors.contains_key(path).then(|| path.clone())
    }

    /// Run `edit` on the focused field and write the result to its state.
    fn edit_focused(
        &mut self,
        kind: Option<EditKind>,
        edit: impl FnOnce(&mut FieldEditor, &mut TextSystem, &mut Ui2),
    ) -> bool {
        let Some(path) = self.focused_field() else { return false };
        self.edit_in(&path, kind, edit)
    }

    /// The same for the field at `path`, whether or not it has focus.
    fn edit_in(
        &mut self,
        path: &str,
        kind: Option<EditKind>,
        edit: impl FnOnce(&mut FieldEditor, &mut TextSystem, &mut Ui2),
    ) -> bool {
        let mut extra = Ui2 { clipboard: &mut *self.store.clipboard.0, yank: &mut self.yank };
        let Some(editor) = self.editors.get_mut(path) else { return false };
        let before = editor.snap();
        let secret = editor.secret_before();
        edit(editor, &mut self.text, &mut extra);
        editor.secret_after(secret);
        if editor.read_only && editor.value_text() != before.text {
            // Nothing edits a read-only field: put back what was there.
            editor.restore(&before, &mut self.text);
        }
        let now = editor.snap();
        let moved = (now.anchor, now.focus) != (before.anchor, before.focus);
        // Typing what is selected already leaves the text as it was.
        let retyped = kind.is_some() && moved;
        match kind {
            Some(kind) => editor.record(before, kind),
            // A caret moved away starts a new step to undo; one told to stay
            // where it is does not.
            None if moved || now.text != before.text => editor.last = None,
            None => {}
        }
        editor.blink = 0.0;
        editor.refresh(&mut self.text, true);
        let value = editor.value_text();
        let id = editor.value;
        let changed = self.store.get_ref::<String>(id).is_some_and(|current| *current != value);
        if changed || retyped {
            if let Some(on_edit) = self.node(path).and_then(|node| node.field.as_ref()?.on_edit.clone()) {
                let text = value.clone();
                self.queue.push(Queued::Press(Rc::new(move |act| on_edit(act, &text))));
            }
            if changed {
                // The same write `State::set` makes from a handler.
                self.store.with_mut::<String>(id, |state| *state = value);
            }
        }
        true
    }

    /// The focused element's `.on_text` handler, if it has one.
    fn text_target(&self) -> Option<crate::pointer::TextHandler> {
        let path = self.focused.as_ref()?;
        self.node(path)?.pointer.text.clone()
    }

    fn send_text(&mut self, handler: crate::pointer::TextHandler, input: crate::TextInput) -> Handled {
        self.run_handlers();
        let mut act = crate::store::Act { store: &mut self.store };
        handler(&mut act, input)
    }

    pub(crate) fn commit(&mut self, text: &str) -> Handled {
        if let Some(handler) = self.text_target() {
            self.composed = None;
            return self.send_text(handler, crate::TextInput::Commit(text.to_string()));
        }
        let Some(path) = self.focused_field() else {
            self.diagnose(format!(
                "`Input::Commit` with no field focused: {:?} was dropped. Route text to Secant only \
                 while `ui.text_input_rect()` is `Some`; focus a field by pressing it or with \
                 `act.focus(..)`.",
                text
            ));
            return Handled::No;
        };
        let Some(editor) = self.editors.get(&path) else { return Handled::No };
        if editor.read_only {
            return Handled::No;
        }
        let text = clean(text, editor.multiline);
        self.edit_focused(Some(EditKind::Typing), |editor, ts, _| {
            if editor.editor.is_composing() {
                editor.driver(ts).clear_compose();
            }
            if !text.is_empty() {
                editor.insert(ts, &text);
            }
        });
        Handled::Yes
    }

    pub(crate) fn compose(&mut self, text: &str, selection: Option<(usize, usize)>) -> Handled {
        self.compose_styled(text, selection, &[])
    }

    /// [`Input::Compose`](crate::Input::Compose) from an input method that
    /// says how the parts of its text show: the clause being converted, or a
    /// suggestion for what may come next. `parts` are byte ranges of `text`;
    /// the rest is [`ComposeStyle::Marked`].
    pub fn compose_styled(&mut self, text: &str, selection: Option<(usize, usize)>, parts: &[(Range<usize>, ComposeStyle)]) -> Handled {
        if let Some(handler) = self.text_target() {
            let selection = selection.map(|(a, b)| (floor_boundary(text, a), floor_boundary(text, b)));
            self.composed = self.focused.clone().filter(|_| !text.is_empty()).map(|path| (path, text.to_string()));
            return self.send_text(handler, crate::TextInput::Compose { text: text.to_string(), selection });
        }
        let Some(path) = self.focused_field() else {
            self.diagnose(
                "`Input::Compose` with no field focused was ignored. Send compositions only while \
                 `ui.text_input_rect()` is `Some`."
                    .to_string(),
            );
            return Handled::No;
        };
        let Some(editor) = self.editors.get(&path) else { return Handled::No };
        // Nothing is composed into a read-only field, and a secure field
        // never shows what is being composed.
        if editor.read_only || editor.is_secure() {
            return Handled::No;
        }
        let text = clean(text, editor.multiline);
        let selection = selection.map(|(a, b)| (floor_boundary(&text, a), floor_boundary(&text, b)));
        let parts = parts.iter().map(|(range, style)| (floor_boundary(&text, range.start)..floor_boundary(&text, range.end), *style)).collect();
        // A composition is not part of the value: no undo step, no write.
        self.edit_focused(None, |editor, ts, _| {
            let mut driver = editor.driver(ts);
            if text.is_empty() {
                driver.clear_compose();
            } else {
                driver.set_compose(&text, selection);
            }
            editor.parts = parts;
        });
        Handled::Yes
    }

    /// Where the host should put an input method's candidate window: the
    /// text being composed, or the caret, in logical surface pixels. `Some`
    /// exactly while a field has focus, so it also tells the host whether to
    /// route key events through the platform's input method.
    pub fn text_input_rect(&self) -> Option<[f32; 4]> {
        if self.text_target().is_some() {
            let index = self.index_of(self.focused.as_ref()?)?;
            let rect = self.painted.get(index)?.rect;
            let local = self.nodes[index].pointer.text_rect.unwrap_or([0.0, 0.0, rect[2], rect[3]]);
            return Some([rect[0] + local[0], rect[1] + local[1], local[2].max(CARET), local[3]]);
        }
        let path = self.focused_field()?;
        let editor = self.editors.get(&path)?;
        let index = self.index_of(&path)?;
        let rect = self.painted.get(index)?.rect;
        let content = content_rect(rect, self.nodes[index].padding);
        let ime = editor.ime;
        Some([
            content[0] - editor.scroll[0] + ime[0],
            content[1] - editor.scroll[1] + ime[1],
            ime[2].max(CARET),
            ime[3],
        ])
    }

    /// The focused field's editor, unless its text goes to an `.on_text`
    /// handler, whose document Secant does not know.
    fn focused_document(&self) -> Option<&FieldEditor> {
        if self.text_target().is_some() {
            return None;
        }
        self.editors.get(self.focused.as_ref()?)
    }

    /// The focused field's selection as `(location, length)` in UTF-16 code
    /// units, for `NSTextInputClient`'s `selectedRange`; a caret has length
    /// 0. `None` when no field has focus.
    ///
    /// This and the queries below count in the text *as shown*: any
    /// composition in place, and in a `.secure()` field its bullets, one per
    /// character, so no range says anything about the secret.
    pub fn focused_field_selection_utf16(&self) -> Option<(usize, usize)> {
        let editor = self.focused_document()?;
        let selection = editor.editor.raw_selection();
        let (anchor, focus) = (selection.anchor().index(), selection.focus().index());
        Some(utf16_range(editor.editor.raw_text(), anchor.min(focus), anchor.max(focus)))
    }

    /// The focused field's composition as `(location, length)` in UTF-16
    /// code units, for `markedRange` and `hasMarkedText`. `None` when nothing
    /// is being composed. An `.on_text` element's counts from zero: what
    /// surrounds it is the app's to know.
    pub fn focused_field_marked_utf16(&self) -> Option<(usize, usize)> {
        if let Some((_, text)) = self.composed.as_ref().filter(|(path, _)| self.focused.as_ref() == Some(path)) {
            return Some((0, text.encode_utf16().count()));
        }
        let editor = self.focused_document()?;
        let range = editor.editor.raw_compose().as_ref()?;
        Some(utf16_range(editor.editor.raw_text(), range.start, range.end))
    }

    /// The focused field's text in a UTF-16 range, for
    /// `attributedSubstringForProposedRange:actualRange:`. A range running
    /// past the end stops there, so the actual range is `location` and the
    /// result's UTF-16 length. `None` with no field focused, a `location`
    /// past the end, or an end inside a surrogate pair. A `.secure()` field
    /// gives bullets, never its value.
    pub fn focused_field_substring_utf16(&self, location: usize, length: usize) -> Option<String> {
        let editor = self.focused_document()?;
        crate::macos_input::utf16_substring(editor.editor.raw_text(), location, length).map(str::to_string)
    }

    /// Select a UTF-16 range of the focused field, for the replacement range
    /// of `insertText:replacementRange:` and
    /// `setMarkedText:selectedRange:replacementRange:`: the text sent next
    /// replaces it, as when the accent menu swaps the letter just typed.
    /// False, changing nothing, with no field focused, during a composition
    /// (which already says what it replaces) or for a range that is not in
    /// the text.
    pub fn focused_field_select_utf16(&mut self, location: usize, length: usize) -> bool {
        let Some(editor) = self.focused_document() else { return false };
        if editor.editor.is_composing() {
            return false;
        }
        let Some((start, end)) = crate::macos_input::utf16_to_bytes(editor.editor.raw_text(), location, length) else {
            return false;
        };
        self.edit_focused(None, |editor, ts, _| editor.driver(ts).select_byte_range(start, end))
    }

    /// A press at `(x, y)` on the field at `index`, already focused: places
    /// the caret, or with shift held extends the selection to it.
    pub(crate) fn field_press(&mut self, index: usize, x: f32, y: f32) {
        let same_place = (x - self.clicks.2.0).abs() < 4.0 && (y - self.clicks.2.1).abs() < 4.0;
        let count = if same_place && self.time - self.clicks.1 <= MULTI_CLICK { self.clicks.0 + 1 } else { 1 };
        self.clicks = (count, self.time, (x, y));
        let Some(painted) = self.painted.get(index) else { return };
        let content = content_rect(painted.rect, self.nodes[index].padding);
        let path = self.nodes[index].path.clone();
        self.drag = Some(path);
        // Shift-click extends the selection from where it was anchored.
        let extend = self.queue.modifiers.shift;
        self.edit_focused(None, |editor, ts, _| {
            let (lx, ly) = editor.local(content, x, y);
            let multiline = editor.multiline;
            editor.settle(ts);
            if let Some(selection) = editor.press_selection(lx, ly, count, multiline, extend) {
                editor.driver(ts).set_selection(selection);
            }
        });
    }

    /// Whether `(x, y)` is on the focused single-line field at `index`, but
    /// beside its text: with a little room, so that a press meant for the
    /// last letter is not taken for one on nothing.
    pub(crate) fn past_text(&self, index: usize, x: f32, y: f32) -> bool {
        const ROOM: f32 = 12.0;
        let node = &self.nodes[index];
        if node.field.is_none() || self.focused.as_deref() != Some(node.path.as_str()) {
            return false;
        }
        let (Some(editor), Some(painted)) = (self.editors.get(&node.path), self.painted.get(index)) else { return false };
        if editor.multiline || editor.editor.raw_compose().is_some() {
            return false;
        }
        if editor.editor.raw_text().is_empty() {
            return true;
        }
        let Some(line) = editor.editor.try_layout().and_then(|layout| layout.lines().next()) else { return false };
        let (from, (at, _)) = (line.metrics().offset, editor.local(content_rect(painted.rect, node.padding), x, y));
        at < from - ROOM || at > from + line.metrics().advance + ROOM
    }

    /// The pointer moved while pressed in a field: extend the selection.
    pub(crate) fn drag_to(&mut self, x: f32, y: f32) {
        let Some(path) = self.drag.clone() else { return };
        if self.focused.as_deref() != Some(path.as_str()) {
            self.drag = None;
            return;
        }
        let Some(index) = self.index_of(&path) else { return };
        let Some(painted) = self.painted.get(index) else { return };
        let content = content_rect(painted.rect, self.nodes[index].padding);
        self.edit_focused(None, |editor, ts, _| {
            let (lx, ly) = editor.local(content, x, y);
            if let Some(selection) = editor.drag_selection(lx, ly) {
                editor.driver(ts).set_selection(selection);
            }
        });
    }

    /// Select everything in the field at `path`, as when Tab reaches it.
    pub(crate) fn select_all_in(&mut self, path: &str) {
        if let Some(editor) = self.editors.get_mut(path) {
            editor.driver(&mut self.text).select_all();
            editor.blink = 0.0;
            editor.last = None;
            editor.refresh(&mut self.text, self.focused.as_deref() == Some(path));
        }
    }

    /// Select the byte range `anchor..focus` (clamped to the text, moved
    /// back to character boundaries) in the field at `path`.
    pub(crate) fn select_range_in(&mut self, path: &str, anchor: usize, focus: usize) {
        if let Some(editor) = self.editors.get_mut(path) {
            let text = editor.value_text();
            // A secure field's editor holds a bullet for each character.
            let shown = |byte: usize| {
                let byte = floor_boundary(&text, byte);
                if editor.is_secure() { mask(&text[..byte]).len() } else { byte }
            };
            let (anchor, focus) = (shown(anchor), shown(focus));
            editor.driver(&mut self.text).select_byte_range(anchor, focus);
            editor.blink = 0.0;
            editor.last = None;
            editor.refresh(&mut self.text, self.focused.as_deref() == Some(path));
        }
    }

    /// Commit any composition in the field at `path`, as when it loses focus.
    pub(crate) fn finish_composing(&mut self, path: &str) {
        self.finish_text(path);
        let composing = self.editors.get(path).is_some_and(|editor| editor.editor.is_composing());
        if composing && self.focused.as_deref() == Some(path) {
            self.edit_focused(Some(EditKind::Other), |editor, ts, _| editor.settle(ts));
        }
    }

    /// The same for the `.on_text` element at `path`, which is told to
    /// commit it.
    pub(crate) fn finish_text(&mut self, path: &str) {
        if let Some((_, text)) = self.composed.take_if(|(composing, _)| composing == path)
            && self.focused.as_deref() == Some(path)
            && let Some(handler) = self.text_target()
        {
            self.send_text(handler, crate::TextInput::Commit(text));
        }
    }

    /// The focused field's response to a key, with macOS conventions.
    /// `None` when the field has no use for the key and it should go on to
    /// shortcuts and the host.
    pub(crate) fn field_key(&mut self, press: KeyPress) -> Option<Handled> {
        let path = self.focused_field()?;
        let index = self.index_of(&path)?;
        let multiline = self.nodes[index].field.as_ref()?.multiline;
        let m = press.modifiers;
        let shift = m.shift;
        let only = |cmd: bool, ctrl: bool, alt: bool| m.cmd == cmd && m.ctrl == ctrl && m.alt == alt;
        let plain = only(false, false, false);
        use EditKind::*;
        type Move = fn(parley::Selection, &parley::Layout<u32>, bool) -> parley::Selection;
        // A movement or selection: `extend` is whether shift is held, and
        // the selection moves against the layout on screen.
        let moving = |ui: &mut Ui, f: Move| {
            ui.edit_focused(None, |editor, ts, _| editor.select_with(ts, |s, l| f(s, l, shift)));
            Some(Handled::Yes)
        };
        let to_start = |s: parley::Selection, l: &parley::Layout<u32>, e: bool| {
            if e {
                s.extend(parley::Cursor::from_byte_index(l, 0, parley::Affinity::Downstream))
            } else {
                parley::Selection::from_byte_index(l, 0, parley::Affinity::Downstream)
            }
        };
        let to_end = |s: parley::Selection, l: &parley::Layout<u32>, e: bool| {
            let end = parley::Cursor::from_byte_index(l, usize::MAX, parley::Affinity::Downstream);
            if e { s.extend(end) } else { end.into() }
        };
        let key = press.key.folded();
        match key {
            Key::Left if plain => moving(self, |s, l, e| s.previous_visual(l, e)),
            Key::Right if plain => moving(self, |s, l, e| s.next_visual(l, e)),
            Key::Left if only(false, false, true) => moving(self, |s, l, e| s.previous_visual_word(l, e)),
            Key::Right if only(false, false, true) => moving(self, |s, l, e| s.next_visual_word(l, e)),
            Key::Left if only(true, false, false) => moving(self, |s, l, e| s.line_start(l, e)),
            Key::Right if only(true, false, false) => moving(self, |s, l, e| s.line_end(l, e)),
            Key::Home if plain => moving(self, |s, l, e| s.line_start(l, e)),
            Key::End if plain => moving(self, |s, l, e| s.line_end(l, e)),
            Key::Up | Key::PageUp if !multiline && (plain || only(true, false, false)) => moving(self, to_start),
            Key::Down | Key::PageDown if !multiline && (plain || only(true, false, false)) => moving(self, to_end),
            Key::Up if plain => moving(self, |s, l, e| s.previous_line(l, e)),
            Key::Down if plain => moving(self, |s, l, e| s.next_line(l, e)),
            Key::Up | Key::PageUp if only(true, false, false) || plain => moving(self, to_start),
            Key::Down | Key::PageDown if only(true, false, false) || plain => moving(self, to_end),
            Key::Up if only(false, false, true) => moving(self, |s, l, e| s.hard_line_start(l, e)),
            Key::Down if only(false, false, true) => moving(self, |s, l, e| s.hard_line_end(l, e)),
            Key::Backspace if plain || only(false, true, false) => {
                self.edit_focused(Some(Deleting), |e, ts, _| e.driver(ts).backdelete());
                Some(Handled::Yes)
            }
            Key::Backspace if only(false, false, true) => {
                self.edit_focused(Some(Other), |e, ts, _| e.driver(ts).backdelete_word());
                Some(Handled::Yes)
            }
            Key::Backspace if only(true, false, false) => {
                self.edit_focused(Some(Other), |e, ts, _| {
                    if e.editor.raw_selection().is_collapsed() {
                        e.select_with(ts, |s, l| s.line_start(l, true));
                    }
                    e.driver(ts).delete_selection();
                });
                Some(Handled::Yes)
            }
            Key::Delete if plain => {
                self.edit_focused(Some(Deleting), |e, ts, _| e.driver(ts).delete());
                Some(Handled::Yes)
            }
            Key::Delete if only(false, false, true) => {
                // To the end of the word, as macOS does; Parley's
                // `delete_word` goes on to the start of the next one.
                self.edit_focused(Some(Other), |e, ts, _| {
                    if e.editor.raw_selection().is_collapsed() {
                        e.select_with(ts, |s, l| s.next_visual_word(l, true));
                    }
                    e.driver(ts).delete_selection();
                });
                Some(Handled::Yes)
            }
            Key::Delete if only(true, false, false) => {
                self.edit_focused(Some(Other), |e, ts, _| {
                    if e.editor.raw_selection().is_collapsed() {
                        e.select_with(ts, |s, l| s.line_end(l, true));
                    }
                    e.driver(ts).delete_selection();
                });
                Some(Handled::Yes)
            }
            Key::Enter if multiline && !m.cmd && !m.ctrl => {
                self.edit_focused(Some(Other), |e, ts, _| e.driver(ts).insert_or_replace_selection("\n"));
                Some(Handled::Yes)
            }
            Key::Enter if !multiline && (plain || m == crate::input::Modifiers::SHIFT) => {
                let field = self.nodes[index].field.as_ref()?;
                match (field.on_submit.clone(), field.options.traits.return_key) {
                    (Some(submit), _) => {
                        self.finish_composing(&path);
                        self.queue.push(Queued::Press(submit));
                    }
                    (None, ReturnKey::Return) => return None,
                    // What the key says, for a field that says nothing else.
                    (None, ReturnKey::Next) if self.focus_next_field(shift) => {}
                    (None, _) => self.blur(),
                }
                Some(Handled::Yes)
            }
            // The emacs keys every macOS text view understands.
            Key::Char(c) if only(false, true, false) => match c {
                'a' => moving(self, |s, l, e| s.line_start(l, e)),
                'e' => moving(self, |s, l, e| s.line_end(l, e)),
                'b' => moving(self, |s, l, e| s.previous_visual(l, e)),
                'f' => moving(self, |s, l, e| s.next_visual(l, e)),
                'p' if multiline => moving(self, |s, l, e| s.previous_line(l, e)),
                'n' if multiline => moving(self, |s, l, e| s.next_line(l, e)),
                'p' => moving(self, to_start),
                'n' => moving(self, to_end),
                'd' => {
                    self.edit_focused(Some(Deleting), |e, ts, _| e.driver(ts).delete());
                    Some(Handled::Yes)
                }
                'h' => {
                    self.edit_focused(Some(Deleting), |e, ts, _| e.driver(ts).backdelete());
                    Some(Handled::Yes)
                }
                'k' => {
                    self.edit_focused(Some(Other), |e, ts, extra| {
                        let keep = !e.is_secure() && !e.read_only;
                        if e.editor.raw_selection().is_collapsed() {
                            e.select_with(ts, |s, l| s.line_end(l, true));
                        }
                        if let Some(killed) = e.editor.selected_text()
                            && keep
                        {
                            *extra.yank = killed.to_string();
                        }
                        e.driver(ts).delete_selection();
                    });
                    Some(Handled::Yes)
                }
                'y' => {
                    let yank = clean(&self.yank, multiline);
                    self.edit_focused(Some(Other), |e, ts, _| e.insert(ts, &yank));
                    Some(Handled::Yes)
                }
                _ => None,
            },
            Key::Char(c) if m.cmd && !m.ctrl && !m.alt => match (c, shift) {
                ('a', false) => {
                    self.edit_focused(None, |e, ts, _| e.driver(ts).select_all());
                    Some(Handled::Yes)
                }
                ('c', false) => {
                    let editor = self.editors.get(&path)?;
                    if let Some(selected) = editor.editor.selected_text()
                        && !editor.is_secure()
                    {
                        self.store.clipboard.0.write(selected.to_string());
                    }
                    Some(Handled::Yes)
                }
                ('x', false) => {
                    self.edit_focused(Some(Other), |e, ts, extra| {
                        if e.is_secure() || e.read_only {
                            return;
                        }
                        if let Some(selected) = e.editor.selected_text() {
                            extra.clipboard.write(selected.to_string());
                            e.driver(ts).delete_selection();
                        }
                    });
                    Some(Handled::Yes)
                }
                ('v', false) => {
                    let pasted = self.store.clipboard.0.read().map(|text| clean(&text, multiline)).unwrap_or_default();
                    if !pasted.is_empty() {
                        self.edit_focused(Some(Other), |e, ts, _| e.insert(ts, &pasted));
                    }
                    Some(Handled::Yes)
                }
                ('z', false) => {
                    self.undo_redo(true);
                    Some(Handled::Yes)
                }
                ('z', true) => {
                    self.undo_redo(false);
                    Some(Handled::Yes)
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn undo_redo(&mut self, undo: bool) {
        self.edit_focused(None, |editor, ts, _| {
            let current = {
                let selection = editor.editor.raw_selection();
                Snap { text: editor.value_text(), anchor: selection.anchor().index(), focus: selection.focus().index() }
            };
            let (from, to) = if undo { (&mut editor.undo, &mut editor.redo) } else { (&mut editor.redo, &mut editor.undo) };
            let Some(snap) = from.pop() else { return };
            to.push(current);
            editor.restore(&snap, ts);
        });
    }
}

/// The parts of `Ui` an edit may touch besides the editor and text system.
pub(crate) struct Ui2<'a> {
    clipboard: &'a mut dyn crate::input::Clipboard,
    yank: &'a mut String,
}

// What the accessibility tree (`a11y.rs`) reads of a field and writes to it.
impl FieldEditor {
    /// The text as shown (bullets in a secure field, any composition in
    /// place) and the selection's anchor and focus as byte offsets into it.
    pub(crate) fn a11y_shown(&self) -> (&str, usize, usize) {
        let selection = self.editor.raw_selection();
        (self.editor.raw_text(), selection.anchor().index(), selection.focus().index())
    }

    /// The text as shown, in runs, relative to its own top-left.
    pub(crate) fn a11y_runs(&self) -> Rc<[TextRun]> {
        let shaped = self.display_shaped().clone();
        let mut kept = self.runs.borrow_mut();
        if let Some((of, runs)) = &*kept
            && Rc::ptr_eq(of, &shaped)
        {
            return runs.clone();
        }
        let text = self.editor.raw_text();
        let runs: Rc<[TextRun]> = match self.layout() {
            Some(layout) => text_runs(layout, text).into(),
            None => plain_runs(text).into(),
        };
        *kept = Some((shaped, runs.clone()));
        runs
    }

    /// The byte of the value that the byte `shown` of the text as shown
    /// stands for: a secure field shows a bullet for each character.
    pub(crate) fn a11y_value_byte(&self, shown: usize) -> usize {
        let text = self.editor.raw_text();
        let shown = floor_boundary(text, shown);
        match &self.secret {
            Some(secret) => char_byte(secret, text[..shown].chars().count()),
            None => floor_boundary(&self.value_text(), shown),
        }
    }
}

/// `text` as a field holding it would keep it.
pub(crate) fn a11y_clean(text: &str, multiline: bool) -> String {
    clean(text, multiline)
}
