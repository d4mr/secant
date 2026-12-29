//! Text: shaping and line breaking, in logical pixels.
//!
//! Parley shapes with the system's fonts and breaks lines. The result is
//! plain data (glyph ids and positions per font), so the core can measure
//! and lay out text without a GPU; rasterizing glyphs is the renderer's job.

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(target_os = "ios")]
pub(crate) mod ios;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use std::borrow::Cow;

use parley::setting::Tag;
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontStyle, FontVariation, FontVariations, FontWeight, GenericFamily,
    Language, Layout, LayoutContext, LineHeight, PositionedLayoutItem, StyleProperty, TextWrapMode,
};

pub use parley::FontData;

use crate::theme::Paint;

/// Which face a piece of text is set in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Font {
    /// The system UI font (SF on macOS and iOS).
    #[default]
    System,
    /// The system monospaced font: SF Mono on macOS and iOS, else Menlo, DejaVu
    /// Sans Mono, Consolas, or the platform's monospace. Printable ASCII on
    /// one line is set on an exact grid: every character advances by
    /// [`mono_advance`].
    Mono,
    /// A font family by name, such as `"Georgia"`. Characters the family
    /// lacks, or a family that is not installed, fall back to the system
    /// UI font and then to whatever font has them (emoji and so on).
    /// For a name known only at run time, use [`Font::named`].
    Family(&'static str),
}

impl Font {
    /// A family named at run time (from a config file, say). Names are
    /// interned: each distinct name is stored once for the life of the
    /// process, however often it is asked for, so `Font` stays `Copy`.
    pub fn named(name: &str) -> Font {
        static NAMES: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> = std::sync::Mutex::new(None);
        let mut names = NAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let names = names.get_or_insert_with(Default::default);
        if let Some(&kept) = names.get(name) {
            return Font::Family(kept);
        }
        let kept: &'static str = Box::leak(name.into());
        names.insert(kept);
        Font::Family(kept)
    }
}

/// Where each line of text sits across its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// Left in left-to-right text, right in right-to-left text.
    #[default]
    Start,
    Center,
    /// Right in left-to-right text, left in right-to-left text.
    End,
    /// Wrapped lines fill the width, their spaces widened; a paragraph's
    /// last line is set as `Start`.
    Justify,
    /// The left edge, whichever way the text reads.
    Left,
    Right,
}

/// Where a line that is too long for its box is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cut {
    #[default]
    End,
    /// Both ends stay: a file's name with its ending, an address with its
    /// site and its page.
    Middle,
    /// The end stays.
    Start,
}

/// The default distance between baselines, as a multiple of the size.
pub const LINE_HEIGHT: f32 = 1.3;

/// How a piece of text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextStyle {
    pub size: f32,
    pub weight: f32,
    pub wrap: bool,
    pub truncate: bool,
    pub font: Font,
    pub italic: bool,
    pub align: TextAlign,
    /// Baseline to baseline, as a multiple of `size`.
    pub line_height: f32,
    /// Extra space after every character, in logical pixels.
    pub letter_spacing: f32,
    /// 0 for no limit; else lines past this many are cut, with an ellipsis.
    pub max_lines: u32,
    /// With `truncate`, above 0: the line is shaped whole and fades out at
    /// its end instead of ending in an ellipsis (how far and where are the
    /// element's look: `El::fade_end_inset`). 0 for none.
    pub fade: f32,
    /// With `truncate`: which part goes.
    pub cut: Cut,
    /// The language the text is in, when that is known.
    pub lang: Option<Language>,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            size: 13.0,
            weight: 400.0,
            wrap: false,
            truncate: false,
            font: Font::System,
            italic: false,
            align: TextAlign::Start,
            line_height: LINE_HEIGHT,
            letter_spacing: 0.0,
            max_lines: 0,
            fade: 0.0,
            cut: Cut::End,
            lang: None,
        }
    }
}

/// How a decoration line is drawn: a span's underline
/// ([`Span::underline_style`]) or a line element ([`El::line_style`]).
/// Each takes the line's thickness `t` as its unit: `Double` is two lines
/// `t` apart, `Dotted` is `t`-square dots `t` apart, `Dashed` is `3t`
/// dashes `2t` apart, and `Curly` is a wave `6t` long that rises and falls
/// `t` around the line.
///
/// [`El::line_style`]: crate::El::line_style
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineStyle {
    #[default]
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// A styled byte range of a [`rich_text`](crate::rich_text): its own ink,
/// weight, slant, face, background and lines (underline, strikethrough).
/// Later spans win where spans overlap; lines and backgrounds of every
/// span are drawn.
/// Ranges are clamped to the text and moved back to character boundaries;
/// empty or reversed ranges do nothing.
///
/// ```
/// # use secant::prelude::*;
/// use secant::text::Span;
/// let code = rich_text("let x = 1;", vec![
///     Span::new(0..3).ink(Ink::Accent).weight(600.0),
///     Span::new(8..9).ink(Paint::rgb8(200, 120, 40)),
/// ]);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    /// `None` keeps the element's ink.
    pub ink: Option<Paint>,
    /// `None` keeps the element's weight.
    pub weight: Option<f32>,
    pub italic: bool,
    /// Painted behind the span's glyphs, a line high.
    pub background: Option<Paint>,
    /// `None` keeps the element's face.
    pub font: Option<Font>,
    /// A line under the span, at the font's underline position and
    /// thickness.
    pub underline: Option<Paint>,
    /// How the underline is drawn.
    pub underline_style: LineStyle,
    /// A line through the span, in its ink, at the font's strikethrough
    /// position and thickness.
    pub strikethrough: bool,
}

impl Span {
    /// Style the bytes in `range`. Until a method below says otherwise, they
    /// look like the rest of the line.
    pub fn new(range: Range<usize>) -> Span {
        Span { range, ink: None, weight: None, italic: false, background: None, font: None, underline: None, underline_style: LineStyle::Single, strikethrough: false }
    }
    /// The color of these letters.
    pub fn ink(mut self, ink: impl Into<Paint>) -> Span {
        self.ink = Some(ink.into());
        self
    }
    /// How heavy these letters are, 100 to 900.
    pub fn weight(mut self, weight: f32) -> Span {
        self.weight = Some(weight);
        self
    }
    /// Slant these letters.
    pub fn italic(mut self) -> Span {
        self.italic = true;
        self
    }
    /// Paint a band behind these letters, as tall as the line.
    pub fn background(mut self, paint: impl Into<Paint>) -> Span {
        self.background = Some(paint.into());
        self
    }
    /// Set the span in another face: inline code in [`Font::Mono`] inside
    /// prose, say. Its weight is the span's, else the element's.
    pub fn font(mut self, font: Font) -> Span {
        self.font = Some(font);
        self
    }
    /// Draw a line under these letters.
    pub fn underline(mut self, paint: impl Into<Paint>) -> Span {
        self.underline = Some(paint.into());
        self
    }
    /// An underline drawn double, curly, dotted or dashed: a spelling
    /// mistake's squiggle, a link's dots.
    pub fn underline_style(mut self, paint: impl Into<Paint>, style: LineStyle) -> Span {
        self.underline = Some(paint.into());
        self.underline_style = style;
        self
    }
    /// Draw a line through these letters.
    pub fn strikethrough(mut self) -> Span {
        self.strikethrough = true;
        self
    }
}

