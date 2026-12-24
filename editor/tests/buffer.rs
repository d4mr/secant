//! The buffer against a plain `String`: random edits, random conversions,
//! anchors, undo and redo, the edit log, hostile positions.

#![allow(clippy::single_range_in_vec_init)]
// Reversed ranges are hostile input on purpose.
#![allow(clippy::reversed_empty_ranges)]

use secant_editor::testing::Rng;
use secant_editor::{Bias, Buffer, EditKind, Point};

fn boundary(text: &str, o: usize, right: bool) -> usize {
    let mut o = o.min(text.len());
    while !text.is_char_boundary(o) {
        if right { o += 1 } else { o -= 1 }
    }
    o
}

/// The anchor rule, stated independently: which side of an edit a
/// position ends up on.
fn naive_anchor(o: usize, s: usize, e: usize, n: usize, right: bool) -> usize {
    if o < s {
        return o;
    }
    if o > e {
        return o - (e - s) + n;
    }
    // o in [s, e]
    let insertion = s == e;
    let at_start = o == s && !insertion;
    let at_end = o == e && !insertion;
    if at_start {
        s
    } else if at_end || right {
        s + n
    } else {
        s
    }
}

#[test]
fn random_edits_match_a_string() {
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let initial = rng.text(200).replace('\r', "");
        let mut buffer = Buffer::new(&initial);
        let mut model = initial.clone();
        let mut anchors = Vec::new();
        let mut versions = vec![(buffer.snapshot(), model.clone())];
        for step in 0..120 {
            // Anchors appear over time and must all follow along.
            if rng.chance(3) {
                let o = boundary(&model, rng.below(model.len() + 1), false);
                let right = rng.chance(2);
                anchors.push((buffer.anchor(o, if right { Bias::Right } else { Bias::Left }), o, right));
            }
            // A batch of disjoint edits, given out of order.
            let mut cuts: Vec<usize> =
                (0..rng.below(3) * 2 + 2).map(|_| boundary(&model, rng.below(model.len() + 1), false)).collect();
            cuts.sort();
            let mut batch: Vec<(std::ops::Range<usize>, String)> = cuts
                .chunks(2)
                .map(|pair| (pair[0]..pair[1], rng.text(6).replace('\r', "")))
                .collect();
            batch.dedup_by(|a, b| a.0.start < b.0.end);
            // Overlap-free after dedup (touching is allowed).
            if rng.chance(2) {
                batch.reverse();
            }
            // The buffer's rule: sorted by range, ties in the order given,
            // applied back to front.
            let mut ordered = batch.clone();
            ordered.sort_by_key(|(r, _)| (r.start, r.end));
            buffer.start_transaction(vec![]);
            buffer.edit(batch.iter().map(|(r, t)| (r.clone(), t.as_str())));
            buffer.end_transaction(vec![], if step % 7 == 0 { EditKind::Other } else { EditKind::Typing });
            if rng.chance(5) {
                buffer.break_undo_group();
            }
            for (r, t) in ordered.iter().rev() {
                model.replace_range(r.clone(), t);
                for (_, at, right) in anchors.iter_mut() {
                    *at = naive_anchor(*at, r.start, r.end, t.len(), *right);
                }
            }
            assert_eq!(buffer.text(), model, "seed {seed} step {step}");
            for (anchor, at, _) in &anchors {
                assert_eq!(buffer.resolve(*anchor), *at, "seed {seed} step {step}");
            }
            versions.push((buffer.snapshot(), model.clone()));
            check_conversions(&buffer, &model, &mut rng);
        }
        // Old snapshots are untouched.
        for (snapshot, text) in &versions {
            assert_eq!(&snapshot.text(), text);
        }
        // The log replayed onto any old version gives the current text.
        let (old, old_text) = &versions[versions.len() / 2];
        // Lengths and line counts replay exactly.
        let mut replay = old_text.clone();
        let mut lines = old.line_count();
        for change in buffer.edits_since(old.version()) {
            replay.replace_range(change.edit.old.clone(), &"\u{0}".repeat(change.edit.new.len()));
            lines = lines - change.lines.old_lines + change.lines.new_lines;
        }
        assert_eq!(replay.len(), model.len(), "seed {seed}: replayed log lengths");
        assert_eq!(lines, buffer.line_count(), "seed {seed}: replayed line edits");
        // Undo everything, then redo everything.
        while buffer.undo().is_some() {}
        assert_eq!(buffer.text(), initial, "seed {seed}: undo all");
        while buffer.redo().is_some() {}
        assert_eq!(buffer.text(), model, "seed {seed}: redo all");
    }
}

