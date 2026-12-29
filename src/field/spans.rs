//! Styled text in a field: spans drawn over the editor's text. A span can
//! change what is painted and what the text is set in. When its weight,
//! slant or face moves letters, the field is shaped with them, and its
//! caret, selection and hits go by the same layout.

use std::ops::Range;
use std::rc::Rc;

use parley::layout::PositionedLayoutItem;
use parley::Layout;

use crate::text::{GlyphRun, ShapedText, Span, TextStyle, TextSystem, range_rects};

pub(crate) type SpansOf = Rc<dyn Fn(&str) -> Vec<Span>>;

/// A field's spans, and the glyphs and boxes they come to.
pub(crate) struct Styled {
    /// What they were asked with. (Held, so its address names it.)
    pub of: SpansOf,
    plain: Rc<ShapedText>,
    pub spans: Vec<Span>,
    /// The glyphs, cut where a span's ink changes, or shaped with the
    /// spans' faces and weights when one moves letters.
    pub shaped: Rc<ShapedText>,
    /// The layout `shaped` came from when a span moved letters: the caret,
    /// the selection and hits go by it.
    pub layout: Option<Layout<u32>>,
    pub backgrounds: Vec<(u32, [f32; 4])>,
    /// `(span, through and not under, [x, y, width, thickness])`.
    pub lines: Vec<(u32, bool, [f32; 4])>,
}

impl Styled {
    /// Bring `slot` up to date. True if its glyphs or layout changed, so the
    /// field refreshes its caret and selection geometry.
    pub fn refresh(
        slot: &mut Option<Styled>,
        of: &SpansOf,
        plain: &Rc<ShapedText>,
        plain_layout: Option<&Layout<u32>>,
        text: &str,
        style: TextStyle,
        max_width: Option<f32>,
        ts: &mut TextSystem,
    ) -> bool {
        let same_text = slot.as_ref().is_some_and(|had| Rc::ptr_eq(&had.plain, plain));
        if same_text && slot.as_ref().is_some_and(|had| Rc::ptr_eq(&had.of, of)) {
            return false;
        }
        let spans = of(text);
        if same_text
            && let Some(had) = slot
            && had.spans == spans
        {
            had.of = of.clone();
            return false;
        }
        let shape = crate::text::shape_spans(text, &spans);
        let ranges: Vec<Range<u32>> = shape.iter().map(|s| s.start..s.end).collect();
        let moves = spans.iter().any(|s| s.weight.is_some() || s.italic || s.font.is_some());
        let (shaped, layout) = if moves {
            let (layout, shaped) = ts.shape_with_layout(text, style, &shape, max_width);
            (Rc::new(shaped), Some(layout))
        } else {
            match plain_layout {
                Some(layout) if spans.iter().any(|s| s.ink.is_some()) => {
                    (Rc::new(ShapedText { runs: cut_runs(layout, &ranges), ..(**plain).clone() }), None)
                }
                _ => (plain.clone(), None),
            }
        };
        let (mut backgrounds, mut lines) = (Vec::new(), Vec::new());
        for (i, (span, range)) in spans.iter().zip(&ranges).enumerate() {
            let i = i as u32;
            if span.background.is_some() {
                range_rects(&shaped, range.clone(), |rect| backgrounds.push((i, rect)));
            }
            let bytes = range.start as usize..range.end as usize;
            if span.underline.is_some() {
                shaped.decoration_rects(bytes.clone(), false, |rect| lines.push((i, false, rect)));
            }
            if span.strikethrough {
                shaped.decoration_rects(bytes, true, |rect| lines.push((i, true, rect)));
            }
        }
        *slot = Some(Styled { of: of.clone(), plain: plain.clone(), spans, shaped, layout, backgrounds, lines });
        true
    }
}

/// Which span each byte is drawn in: the last one over it, as `i + 1`, from
/// each start to the next.
fn covers(ranges: &[Range<u32>]) -> Vec<(u32, u32)> {
    let mut edges: Vec<(u32, bool, u32)> = Vec::with_capacity(2 * ranges.len());
    for (i, range) in ranges.iter().enumerate().filter(|(_, r)| !r.is_empty()) {
        edges.push((range.start, true, i as u32 + 1));
        edges.push((range.end, false, i as u32 + 1));
    }
    edges.sort_unstable();
    let mut open = std::collections::BTreeSet::new();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(edges.len());
    for (at, opens, i) in edges {
        if opens {
            open.insert(i);
        } else {
            open.remove(&i);
        }
        let style = open.last().copied().unwrap_or(0);
        match out.last_mut() {
            Some(last) if last.0 == at => last.1 = style,
            _ => out.push((at, style)),
        }
    }
    out
}

/// The glyph runs of `layout`, cut so that each is in one span's style.
fn cut_runs(layout: &Layout<u32>, ranges: &[Range<u32>]) -> Vec<GlyphRun> {
    let covers = covers(ranges);
    let style_at = |byte: usize| match covers.partition_point(|&(at, _)| at as usize <= byte) {
        0 => 0,
        n => covers[n - 1].1,
    };
    let mut out: Vec<GlyphRun> = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            // The editor has one style, so a run is one glyph run.
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else { continue };
            let run = glyph_run.run();
            let mut glyphs = glyph_run.positioned_glyphs();
            let first = out.len();
            for cluster in run.visual_clusters() {
                let style = style_at(cluster.text_range().start);
                for glyph in glyphs.by_ref().take(cluster.glyphs().count()) {
                    let glyph = (glyph.id, glyph.x, glyph.y);
                    match out[first..].last_mut() {
                        Some(last) if last.style == style => last.glyphs.push(glyph),
                        _ => out.push(GlyphRun {
                            font: run.font().clone(),
                            size: run.font_size(),
                            coords: run.normalized_coords().iter().map(|coord| coord.to_bits()).collect(),
                            glyphs: vec![glyph],
                            style,
                        }),
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_span_over_a_byte_draws_it() {
        assert_eq!(covers(&[2..8, 4..6, 6..7, 9..9]), [(2, 1), (4, 2), (6, 3), (7, 1), (8, 0)]);
        assert_eq!(covers(&[4..6, 2..8]), [(2, 2), (4, 2), (6, 2), (8, 0)]);
    }
}