/// The part of a span that changes shaping, with the range made safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShapeSpan {
    pub start: u32,
    pub end: u32,
    /// `f32` bits of the weight, or 0 for none.
    pub weight: u32,
    pub italic: bool,
    pub font: Option<Font>,
}

fn floor_char(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Safe shaping spans for `text`: index `i` here is span `i` (brush `i + 1`).
pub(crate) fn shape_spans(text: &str, spans: &[Span]) -> Rc<[ShapeSpan]> {
    spans
        .iter()
        .map(|span| {
            let start = floor_char(text, span.range.start);
            let end = floor_char(text, span.range.end).max(start);
            let weight = span.weight.filter(|w| w.is_finite()).map(|w| w.clamp(1.0, 1000.0).to_bits()).unwrap_or(0);
            ShapeSpan { start: start as u32, end: end as u32, weight, italic: span.italic, font: span.font }
        })
        .collect()
}

/// One run of glyphs in one font at one size.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub font: FontData,
    /// Font size in logical pixels.
    pub size: f32,
    /// Normalized variation coordinates (weight and so on for variable fonts).
    pub coords: Vec<i16>,
    /// `(glyph id, x, y)`: the glyph's origin on its baseline, relative to
    /// the text's top-left, in logical pixels.
    pub glyphs: Vec<(u32, f32, f32)>,
    /// 0 for the element's own style, `i + 1` for span `i` of a rich text.
    pub style: u32,
}

/// A caret position: the byte offset of a cluster boundary, its x, and the
/// line it is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub byte: u32,
    pub x: f32,
    pub line: u32,
}

/// Text after shaping and line breaking.
#[derive(Clone, Debug, Default)]
pub struct ShapedText {
    /// How wide the widest line is.
    pub width: f32,
    pub height: f32,
    /// It reads from right to left: a line begins at its right end.
    pub rtl: bool,
    /// The left and right end of its glyph runs, over all lines, from the
    /// text's own left edge. Centered and end-aligned lines, and wrapped
    /// right-to-left ones, do not start at 0.
    pub across: [f32; 2],
    pub runs: Vec<GlyphRun>,
    /// The text that was actually shaped: shorter than the source, and ending
    /// in an ellipsis, when it was truncated to fit.
    pub shown: String,
    /// Every caret position, by line then in visual order.
    pub edges: Vec<Edge>,
    /// Each line's top and height.
    pub lines: Vec<[f32; 2]>,
    /// Each line's baseline (from the text's top) and its first font's
    /// decoration metrics: where underlines and strikethroughs go.
    pub decorations: Vec<LineDecorations>,
}

/// Where a line's underline and strikethrough go, in logical pixels from
/// the text's top: each the top of the line and its thickness.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineDecorations {
    pub baseline: f32,
    pub underline: [f32; 2],
    pub strikethrough: [f32; 2],
}

impl ShapedText {
    /// The boxes a byte range covers, one per line it is on, with the
    /// line's index: `[x, y, width, height]`, a line high, relative to the
    /// text's top-left. What a selection is drawn from.
    pub fn range_rects(&self, range: Range<usize>, out: impl FnMut(usize, [f32; 4])) {
        range_rects_on_lines(self, range.start.min(u32::MAX as usize) as u32..range.end.min(u32::MAX as usize) as u32, out);
    }

    /// Where `text`, which this shows, can be cut: before each cluster, from
    /// 0, and at its end.
    fn boundaries(&self, text: &str) -> Vec<usize> {
        let mut at: Vec<usize> = self.edges.iter().map(|edge| edge.byte as usize).filter(|&at| text.is_char_boundary(at)).collect();
        at.extend([0, text.len()]);
        at.sort_unstable();
        at.dedup();
        at
    }

    /// The decoration lines a byte range covers, one per line it is on:
    /// `[x, y, width, thickness]` relative to the text's top-left.
    pub fn decoration_rects(&self, range: Range<usize>, strike: bool, mut out: impl FnMut([f32; 4])) {
        let range = range.start.min(u32::MAX as usize) as u32..range.end.min(u32::MAX as usize) as u32;
        range_rects_on_lines(self, range, |line, rect| {
            let Some(d) = self.decorations.get(line) else { return };
            let [top, thickness] = if strike { d.strikethrough } else { d.underline };
            out([rect[0], top, rect[2], thickness.max(0.5)]);
        });
    }
}

/// The x of the caret before byte `byte` (the nearest cluster boundary at
/// or before it), on the first line that has it. Past the end it is the
/// end of the text.
pub fn caret_x(shaped: &ShapedText, byte: usize) -> f32 {
    let byte = byte.min(u32::MAX as usize) as u32;
    let mut best: Option<Edge> = None;
    for edge in &shaped.edges {
        if edge.byte <= byte && best.is_none_or(|b| edge.byte > b.byte) {
            best = Some(*edge);
        }
    }
    best.map(|e| e.x).unwrap_or(0.0)
}

/// The byte offset of the caret position nearest `x` on the first line.
pub fn byte_at_x(shaped: &ShapedText, x: f32) -> usize {
    byte_at(shaped, x, shaped.lines.first().map(|l| l[0] + l[1] / 2.0).unwrap_or(0.0))
}

/// The byte offset of the caret position nearest `(x, y)`: the line under
/// `y` (clamped to the first and last), then the nearest edge on it.
pub fn byte_at(shaped: &ShapedText, x: f32, y: f32) -> usize {
    let line = if !y.is_finite() || shaped.lines.is_empty() {
        0
    } else {
        shaped.lines.iter().position(|l| y < l[0] + l[1]).unwrap_or(shaped.lines.len() - 1) as u32
    };
    let x = if x.is_finite() { x as f64 } else { 0.0 };
    shaped
        .edges
        .iter()
        .filter(|e| e.line == line)
        .min_by(|a, b| (a.x as f64 - x).abs().total_cmp(&(b.x as f64 - x).abs()))
        .map(|e| e.byte as usize)
        .unwrap_or(0)
}

/// The boxes a byte range covers, one per line it is on, a line high,
/// relative to the text's top-left.
pub(crate) fn range_rects(shaped: &ShapedText, range: Range<u32>, mut out: impl FnMut([f32; 4])) {
    range_rects_on_lines(shaped, range, |_, rect| out(rect));
}

