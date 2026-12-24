//! The display map against a naive model built from strings, under random
//! edits and random decorations: rows and their text, incremental against
//! from-scratch, and conversions both ways with bias.

#![allow(clippy::single_range_in_vec_init)]

use secant_editor::display::block::{BlockStyle, Placement};
use secant_editor::display::tab;
use secant_editor::display::wrap::wrap_cells;
use secant_editor::display::{DisplayMap, DisplayPoint, FOLD_PLACEHOLDER};
use secant_editor::testing::Rng;
use secant_editor::{Bias, Buffer};

#[derive(Clone, Debug, PartialEq)]
struct NaiveCell {
    shown: String,
    /// Buffer offset of the character, `None` for inlays and placeholders.
    offset: Option<usize>,
    width: u32,
    space: bool,
}

/// The rows the display should have, as text, plus where each visible
/// buffer character lands (row, col).
fn naive(map: &DisplayMap, text: &str, tab_size: u32, wrap: Option<u32>) -> (Vec<String>, Vec<(usize, u32, u32)>) {
    let folds: Vec<std::ops::Range<usize>> = map.folds().iter().map(|(r, _)| r.clone()).collect();
    let inlays = map.inlays();
    let blocks = map.blocks();
    // Display lines as cell lists, each with the buffer line it starts on.
    let mut lines: Vec<(usize, Vec<NaiveCell>)> = vec![(0, Vec::new())];
    let mut line_no = 0;
    let mut o = 0;
    let push_inlays = |o: usize, cells: &mut Vec<NaiveCell>| {
        for (_, at, t) in &inlays {
            if *at == o {
                for c in t.chars() {
                    cells.push(NaiveCell { shown: c.to_string(), offset: None, width: 0, space: c == ' ' });
                }
            }
        }
    };
    loop {
        let cells = &mut lines.last_mut().unwrap().1;
        push_inlays(o, cells);
        if o >= text.len() {
            break;
        }
        if let Some(f) = folds.iter().find(|f| f.start == o) {
            cells.push(NaiveCell { shown: FOLD_PLACEHOLDER.to_string(), offset: None, width: 1, space: false });
            line_no += text[f.clone()].matches('\n').count();
            o = f.end;
            continue;
        }
        let c = text[o..].chars().next().unwrap();
        if c == '\n' {
            line_no += 1;
            lines.push((line_no, Vec::new()));
        } else {
            cells.push(NaiveCell { shown: c.to_string(), offset: Some(o), width: 0, space: c == ' ' || c == '\t' });
        }
        o += c.len_utf8();
    }
    let mut rows = Vec::new();
    let mut places = Vec::new();
    for (line, mut cells) in lines {
        // Widths, tabs expanded.
        let mut col = 0;
        for cell in &mut cells {
            let c = cell.shown.chars().next().unwrap();
            cell.width = if cell.offset.is_none() && c != FOLD_PLACEHOLDER {
                if c == '\t' { 1 } else { tab::width(c, col, tab_size) }
            } else if c == FOLD_PLACEHOLDER {
                1
            } else {
                tab::width(c, col, tab_size)
            };
            if c == '\t' && cell.offset.is_some() {
                cell.shown = " ".repeat(cell.width as usize);
            } else if cell.offset.is_some() {
                cell.shown = tab::shown(c).to_string();
            }
            col += cell.width;
        }
        let starts = match wrap {
            Some(w) => wrap_cells(&cells.iter().map(|c| (c.width, c.space)).collect::<Vec<_>>(), w),
            None => Vec::new(),
        };
        let mut bounds = vec![0];
        bounds.extend(starts);
        bounds.push(cells.len());
        for (b, block) in blocks.iter().filter(|(l, b)| *l == line && b.placement == Placement::Above) {
            let _ = b;
            for i in 0..block.rows {
                rows.push(format!("[{}]", block.lines.get(i as usize).cloned().unwrap_or_default()));
            }
        }
        for pair in bounds.windows(2) {
            let mut s = String::new();
            let mut col = 0;
            for cell in &cells[pair[0]..pair[1]] {
                if let Some(off) = cell.offset {
                    places.push((off, rows.len() as u32, col));
                }
                s.push_str(&cell.shown);
                col += cell.width;
            }
            rows.push(s);
        }
        for (_, block) in blocks.iter().filter(|(l, b)| *l == line && b.placement == Placement::Below) {
            for i in 0..block.rows {
                rows.push(format!("[{}]", block.lines.get(i as usize).cloned().unwrap_or_default()));
            }
        }
    }
    (rows, places)
}