fn check_conversions(buffer: &Buffer, model: &str, rng: &mut Rng) {
    for _ in 0..8 {
        let raw = rng.below(model.len() + 4);
        let o = boundary(model, raw, false);
        assert_eq!(buffer.clip(raw, Bias::Left), o);
        assert_eq!(buffer.clip(raw, Bias::Right), boundary(model, raw, true));
        let before = &model[..o];
        let line = before.matches('\n').count();
        let column = o - before.rfind('\n').map(|i| i + 1).unwrap_or(0);
        assert_eq!(buffer.offset_to_point(o), Point::new(line, column));
        assert_eq!(buffer.point_to_offset(Point::new(line, column)), o);
        assert_eq!(buffer.offset_to_char(o), before.chars().count());
        assert_eq!(buffer.char_to_offset(before.chars().count()), o);
        let utf16 = before.encode_utf16().count();
        assert_eq!(buffer.offset_to_utf16(o), utf16);
        assert_eq!(buffer.utf16_to_offset(utf16), o);
    }
    assert_eq!(buffer.line_count(), model.matches('\n').count() + 1);
    let l = rng.below(buffer.line_count());
    assert_eq!(buffer.line(l), model.split('\n').nth(l).unwrap());
}

#[test]
fn hostile_positions_never_panic() {
    let mut b = Buffer::new("a😀b\né");
    let huge = usize::MAX / 2;
    assert_eq!(b.clip(2, Bias::Left), 1);
    assert_eq!(b.clip(2, Bias::Right), 5);
    assert_eq!(b.clip(huge, Bias::Left), b.len());
    assert_eq!(b.point_to_offset(Point::new(huge, huge)), b.len());
    assert_eq!(b.point_to_offset(Point::new(0, 3)), 1, "inside the emoji rounds back");
    assert_eq!(b.clip_point(Point::new(0, huge), Bias::Left), Point::new(0, 6));
    assert_eq!(b.utf16_to_offset(2), 1, "the middle of a surrogate pair is the emoji's start");
    assert_eq!(b.utf16_to_offset(huge), b.len());
    assert_eq!(b.slice(huge..0), b.text(), "a reversed range is put in order");
    assert_eq!(b.line(huge), "é");
    b.edit([(huge..huge, "x"), (3..2, "y"), (0..huge, "z")]);
    assert!(b.text().is_char_boundary(0));
    let a = b.anchor(huge, Bias::Right);
    assert_eq!(b.resolve(a), b.len());
    assert!(b.edits_since(u64::MAX).is_empty());
}

#[test]
fn transactions_restore_selections_and_merge_typing() {
    let mut b = Buffer::new("");
    for (i, c) in ["h", "e", "y"].iter().enumerate() {
        b.start_transaction(vec![i..i]);
        b.edit([(i..i, *c)]);
        b.end_transaction(vec![i + 1..i + 1], EditKind::Typing);
    }
    b.break_undo_group();
    b.start_transaction(vec![3..3]);
    b.edit([(3..3, "!")]);
    b.end_transaction(vec![4..4], EditKind::Typing);
    assert_eq!(b.undo(), Some(vec![3..3]));
    assert_eq!(b.text(), "hey");
    assert_eq!(b.undo(), Some(vec![0..0]), "the three typed letters are one step");
    assert_eq!(b.text(), "");
    assert_eq!(b.redo(), Some(vec![3..3]));
    assert_eq!(b.text(), "hey");
}

#[test]
fn edit_returns_where_new_text_landed() {
    let mut b = Buffer::new("abc def");
    let ranges = b.edit([(4..7, "XYZW"), (0..3, "Q")]);
    assert_eq!(b.text(), "Q XYZW");
    assert_eq!(ranges, vec![2..6, 0..1]);
}

#[test]
fn append_logs_one_line_edit_at_the_end() {
    let mut b = Buffer::new("one\ntwo");
    let v = b.version();
    b.append(" more\nthree\nfour");
    let changes = b.edits_since(v);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].lines.start, 1);
    assert_eq!(changes[0].lines.old_lines, 1);
    assert_eq!(changes[0].lines.new_lines, 3);
    assert!(!b.can_undo(), "streamed output is not an undo step");
}

/// Only `\n` ends a line. The rope must not also break at VT, FF, NEL,
/// LINE SEPARATOR or PARAGRAPH SEPARATOR: the highlighter, the display map
/// and `line_end` all count `\n`, and any disagreement shifts every line
/// after the character.
#[test]
fn only_newline_ends_a_line() {
    use secant_editor::{Highlighter, Language};
    let odd = ["\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"];
    let text = format!("let a{}= 1;\nb", odd.concat());
    let mut buffer = Buffer::new(&text);
    assert_eq!(buffer.line_count(), 2, "one `\\n`, two lines");
    assert_eq!(buffer.line(0), text.split('\n').next().unwrap());
    assert_eq!(buffer.line_end(0), text.find('\n').unwrap());
    assert_eq!(buffer.offset_to_point(text.len()), Point { line: 1, column: 1 });
    let mut highlighter = Highlighter::new(&buffer, Language::Rust);
    for c in odd {
        let end = buffer.len();
        buffer.edit([(end..end, format!("{c}x\n"))]);
        highlighter.sync(&buffer);
        let lines = buffer.line_count();
        assert_eq!(lines, buffer.text().matches('\n').count() + 1, "after appending {c:?}");
        let _ = highlighter.spans(lines - 1);
    }
}