/// [`range_rects`], with the index of the line each box is on.
fn range_rects_on_lines(shaped: &ShapedText, range: Range<u32>, mut out: impl FnMut(usize, [f32; 4])) {
    if range.start >= range.end {
        return;
    }
    // Edges are in line order, and a line's bytes all come before the next
    // one's: only the lines the range is on are walked.
    let on_line = |line: usize| {
        let from = shaped.edges.partition_point(|e| (e.line as usize) < line);
        let rest = &shaped.edges[from..];
        &rest[..rest.partition_point(|e| e.line as usize == line)]
    };
    let ends = |line: usize| on_line(line).iter().map(|e| e.byte).max().unwrap_or(0);
    let (mut first, mut after) = (0, shaped.lines.len());
    while first < after {
        let middle = (first + after) / 2;
        if ends(middle) <= range.start { first = middle + 1 } else { after = middle }
    }
    for (line, &[top, height]) in shaped.lines.iter().enumerate().skip(first) {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        // The span covers the clusters from its start to its end: the
        // edges at or inside the range bound them.
        let mut edges: Vec<Edge> = on_line(line).to_vec();
        if edges.iter().all(|e| e.byte >= range.end) {
            break;
        }
        edges.sort_by(|a, b| a.x.total_cmp(&b.x));
        for pair in edges.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let cluster_start = a.byte.min(b.byte);
            if cluster_start >= range.start && cluster_start < range.end {
                lo = lo.min(a.x);
                hi = hi.max(b.x);
            }
        }
        if hi > lo {
            out(line, [lo, top, hi - lo, height]);
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapeKey {
    text: String,
    size: u32,
    weight: u32,
    font: Font,
    italic: bool,
    spans: Option<Rc<[ShapeSpan]>>,
    /// Wrap width in logical pixels, or `u32::MAX` for a single line.
    max_width: u32,
    line_height: u32,
    letter_spacing: u32,
    max_lines: u32,
    align: TextAlign,
    lang: Option<Language>,
    /// The width lines are aligned across, or `u32::MAX` for none.
    align_width: u32,
}

/// What the grid fast path needs for one size and weight of the mono face.
struct MonoFace {
    font: FontData,
    coords: Vec<i16>,
    /// Glyph ids of printable ASCII, `' '..='~'`.
    glyphs: [u32; 95],
    advance: f32,
    baseline: f32,
    height: f32,
    decorations: LineDecorations,
}

const ASCII: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";

/// The build a cached text was last asked for in, shared with whoever keeps
/// the text without asking again ([`TextSystem::pin`]).
pub(crate) type Pin = Rc<std::cell::Cell<u64>>;

/// Fonts, scratch space and a cache of shaped text.
pub(crate) struct TextSystem {
    pub(crate) fonts: FontContext,
    pub(crate) layouts: LayoutContext<u32>,
    cache: HashMap<ShapeKey, (Rc<ShapedText>, Pin)>,
    /// While set, every cached text asked for is noted here ([`traced`](Self::traced)).
    trace: Option<Vec<Pin>>,
    /// `None` when the mono face is not on a grid (or not found).
    mono: HashMap<(u32, u32), Option<Rc<MonoFace>>>,
    generation: u64,
    /// The symbol fallback the cache was shaped with.
    symbols_epoch: u64,
    /// Texts shaped from scratch, for `ui.stats()`.
    pub(crate) shapes: u64,
    /// Of those, the ones set on the mono grid without the shaper.
    pub(crate) grid_shapes: u64,
    /// The system fonts loaded for glyphs the text's own fonts lack.
    pub(crate) substitutes: std::collections::HashSet<String>,
}

/// The family the system's monospaced faces are registered under, first in
/// the mono stack.
const MONO_FAMILY: &str = "Secant Mono";

/// macOS ships SF Mono as two variable files, upright and italic, and the
/// italic file does not set the OS/2 italic bit: the system collection lists
/// both as one upright family at the same weight, so a weight above 500
/// matched the italic face. They are registered again under `MONO_FAMILY`
/// with the italic one marked italic. Read once per process.
#[cfg(not(target_os = "ios"))]
fn register_mono(fonts: &mut FontContext) {
    use parley::fontique::{Blob, FontInfoOverride};
    use std::sync::{Arc, OnceLock};
    static FILES: OnceLock<Vec<(Blob<u8>, FontStyle)>> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return Vec::new();
        }
        let upright = "/System/Library/Fonts/SFNSMono.ttf";
        let italic = "/System/Library/Fonts/SFNSMonoItalic.ttf";
        let read = |path: &str| std::fs::read(path).ok().map(|bytes| Blob::new(Arc::new(bytes)));
        // Both or neither: an italic face alone would answer upright text.
        match (read(upright), read(italic)) {
            (Some(u), Some(i)) => vec![(u, FontStyle::Normal), (i, FontStyle::Italic)],
            _ => Vec::new(),
        }
    });
    for (blob, style) in files {
        let info = FontInfoOverride { family_name: Some(MONO_FAMILY), style: Some(*style), ..Default::default() };
        fonts.collection.register_fonts(blob.clone(), Some(info));
    }
}

impl Default for TextSystem {
    fn default() -> Self {
        #[cfg(target_os = "ios")]
        let mut fonts = ios::context();
        #[cfg(not(target_os = "ios"))]
        let mut fonts = FontContext::new();
        #[cfg(not(target_os = "ios"))]
        register_mono(&mut fonts);
        DEFAULT_SYMBOLS.get_or_init(|| default_symbols(&mut fonts));
        TextSystem {
            fonts,
            layouts: LayoutContext::new(),
            cache: HashMap::new(),
            trace: None,
            mono: HashMap::new(),
            generation: 0,
            symbols_epoch: SYMBOLS_EPOCH.load(std::sync::atomic::Ordering::Relaxed),
            shapes: 0,
            grid_shapes: 0,
            substitutes: Default::default(),
        }
    }
}

/// How much text no longer shown is kept shaped, in bytes, each text counted
/// as [`SPARE_ENTRY`] more: about a thousand labels.
const MOST_SPARE: usize = 128 * 1024;
const SPARE_ENTRY: usize = 96;

impl TextSystem {
    /// Start a build: what it doesn't ask for is spare after it.
    pub(crate) fn begin_build(&mut self) {
        self.generation += 1;
    }

    pub(crate) fn end_build(&mut self) {
        // Spare texts stay while they are few: a list that comes back, a
        // menu opened again and a hover that ends show what was shaped
        // before, and shaping is the dearest part of a first frame.
        let generation = self.generation;
        let spare: usize = self.cache.iter().filter(|(_, (_, seen))| seen.get() != generation).map(|(key, _)| key.text.len() + SPARE_ENTRY).sum();
        if spare > MOST_SPARE {
            self.cache.retain(|_, (_, seen)| seen.get() == generation);
        }
    }

    /// Forget every text the last build did not show.
    pub(crate) fn drop_spares(&mut self) {
        let generation = self.generation;
        self.cache.retain(|_, (_, seen)| seen.get() == generation);
        self.cache.shrink_to_fit();
    }

    /// Run `shape`, noting in `pins` every cached text it asks for: what
    /// to [`pin`](Self::pin) in a later build that keeps its result
    /// without shaping again.
    pub(crate) fn traced<R>(&mut self, pins: &mut Vec<Pin>, shape: impl FnOnce(&mut Self) -> R) -> R {
        pins.clear();
        let outer = self.trace.replace(std::mem::take(pins));
        let shaped = shape(self);
        *pins = std::mem::replace(&mut self.trace, outer).unwrap_or_default();
        shaped
    }

    /// Keep these cached texts through this build, as asking for them
    /// again would.
    pub(crate) fn pin(&self, pins: &[Pin]) {
        for pin in pins {
            pin.set(self.generation);
        }
    }

    /// Shape `text`, breaking lines at `max_width` when given.
    pub(crate) fn shape(&mut self, text: &str, style: TextStyle, max_width: Option<f32>) -> Rc<ShapedText> {
        self.shape_rich(text, style, None, max_width)
    }

    /// Shape `text`, breaking lines at `max_width` when given. Lines are
    /// aligned across `max_width`, or the widest line.
    pub(crate) fn shape_rich(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: Option<&Rc<[ShapeSpan]>>,
        max_width: Option<f32>,
    ) -> Rc<ShapedText> {
        self.shape_in(text, style, spans, max_width, None)
    }