fn random_text(rng: &mut Rng, len: usize) -> String {
    let mut t = rng.text(len).replace('\r', "");
    if rng.chance(3) {
        t.push('\u{1b}');
    }
    t
}

fn boundary(text: &str, o: usize) -> usize {
    let mut o = o.min(text.len());
    while !text.is_char_boundary(o) {
        o -= 1;
    }
    o
}

fn check(map: &DisplayMap, buffer: &Buffer, tab_size: u32, wrap: Option<u32>, ctx: &str) {
    let text = buffer.text();
    let (rows, places) = naive(map, &text, tab_size, wrap);
    let got: Vec<String> = map.debug_text().split('\n').map(str::to_string).collect();
    if got != rows {
        eprintln!("text {text:?}\nfolds {:?}\ninlays {:?}", map.folds(), map.inlays());
    }
    assert_eq!(got, rows, "{ctx}: rows");
    assert_eq!(map.row_count() as usize, rows.len(), "{ctx}: row count");
    // Every visible character lands where the naive layout put it.
    for &(offset, row, col) in &places {
        // A zero-width character shares its display position with what
        // follows it, so positions on either side of one are equivalent.
        let zero = |c: Option<char>| c.is_some_and(|c| tab::width(c, 0, 4) == 0);
        if zero(text[offset..].chars().next()) || zero(text[..offset].chars().next_back()) {
            continue;
        }
        let p = map.to_display(offset, Bias::Right);
        assert_eq!(p, DisplayPoint::new(row, col), "{ctx}: to_display({offset}, Right)");
        assert_eq!(map.to_buffer(p, Bias::Right), offset, "{ctx}: to_buffer of {p:?}");
        let left = map.to_display(offset, Bias::Left);
        if map.to_buffer(left, Bias::Left) != offset {
            eprintln!("text {text:?}\nfolds {:?}\ninlays {:?}\nrows {:#?}", map.folds(), map.inlays(), map.rows(left.row.saturating_sub(1)..left.row + 2, 0..99));
        }
        assert_eq!(map.to_buffer(left, Bias::Left), offset, "{ctx}: Left round trip of {offset} via {left:?}");
    }
    // Monotonic, and every display point clips to a fixed point.
    let mut last = DisplayPoint::new(0, 0);
    let mut o = 0;
    while o <= text.len() {
        let p = map.to_display(o, Bias::Right);
        assert!(p >= last, "{ctx}: to_display not monotonic at {o}: {p:?} < {last:?}");
        last = p;
        o += text[o..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
    for row in 0..map.row_count() + 1 {
        for col in [0, 1, 3, 200] {
            for bias in [Bias::Left, Bias::Right] {
                let p = DisplayPoint::new(row, col);
                let b = map.to_buffer(p, bias);
                assert!(text.is_char_boundary(b), "{ctx}: to_buffer({p:?}) = {b} is not a boundary");
                let c = map.clip(p, bias);
                if map.clip(c, bias) != c {
                    eprintln!("text {text:?}\nfolds {:?}\ninlays {:?}\nbias {bias:?} b {b} c {c:?} cb {}\nrows {:#?}", map.folds(), map.inlays(), map.to_buffer(c, bias), map.rows(c.row..c.row + 2, 0..99));
                }
                assert_eq!(map.clip(c, bias), c, "{ctx}: clip of {p:?} is not stable");
            }
        }
    }
}

#[test]
fn random_edits_and_decorations_match_the_naive_model() {
    for seed in 0..12 {
        let mut rng = Rng::new(seed + 1000);
        let mut buffer = Buffer::new(&random_text(&mut rng, 120));
        let mut map = DisplayMap::new(&buffer);
        let tab_size = 1 + rng.below(8) as u32;
        let wrap = if rng.chance(2) { Some(1 + rng.below(14) as u32) } else { None };
        map.set_tab_size(tab_size);
        map.set_wrap_width(wrap);
        for step in 0..40 {
            let ctx = format!("seed {seed} step {step}");
            let text = buffer.text();
            let len = text.len();
            match rng.below(10) {
                0 => {
                    let a = boundary(&text, rng.below(len + 1));
                    let b = boundary(&text, rng.below(len + 1));
                    map.fold(&buffer, a.min(b)..a.max(b));
                }
                1 => {
                    let o = boundary(&text, rng.below(len + 1));
                    let t = ["x", ": i32", " ", "日"][rng.below(4)];
                    map.insert_inlay(&buffer, o, t);
                }
                2 => {
                    let o = boundary(&text, rng.below(len + 1));
                    let place = if rng.chance(2) { Placement::Above } else { Placement::Below };
                    let lines = (0..1 + rng.below(2)).map(|i| format!("note {i}")).collect();
                    map.insert_block(&buffer, o, place, lines, BlockStyle::Note);
                }
                3 if !map.folds().is_empty() => {
                    let id = map.folds()[rng.below(map.folds().len())].1;
                    map.unfold(&buffer, id);
                }
                _ => {
                    let a = boundary(&text, rng.below(len + 1));
                    let b = boundary(&text, (a + rng.below(8)).min(len));
                    let new = random_text(&mut rng, 10);
                    buffer.edit([(a..b, new.as_str())]);
                    map.sync(&buffer);
                }
            }
            check(&map, &buffer, tab_size, wrap, &ctx);
            // Incremental equals from scratch with the same decorations.
            let mut fresh = DisplayMap::new(&buffer);
            fresh.set_tab_size(tab_size);
            fresh.set_wrap_width(wrap);
            for (r, _) in map.folds() {
                fresh.fold(&buffer, r.clone());
            }
            for (_, o, t) in map.inlays() {
                fresh.insert_inlay(&buffer, o, &t);
            }
            for (line, b) in map.blocks() {
                fresh.insert_block(&buffer, buffer.line_start(line), b.placement, b.lines.clone(), b.style);
            }
            assert_eq!(fresh.debug_text(), map.debug_text(), "{ctx}: fresh vs incremental");
            for line in 0..buffer.line_count() {
                assert_eq!(fresh.line_row(line), map.line_row(line), "{ctx}: line_row({line})");
            }
        }
    }
}

#[test]
fn a_fold_joins_lines_and_hides_them() {
    let buffer = Buffer::new("fn a() {\n    body\n}\nnext");
    let mut map = DisplayMap::new(&buffer);
    map.fold(&buffer, 8..buffer.line_end(1) + 1);
    assert_eq!(map.debug_text(), "fn a() {⋯}\nnext");
    assert_eq!(map.row_count(), 2);
    // Inside the fold rounds to its edges.
    assert_eq!(map.to_display(12, Bias::Left), DisplayPoint::new(0, 8));
    assert_eq!(map.to_display(12, Bias::Right), DisplayPoint::new(0, 9));
    assert_eq!(map.to_buffer(DisplayPoint::new(1, 2), Bias::Left), buffer.line_start(3) + 2);
}

#[test]
fn removing_one_of_two_merged_folds_restores_the_lines_between() {
    // Two overlapping folds merge into one hidden run that starts on line 1
    // and ends inside line 10, whose long tail wraps. Removing the inner
    // fold changes how line 1's row wraps although line 1 is outside the
    // removed fold's own range.
    let mut text: String = (0..12).map(|i| format!("line {i}\n")).collect();
    text = text.replace("line 10\n", "line 10 and a long tail that wraps over several rows\n");
    let buffer = Buffer::new(&text);
    let mut map = DisplayMap::new(&buffer);
    map.set_wrap_width(Some(16));
    let outer = buffer.line_end(1)..buffer.line_end(8);
    let _ = map.fold(&buffer, outer.clone());
    let inner = map.fold(&buffer, buffer.line_end(6)..buffer.line_start(10) + 8);
    map.unfold(&buffer, inner);
    let mut fresh = DisplayMap::new(&buffer);
    fresh.set_wrap_width(Some(16));
    fresh.fold(&buffer, outer);
    assert_eq!(map.debug_text(), fresh.debug_text());
    assert_eq!(map.row_count(), fresh.row_count());
    for row in 0..fresh.row_count() {
        assert_eq!(map.row_line(row), fresh.row_line(row), "row {row}");
    }
}

#[test]
fn hostile_display_points_clip() {
    let buffer = Buffer::new("a\tb\n日本");
    let mut map = DisplayMap::new(&buffer);
    map.set_wrap_width(Some(1));
    assert_eq!(map.to_buffer(DisplayPoint::new(u32::MAX, u32::MAX), Bias::Right), buffer.len());
    assert_eq!(map.to_display(usize::MAX, Bias::Left), map.to_display(buffer.len(), Bias::Left));
    let _ = map.rows(u32::MAX - 1..u32::MAX, u32::MAX - 3..u32::MAX);
    map.set_wrap_width(Some(0));
    map.set_tab_size(0);
    let _ = map.debug_text();
}
