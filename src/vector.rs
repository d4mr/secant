//! Vector shapes: paths, and icons made of them.
//!
//! A [`Path`] is built from commands or parsed from SVG path data
//! (`Path::parse("M4 4 L20 20")`). An [`Icon`] is a set of filled and
//! stroked paths in a view box, built from shapes or read from an SVG file
//! ([`Icon::from_svg`]): the `path`, `circle`, `ellipse`, `rect`, `line`,
//! `polyline` and `polygon` elements, with `fill`, `stroke`, `stroke-width`,
//! `stroke-linecap`, `stroke-linejoin` and `fill-rule` set on them or
//! inherited from `svg` and `g`. That is what icon sets (Lucide, Heroicons,
//! SF Symbols exports) use.
//!
//! [`icon`](crate::icon) shows one. It is drawn in the element's ink (the
//! SVG `currentColor`, whatever color the file names), rasterized at the
//! surface's pixel scale and placed on whole device pixels, so a 16-point
//! icon is sharp at 1x and at 2x. Its size defaults to the view box, and
//! keeps the view box's aspect ratio when only one side is set.

use std::cell::Cell;
use std::rc::Rc;

/// One step of a path, in the path's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([f32; 2], [f32; 2]),
    Cubic([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

/// How a stroke ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

/// How a stroke turns a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

/// How a shape's path is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Draw {
    /// The inside, by the nonzero rule, or even-odd.
    Fill { even_odd: bool },
    /// Along the path, `width` units wide.
    Stroke { width: f32, cap: Cap, join: Join },
}

/// A path built step by step, or parsed from SVG path data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    segs: Vec<Seg>,
    /// The current point and the start of the current subpath.
    at: [f32; 2],
    start: [f32; 2],
}

fn finite(p: [f32; 2]) -> [f32; 2] {
    p.map(|v| if v.is_finite() { v } else { 0.0 })
}

impl Path {
    /// An empty path.
    pub fn new() -> Path {
        Path::default()
    }

    /// Lift the pen and put it down here.
    pub fn move_to(mut self, x: f32, y: f32) -> Path {
        let p = finite([x, y]);
        self.segs.push(Seg::Move(p));
        (self.at, self.start) = (p, p);
        self
    }

    /// A straight line to here.
    pub fn line_to(mut self, x: f32, y: f32) -> Path {
        let p = finite([x, y]);
        self.segs.push(Seg::Line(p));
        self.at = p;
        self
    }

    /// A curve to the last point, pulled toward the first.
    pub fn quad_to(mut self, cx: f32, cy: f32, x: f32, y: f32) -> Path {
        let p = finite([x, y]);
        self.segs.push(Seg::Quad(finite([cx, cy]), p));
        self.at = p;
        self
    }

    /// A curve to the last point, pulled toward the first two.
    pub fn cubic_to(mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) -> Path {
        let p = finite([x, y]);
        self.segs.push(Seg::Cubic(finite([c1x, c1y]), finite([c2x, c2y]), p));
        self.at = p;
        self
    }

    /// An elliptical arc to `(x, y)`, as SVG's `A` command draws it.
    #[allow(clippy::too_many_arguments)]
    pub fn arc_to(mut self, rx: f32, ry: f32, rotation_deg: f32, large: bool, sweep: bool, x: f32, y: f32) -> Path {
        let to = finite([x, y]);
        arc(&mut self.segs, self.at, rx, ry, rotation_deg, large, sweep, to);
        self.at = to;
        self
    }

    /// A straight line back to where this part began.
    pub fn close(mut self) -> Path {
        self.segs.push(Seg::Close);
        self.at = self.start;
        self
    }

    /// A rectangle with corners rounded by `radius`.
    pub fn rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Path {
        let r = radius.max(0.0).min(w.abs() / 2.0).min(h.abs() / 2.0);
        // NaN radii count as square corners.
        if r.is_nan() || r <= 0.0 {
            return Path::new().move_to(x, y).line_to(x + w, y).line_to(x + w, y + h).line_to(x, y + h).close();
        }
        Path::new()
            .move_to(x + r, y)
            .line_to(x + w - r, y)
            .arc_to(r, r, 0.0, false, true, x + w, y + r)
            .line_to(x + w, y + h - r)
            .arc_to(r, r, 0.0, false, true, x + w - r, y + h)
            .line_to(x + r, y + h)
            .arc_to(r, r, 0.0, false, true, x, y + h - r)
            .line_to(x, y + r)
            .arc_to(r, r, 0.0, false, true, x + r, y)
            .close()
    }