    /// [`shape_rich`](Self::shape_rich), with the lines aligned across a
    /// box `box_width` wide (unless they wrap at a width of their own).
    pub(crate) fn shape_in(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: Option<&Rc<[ShapeSpan]>>,
        max_width: Option<f32>,
        box_width: Option<f32>,
    ) -> Rc<ShapedText> {
        let style = style.sane();
        let width = |w: Option<f32>| w.filter(|w| !w.is_nan()).map(|w| w.clamp(0.0, 1e7).ceil());
        let max_width = width(max_width);
        let align_width = if style.align == TextAlign::Start { None } else { max_width.or(width(box_width)) };
        let key = ShapeKey {
            text: text.to_string(),
            size: style.size.to_bits(),
            weight: style.weight.to_bits(),
            font: style.font,
            italic: style.italic,
            spans: spans.cloned(),
            max_width: max_width.map(|w| w as u32).unwrap_or(u32::MAX),
            line_height: style.line_height.to_bits(),
            letter_spacing: style.letter_spacing.to_bits(),
            max_lines: style.max_lines,
            align: if align_width.is_some() { style.align } else { TextAlign::Start },
            lang: style.lang,
            align_width: align_width.map(|w| w as u32).unwrap_or(u32::MAX),
        };
        let epoch = SYMBOLS_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
        if epoch != self.symbols_epoch {
            self.symbols_epoch = epoch;
            self.cache.clear();
        }
        let generation = self.generation;
        if let Some((shaped, seen)) = self.cache.get(&key) {
            seen.set(generation);
            if let Some(trace) = &mut self.trace {
                trace.push(seen.clone());
            }
            return shaped.clone();
        }
        let shaped = if style.max_lines > 0 {
            self.clamp_lines(text, style, spans, max_width, align_width)
        } else {
            self.shapes += 1;
            let spans = spans.map(|s| &**s).unwrap_or(&[]);
            match self.shape_grid(text, style, spans, max_width, align_width) {
                Some(shaped) => {
                    self.grid_shapes += 1;
                    shaped
                }
                None => self.shape_parley(text, style, spans, max_width, align_width),
            }
        };
        let shaped = Rc::new(shaped);
        let seen: Pin = Rc::new(std::cell::Cell::new(generation));
        if let Some(trace) = &mut self.trace {
            trace.push(seen.clone());
        }
        self.cache.insert(key, (shaped.clone(), seen));
        shaped
    }

    /// `text` cut to `style.max_lines` lines, the last ending in an
    /// ellipsis when anything was cut.
    fn clamp_lines(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: Option<&Rc<[ShapeSpan]>>,
        max_width: Option<f32>,
        align_width: Option<f32>,
    ) -> ShapedText {
        let open = TextStyle { max_lines: 0, ..style };
        let full = self.shape_in(text, open, spans, max_width, align_width);
        let limit = style.max_lines as usize;
        if full.lines.len() <= limit {
            return (*full).clone();
        }
        // Everything up to the end of the last line kept, then the longest
        // prefix of that which still fits in the lines with an ellipsis.
        let last = limit as u32 - 1;
        let end = full.edges.iter().filter(|e| e.line == last).map(|e| e.byte as usize).max().unwrap_or(0);
        let end = floor_char(text, end);
        let mut cuts = full.boundaries(text);
        cuts.retain(|&at| at < end);
        cuts.push(end);
        let fits = |system: &mut TextSystem, at: usize| {
            let candidate = format!("{}…", text[..cuts[at]].trim_end());
            system.shape_in(&candidate, open, spans, max_width, align_width).lines.len() <= limit
        };
        let (mut good, mut bad) = (0, cuts.len());
        while good + 1 < bad {
            let mid = (good + bad) / 2;
            if fits(self, mid) {
                good = mid;
            } else {
                bad = mid;
            }
        }
        let shown = format!("{}…", text[..cuts[good]].trim_end());
        (*self.shape_in(&shown, open, spans, max_width, align_width)).clone()
    }

    /// Shape `text` on one line, cut short with an ellipsis if it is wider
    /// than `width`.
    pub(crate) fn shape_truncated(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: Option<&Rc<[ShapeSpan]>>,
        width: f32,
    ) -> Rc<ShapedText> {
        let style = TextStyle { max_lines: 0, ..style };
        let full = self.shape_in(text, style, spans, None, Some(width));
        if full.width <= width + 0.5 {
            return full;
        }
        // Cut between characters as the person counts them, never inside an
        // emoji or a letter with its marks; find the longest prefix that
        // fits with the ellipsis attached.
        let mut cuts = full.boundaries(text);
        if style.cut != Cut::End && spans.is_none() {
            return self.shape_cut(text, &cuts, style, width);
        }
        cuts.pop();
        let (mut fits, mut too_long) = (0, cuts.len());
        while fits + 1 < too_long {
            let mid = (fits + too_long) / 2;
            let candidate = format!("{}…", text[..cuts[mid]].trim_end());
            if self.shape_in(&candidate, style, spans, None, Some(width)).width <= width + 0.5 {
                fits = mid;
            } else {
                too_long = mid;
            }
        }
        let shown = format!("{}…", text[..cuts[fits]].trim_end());
        self.shape_in(&shown, style, spans, None, Some(width))
    }

    /// [`shape_truncated`](Self::shape_truncated) with the ellipsis at the
    /// start or in the middle: the most characters that fit around it.
    fn shape_cut(&mut self, text: &str, cuts: &[usize], style: TextStyle, width: f32) -> Rc<ShapedText> {
        let count = cuts.len() - 1;
        let shown = |kept: usize| {
            let front = if style.cut == Cut::Start { 0 } else { kept.div_ceil(2) };
            let back = cuts[count - (kept - front)];
            format!("{}…{}", text[..cuts[front]].trim_end(), text[back..].trim_start())
        };
        let (mut fits, mut too_long) = (0, count);
        while fits + 1 < too_long {
            let mid = (fits + too_long) / 2;
            if self.shape_in(&shown(mid), style, None, None, Some(width)).width <= width + 0.5 {
                fits = mid;
            } else {
                too_long = mid;
            }
        }
        self.shape_in(&shown(fits), style, None, None, Some(width))
    }

    /// The height of one line of text in this style.
    pub(crate) fn line_height(&mut self, style: TextStyle) -> f32 {
        self.shape("Mg", style, None).height
    }

    fn shape_uncached(&mut self, text: &str, style: TextStyle, spans: &[ShapeSpan], max_width: Option<f32>) -> ShapedText {
        self.shapes += 1;
        if let Some(shaped) = self.shape_grid(text, style, spans, max_width, None) {
            self.grid_shapes += 1;
            return shaped;
        }
        self.shape_parley(text, style, spans, max_width, None)
    }

    fn shape_parley(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: &[ShapeSpan],
        max_width: Option<f32>,
        align_width: Option<f32>,
    ) -> ShapedText {
        let layout = self.shape_parley_layout(text, style, spans, max_width, align_width);
        shaped_from_layout(&layout, text)
    }

    /// Lay `text` out with its spans' faces and weights, and keep the layout
    /// as well as its glyphs: a field's caret, selection and hit tests use
    /// the same advances as the glyphs it draws.
    pub(crate) fn shape_with_layout(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: &Rc<[ShapeSpan]>,
        max_width: Option<f32>,
    ) -> (Layout<u32>, ShapedText) {
        let style = style.sane();
        self.shapes += 1;
        let layout = self.shape_parley_layout(text, style, spans, max_width, None);
        let shaped = shaped_from_layout(&layout, text);
        (layout, shaped)
    }

