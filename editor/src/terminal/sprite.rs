//! Characters the terminal draws itself instead of taking from a font:
//! box drawing (U+2500..257F), block elements (U+2580..259F), braille
//! (U+2800..28FF), the sextants, smooth mosaics and eighth blocks of
//! Symbols for Legacy Computing (U+1FB00..1FB94), the octants
//! (U+1CD00..1CDE5) and the geometric Powerline symbols (U+E0B0..E0BF,
//! E0D2, E0D4). They join their neighbours, so they must fill the cell
//! exactly: a font's version is sized for its own em box, not this cell,
//! and leaves seams and gaps.
//!
//! The shapes are adapted from Ghostty's sprite font (MIT,
//! `src/font/sprite/draw`; see `THIRD_PARTY.md`). The stylized Powerline
//! extras (flames, pixels, waves, bricks) are left to fonts.
//!
//! Most drawings are rects, which the renderer snaps edge by edge to
//! device pixels: two rects that share an edge in points share it in
//! pixels, so neighbours meet with no seam at any scale. Curves and slants
//! are vector shapes drawn over the cell grown by [`BLEED`] on every side
//! and clipped to the cell, whose clip edges snap like rects; a shape that
//! reaches a cell edge is drawn past it, so the clip, not antialiasing,
//! makes that edge.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use secant::vector::{Cap, Draw, Icon, Join, Path, Shape};

/// How far a clipped shape's drawing reaches past its cell, in points.
pub(crate) const BLEED: f32 = 2.0;

/// One part of a drawing, in the cell's own points (its top-left is 0, 0).
#[derive(Clone, Debug)]
pub(crate) enum Piece {
    /// A rect `[x, y, width, height]` filled at an opacity.
    Rect([f32; 4], f32),
    /// Shapes over `[-BLEED, -BLEED, w + 2 BLEED, h + 2 BLEED]`, clipped
    /// to the cell.
    Shape(Icon),
}

/// Whether `c` is drawn here rather than from a font.
pub(crate) fn is_sprite(c: char) -> bool {
    matches!(
        c as u32,
        0x2500..=0x259F | 0x2800..=0x28FF | 0x1FB00..=0x1FB92 | 0x1FB94 | 0x1CD00..=0x1CDE5 | 0xE0B0..=0xE0BF | 0xE0D2 | 0xE0D4
    )
}

type Key = (u32, u32, u32, u32);

thread_local! {
    static CACHE: RefCell<HashMap<Key, Rc<[Piece]>>> = RefCell::new(HashMap::new());
}

/// The drawing of `c` in a `w` by `h` cell with light lines `line` points
/// thick, or `None` when `c` is not a sprite. Kept per size: the renderer
/// rasterizes each shape once.
pub(crate) fn pieces(c: char, w: f32, h: f32, line: f32) -> Option<Rc<[Piece]>> {
    if !(is_sprite(c) && w > 0.0 && h > 0.0 && line > 0.0) {
        return None;
    }
    let key = (c as u32, w.to_bits(), h.to_bits(), line.to_bits());
    if let Some(p) = CACHE.with(|m| m.borrow().get(&key).cloned()) {
        return Some(p);
    }
    let mut d = Drawing { w, h, t: line, out: Vec::new() };
    d.draw(c as u32);
    let p: Rc<[Piece]> = d.out.into();
    CACHE.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 2048 {
            m.clear();
        }
        m.insert(key, p.clone());
    });
    Some(p)
}

/// A line style for one arm of a box-drawing character.
const NONE: u8 = 0;
const LIGHT: u8 = 1;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

/// The arms of U+2500..257F, up, right, down, left (0 none, 1 light,
/// 2 heavy, 3 double); `....` is drawn some other way.
const LINES: [&str; 128] = [
    "0101", "0202", "1010", "2020", "....", "....", "....", "....", //
    "....", "....", "....", "....", "0110", "0210", "0120", "0220", //
    "0011", "0012", "0021", "0022", "1100", "1200", "2100", "2200", //
    "1001", "1002", "2001", "2002", "1110", "1210", "2110", "1120", //
    "2120", "2210", "1220", "2220", "1011", "1012", "2011", "1021", //
    "2021", "2012", "1022", "2022", "0111", "0112", "0211", "0212", //
    "0121", "0122", "0221", "0222", "1101", "1102", "1201", "1202", //
    "2101", "2102", "2201", "2202", "1111", "1112", "1211", "1212", //
    "2111", "1121", "2121", "2112", "2211", "1122", "1221", "2212", //
    "1222", "2122", "2221", "2222", "....", "....", "....", "....", //
    "0303", "3030", "0310", "0130", "0330", "0013", "0031", "0033", //
    "1300", "3100", "3300", "1003", "3001", "3003", "1310", "3130", //
    "3330", "1013", "3031", "3033", "0313", "0131", "0333", "1303", //
    "3101", "3303", "1313", "3131", "3333", "....", "....", "....", //
    "....", "....", "....", "....", "0001", "1000", "0100", "0010", //
    "0002", "2000", "0200", "0020", "0201", "1020", "0102", "2010", //
];