    /// An ellipse centered on `(cx, cy)`.
    pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
        Path::new()
            .move_to(cx + rx, cy)
            .arc_to(rx, ry, 0.0, false, true, cx - rx, cy)
            .arc_to(rx, ry, 0.0, false, true, cx + rx, cy)
            .close()
    }

    /// A circle around a point.
    pub fn circle(cx: f32, cy: f32, r: f32) -> Path {
        Path::ellipse(cx, cy, r, r)
    }

    /// Parse SVG path data (`M`, `L`, `H`, `V`, `C`, `S`, `Q`, `T`, `A`,
    /// `Z`, absolute and relative). The error says where it went wrong.
    pub fn parse(data: &str) -> Result<Path, String> {
        parse(data)
    }

    /// The commands this path is made of.
    pub fn segs(&self) -> &[Seg] {
        &self.segs
    }

    /// Paint the inside (nonzero rule).
    pub fn fill(self) -> Shape {
        Shape { segs: self.segs, draw: Draw::Fill { even_odd: false } }
    }

    /// Paint along the path, `width` units wide, with round caps and joins.
    pub fn stroke(self, width: f32) -> Shape {
        let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
        Shape { segs: self.segs, draw: Draw::Stroke { width, cap: Cap::Round, join: Join::Round } }
    }
}

/// A path and how it is painted.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub segs: Vec<Seg>,
    pub draw: Draw,
}

impl Shape {
    pub fn draw(mut self, draw: Draw) -> Shape {
        self.draw = draw;
        self
    }
}

thread_local! {
    static NEXT_ICON: Cell<u64> = const { Cell::new(1) };
}

#[derive(Debug)]
pub(crate) struct IconData {
    /// Unique per icon made, for the renderer's cache.
    pub(crate) id: u64,
    pub(crate) view: [f32; 4],
    pub(crate) shapes: Vec<Shape>,
}

/// Shapes in a view box (`[x, y, width, height]`), drawn as one. Cheap to
/// clone; make icons once (a `static` with `LazyLock`, or a model) rather
/// than in every build, so the renderer rasterizes each once per size.
#[derive(Clone, Debug)]
pub struct Icon(pub(crate) Rc<IconData>);

/// The same icon: made by the same call (clones are the same icon).
impl PartialEq for Icon {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl Icon {
    /// An icon of `shapes` drawn in a view box.
    pub fn new(view: [f32; 4], shapes: Vec<Shape>) -> Icon {
        let view = if view.iter().all(|v| v.is_finite()) && view[2] > 0.0 && view[3] > 0.0 { view } else { [0.0, 0.0, 1.0, 1.0] };
        let id = NEXT_ICON.with(|next| {
            let id = next.get();
            next.set(id + 1);
            id
        });
        Icon(Rc::new(IconData { id, view, shapes }))
    }

    /// Read an SVG icon. Errors say what is not supported, or where the
    /// path data is wrong.
    pub fn from_svg(svg: &str) -> Result<Icon, String> {
        from_svg(svg)
    }

    /// The view box: `[x, y, width, height]`.
    pub fn view(&self) -> [f32; 4] {
        self.0.view
    }