    /// The Parley layout of `text`, retried once with fallback families and
    /// with room for a tall script's lines, as [`shape_parley`](Self::shape_parley)
    /// does.
    fn shape_parley_layout(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: &[ShapeSpan],
        max_width: Option<f32>,
        align_width: Option<f32>,
    ) -> Layout<u32> {
        let layout = self.layout_parley(text, style, spans, max_width, align_width, &[]);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            let missing = apple::missing_families(&mut self.fonts, &layout, text, style.lang);
            if !missing.is_empty() {
                self.substitutes.extend(missing.iter().map(|(_, name)| name.clone()));
                // Retry once, before measuring, breaking or painting the final
                // line. Leave every other cluster and all span styles intact.
                let retry = self.layout_parley(text, style, spans, max_width, align_width, &missing);
                if let Some(line_height) = tall(&retry, style) {
                    return self.layout_parley(text, TextStyle { line_height, ..style }, spans, max_width, align_width, &missing);
                }
                return retry;
            }
        }
        if let Some(line_height) = tall(&layout, style) {
            return self.layout_parley(text, TextStyle { line_height, ..style }, spans, max_width, align_width, &[]);
        }
        layout
    }

    fn layout_parley(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: &[ShapeSpan],
        max_width: Option<f32>,
        align_width: Option<f32>,
        missing: &[(Range<usize>, String)],
    ) -> Layout<u32> {
        // iOS's families are opened as they are asked for.
        #[cfg(target_os = "ios")]
        for font in std::iter::once(style.font).chain(spans.iter().filter_map(|span| span.font)) {
            if let Font::Family(name) = font {
                ios::named(&mut self.fonts, name);
            }
        }
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        for property in style_properties(style) {
            builder.push_default(property);
        }
        builder.push_default(StyleProperty::Locale(style.lang));
        if max_width.is_none() {
            builder.push_default(StyleProperty::TextWrapMode(TextWrapMode::NoWrap));
        } else {
            // A URL or long identifier must not overrun a wrapped label.
            builder.push_default(StyleProperty::OverflowWrap(parley::style::OverflowWrap::BreakWord));
        }
        for (i, span) in spans.iter().enumerate() {
            // Spans were made safe for the full text; a truncated one is
            // shorter.
            let end = floor_char(text, span.end as usize);
            let range = floor_char(text, span.start as usize).min(end)..end;
            if range.is_empty() {
                continue;
            }
            builder.push(StyleProperty::Brush(i as u32 + 1), range.clone());
            if let Some(font) = span.font {
                builder.push(StyleProperty::FontFamily(family(font)), range.clone());
            }
            if span.weight != 0 || span.font.is_some() {
                let font = span.font.unwrap_or(style.font);
                let weight = if span.weight != 0 { f32::from_bits(span.weight) } else { style.weight };
                builder.push(StyleProperty::FontWeight(FontWeight::new(weight_for(font, weight))), range.clone());
                builder.push(StyleProperty::FontVariations(variations(font, style.size, weight)), range.clone());
            }
            if span.italic {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), range);
            }
        }
        for (range, name) in missing {
            builder.push(StyleProperty::FontFamily(FontFamily::named(name)), range.clone());
        }
        let mut layout: Layout<u32> = builder.build(text);
        let alignment = match style.align {
            TextAlign::Start => Alignment::Start,
            TextAlign::Center => Alignment::Center,
            TextAlign::End => Alignment::End,
            TextAlign::Justify => Alignment::Justify,
            TextAlign::Left => Alignment::Left,
            TextAlign::Right => Alignment::Right,
        };
        layout.set_alignment(alignment, AlignmentOptions::default());
        // Text that does not wrap still breaks at the box width, for its
        // alignment: `NoWrap` keeps it from breaking there.
        layout.break_all_lines(max_width.or(align_width));
        layout
    }

    /// The mono face at this size and weight, if it sets ASCII on a grid.
    fn mono_face(&mut self, size: f32, weight: f32) -> Option<Rc<MonoFace>> {
        let key = (size.to_bits(), weight.to_bits());
        if let Some(face) = self.mono.get(&key) {
            return face.clone();
        }
        let style = TextStyle { size, weight, font: Font::Mono, ..TextStyle::default() };
        let reference = self.shape_parley(ASCII, style, &[], None, None);
        let face = (|| {
            let [run] = &reference.runs[..] else { return None };
            if run.glyphs.len() != 95 {
                return None;
            }
            let advance = reference.width / 95.0;
            let on_grid = run.glyphs.iter().enumerate().all(|(i, g)| (g.1 - advance * i as f32).abs() < 1e-3);
            if !on_grid || advance.is_nan() || advance <= 0.0 {
                return None;
            }
            let mut glyphs = [0u32; 95];
            for (slot, g) in glyphs.iter_mut().zip(&run.glyphs) {
                *slot = g.0;
            }
            Some(Rc::new(MonoFace {
                font: run.font.clone(),
                coords: run.coords.clone(),
                glyphs,
                advance,
                baseline: run.glyphs[0].2,
                height: reference.height,
                decorations: reference.decorations.first().copied().unwrap_or_default(),
            }))
        })();
        self.mono.insert(key, face.clone());
        face
    }

    /// Printable ASCII on one line in the mono face: glyphs straight from
    /// the face, on the grid, no shaper.
    fn shape_grid(
        &mut self,
        text: &str,
        style: TextStyle,
        spans: &[ShapeSpan],
        max_width: Option<f32>,
        align_width: Option<f32>,
    ) -> Option<ShapedText> {
        if style.font != Font::Mono
            || style.italic
            || align_width.is_some()
            || style.letter_spacing != 0.0
            || style.line_height != LINE_HEIGHT
            || (max_width.is_some() && style.wrap)
            || !text.bytes().all(|b| (0x20..=0x7e).contains(&b))
            || spans.iter().any(|s| s.italic || s.font.is_some_and(|f| f != Font::Mono))
        {
            return None;
        }
        let base = self.mono_face(style.size, style.weight)?;
        // Each byte's style: 0, or the last span covering it.
        let mut styles = vec![0u32; text.len()];
        for (i, span) in spans.iter().enumerate() {
            let end = (span.end as usize).min(text.len());
            for slot in &mut styles[(span.start as usize).min(end)..end] {
                *slot = i as u32 + 1;
            }
        }
        let mut faces: Vec<Rc<MonoFace>> = Vec::with_capacity(spans.len() + 1);
        faces.push(base.clone());
        for span in spans {
            let face = if span.weight == 0 { base.clone() } else { self.mono_face(style.size, f32::from_bits(span.weight))? };
            if (face.advance - base.advance).abs() > 1e-4 {
                return None;
            }
            faces.push(face);
        }
        let mut runs: Vec<GlyphRun> = Vec::new();
        let mut edges = Vec::with_capacity(text.len() + 1);
        for (i, b) in text.bytes().enumerate() {
            let x = base.advance * i as f32;
            edges.push(Edge { byte: i as u32, x, line: 0 });
            let style_index = styles[i];
            let face = &faces[style_index as usize];
            let glyph = (face.glyphs[(b - 0x20) as usize], x, face.baseline);
            match runs.last_mut() {
                Some(run) if run.style == style_index => run.glyphs.push(glyph),
                _ => runs.push(GlyphRun {
                    font: face.font.clone(),
                    size: style.size,
                    coords: face.coords.clone(),
                    glyphs: vec![glyph],
                    style: style_index,
                }),
            }
        }
        let width = base.advance * text.len() as f32;
        edges.push(Edge { byte: text.len() as u32, x: width, line: 0 });
        Some(ShapedText {
            width,
            height: base.height,
            rtl: false,
            across: [0.0, width],
            runs,
            shown: text.to_string(),
            edges,
            lines: vec![[0.0, base.height]],
            decorations: vec![base.decorations],
        })
    }
}