/// The octants U+1CD00..1CDE5 in order: bit `i` fills eighth `i + 1`
/// (left then right, top to bottom), as their Unicode names number them.
const OCTANTS: [u8; 230] = [
    4, 6, 7, 8, 9, 11, 12, 13, 14, 16, 17, 18, 19, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 41, 42, 43,
    44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
    81, 82, 83, 84, 86, 87, 88, 89, 91, 92, 93, 94, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113,
    114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141,
    142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 161, 162, 163, 164, 166, 167, 168, 169, 171,
    172, 173, 174, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 193, 194, 195, 196, 197, 198, 199, 200,
    201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227,
    228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 239, 241, 242, 243, 244, 246, 247, 248, 249, 251, 253, 254,
];

/// The smooth mosaics U+1FB3C..1FB67: each a polygon through some of ten
/// points around the cell. Bit `i` takes point `i` of top-left, upper
/// left (a third down), lower left, bottom-left, bottom centre,
/// bottom-right, lower right, upper right, top-right, top centre.
const MOSAICS: [u16; 44] = [
    0b0000011100, 0b0000101100, 0b0000011010, 0b0000101010, 0b0000011001, 0b1100101010, 0b0100101010, 0b1100101100, 0b0100101100,
    0b1100101000, 0b0010101100, 0b0001110000, 0b0001101000, 0b0010110000, 0b0010101000, 0b0100110000, 0b1010101001, 0b0010101001,
    0b1001101001, 0b0001101001, 0b1000101001, 0b0001101010, 0b0100110101, 0b0100100101, 0b0100110011, 0b0100100011, 0b0100110001,
    0b1000000011, 0b0100000011, 0b1000000101, 0b0100000101, 0b1000001001, 0b0110000101, 0b0101011001, 0b0101001001, 0b0110011001,
    0b0110001001, 0b0100011001, 0b1110000000, 0b0110000001, 0b1101000000, 0b0101000001, 0b1100100000, 0b0101000011,
];

/// Shade opacities: light, medium, dark.
const LIGHT_SHADE: f32 = 0.25;
const MEDIUM_SHADE: f32 = 0.5;
const DARK_SHADE: f32 = 0.75;

struct Drawing {
    w: f32,
    h: f32,
    /// Light line thickness.
    t: f32,
    out: Vec<Piece>,
}