    /// The shapes it is made of.
    pub fn shapes(&self) -> &[Shape] {
        &self.0.shapes
    }
}

/// SVG's endpoint arc as cubic curves (at most 90 degrees each).
#[allow(clippy::too_many_arguments)]
fn arc(segs: &mut Vec<Seg>, from: [f32; 2], rx: f32, ry: f32, rotation_deg: f32, large: bool, sweep: bool, to: [f32; 2]) {
    let (mut rx, mut ry) = (rx.abs() as f64, ry.abs() as f64);
    let rotation = if rotation_deg.is_finite() { rotation_deg as f64 } else { 0.0 };
    if from == to {
        return;
    }
    if !(rx > 0.0 && ry > 0.0 && rx.is_finite() && ry.is_finite()) {
        segs.push(Seg::Line(to));
        return;
    }
    let (x1, y1, x2, y2) = (from[0] as f64, from[1] as f64, to[0] as f64, to[1] as f64);
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (x1p, y1p) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    // Radii too small to reach are scaled up just enough.
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = if den > 0.0 { (num / den).max(0.0).sqrt() } else { 0.0 };
    if large == sweep {
        coef = -coef;
    }
    let (cxp, cyp) = (coef * rx * y1p / ry, -coef * ry * x1p / rx);
    let (cx, cy) = (cos * cxp - sin * cyp + (x1 + x2) / 2.0, sin * cxp + cos * cyp + (y1 + y2) / 2.0);
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if a.is_finite() { a } else { 0.0 }
    };
    let (ux, uy) = ((x1p - cxp) / rx, (y1p - cyp) / ry);
    let (vx, vy) = ((-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let start = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    if !sweep && delta > 0.0 {
        delta -= std::f64::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f64::consts::TAU;
    }
    let pieces = (delta.abs() / std::f64::consts::FRAC_PI_2).ceil().clamp(1.0, 4.0) as usize;
    let step = delta / pieces as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f64| {
        let (s, c) = t.sin_cos();
        (cx + rx * c * cos - ry * s * sin, cy + rx * c * sin + ry * s * cos)
    };
    let tangent = |t: f64| {
        let (s, c) = t.sin_cos();
        (-rx * s * cos - ry * c * sin, -rx * s * sin + ry * c * cos)
    };
    let mut t = start;
    for i in 0..pieces {
        let t2 = t + step;
        let (p0, d0) = (point(t), tangent(t));
        let (p3, d3) = (point(t2), tangent(t2));
        let end = if i + 1 == pieces { to } else { [p3.0 as f32, p3.1 as f32] };
        segs.push(Seg::Cubic(
            [(p0.0 + k * d0.0) as f32, (p0.1 + k * d0.1) as f32],
            [(p3.0 - k * d3.0) as f32, (p3.1 - k * d3.1) as f32],
            end,
        ));
        t = t2;
    }
}

/// Numbers and command letters of SVG path data.
struct Lexer<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Lexer<'_> {
    fn skip(&mut self) {
        while self.at < self.bytes.len() && (self.bytes[self.at].is_ascii_whitespace() || self.bytes[self.at] == b',') {
            self.at += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.bytes.get(self.at)?;
        if c.is_ascii_alphabetic() && c != b'e' && c != b'E' {
            self.at += 1;
            Some(c)
        } else {
            None
        }
    }

    /// Whether a number comes next.
    fn number_next(&mut self) -> bool {
        self.skip();
        self.bytes.get(self.at).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
    }

    fn number(&mut self) -> Result<f32, String> {
        self.skip();
        let start = self.at;
        let b = self.bytes;
        if self.at < b.len() && matches!(b[self.at], b'-' | b'+') {
            self.at += 1;
        }
        let mut dot = false;
        while self.at < b.len() && (b[self.at].is_ascii_digit() || (b[self.at] == b'.' && !dot)) {
            dot |= b[self.at] == b'.';
            self.at += 1;
        }
        if self.at < b.len() && matches!(b[self.at], b'e' | b'E') {
            let save = self.at;
            self.at += 1;
            if self.at < b.len() && matches!(b[self.at], b'-' | b'+') {
                self.at += 1;
            }
            let digits = self.at;
            while self.at < b.len() && b[self.at].is_ascii_digit() {
                self.at += 1;
            }
            if self.at == digits {
                self.at = save;
            }
        }
        let text = std::str::from_utf8(&b[start..self.at]).unwrap_or("");
        match text.parse::<f32>() {
            Ok(v) if v.is_finite() => Ok(v),
            _ => Err(format!("expected a number at byte {start}")),
        }
    }

    /// An arc flag: `0` or `1`, which need no separator.
    fn flag(&mut self) -> Result<bool, String> {
        self.skip();
        match self.bytes.get(self.at) {
            Some(b'0') => {
                self.at += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.at += 1;
                Ok(true)
            }
            _ => Err(format!("expected an arc flag (0 or 1) at byte {}", self.at)),
        }
    }
}

fn parse(data: &str) -> Result<Path, String> {
    let mut lx = Lexer { bytes: data.as_bytes(), at: 0 };
    let mut path = Path::new();
    // The last control point, for the smooth `S` and `T` commands.
    let mut last_cubic: Option<[f32; 2]> = None;
    let mut last_quad: Option<[f32; 2]> = None;
    let mut command = None;
    loop {
        lx.skip();
        if lx.at >= lx.bytes.len() {
            break;
        }
        let c = match lx.command() {
            Some(c) => c,
            // Repeated arguments continue the last command (a `M` goes on
            // as `L`).
            None => match command {
                Some(b'M') if lx.number_next() => b'L',
                Some(b'm') if lx.number_next() => b'l',
                Some(c) if lx.number_next() => c,
                _ => return Err(format!("expected a command at byte {}", lx.at)),
            },
        };
        command = Some(c);
        let rel = c.is_ascii_lowercase();
        let [ax, ay] = path.at;
        let off = |x: f32, y: f32| if rel { [ax + x, ay + y] } else { [x, y] };
        let (mut cubic, mut quad) = (None, None);
        match c.to_ascii_uppercase() {
            b'M' => {
                let p = off(lx.number()?, lx.number()?);
                path = path.move_to(p[0], p[1]);
            }
            b'L' => {
                let p = off(lx.number()?, lx.number()?);
                path = path.line_to(p[0], p[1]);
            }
            b'H' => {
                let x = lx.number()?;
                path = path.line_to(if rel { ax + x } else { x }, ay);
            }
            b'V' => {
                let y = lx.number()?;
                path = path.line_to(ax, if rel { ay + y } else { y });
            }
            b'C' => {
                let c1 = off(lx.number()?, lx.number()?);
                let c2 = off(lx.number()?, lx.number()?);
                let p = off(lx.number()?, lx.number()?);
                path = path.cubic_to(c1[0], c1[1], c2[0], c2[1], p[0], p[1]);
                cubic = Some(c2);
            }
            b'S' => {
                let c1 = last_cubic.map_or([ax, ay], |c| [2.0 * ax - c[0], 2.0 * ay - c[1]]);
                let c2 = off(lx.number()?, lx.number()?);
                let p = off(lx.number()?, lx.number()?);
                path = path.cubic_to(c1[0], c1[1], c2[0], c2[1], p[0], p[1]);
                cubic = Some(c2);
            }
            b'Q' => {
                let c1 = off(lx.number()?, lx.number()?);
                let p = off(lx.number()?, lx.number()?);
                path = path.quad_to(c1[0], c1[1], p[0], p[1]);
                quad = Some(c1);
            }
            b'T' => {
                let c1 = last_quad.map_or([ax, ay], |c| [2.0 * ax - c[0], 2.0 * ay - c[1]]);
                let p = off(lx.number()?, lx.number()?);
                path = path.quad_to(c1[0], c1[1], p[0], p[1]);
                quad = Some(c1);
            }
            b'A' => {
                let (rx, ry, rot) = (lx.number()?, lx.number()?, lx.number()?);
                let (large, sweep) = (lx.flag()?, lx.flag()?);
                let p = off(lx.number()?, lx.number()?);
                path = path.arc_to(rx, ry, rot, large, sweep, p[0], p[1]);
            }
            b'Z' => path = path.close(),
            _ => return Err(format!("unknown path command `{}`", c as char)),
        }
        (last_cubic, last_quad) = (cubic, quad);
    }
    Ok(path)
}

/// A start tag: its name, its attributes, and whether it closes itself.
type Tag<'a> = (&'a str, Vec<(&'a str, &'a str)>, bool);

/// One XML start tag: its name and attributes.
fn tags(svg: &str) -> Vec<Tag<'_>> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        if rest.starts_with("!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[..close];
        rest = &rest[close + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            out.push((name.trim(), Vec::new(), true));
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        let name = &tag[..name_end];
        let mut attrs = Vec::new();
        let mut a = &tag[name_end..];
        while let Some(eq) = a.find('=') {
            let key = a[..eq].trim();
            let after = a[eq + 1..].trim_start();
            let Some(quote) = after.chars().next().filter(|q| *q == '"' || *q == '\'') else { break };
            let body = &after[1..];
            let Some(end) = body.find(quote) else { break };
            attrs.push((key, &body[..end]));
            a = &body[end + 1..];
        }
        out.push((name, attrs, false));
        if self_closing {
            out.push((name, Vec::new(), true));
        }
    }
    out
}