thread_local! {
    static INSPECT: std::cell::RefCell<TextSystem> = std::cell::RefCell::new(TextSystem::default());
}

/// Shape one line of system-font text the way a `text(..)` element with
/// this size and weight is shaped, for inspection and measurement outside
/// a `Ui` (glyph positions, advance width, the font and its variation
/// coordinates).
pub fn shape_line(text: &str, size: f32, weight: f32) -> ShapedText {
    shape_line_in(text, Font::System, size, weight)
}

/// [`shape_line`] in a chosen face.
pub fn shape_line_in(text: &str, font: Font, size: f32, weight: f32) -> ShapedText {
    let style = TextStyle { size: size.max(1.0), weight, font, ..TextStyle::default() };
    INSPECT.with(|system| system.borrow_mut().shape_uncached(text, style, &[], None))
}

/// [`shape_rich_line`] through the shaper even where the mono grid path
/// would apply: for checking that the two agree.
#[doc(hidden)]
pub fn shape_rich_line_shaper(text: &str, spans: &[Span], font: Font, size: f32, weight: f32) -> ShapedText {
    let style = TextStyle { size: size.max(1.0), weight, font, ..TextStyle::default() };
    let spans = shape_spans(text, spans);
    INSPECT.with(|system| system.borrow_mut().shape_parley(text, style, &spans, None, None))
}

/// One line of rich text shaped as [`rich_text`](crate::rich_text) shapes
/// it, for measuring carets and hits outside a `Ui`.
pub fn shape_rich_line(text: &str, spans: &[Span], font: Font, size: f32, weight: f32) -> ShapedText {
    let style = TextStyle { size: size.max(1.0), weight, font, ..TextStyle::default() };
    let spans = shape_spans(text, spans);
    INSPECT.with(|system| system.borrow_mut().shape_uncached(text, style, &spans, None))
}

/// Rich text broken into lines at `max_width`, as a
/// [`rich_text`](crate::rich_text) with `.wrap()` is in a box that wide:
/// for measuring heights and hit testing outside a `Ui`. `lines` and
/// `edges` say where it broke.
pub fn shape_rich_wrapped(text: &str, spans: &[Span], font: Font, size: f32, weight: f32, max_width: f32) -> ShapedText {
    let style = TextStyle { size: size.max(1.0), weight, font, wrap: true, ..TextStyle::default() };
    let spans = shape_spans(text, spans);
    let max_width = if max_width.is_nan() { 0.0 } else { max_width.clamp(0.0, 1e7).ceil() };
    INSPECT.with(|system| system.borrow_mut().shape_uncached(text, style, &spans, Some(max_width)))
}

/// The width of one cell of the mono face at this size and weight: every
/// printable ASCII character advances by exactly this. `None` if the
/// system's monospaced font is not monospaced on this machine.
pub fn mono_advance(size: f32, weight: f32) -> Option<f32> {
    INSPECT.with(|system| system.borrow_mut().mono_face(size.max(1.0), weight).map(|face| face.advance))
}

/// The weight that Bold Text asks for in place of `weight`: what iOS gives
/// its own font (measured on iOS 27: Regular becomes Semibold, Medium Bold,
/// Semibold Heavy, Bold Black, and the light ones one step more).
pub(crate) fn bolder(weight: f32) -> f32 {
    const STEPS: [(f32, f32); 7] = [(100.0, 200.0), (200.0, 300.0), (300.0, 400.0), (400.0, 600.0), (500.0, 700.0), (600.0, 800.0), (700.0, 900.0)];
    if !weight.is_finite() || weight >= 700.0 {
        return weight.max(900.0);
    }
    let w = weight.max(100.0);
    let i = (((w - 100.0) / 100.0) as usize).min(5);
    let ((a, from), (b, to)) = (STEPS[i], STEPS[i + 1]);
    from + (to - from) * (w - a) / (b - a)
}

/// The `wght` the system font is drawn at for a CSS-style weight. On macOS
/// and iOS these are the values CoreText picks for the system's named weights (Medium
/// is 510, Semibold 590, Heavy 860 in SF), interpolated between them, so
/// "600" here looks like `NSFontWeightSemibold` there. Elsewhere the weight
/// is used as written.
pub fn system_weight(weight: f32) -> f32 {
    if !cfg!(any(target_os = "macos", target_os = "ios")) || !weight.is_finite() {
        return weight;
    }
    const ANCHORS: [(f32, f32); 9] = [
        (100.0, 30.925),
        (200.0, 110.725),
        (300.0, 274.315),
        (400.0, 400.0),
        (500.0, 510.0),
        (600.0, 590.0),
        (700.0, 700.0),
        (800.0, 860.0),
        (900.0, 1000.0),
    ];
    let w = weight.clamp(100.0, 900.0);
    let i = (((w - 100.0) / 100.0) as usize).min(7);
    let ((a, wa), (b, wb)) = (ANCHORS[i], ANCHORS[i + 1]);
    wa + (wb - wa) * (w - a) / (b - a)
}

/// The `wght` and `YAXS` axes the monospaced system font is drawn at for a
/// CSS-style weight. On macOS these are what CoreText uses for
/// `monospacedSystemFontOfSize:weight:` (SF Mono's Regular is wght 400 with
/// its hidden YAXS axis at 324.3; Semibold is wght 571.3), interpolated
/// between AppKit's named weights. Elsewhere `(weight, 0)`.
pub fn mono_weight(weight: f32) -> (f32, f32) {
    if !cfg!(any(target_os = "macos", target_os = "ios")) || !weight.is_finite() {
        return (weight, 0.0);
    }
    const ANCHORS: [(f32, f32, f32); 8] = [
        (100.0, 294.673, 294.673),
        (300.0, 294.673, 294.673),
        (400.0, 400.0, 324.3341),
        (500.0, 483.535, 320.702),
        (600.0, 571.3074, 324.9394),
        (700.0, 683.2929, 335.8352),
        (800.0, 900.0, 294.673),
        (900.0, 900.0, 294.673),
    ];
    let w = weight.clamp(100.0, 900.0);
    let i = ANCHORS.windows(2).position(|pair| w <= pair[1].0).unwrap_or(6);
    let ((a, wa, ya), (b, wb, yb)) = (ANCHORS[i], ANCHORS[i + 1]);
    let t = (w - a) / (b - a);
    (wa + (wb - wa) * t, ya + (yb - ya) * t)
}

fn weight_for(font: Font, weight: f32) -> f32 {
    match font {
        Font::System => system_weight(weight),
        Font::Mono => mono_weight(weight).0,
        Font::Family(_) => weight.clamp(1.0, 1000.0),
    }
}

/// The variation axes set besides weight: optical size, and SF Mono's
/// hidden `YAXS`, which CoreText moves with the weight.
fn variations(font: Font, size: f32, weight: f32) -> FontVariations<'static> {
    let mut axes = vec![FontVariation::new(Tag::new(b"opsz"), size)];
    if font == Font::Mono && cfg!(any(target_os = "macos", target_os = "ios")) {
        axes.push(FontVariation::new(Tag::new(b"YAXS"), mono_weight(weight).1));
    }
    FontVariations::List(Cow::Owned(axes))
}

