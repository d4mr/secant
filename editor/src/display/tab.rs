//! Tab expansion and character widths: the layer that turns characters into
//! display columns.
//!
//! * A tab reaches the next multiple of the tab size.
//! * Wide characters (CJK, most emoji) take two columns, combining marks and
//!   other zero-width characters none (they sit on the character before).
//! * Control characters are shown as their Unicode control picture (`␀`,
//!   `␛`) so they are visible and one column wide.

use unicode_width::UnicodeWidthChar;

/// Columns `c` takes when it starts at column `col`.
pub fn width(c: char, col: u32, tab_size: u32) -> u32 {
    if c == '\t' {
        let tab = tab_size.max(1);
        return tab - col % tab;
    }
    if c.is_control() {
        return 1;
    }
    c.width().unwrap_or(1) as u32
}

/// What to draw for `c` (a tab is drawn as spaces by the caller).
pub fn shown(c: char) -> char {
    match c as u32 {
        0..=0x1f => char::from_u32(0x2400 + c as u32).unwrap_or('�'),
        0x7f => '␡',
        0x80..=0x9f => '�',
        _ => c,
    }
}

/// Display column of every character boundary of `line`: `cols[i]` is the
/// column where the `i`th character starts, and the last entry is the
/// line's width. The reference the display map is tested against.
pub fn columns(line: &str, tab_size: u32) -> Vec<u32> {
    let mut cols = Vec::with_capacity(line.len() + 1);
    let mut col = 0;
    for c in line.chars() {
        cols.push(col);
        col += width(c, col, tab_size);
    }
    cols.push(col);
    cols
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_reach_the_next_stop() {
        assert_eq!(columns("\ta\tbc\t", 4), vec![0, 4, 5, 8, 9, 10, 12]);
        assert_eq!(width('\t', 3, 4), 1);
        assert_eq!(width('\t', 4, 4), 4);
        // A zero tab size is treated as one.
        assert_eq!(width('\t', 7, 0), 1);
    }

    #[test]
    fn wide_zero_width_and_control() {
        assert_eq!(columns("日e\u{301}\u{0}", 4), vec![0, 2, 3, 3, 4]);
        assert_eq!(shown('\u{1b}'), '␛');
        assert_eq!(shown('a'), 'a');
    }
}