/// Paint attributes, inherited down the tree.
#[derive(Clone, Copy)]
struct Style {
    fill: bool,
    even_odd: bool,
    stroke: bool,
    width: f32,
    cap: Cap,
    join: Join,
}

fn from_svg(svg: &str) -> Result<Icon, String> {
    let num = |v: &str| v.trim().trim_end_matches("px").parse::<f32>().ok().filter(|v| v.is_finite());
    let mut stack = vec![Style { fill: true, even_odd: false, stroke: false, width: 1.0, cap: Cap::Butt, join: Join::Miter }];
    let mut view: Option<[f32; 4]> = None;
    let mut shapes = Vec::new();
    for (name, attrs, closing) in tags(svg) {
        if closing {
            if matches!(name, "svg" | "g") && stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        let get = |key: &str| attrs.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        if get("transform").is_some() {
            return Err(format!("`transform` on <{name}> is not supported; flatten the icon's transforms when exporting it"));
        }
        let mut style = *stack.last().unwrap_or(&stack[0]);
        if let Some(fill) = get("fill") {
            style.fill = fill.trim() != "none";
        }
        if let Some(stroke) = get("stroke") {
            style.stroke = stroke.trim() != "none";
        }
        if let Some(width) = get("stroke-width").and_then(num) {
            style.width = width.max(0.0);
        }
        if let Some(rule) = get("fill-rule") {
            style.even_odd = rule.trim() == "evenodd";
        }
        if let Some(cap) = get("stroke-linecap") {
            style.cap = match cap.trim() {
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => Cap::Butt,
            };
        }
        if let Some(join) = get("stroke-linejoin") {
            style.join = match join.trim() {
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => Join::Miter,
            };
        }
        let n = |key: &str| get(key).and_then(num).unwrap_or(0.0);
        let path = match name {
            "svg" => {
                if let Some(vb) = get("viewBox") {
                    let parts: Vec<f32> =
                        vb.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).filter_map(num).collect();
                    if parts.len() != 4 {
                        return Err(format!("viewBox \"{vb}\" is not four numbers"));
                    }
                    view = Some([parts[0], parts[1], parts[2], parts[3]]);
                } else if let (Some(w), Some(h)) = (get("width").and_then(num), get("height").and_then(num)) {
                    view = Some([0.0, 0.0, w, h]);
                }
                stack.push(style);
                continue;
            }
            "g" => {
                stack.push(style);
                continue;
            }
            "path" => match get("d") {
                Some(d) => Path::parse(d).map_err(|e| format!("<path d>: {e}"))?,
                None => continue,
            },
            "circle" => Path::circle(n("cx"), n("cy"), n("r")),
            "ellipse" => Path::ellipse(n("cx"), n("cy"), n("rx"), n("ry")),
            "rect" => Path::rect(n("x"), n("y"), n("width"), n("height"), n("rx").max(n("ry"))),
            "line" => Path::new().move_to(n("x1"), n("y1")).line_to(n("x2"), n("y2")),
            "polyline" | "polygon" => {
                let points = get("points").unwrap_or("");
                let mut lx = Lexer { bytes: points.as_bytes(), at: 0 };
                let mut path = Path::new();
                let mut first = true;
                while lx.number_next() {
                    let (x, y) = (lx.number()?, lx.number()?);
                    path = if first { path.move_to(x, y) } else { path.line_to(x, y) };
                    first = false;
                }
                if name == "polygon" { path.close() } else { path }
            }
            // Titles, descriptions, definitions and the like draw nothing.
            _ => continue,
        };
        if style.fill {
            shapes.push(Shape { segs: path.segs.clone(), draw: Draw::Fill { even_odd: style.even_odd } });
        }
        if style.stroke && style.width > 0.0 {
            shapes.push(Shape { segs: path.segs, draw: Draw::Stroke { width: style.width, cap: style.cap, join: style.join } });
        }
    }
    let view = view.ok_or_else(|| "no <svg> with a viewBox (or width and height)".to_string())?;
    if !(view[2] > 0.0 && view[3] > 0.0) {
        return Err(format!("the view box {view:?} is empty"));
    }
    Ok(Icon::new(view, shapes))
}