const MONO_STACK: &[FontFamilyName<'static>] = &[
    FontFamilyName::named(MONO_FAMILY),
    FontFamilyName::named(".SF NS Mono"),
    FontFamilyName::named("SF Mono"),
    FontFamilyName::named("Menlo"),
    FontFamilyName::named("DejaVu Sans Mono"),
    FontFamilyName::named("Consolas"),
    FontFamilyName::Generic(GenericFamily::Monospace),
];

/// The families a face is looked up in, in order.
fn family(font: Font) -> FontFamily<'static> {
    family_with_fallback(font, &[])
}

fn family_with_fallback(font: Font, extra: &[String]) -> FontFamily<'static> {
    let symbols = symbol_fallback();
    if symbols.is_empty() && extra.is_empty() {
        return match font {
            Font::System => FontFamily::from(GenericFamily::SystemUi),
            Font::Mono => FontFamily::List(Cow::Borrowed(MONO_STACK)),
            Font::Family(name) => FontFamily::List(Cow::Owned(vec![
                FontFamilyName::named(name),
                FontFamilyName::Generic(GenericFamily::SystemUi),
            ])),
        };
    }
    let mut list = match font {
        Font::System => vec![FontFamilyName::Generic(GenericFamily::SystemUi)],
        Font::Mono => MONO_STACK.to_vec(),
        Font::Family(name) => vec![FontFamilyName::named(name), FontFamilyName::Generic(GenericFamily::SystemUi)],
    };
    list.extend(symbols.iter().map(|&name| FontFamilyName::named(name)));
    list.extend(extra.iter().map(|name| FontFamilyName::Named(Cow::Owned(name.clone()))));
    FontFamily::List(Cow::Owned(list))
}

/// The families every face falls back to after its own, before the
/// system's script fallback: [`set_symbol_fallback`], else the default.
static SYMBOLS: std::sync::RwLock<Option<&'static [&'static str]>> = std::sync::RwLock::new(None);
static DEFAULT_SYMBOLS: std::sync::OnceLock<&'static [&'static str]> = std::sync::OnceLock::new();
/// Bumped when the symbol fallback changes, so cached shapes are redone.
static SYMBOLS_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Bumped whenever the symbol fallback changes: text shaped before is stale.
pub(crate) fn symbols_epoch() -> u64 {
    SYMBOLS_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

fn symbol_fallback() -> &'static [&'static str] {
    let set = *SYMBOLS.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    set.or_else(|| DEFAULT_SYMBOLS.get().copied()).unwrap_or(&[])
}

/// The installed Nerd Font to fall back to for icons: the symbols-only
/// family when installed, else the first patched mono family, else any.
fn default_symbols(fonts: &mut FontContext) -> &'static [&'static str] {
    let mut names: Vec<String> = fonts.collection.family_names().map(str::to_string).collect();
    names.sort();
    let pick = ["Symbols Nerd Font Mono", "Symbols Nerd Font"]
        .iter()
        .map(|s| s.to_string())
        .find(|name| names.contains(name))
        .or_else(|| names.iter().find(|n| n.ends_with("Nerd Font Mono")).cloned())
        .or_else(|| names.iter().find(|n| n.ends_with("Nerd Font")).cloned());
    match pick {
        Some(name) => {
            let Font::Family(name) = Font::named(&name) else { unreachable!() };
            Box::leak(Box::new([name]))
        }
        None => &[],
    }
}

/// End every face's family list with `families` (before the system's own
/// fallback by script), so glyphs no ordinary font has, such as Nerd Font
/// icons in the private use area, resolve wherever text is drawn. The
/// default is the installed Nerd Font: `Symbols Nerd Font Mono` or
/// `Symbols Nerd Font` when installed, else the first patched family
/// (`… Nerd Font Mono`, then `… Nerd Font`), else none. An empty list
/// turns it off. Set it at start-up: text is shaped again with it the
/// next time it is shaped.
pub fn set_symbol_fallback(families: &[&str]) {
    let interned: Vec<&'static str> = families
        .iter()
        .map(|name| match Font::named(name) {
            Font::Family(name) => name,
            _ => unreachable!(),
        })
        .collect();
    *SYMBOLS.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Box::leak(interned.into_boxed_slice()));
    SYMBOLS_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The symbol fallback in effect ([`set_symbol_fallback`]).
pub fn symbol_fallback_families() -> Vec<&'static str> {
    // The default is found when the first text system starts.
    INSPECT.with(|_| ());
    symbol_fallback().to_vec()
}

/// The font families installed (and registered), sorted, without the
/// system's hidden ones (names starting with `.`).
pub fn families() -> Vec<String> {
    INSPECT.with(|system| {
        let mut system = system.borrow_mut();
        let mut names: Vec<String> = system.fonts.collection.family_names().filter(|n| !n.starts_with('.')).map(str::to_string).collect();
        // Faces are opened there as they are used: ask the system.
        #[cfg(target_os = "ios")]
        names.extend(ios::installed().into_iter().filter(|n| !n.starts_with('.')));
        names.sort();
        names.dedup();
        names
    })
}

/// Whether a family by this name is installed, as [`Font::named`] would
/// find it.
pub fn has_family(name: &str) -> bool {
    INSPECT.with(|system| {
        let fonts = &mut system.borrow_mut().fonts;
        #[cfg(target_os = "ios")]
        ios::named(fonts, name);
        fonts.collection.family_id(name).is_some()
    })
}

/// The box the ink of `text` covers, set on one line in `font` (logical
/// pixels from the text's top-left, as [`GlyphRun`] positions are), or
/// `None` when nothing is inked (spaces) or the glyphs have no outlines
/// (bitmap emoji). To centre an icon by what is drawn rather than by its
/// advance and line box.
pub fn ink_bounds(text: &str, font: Font, size: f32, weight: f32) -> Option<[f32; 4]> {
    use skrifa::MetadataProvider;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    struct Bounds {
        min: [f32; 2],
        max: [f32; 2],
    }
    impl Bounds {
        fn add(&mut self, x: f32, y: f32) {
            self.min = [self.min[0].min(x), self.min[1].min(y)];
            self.max = [self.max[0].max(x), self.max[1].max(y)];
        }
        /// A curve's control points: fonts put points on their curves'
        /// extremes, so these bound the ink.
        fn curve(&mut self, points: &[[f32; 2]]) {
            for p in points {
                self.add(p[0], p[1]);
            }
        }
    }
    impl OutlinePen for Bounds {
        fn move_to(&mut self, x: f32, y: f32) {
            self.add(x, y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.add(x, y);
        }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.curve(&[[cx0, cy0], [x, y]]);
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.curve(&[[cx0, cy0], [cx1, cy1], [x, y]]);
        }
        fn close(&mut self) {}
    }
    let shaped = shape_line_in(text, font, size, weight);
    let mut ink: Option<[f32; 4]> = None;
    for run in &shaped.runs {
        let Ok(face) = skrifa::FontRef::from_index(run.font.data.data(), run.font.index) else { continue };
        let coords: Vec<skrifa::raw::types::F2Dot14> = run.coords.iter().map(|&c| skrifa::raw::types::F2Dot14::from_bits(c)).collect();
        let outlines = face.outline_glyphs();
        for &(id, gx, gy) in &run.glyphs {
            let Some(glyph) = outlines.get(skrifa::GlyphId::new(id)) else { continue };
            let mut pen = Bounds { min: [f32::INFINITY; 2], max: [f32::NEG_INFINITY; 2] };
            let settings = DrawSettings::unhinted(Size::new(run.size), LocationRef::new(&coords));
            if glyph.draw(settings, &mut pen).is_err() || pen.min[0] > pen.max[0] {
                continue;
            }
            // Font units are y-up from the baseline.
            let rect = [gx + pen.min[0], gy - pen.max[1], pen.max[0] - pen.min[0], pen.max[1] - pen.min[1]];
            if rect[2] <= 0.0 && rect[3] <= 0.0 {
                continue;
            }
            ink = Some(match ink {
                None => rect,
                Some(r) => {
                    let (x0, y0) = (r[0].min(rect[0]), r[1].min(rect[1]));
                    let (x1, y1) = ((r[0] + r[2]).max(rect[0] + rect[2]), (r[1] + r[3]).max(rect[1] + rect[3]));
                    [x0, y0, x1 - x0, y1 - y0]
                }
            });
        }
    }
    ink
}