impl Drawing {
    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.shade(x0, y0, x1, y1, 1.0);
    }

    fn shade(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, alpha: f32) {
        let (x0, x1) = (x0.clamp(0.0, self.w), x1.clamp(0.0, self.w));
        let (y0, y1) = (y0.clamp(0.0, self.h), y1.clamp(0.0, self.h));
        if x1 > x0 && y1 > y0 {
            self.out.push(Piece::Rect([x0, y0, x1 - x0, y1 - y0], alpha));
        }
    }

    /// The fraction `[fx0, fx1] x [fy0, fy1]` of the cell.
    fn part(&mut self, fx0: f32, fx1: f32, fy0: f32, fy1: f32) {
        let (w, h) = (self.w, self.h);
        self.rect(fx0 * w, fy0 * h, fx1 * w, fy1 * h);
    }

    /// A block `fw` of the width by `fh` of the height against an edge.
    fn block(&mut self, align: Align, fw: f32, fh: f32, alpha: f32) {
        let (w, h) = (self.w * fw, self.h * fh);
        let x = match align {
            Align::Right => self.w - w,
            _ => 0.0,
        };
        let y = match align {
            Align::Lower => self.h - h,
            _ => 0.0,
        };
        self.shade(x, y, x + w, y + h, alpha);
    }

    /// Shapes in cell points, clipped to the cell.
    fn shapes(&mut self, shapes: Vec<Shape>) {
        let view = [-BLEED, -BLEED, self.w + 2.0 * BLEED, self.h + 2.0 * BLEED];
        self.out.push(Piece::Shape(Icon::new(view, shapes)));
    }

    /// A filled polygon given in cell points; its edges on the cell's
    /// boundary are drawn past it ([`grow`]).
    fn polygon(&mut self, points: &[[f32; 2]]) {
        let shape = polygon(&grow(points, self.w, self.h)).fill();
        self.shapes(vec![shape]);
    }

    fn draw(&mut self, cp: u32) {
        match cp {
            0x2500..=0x257F => self.box_drawing(cp),
            0x2580..=0x259F => self.block_element(cp),
            0x2800..=0x28FF => self.braille(cp as u8),
            0x1FB00..=0x1FB3B => self.sextant(cp - 0x1FB00),
            0x1FB3C..=0x1FB67 => self.mosaic(MOSAICS[(cp - 0x1FB3C) as usize]),
            0x1FB68..=0x1FB6F => self.edge_triangle(cp),
            0x1FB70..=0x1FB94 => self.eighths(cp),
            0x1CD00..=0x1CDE5 => self.octant(OCTANTS[(cp - 0x1CD00) as usize]),
            0xE0B0..=0xE0BF | 0xE0D2 | 0xE0D4 => self.powerline(cp),
            _ => {}
        }
    }

    fn box_drawing(&mut self, cp: u32) {
        let arms = LINES[(cp - 0x2500) as usize].as_bytes();
        if arms[0] != b'.' {
            let a = |i: usize| arms[i] - b'0';
            return self.lines(a(0), a(1), a(2), a(3));
        }
        let (t, heavy) = (self.t, 2.0 * self.t);
        match cp {
            0x2504 => self.dash_h(3, t, t.max(2.0)),
            0x2505 => self.dash_h(3, heavy, t.max(2.0)),
            0x2506 => self.dash_v(3, t, t.max(2.0)),
            0x2507 => self.dash_v(3, heavy, t.max(2.0)),
            0x2508 => self.dash_h(4, t, t.max(2.0)),
            0x2509 => self.dash_h(4, heavy, t.max(2.0)),
            0x250A => self.dash_v(4, t, t.max(2.0)),
            0x250B => self.dash_v(4, heavy, t.max(2.0)),
            0x254C => self.dash_h(2, t, t),
            0x254D => self.dash_h(2, heavy, heavy),
            0x254E => self.dash_v(2, t, heavy),
            0x254F => self.dash_v(2, heavy, heavy),
            0x256D => self.arc(Corner::BottomRight),
            0x256E => self.arc(Corner::BottomLeft),
            0x256F => self.arc(Corner::TopLeft),
            0x2570 => self.arc(Corner::TopRight),
            0x2571 => self.diagonals(true, false),
            0x2572 => self.diagonals(false, true),
            0x2573 => self.diagonals(true, true),
            _ => {}
        }
    }

    /// Lines from the centre to each edge, joined the way Ghostty joins
    /// them (heavy arms widen the crossing; double arms leave its middle
    /// open).
    fn lines(&mut self, up: u8, right: u8, down: u8, left: u8) {
        let (w, h) = (self.w, self.h);
        let light = self.t;
        let heavy = 2.0 * light;
        let h_light_top = (h - light) / 2.0;
        let h_light_bottom = h_light_top + light;
        let h_heavy_top = (h - heavy) / 2.0;
        let h_heavy_bottom = h_heavy_top + heavy;
        let h_double_top = h_light_top - light;
        let h_double_bottom = h_light_bottom + light;
        let v_light_left = (w - light) / 2.0;
        let v_light_right = v_light_left + light;
        let v_heavy_left = (w - heavy) / 2.0;
        let v_heavy_right = v_heavy_left + heavy;
        let v_double_left = v_light_left - light;
        let v_double_right = v_light_right + light;

        let up_bottom = if left == HEAVY || right == HEAVY {
            h_heavy_bottom
        } else if left != right || down == up {
            if left == DOUBLE || right == DOUBLE { h_double_bottom } else { h_light_bottom }
        } else if left == NONE && right == NONE {
            h_light_bottom
        } else {
            h_light_top
        };
        let down_top = if left == HEAVY || right == HEAVY {
            h_heavy_top
        } else if left != right || up == down {
            if left == DOUBLE || right == DOUBLE { h_double_top } else { h_light_top }
        } else if left == NONE && right == NONE {
            h_light_top
        } else {
            h_light_bottom
        };
        let left_right = if up == HEAVY || down == HEAVY {
            v_heavy_right
        } else if up != down || left == right {
            if up == DOUBLE || down == DOUBLE { v_double_right } else { v_light_right }
        } else if up == NONE && down == NONE {
            v_light_right
        } else {
            v_light_left
        };
        let right_left = if up == HEAVY || down == HEAVY {
            v_heavy_left
        } else if up != down || right == left {
            if up == DOUBLE || down == DOUBLE { v_double_left } else { v_light_left }
        } else if up == NONE && down == NONE {
            v_light_left
        } else {
            v_light_right
        };

        match up {
            LIGHT => self.rect(v_light_left, 0.0, v_light_right, up_bottom),
            HEAVY => self.rect(v_heavy_left, 0.0, v_heavy_right, up_bottom),
            DOUBLE => {
                let lb = if left == DOUBLE { h_light_top } else { up_bottom };
                let rb = if right == DOUBLE { h_light_top } else { up_bottom };
                self.rect(v_double_left, 0.0, v_light_left, lb);
                self.rect(v_light_right, 0.0, v_double_right, rb);
            }
            _ => {}
        }
        match right {
            LIGHT => self.rect(right_left, h_light_top, w, h_light_bottom),
            HEAVY => self.rect(right_left, h_heavy_top, w, h_heavy_bottom),
            DOUBLE => {
                let tl = if up == DOUBLE { v_light_right } else { right_left };
                let bl = if down == DOUBLE { v_light_right } else { right_left };
                self.rect(tl, h_double_top, w, h_light_top);
                self.rect(bl, h_light_bottom, w, h_double_bottom);
            }
            _ => {}
        }
        match down {
            LIGHT => self.rect(v_light_left, down_top, v_light_right, h),
            HEAVY => self.rect(v_heavy_left, down_top, v_heavy_right, h),
            DOUBLE => {
                let lt = if left == DOUBLE { h_light_bottom } else { down_top };
                let rt = if right == DOUBLE { h_light_bottom } else { down_top };
                self.rect(v_double_left, lt, v_light_left, h);
                self.rect(v_light_right, rt, v_double_right, h);
            }
            _ => {}
        }
        match left {
            LIGHT => self.rect(0.0, h_light_top, left_right, h_light_bottom),
            HEAVY => self.rect(0.0, h_heavy_top, left_right, h_heavy_bottom),
            DOUBLE => {
                let tr = if up == DOUBLE { v_light_left } else { left_right };
                let br = if down == DOUBLE { v_light_left } else { left_right };
                self.rect(0.0, h_double_top, tr, h_light_top);
                self.rect(0.0, h_light_bottom, br, h_double_bottom);
            }
            _ => {}
        }
    }

    /// `count` dashes across the cell, half a gap at each end, so a row of
    /// them tiles evenly.
    fn dash_h(&mut self, count: u8, thick: f32, gap: f32) {
        let n = count as f32;
        let gap = gap.min(self.w / (2.0 * n));
        let dash = (self.w - n * gap) / n;
        let y = (self.h - thick) / 2.0;
        for i in 0..count {
            let x = gap / 2.0 + i as f32 * (dash + gap);
            self.rect(x, y, x + dash, y + thick);
        }
    }

    /// `count` dashes down the cell, a whole gap at the bottom, so they
    /// join solid lines above without a half gap.
    fn dash_v(&mut self, count: u8, thick: f32, gap: f32) {
        let n = count as f32;
        let gap = gap.min(self.h / (2.0 * n));
        let dash = (self.h - n * gap) / n;
        let x = (self.w - thick) / 2.0;
        for i in 0..count {
            let y = i as f32 * (dash + gap);
            self.rect(x, y, x + thick, y + dash);
        }
    }

    /// A rounded corner joining the middle of two edges.
    fn arc(&mut self, corner: Corner) {
        let (w, h, t) = (self.w, self.h, self.t);
        let (cx, cy) = (w / 2.0, h / 2.0);
        let r = w.min(h) / 2.0;
        let s = 0.25;
        // Drawn for the top-left corner, then mirrored.
        let (fx, fy) = match corner {
            Corner::TopLeft => (1.0, 1.0),
            Corner::TopRight => (-1.0, 1.0),
            Corner::BottomLeft => (1.0, -1.0),
            Corner::BottomRight => (-1.0, -1.0),
        };
        let px = |x: f32| cx + fx * (x - cx);
        let py = |y: f32| cy + fy * (y - cy);
        let path = Path::new()
            .move_to(px(cx), py(-BLEED))
            .line_to(px(cx), py(cy - r))
            .cubic_to(px(cx), py(cy - s * r), px(cx - s * r), py(cy), px(cx - r), py(cy))
            .line_to(px(-BLEED), py(cy));
        self.shapes(vec![butt(path, t)]);
    }

    fn diagonals(&mut self, rising: bool, falling: bool) {
        let (w, h, t) = (self.w, self.h, self.t);
        let mut shapes = Vec::new();
        if rising {
            let (a, b) = extend([w, 0.0], [0.0, h], 2.0 * BLEED);
            shapes.push(butt(Path::new().move_to(a[0], a[1]).line_to(b[0], b[1]), t));
        }
        if falling {
            let (a, b) = extend([0.0, 0.0], [w, h], 2.0 * BLEED);
            shapes.push(butt(Path::new().move_to(a[0], a[1]).line_to(b[0], b[1]), t));
        }
        self.shapes(shapes);
    }

    fn block_element(&mut self, cp: u32) {
        use Align::*;
        match cp {
            0x2580 => self.block(Upper, 1.0, 0.5, 1.0),
            0x2581..=0x2587 => self.block(Lower, 1.0, (cp - 0x2580) as f32 / 8.0, 1.0),
            0x2588 => self.block(Upper, 1.0, 1.0, 1.0),
            0x2589..=0x258F => self.block(Left, (0x2590 - cp) as f32 / 8.0, 1.0, 1.0),
            0x2590 => self.block(Right, 0.5, 1.0, 1.0),
            0x2591 => self.block(Upper, 1.0, 1.0, LIGHT_SHADE),
            0x2592 => self.block(Upper, 1.0, 1.0, MEDIUM_SHADE),
            0x2593 => self.block(Upper, 1.0, 1.0, DARK_SHADE),
            0x2594 => self.block(Upper, 1.0, 0.125, 1.0),
            0x2595 => self.block(Right, 0.125, 1.0, 1.0),
            _ => {
                // Quadrants: top-left, top-right, bottom-left, bottom-right.
                let q: u8 = match cp {
                    0x2596 => 0b0100,
                    0x2597 => 0b1000,
                    0x2598 => 0b0001,
                    0x2599 => 0b1101,
                    0x259A => 0b1001,
                    0x259B => 0b0111,
                    0x259C => 0b1011,
                    0x259D => 0b0010,
                    0x259E => 0b0110,
                    0x259F => 0b1110,
                    _ => 0,
                };
                self.grid(q as u32, 2);
            }
        }
    }

    /// Fill cells of a 2-wide grid of `rows` rows: bit `i` is column
    /// `i % 2` of row `i / 2`.
    fn grid(&mut self, bits: u32, rows: u32) {
        for i in 0..2 * rows {
            if bits & (1 << i) != 0 {
                let (col, row) = ((i % 2) as f32, (i / 2) as f32);
                let r = rows as f32;
                self.part(col / 2.0, (col + 1.0) / 2.0, row / r, (row + 1.0) / r);
            }
        }
    }

    fn sextant(&mut self, idx: u32) {
        // The two half blocks the sextants skip are ▌ and ▐.
        self.grid(idx + idx / 0x14 + 1, 3);
    }

    fn octant(&mut self, bits: u8) {
        self.grid(bits as u32, 4);
    }

    fn mosaic(&mut self, bits: u16) {
        let (w, h) = (self.w, self.h);
        let (third, two_thirds) = (h / 3.0, 2.0 * h / 3.0);
        let points = [
            [0.0, 0.0],
            [0.0, third],
            [0.0, two_thirds],
            [0.0, h],
            [w / 2.0, h],
            [w, h],
            [w, two_thirds],
            [w, third],
            [w, 0.0],
            [w / 2.0, 0.0],
        ];
        let chosen: Vec<[f32; 2]> = (0..10).filter(|i| bits & (1 << i) != 0).map(|i| points[i]).collect();
        self.polygon(&chosen);
    }

    /// A triangle from an edge to the centre (U+1FB6C..1FB6F), or the cell
    /// without it (U+1FB68..1FB6B).
    fn edge_triangle(&mut self, cp: u32) {
        let (w, h) = (self.w, self.h);
        let c = [w / 2.0, h / 2.0];
        let (a, b) = match (cp - 0x1FB68) % 4 {
            0 => ([0.0, 0.0], [0.0, h]),
            1 => ([w, 0.0], [0.0, 0.0]),
            2 => ([w, h], [w, 0.0]),
            _ => ([0.0, h], [w, h]),
        };
        if cp >= 0x1FB6C {
            self.polygon(&[c, a, b]);
        } else {
            let tri = grow(&[c, a, b], w, h);
            let b2 = BLEED * 2.0;
            let outer = polygon(&[[-b2, -b2], [w + b2, -b2], [w + b2, h + b2], [-b2, h + b2]]);
            let mut segs = outer.segs().to_vec();
            segs.extend_from_slice(polygon(&tri).segs());
            let shape = Shape { segs, draw: Draw::Fill { even_odd: true } };
            self.shapes(vec![shape]);
        }
    }

    fn eighths(&mut self, cp: u32) {
        use Align::*;
        let e = |n: u32| n as f32 / 8.0;
        match cp {
            0x1FB70..=0x1FB75 => {
                let n = cp + 1 - 0x1FB70;
                self.part(e(n), e(n + 1), 0.0, 1.0);
            }
            0x1FB76..=0x1FB7B => {
                let n = cp + 1 - 0x1FB76;
                self.part(0.0, 1.0, e(n), e(n + 1));
            }
            0x1FB7C => {
                self.block(Left, 0.125, 1.0, 1.0);
                self.block(Lower, 1.0, 0.125, 1.0);
            }
            0x1FB7D => {
                self.block(Left, 0.125, 1.0, 1.0);
                self.block(Upper, 1.0, 0.125, 1.0);
            }
            0x1FB7E => {
                self.block(Right, 0.125, 1.0, 1.0);
                self.block(Upper, 1.0, 0.125, 1.0);
            }
            0x1FB7F => {
                self.block(Right, 0.125, 1.0, 1.0);
                self.block(Lower, 1.0, 0.125, 1.0);
            }
            0x1FB80 => {
                self.block(Upper, 1.0, 0.125, 1.0);
                self.block(Lower, 1.0, 0.125, 1.0);
            }
            0x1FB81 => {
                for n in [0, 2, 4, 7] {
                    self.part(0.0, 1.0, e(n), e(n + 1));
                }
            }
            0x1FB82..=0x1FB86 => {
                let f = [0.25, 0.375, 0.625, 0.75, 0.875][(cp - 0x1FB82) as usize];
                self.block(Upper, 1.0, f, 1.0);
            }
            0x1FB87..=0x1FB8B => {
                let f = [0.25, 0.375, 0.625, 0.75, 0.875][(cp - 0x1FB87) as usize];
                self.block(Right, f, 1.0, 1.0);
            }
            0x1FB8C => self.block(Left, 0.5, 1.0, MEDIUM_SHADE),
            0x1FB8D => self.block(Right, 0.5, 1.0, MEDIUM_SHADE),
            0x1FB8E => self.block(Upper, 1.0, 0.5, MEDIUM_SHADE),
            0x1FB8F => self.block(Lower, 1.0, 0.5, MEDIUM_SHADE),
            0x1FB90 => self.block(Upper, 1.0, 1.0, MEDIUM_SHADE),
            // A medium shade with a solid half: the halves do not overlap,
            // so the solid one is not drawn over the shade.
            0x1FB91 => {
                self.block(Upper, 1.0, 0.5, 1.0);
                self.block(Lower, 1.0, 0.5, MEDIUM_SHADE);
            }
            0x1FB92 => {
                self.block(Upper, 1.0, 0.5, MEDIUM_SHADE);
                self.block(Lower, 1.0, 0.5, 1.0);
            }
            0x1FB94 => {
                self.block(Left, 0.5, 1.0, MEDIUM_SHADE);
                self.block(Right, 0.5, 1.0, 1.0);
            }
            _ => {}
        }
    }

    fn braille(&mut self, bits: u8) {
        let (w, h) = (self.w, self.h);
        let dot = (w / 4.0).min(h / 8.0);
        let (sx, sy) = (w / 4.0, h / 8.0);
        let xs = [sx / 2.0, sx / 2.0 + dot + sx];
        let ys: [f32; 4] = std::array::from_fn(|i| sy / 2.0 + i as f32 * (dot + sy));
        // Bits: dots 1, 2, 3 down the left, 4, 5, 6 down the right, then 7
        // and 8 along the bottom.
        let at = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
        for (i, (col, row)) in at.into_iter().enumerate() {
            if bits & (1 << i) != 0 {
                let (x, y) = (xs[col], ys[row]);
                self.rect(x, y, x + dot, y + dot);
            }
        }
    }

    fn powerline(&mut self, cp: u32) {
        let (w, h, t) = (self.w, self.h, self.t);
        // Every shape is drawn pointing right, then mirrored for the ones
        // pointing left.
        let mirror = matches!(cp, 0xE0B2 | 0xE0B3 | 0xE0B6 | 0xE0B7 | 0xE0D4);
        let fx = |x: f32| if mirror { w - x } else { x };
        let mid = h / 2.0;
        match cp {
            // Solid and outline arrows.
            0xE0B0 | 0xE0B2 => self.polygon(&[[fx(0.0), 0.0], [fx(w), mid], [fx(0.0), h]]),
            0xE0B1 | 0xE0B3 => {
                let (a, _) = extend([0.0, 0.0], [w, mid], BLEED);
                let (b, _) = extend([0.0, h], [w, mid], BLEED);
                let path = Path::new().move_to(fx(a[0]), a[1]).line_to(fx(w), mid).line_to(fx(b[0]), b[1]);
                self.shapes(vec![path.stroke(t).draw(Draw::Stroke { width: t, cap: Cap::Butt, join: Join::Miter })]);
            }
            // Solid and outline half circles.
            0xE0B4 | 0xE0B6 => {
                let path = half_circle(w, h, 0.0, &fx).line_to(fx(-BLEED), h).line_to(fx(-BLEED), 0.0).close();
                self.shapes(vec![path.fill()]);
            }
            0xE0B5 | 0xE0B7 => {
                // The outline inside the solid shape's edge.
                let inset = t / 2.0;
                let path = Path::new().move_to(fx(-BLEED), inset);
                let path = half_circle_from(path, w, h, inset, &fx).line_to(fx(-BLEED), h - inset);
                self.shapes(vec![butt(path, t)]);
            }
            // Corner triangles: lower left, lower right, upper left, upper right.
            0xE0B8 => self.polygon(&[[0.0, 0.0], [w, h], [0.0, h]]),
            0xE0BA => self.polygon(&[[w, 0.0], [w, h], [0.0, h]]),
            0xE0BC => self.polygon(&[[0.0, 0.0], [w, 0.0], [0.0, h]]),
            0xE0BE => self.polygon(&[[0.0, 0.0], [w, 0.0], [w, h]]),
            0xE0B9 | 0xE0BF => self.diagonals(false, true),
            0xE0BB | 0xE0BD => self.diagonals(true, false),
            // Two wedges meeting at the centre with a line's gap between.
            0xE0D2 | 0xE0D4 => {
                let (above, below) = (mid - t / 2.0, mid + t / 2.0);
                let upper = [[fx(0.0), 0.0], [fx(w), 0.0], [fx(w / 2.0), above], [fx(0.0), above]];
                let lower = [[fx(0.0), h], [fx(w), h], [fx(w / 2.0), below], [fx(0.0), below]];
                let shapes = vec![polygon(&grow(&upper, w, h)).fill(), polygon(&grow(&lower, w, h)).fill()];
                self.shapes(shapes);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Align {
    Upper,
    Lower,
    Left,
    Right,
}

#[derive(Clone, Copy)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

fn polygon(points: &[[f32; 2]]) -> Path {
    let mut path = Path::new();
    for (i, &[x, y]) in points.iter().enumerate() {
        path = if i == 0 { path.move_to(x, y) } else { path.line_to(x, y) };
    }
    path.close()
}

fn butt(path: Path, width: f32) -> Shape {
    path.stroke(width).draw(Draw::Stroke { width, cap: Cap::Butt, join: Join::Miter })
}

/// The segment `a`..`b` lengthened by `by` at both ends.
fn extend(a: [f32; 2], b: [f32; 2], by: f32) -> ([f32; 2], [f32; 2]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
    let (ux, uy) = (dx / len * by, dy / len * by);
    ([a[0] - ux, a[1] - uy], [b[0] + ux, b[1] + uy])
}

/// A polygon's points with its edges on the cell's boundary moved out past
/// it, its other edges kept on their lines: each point on the boundary
/// becomes the edges into and out of it lengthened past it, joined around
/// the outside. Clipped to the cell, the result is the polygon, with the
/// clip making its boundary edges.
fn grow(points: &[[f32; 2]], w: f32, h: f32) -> Vec<[f32; 2]> {
    let b = BLEED;
    let on_x = |x: f32| x == 0.0 || x == w;
    let on_y = |y: f32| y == 0.0 || y == h;
    let on = |p: [f32; 2]| on_x(p[0]) || on_y(p[1]);
    // An edge along the boundary: both ends on the same side.
    let along = |a: [f32; 2], c: [f32; 2]| (a[0] == c[0] && on_x(a[0])) || (a[1] == c[1] && on_y(a[1]));
    let out = |v: f32, end: f32| if v == 0.0 { -b } else if v == end { end + b } else { v };
    let n = points.len();
    let mut grown = Vec::with_capacity(n * 3);
    for i in 0..n {
        let (prev, p, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        if !on(p) {
            grown.push(p);
            continue;
        }
        if !along(prev, p) {
            grown.push(extend(prev, p, b).1);
        }
        grown.push([out(p[0], w), out(p[1], h)]);
        if !along(p, next) {
            grown.push(extend(p, next, b).0);
        }
    }
    grown
}

/// The right-hand half circle (straight in the middle when the cell is
/// tall) from the top-left to the bottom-left, `inset` inside its edge.
fn half_circle(w: f32, h: f32, inset: f32, fx: &dyn Fn(f32) -> f32) -> Path {
    half_circle_from(Path::new().move_to(fx(0.0), inset), w, h, inset, fx)
}

fn half_circle_from(path: Path, w: f32, h: f32, inset: f32, fx: &dyn Fn(f32) -> f32) -> Path {
    // The control-point distance that makes a cubic a quarter circle.
    let c = (std::f32::consts::SQRT_2 - 1.0) * 4.0 / 3.0;
    let r = w.min(h / 2.0) - inset;
    let (top, bottom) = (inset, h - inset);
    path.line_to(fx(0.0), top)
        .cubic_to(fx(r * c), top, fx(r), top + r - r * c, fx(r), top + r)
        .line_to(fx(r), bottom - r)
        .cubic_to(fx(r), bottom - r + r * c, fx(r * c), bottom, fx(0.0), bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 7.83;
    const H: f32 = 18.0;
    const T: f32 = 1.0;

    fn rects(c: char) -> Vec<[f32; 4]> {
        pieces(c, W, H, T)
            .unwrap()
            .iter()
            .filter_map(|p| match p {
                Piece::Rect(r, a) if *a == 1.0 => Some(*r),
                _ => None,
            })
            .collect()
    }

    /// The rects' union as cell fractions it covers on a fine grid.
    fn covered(c: char, x: f32, y: f32) -> bool {
        rects(c).iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
    }

    #[test]
    fn the_full_block_is_exactly_the_cell_and_shades_are_translucent() {
        assert_eq!(rects('█'), [[0.0, 0.0, W, H]]);
        let shade = |c| match &pieces(c, W, H, T).unwrap()[0] {
            Piece::Rect(r, a) => (*r, *a),
            _ => panic!("not a rect"),
        };
        assert_eq!(shade('░'), ([0.0, 0.0, W, H], 0.25));
        assert_eq!(shade('▒').1, 0.5);
        assert_eq!(shade('▓').1, 0.75);
        assert!(pieces('a', W, H, T).is_none(), "letters come from the font");
        assert!(pieces('\u{E0A0}', W, H, T).is_none(), "the branch icon comes from a font");
        assert!(pieces('\u{E0C0}', W, H, T).is_none(), "so do the flames");
    }

    #[test]
    fn lines_reach_the_edges_their_arms_point_at() {
        // A horizontal arm spans to both edges at the same height, so a
        // row of them is one line; a vertical arm likewise down a column.
        let h = rects('─');
        assert_eq!(h.len(), 2);
        let ys: Vec<[f32; 2]> = h.iter().map(|r| [r[1], r[3]]).collect();
        assert_eq!(ys[0], ys[1]);
        assert_eq!(h.iter().map(|r| r[0]).fold(f32::MAX, f32::min), 0.0);
        assert_eq!(h.iter().map(|r| r[0] + r[2]).fold(0.0, f32::max), W);
        assert!((ys[0][0] + ys[0][1] / 2.0 - H / 2.0).abs() < 1e-4, "centred");
        let v = rects('│');
        assert_eq!(v.iter().map(|r| r[1]).fold(f32::MAX, f32::min), 0.0);
        assert_eq!(v.iter().map(|r| r[1] + r[3]).fold(0.0, f32::max), H);
        // Joins: ┌ reaches right and down only; ┼ every edge.
        let (cx, cy) = (W / 2.0, H / 2.0);
        assert!(covered('┌', W - 0.01, cy) && covered('┌', cx, H - 0.01));
        assert!(!covered('┌', 0.01, cy) && !covered('┌', cx, 0.01));
        for (x, y) in [(0.01, cy), (W - 0.01, cy), (cx, 0.01), (cx, H - 0.01), (cx, cy)] {
            assert!(covered('┼', x, y), "┼ at {x},{y}");
        }
        // Heavy is twice light; double is two light lines with a gap.
        let thick = |c| rects(c)[0][3];
        assert_eq!(thick('━'), 2.0 * thick('─'));
        assert!(covered('═', 1.0, cy - T) && !covered('═', 1.0, cy) && covered('═', 1.0, cy + T));
        // A double corner leaves its inside open: ╔'s inner lines start
        // past the outer ones.
        assert!(!covered('╔', cx, cy), "the middle of ╔ is open");
    }

    #[test]
    fn halves_quadrants_sextants_and_octants_tile_the_cell() {
        let sum = |c| rects(c).iter().map(|r| r[2] * r[3]).sum::<f32>();
        let area = W * H;
        assert!((sum('▀') + sum('▄') - area).abs() < 1e-3);
        assert!((sum('▌') + sum('▐') - area).abs() < 1e-3);
        // ▀ ends where ▄ starts: the shared edge is one value.
        assert_eq!(rects('▀')[0][3], rects('▄')[0][1]);
        assert!(covered('▚', 0.1, 0.1) && covered('▚', W - 0.1, H - 0.1) && !covered('▚', W - 0.1, 0.1));
        // 🬀 is sextant 1 (top-left); 🬓 is 3 and 5; 🬔 is 2, 3 and 5, as
        // 1, 3 and 5 is ▌, which the sextants skip; 🬻 is all but 1.
        assert_eq!(rects('\u{1FB00}'), [[0.0, 0.0, W / 2.0, H / 3.0]]);
        let (left, right, mid, low) = (0.1, W - 0.1, H / 2.0, H - 0.1);
        assert!(covered('\u{1FB13}', left, mid) && covered('\u{1FB13}', left, low) && !covered('\u{1FB13}', left, 0.1));
        assert!(covered('\u{1FB14}', right, 0.1) && covered('\u{1FB14}', left, mid) && !covered('\u{1FB14}', left, 0.1));
        assert!(!covered('\u{1FB14}', right, mid));
        assert!(!covered('\u{1FB3B}', 0.1, 0.1) && covered('\u{1FB3B}', W - 0.1, 0.1) && covered('\u{1FB3B}', 0.1, H - 0.1));
        // 𜴀 is BLOCK OCTANT-3: the left of the second row.
        assert_eq!(rects('\u{1CD00}'), [[0.0, H / 4.0, W / 2.0, H / 4.0]]);
        // Lower one eighth, left seven eighths, right one eighth.
        assert_eq!(rects('▁'), [[0.0, H * 7.0 / 8.0, W, H / 8.0]]);
        assert_eq!(rects('▉')[0][2], W * 7.0 / 8.0);
        let r = rects('▕')[0];
        assert!((r[0] - W * 7.0 / 8.0).abs() < 1e-4 && (r[0] + r[2] - W).abs() < 1e-4 && r[3] == H);
    }

    #[test]
    fn braille_dots_follow_their_bits() {
        assert!(rects('\u{2800}').is_empty());
        assert_eq!(rects('\u{28FF}').len(), 8);
        let one = rects('\u{2801}')[0];
        let four = rects('\u{2808}')[0];
        let seven = rects('\u{2840}')[0];
        assert!(four[0] > one[0] && four[1] == one[1], "dot 4 is right of dot 1");
        assert!(seven[0] == one[0] && seven[1] > one[1], "dot 7 is below dot 1");
        assert!(seven[1] + seven[3] <= H && four[0] + four[2] <= W, "inside the cell");
    }

    #[test]
    fn powerline_and_curves_are_clipped_shapes_cached_per_size() {
        for c in ['\u{E0B0}', '\u{E0B1}', '\u{E0B4}', '\u{E0B6}', '\u{E0BC}', '\u{E0D2}', '╭', '╱', '\u{1FB3C}', '\u{1FB68}'] {
            let p = pieces(c, W, H, T).unwrap();
            assert!(matches!(p[..], [Piece::Shape(_)]), "{c:?} is one shape");
            let Piece::Shape(icon) = &p[0] else { unreachable!() };
            assert_eq!(icon.view(), [-BLEED, -BLEED, W + 2.0 * BLEED, H + 2.0 * BLEED]);
        }
        let a = pieces('\u{E0B0}', W, H, T).unwrap();
        let b = pieces('\u{E0B0}', W, H, T).unwrap();
        assert!(Rc::ptr_eq(&a, &b), "made once per size");
        assert!(!Rc::ptr_eq(&a, &pieces('\u{E0B0}', W, H + 1.0, T).unwrap()));
    }

    #[test]
    fn edges_on_the_cell_boundary_are_drawn_past_it_and_slants_keep_their_line() {
        // The lower-left wedge 🬼: its slant from a third up the left edge
        // to the bottom centre stays on that line past both edges.
        let g = grow(&[[0.0, H * 2.0 / 3.0], [0.0, H], [W / 2.0, H]], W, H);
        let on_slant = |p: [f32; 2]| {
            let (dx, dy) = (W / 2.0, H / 3.0);
            ((p[0] - 0.0) * dy - (p[1] - H * 2.0 / 3.0) * dx).abs() < 1e-3
        };
        assert!(g.iter().filter(|p| on_slant(**p) && (p[0] < 0.0 || p[1] > H)).count() == 2, "{g:?}");
        assert!(g.iter().all(|p| p[0] < 0.0 || p[1] > H || on_slant(*p)), "every other point is outside: {g:?}");
        assert!(g.contains(&[-BLEED, H + BLEED]), "the corner goes out diagonally");
        // A point off the boundary stays put.
        let tri = grow(&[[W / 2.0, H / 2.0], [0.0, 0.0], [0.0, H]], W, H);
        assert!(tri.contains(&[W / 2.0, H / 2.0]));
    }
}