/// Scripts stacked higher than this many times the size (Burmese, Khmer) get
/// lines as far apart as their font asks for, where the text says nothing of
/// its own; the others all sit on the same lines, so that a list does not
/// jump at a name in another alphabet.
const TALL: f32 = 1.45;

fn tall(layout: &Layout<u32>, style: TextStyle) -> Option<f32> {
    if style.line_height != LINE_HEIGHT {
        return None;
    }
    let runs = layout.lines().flat_map(|line| line.runs().map(|run| (run.font_metrics().ascent + run.font_metrics().descent) / run.font_size()).collect::<Vec<_>>());
    Some(runs.fold(0.0, f32::max)).filter(|tallest| *tallest > TALL && tallest.is_finite())
}

/// PlainEditor takes one family stack for its entire value. Keep the
/// requested face and symbol overrides ahead of native substitutes.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) fn field_fallback(fonts: &mut FontContext, layout: &Layout<u32>, text: &str, font: Font) -> Option<StyleProperty<'static, u32>> {
    let mut extra = Vec::new();
    for (_, name) in apple::missing_families(fonts, layout, text, None) {
        if !extra.contains(&name) {
            extra.push(name);
        }
    }
    (!extra.is_empty()).then(|| StyleProperty::FontFamily(family_with_fallback(font, &extra)))
}

pub(crate) fn style_properties(style: TextStyle) -> [StyleProperty<'static, u32>; 7] {
    // Optical size follows the point size, as CoreText sets it: without it
    // a variable system font draws every size with its default (display)
    // outlines and spacing. Fonts without the axis ignore it; the font
    // clamps it to its range.
    let style = style.sane();
    [
        StyleProperty::FontFamily(family(style.font)),
        StyleProperty::FontSize(style.size),
        StyleProperty::FontWeight(FontWeight::new(weight_for(style.font, style.weight))),
        StyleProperty::LineHeight(LineHeight::FontSizeRelative(style.line_height)),
        StyleProperty::FontVariations(variations(style.font, style.size, style.weight)),
        StyleProperty::FontStyle(if style.italic { FontStyle::Italic } else { FontStyle::Normal }),
        StyleProperty::LetterSpacing(style.letter_spacing),
    ]
}

impl TextStyle {
    /// Every number in range: a style from hostile input shapes like the
    /// nearest sensible one.
    pub(crate) fn sane(self) -> TextStyle {
        let finite = |v: f32, default: f32| if v.is_finite() { v } else { default };
        TextStyle {
            size: finite(self.size, 13.0).clamp(1.0, 4096.0),
            weight: finite(self.weight, 400.0).clamp(1.0, 1000.0),
            line_height: finite(self.line_height, LINE_HEIGHT).clamp(0.1, 100.0),
            letter_spacing: finite(self.letter_spacing, 0.0).clamp(-1000.0, 1000.0),
            ..self
        }
    }
}

/// Glyph runs and caret edges out of a laid-out Parley layout.
pub(crate) fn shaped_from_layout(layout: &Layout<u32>, shown: &str) -> ShapedText {
    let mut runs = Vec::new();
    let mut edges = Vec::new();
    let mut lines = Vec::new();
    let mut decorations = Vec::new();
    let mut across: Option<[f32; 2]> = None;
    for (line_index, line) in layout.lines().enumerate() {
        let metrics = line.metrics();
        lines.push([metrics.block_min_coord, metrics.block_max_coord - metrics.block_min_coord]);
        // The line's first run's font, in y-down: offsets are y-up from
        // the baseline to the top of the stroke.
        let baseline = metrics.baseline;
        let first = line.items().find_map(|item| match item {
            PositionedLayoutItem::GlyphRun(glyph_run) => Some(*glyph_run.run().font_metrics()),
            _ => None,
        });
        decorations.push(match first {
            Some(m) => LineDecorations {
                baseline,
                underline: [baseline - m.underline_offset, m.underline_size],
                strikethrough: [baseline - m.strikethrough_offset, m.strikethrough_size],
            },
            None => LineDecorations { baseline, ..LineDecorations::default() },
        });
        let line_index = line_index as u32;
        let mut seen_run: Option<usize> = None;
        let mut end_x = 0.0f32;
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else { continue };
            let run = glyph_run.run();
            let (left, right) = (glyph_run.offset(), glyph_run.offset() + glyph_run.advance());
            end_x = end_x.max(right);
            across = Some(across.map_or([left, right], |a| [a[0].min(left), a[1].max(right)]));
            // A run split by style shows up as several glyph runs; its
            // clusters are walked once, from where it starts.
            if seen_run != Some(run.index()) {
                seen_run = Some(run.index());
                let mut x = glyph_run.offset();
                for cluster in run.visual_clusters() {
                    let range = cluster.text_range();
                    let advance = cluster.advance();
                    let at = if cluster.is_rtl() { x + advance } else { x };
                    if !cluster.is_ligature_continuation() {
                        edges.push(Edge { byte: range.start as u32, x: at, line: line_index });
                    }
                    x += advance;
                }
            }
            let glyphs: Vec<_> =
                glyph_run.positioned_glyphs().map(|glyph| (glyph.id, glyph.x, glyph.y)).collect();
            if glyphs.is_empty() {
                continue;
            }
            runs.push(GlyphRun {
                font: run.font().clone(),
                size: run.font_size(),
                coords: run.normalized_coords().iter().map(|coord| coord.to_bits()).collect(),
                glyphs,
                style: glyph_run.style().brush,
            });
        }
        let end = line.text_range().end as u32;
        if !edges.iter().any(|e| e.line == line_index && e.byte == end) {
            edges.push(Edge { byte: end, x: end_x, line: line_index });
        }
    }
    if edges.is_empty() {
        edges.push(Edge { byte: 0, x: 0.0, line: 0 });
    }
    if lines.is_empty() {
        lines.push([0.0, layout.height()]);
        decorations.push(LineDecorations::default());
    }
    let across = across.unwrap_or([0.0, layout.width()]);
    ShapedText { width: layout.width(), height: layout.height(), rtl: layout.is_rtl(), across, runs, shown: shown.to_string(), edges, lines, decorations }
}

#[cfg(test)]
mod tests;
