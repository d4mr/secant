//! What changed between two scenes, on the target: the part of a frame
//! that has to be drawn again when the rest is kept from the frame before.
//!
//! Conservative throughout: a primitive that differs counts with its old
//! bounds and its new, grown past every antialiased edge (a plain box whose
//! edges moved, only what is near those edges: its middle is as it was, and
//! a window-sized one would take the whole frame with it), and less what an
//! unchanged opaque box painted after it hides; a change a
//! backdrop can see takes in the whole backdrop; a host texture, whose
//! pixels change without the scene changing, always counts, with its own
//! bounds.

use crate::scene::{Affine, Clip, GradientRef, Prim, Quad, Scene, Span, corner_reach};
use crate::ui::prim_bounds;

/// What to draw again.
#[derive(Clone, Debug, PartialEq)]
pub enum Damage {
    /// Nothing changed.
    None,
    /// These rects, logical pixels, apart from each other (at most
    /// [`MOST_RECTS`]).
    Rects(Vec<[f32; 4]>),
    /// The whole frame.
    All,
}

/// Of more separate changes than this, those that waste least between them
/// are drawn as the one rect around them.
pub const MOST_RECTS: usize = 6;

/// Rounds of growing rects into the backdrops that see them and merging
/// those that meet: each round grows a rect or merges two, so a frame
/// needs a few; past this many it is drawn whole rather than worked out.
const MOST_ROUNDS: usize = 16;

/// Changed primitives past this many: the frame is drawn whole.
const MOST_CHANGED: usize = 512;

/// How many primitives that came or went in one place are told from changed
/// ones.
const LOOK_AHEAD: usize = 12;

/// What differs between `old` and `new`.
pub fn damage(old: &Scene, new: &Scene) -> Damage {
    let (a, b) = (&old.prims, &new.prims);
    // The primitives both share at the front and at the back; what lies
    // between changed (moved, restyled, added or removed).
    let front = a.iter().zip(b).take_while(|(x, y)| same(x, old, y, new)).count();
    let room = a.len().min(b.len()) - front;
    let back = a.iter().rev().zip(b.iter().rev()).take(room).take_while(|(x, y)| same(x, old, y, new)).count();
    let mut rects: Vec<[f32; 4]> = Vec::new();
    // An end of a group has no bounds: if it changed place, the group did,
    // and its start is in the range too, with its bounds.
    let mut add = |rect: Option<[f32; 4]>| rects.extend(rect.filter(|r| r[2] > 0.0 && r[3] > 0.0));
    let (middle_a, middle_b) = (&a[front..a.len() - back], &b[front..b.len() - back]);
    let level = middle_a.len() == middle_b.len();
    let (mut i, mut j) = (0, 0);
    while i < middle_a.len() || j < middle_b.len() {
        let (x, y) = (middle_a.get(i), middle_b.get(j));
        let (Some(x), Some(y)) = (x, y) else {
            // What is left was added or removed.
            x.into_iter().for_each(|x| add(bounds(x, old)));
            y.into_iter().for_each(|y| add(bounds(y, new)));
            (i, j) = (i + 1, j + 1);
            continue;
        };
        if same(x, old, y, new) {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        // With as many as before, each changed in place or not (two spinners
        // far apart are two changes, not everything between them). Otherwise
        // some came or went: look a little ahead for where the two meet
        // again. What matches keeps its order, so it looks as it did
        // wherever nothing else changed.
        let came = |by: &usize| middle_b.get(j + by).is_some_and(|y| same(x, old, y, new));
        let went = |by: &usize| middle_a.get(i + by).is_some_and(|x| same(x, old, y, new));
        if !level && let Some(by) = (1..=LOOK_AHEAD).find(|by| came(by) || went(by)) {
            if came(&by) {
                middle_b[j..j + by].iter().for_each(|prim| add(bounds(prim, new)));
                j += by;
            } else {
                middle_a[i..i + by].iter().for_each(|prim| add(bounds(prim, old)));
                i += by;
            }
            continue;
        }
        if let Some(edges) = moved_edges(x, old, y, new) {
            edges.into_iter().for_each(|rect| add(Some(rect)));
        } else {
            add(bounds(x, old));
            add(bounds(y, new));
        }
        (i, j) = (i + 1, j + 1);
    }
    // One that came, went or changed is among those already; its bounds
    // twice are one rect.
    rects.extend(new.prims.iter().filter(|p| matches!(p, Prim::Texture(_))).filter_map(|p| bounds(p, new)).filter(|r| area(*r) > 0.0));
    if rects.len() > MOST_CHANGED {
        return Damage::All;
    }
    // A backdrop shows what is under it, blurred: a change it can see
    // changes all of it. Taking it in can reach another, and rects that
    // meet become one; go until nothing changes.
    let backdrops: Vec<([f32; 4], [f32; 4])> = [old, new]
        .into_iter()
        .flat_map(|scene| scene.prims.iter().map(move |prim| (prim, scene)))
        .filter_map(|(prim, scene)| {
            let Prim::Quad(q) = prim else { return None };
            let fx = q.backdrop.filter(|fx| !fx.is_identity())?;
            let own = bounds(prim, scene)?;
            // The blur reaches three deviations, refraction a little more.
            // (Generously: the downsampling adds a little support.)
            let reach = 4.0 * fx.sigma + fx.refraction.abs() * 3.0 + 8.0;
            Some((own, [own[0] - reach, own[1] - reach, own[2] + 2.0 * reach, own[3] + 2.0 * reach]))
        })
        .collect();
    if backdrops.iter().any(|&(_, sees)| rects.iter().any(|&rect| overlaps(rect, sees))) {
        // A part that shows a backdrop holds all of it, so rects that meet
        // there stay one.
        if !grow(&mut rects, &backdrops) {
            return Damage::All;
        }
    } else {
        // With no backdrop near to look under it, what a box hides doesn't
        // show.
        if backdrops.is_empty() {
            for hides in covers(old, new, back) {
                rects = rects.into_iter().flat_map(|rect| outside(rect, hides)).collect();
            }
        }
        match apart(rects) {
            Some(tiled) => rects = tiled,
            None => return Damage::All,
        }
    }
    fewer(&mut rects);
    if !backdrops.is_empty() && !grow(&mut rects, &backdrops) {
        return Damage::All;
    }
    if rects.is_empty() {
        return Damage::None;
    }
    Damage::Rects(rects)
}

/// Grow each rect over every backdrop (its own bounds, and what it sees)
/// that sees it, and merge rects that meet, until nothing changes. False
/// past [`MOST_ROUNDS`] rounds: draw the whole frame.
fn grow(rects: &mut Vec<[f32; 4]>, backdrops: &[([f32; 4], [f32; 4])]) -> bool {
    for _ in 0..MOST_ROUNDS {
        let mut grew = false;
        for rect in rects.iter_mut() {
            for &(own, sees) in backdrops {
                // Grown only if the union is larger: rounding can leave a
                // rect that holds `own` failing `contains` by an ulp, and
                // that must not count as growth (it would never end).
                if overlaps(*rect, sees) && !contains(*rect, own) {
                    let grown = union(*rect, own);
                    if grown != *rect {
                        *rect = grown;
                        grew = true;
                    }
                }
            }
        }
        grew |= merge(rects);
        if !grew {
            return true;
        }
    }
    false
}

/// Make rects that meet into one. True if any did.
fn merge(rects: &mut Vec<[f32; 4]>) -> bool {
    let mut merged = false;
    let mut i = 0;
    while i < rects.len() {
        let mut j = i + 1;
        while j < rects.len() {
            if overlaps(rects[i], rects[j]) {
                let other = rects.swap_remove(j);
                rects[i] = union(rects[i], other);
                merged = true;
                j = i + 1;
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    merged
}

/// The same area as `rects`, as rects apart from each other: two that meet
/// are one where the rect around them holds little else, and otherwise the
/// second is cut where the first lies (the edges of a window-sized box are
/// four strips, not the window). `None` past what is worth working out.
fn apart(rects: Vec<[f32; 4]>) -> Option<Vec<[f32; 4]>> {
    let mut steps = 0;
    let mut out: Vec<[f32; 4]> = Vec::new();
    // On whole pixels, where cutting and joining lose nothing to rounding.
    let mut todo = rects;
    for r in &mut todo {
        let (x0, y0) = (r[0].floor(), r[1].floor());
        *r = [x0, y0, (r[0] + r[2]).ceil() - x0, (r[1] + r[3]).ceil() - y0];
    }
    while let Some(rect) = todo.pop() {
        steps += 1;
        if steps > MOST_CHANGED * 4 {
            return None;
        }
        let Some(at) = out.iter().position(|&other| overlaps(rect, other)) else {
            out.push(rect);
            continue;
        };
        let other = out[at];
        if contains(other, rect) {
            continue;
        }
        let around = union(rect, other);
        if area(around) <= LITTLE_ELSE * (area(rect) + area(other)) {
            out.swap_remove(at);
            todo.push(around);
        } else {
            todo.extend(cut(rect, other));
        }
    }
    Some(out)
}

/// A box hides a change only where it hides this much of it, square logical
/// pixels: a part of its own costs more than drawing less.
const LEAST_HIDDEN: f32 = 128.0 * 128.0;

/// What the opaque boxes among the last `back` primitives, the same in both
/// scenes, hide of everything painted before those: the inside of each, in
/// by its roundest corner and past its antialiased edge.
fn covers(old: &Scene, new: &Scene, back: usize) -> Vec<[f32; 4]> {
    // Inside a group a box may be let through.
    let open = |scene: &Scene| {
        scene.prims[..scene.prims.len() - back].iter().fold(0i32, |depth, prim| match prim {
            Prim::Layer(_) => depth + 1,
            Prim::EndLayer => depth - 1,
            _ => depth,
        })
    };
    let mut depth = open(new);
    if depth != open(old) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for prim in &new.prims[new.prims.len() - back..] {
        match prim {
            Prim::Layer(_) => depth += 1,
            Prim::EndLayer => depth -= 1,
            Prim::Quad(q) if depth == 0 && !q.cut && q.color[3] >= 1.0 && q.gradient.is_none() && q.clip.is_none() && q.xf.is_translation() => {
                let pad = corner_reach(q.radii.into_iter().fold(0.0, f32::max), [f32::MAX; 2], q.squircle) + 2.0;
                let inner = [q.rect[0] + q.xf.0[4] + pad, q.rect[1] + q.xf.0[5] + pad, q.rect[2] - 2.0 * pad, q.rect[3] - 2.0 * pad];
                // On whole pixels, as the parts are.
                let (x0, y0) = (inner[0].ceil(), inner[1].ceil());
                let inner = [x0, y0, (inner[0] + inner[2]).floor() - x0, (inner[1] + inner[3]).floor() - y0];
                if inner[2] > 0.0 && inner[3] > 0.0 && area(inner) >= LEAST_HIDDEN {
                    out.push(inner);
                }
            }
            _ => {}
        }
    }
    out
}

/// `rect` without what lies under `hides`, if that is worth it.
fn outside(rect: [f32; 4], hides: [f32; 4]) -> Vec<[f32; 4]> {
    if intersection(rect, hides).is_some_and(|hidden| area(hidden) >= LEAST_HIDDEN) { cut(rect, hides).collect() } else { vec![rect] }
}

/// How much larger than two rects the one around them may be to stand for
/// them.
const LITTLE_ELSE: f32 = 1.25;

/// What of `rect` lies outside `hole`, which it meets.
fn cut(rect: [f32; 4], hole: [f32; 4]) -> impl Iterator<Item = [f32; 4]> {
    let [x0, y0, x1, y1] = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
    let [hx0, hy0] = [hole[0].max(x0), hole[1].max(y0)];
    let [hx1, hy1] = [(hole[0] + hole[2]).min(x1), (hole[1] + hole[3]).min(y1)];
    [[x0, y0, x1, hy0], [x0, hy1, x1, y1], [x0, hy0, hx0, hy1], [hx1, hy0, x1, hy1]]
        .into_iter()
        .map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0, y1 - y0])
        .filter(|r| r[2] > 0.0 && r[3] > 0.0)
}

/// Make rects one where that wastes least, until [`MOST_RECTS`] are left.
fn fewer(rects: &mut Vec<[f32; 4]>) {
    // Pairs of very many are not worth weighing.
    if rects.len() > MOST_RECTS * 8 {
        let around = rects.iter().copied().reduce(union).expect("many");
        *rects = vec![around];
    }
    while rects.len() > MOST_RECTS {
        let mut best = (f32::MAX, 0, 1);
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let waste = area(union(rects[i], rects[j])) - area(rects[i]) - area(rects[j]);
                if waste < best.0 {
                    best = (waste, i, j);
                }
            }
        }
        let other = rects.swap_remove(best.2);
        rects[best.1] = union(rects[best.1], other);
        merge(rects);
    }
}

fn area(r: [f32; 4]) -> f32 {
    r[2] * r[3]
}

/// Where a plain box, or the clip on it, only moved its edges: the parts
/// near the edges that moved. The rest of the box looks as it did, since a
/// solid fill, a border, a corner and a shadow depend on no edge further
/// away than they reach. `None` where that doesn't hold.
fn moved_edges(a: &Prim, sa: &Scene, b: &Prim, sb: &Scene) -> Option<Vec<[f32; 4]>> {
    let (Prim::Quad(p), Prim::Quad(q)) = (a, b) else { return None };
    let clip = match (p.clip, q.clip) {
        (None, None) => None,
        // (A clip around either has corners of its own to look at.)
        (Some(x), Some(y)) if x.outer == 0 && Clip { rect: y.rect, shape: y.shape, ..x } == y => Some((x, y)),
        _ => return None,
    };
    if !same(&Prim::Quad(Quad { rect: q.rect, clip: q.clip, ..*p }), sa, b, sb) || q.backdrop.is_some_and(|fx| !fx.is_identity()) {
        return None;
    }
    // Both frames' bounds, so nothing outside a clip counts.
    let within = [bounds(a, sa)?, bounds(b, sb)?];
    let within = match within {
        [x, y] if area(x) <= 0.0 => y,
        [x, y] if area(y) <= 0.0 => x,
        [x, y] => union(x, y),
    };
    let mut out = Vec::new();
    if p.rect != q.rect {
        // These run over the whole box, from its edges.
        if q.gradient.is_some() || q.border_gradient.is_some() || q.grain > 0.0 {
            return None;
        }
        let border = q.border_widths.iter().copied().fold(if q.hairline { 1.0 } else { 0.0 }, f32::max);
        let shadow = sb.shadows[q.shadows.range()]
            .iter()
            .map(|s| s.offset[0].abs().max(s.offset[1].abs()) + s.spread.abs() + 4.0 * s.sigma)
            .fold(0.0, f32::max);
        strips(p.rect, q.rect, q.radii, q.squircle, border + shadow, q.outset(sb), q.xf, &mut out)?;
    }
    if let Some((x, y)) = clip
        && x.rect != y.rect
    {
        strips(x.rect, y.rect, y.radii, y.squircle, 0.0, 0.0, y.xf, &mut out)?;
    }
    Some(out.into_iter().filter_map(|rect| intersection(rect, within)).collect())
}

/// Add the parts of a box that change where its edges move from `a` to `b`:
/// along each edge that moved, from `outset` outside it to past the corners
/// and `inset` inside it. `None` if the box is too small to have a middle.
#[allow(clippy::too_many_arguments)]
fn strips(a: [f32; 4], b: [f32; 4], radii: [f32; 4], squircle: bool, inset: f32, outset: f32, xf: Affine, out: &mut Vec<[f32; 4]>) -> Option<()> {
    if xf.0[1] != 0.0 || xf.0[2] != 0.0 {
        return None;
    }
    let ends = |r: [f32; 4]| [r[0], r[1], r[0] + r[2], r[1] + r[3]];
    let (a, b) = (ends(a), ends(b));
    let radius = radii.into_iter().fold(0.0, f32::max);
    let deep = corner_reach(radius, [f32::MAX; 2], squircle) + inset + 2.0;
    let far = outset + 2.0;
    // The box both have, and where its middle starts on each side.
    let shared = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    let middle = [shared[0] + deep, shared[1] + deep, shared[2] - deep, shared[3] - deep];
    if middle[0] >= middle[2] || middle[1] >= middle[3] {
        return None;
    }
    let all = [a[0].min(b[0]) - far, a[1].min(b[1]) - far, a[2].max(b[2]) + far, a[3].max(b[3]) + far];
    let mut left = all;
    let mut add = |[x0, y0, x1, y1]: [f32; 4]| out.push(xf.bounds([x0, y0, x1 - x0, y1 - y0]));
    if a[1] != b[1] {
        add([left[0], left[1], left[2], middle[1]]);
        left[1] = middle[1];
    }
    if a[3] != b[3] {
        add([left[0], middle[3], left[2], left[3]]);
        left[3] = middle[3];
    }
    if a[0] != b[0] {
        add([left[0], left[1], middle[0], left[3]]);
    }
    if a[2] != b[2] {
        add([middle[2], left[1], left[2], left[3]]);
    }
    Some(())
}

fn intersection(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let (x0, y0) = (a[0].max(b[0]), a[1].max(b[1]));
    let (x1, y1) = ((a[0] + a[2]).min(b[0] + b[2]), (a[1] + a[3]).min(b[1] + b[3]));
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
}

/// Where `prim` can paint: its box grown by what reaches past it
/// (antialiasing, shadows, glyphs past their line), as layers bound
/// themselves.
fn bounds(prim: &Prim, scene: &Scene) -> Option<[f32; 4]> {
    prim_bounds(prim, scene)
}

/// Whether two primitives draw the same pixels: equal, with what they
/// take from the scene's arenas compared by content (an insertion before
/// them moves their spans without changing them).
fn same(a: &Prim, sa: &Scene, b: &Prim, sb: &Scene) -> bool {
    if let (Some(x), Some(y)) = (a.clip(), b.clip())
        && (x.outer > 0 || y.outer > 0)
    {
        if !same_clip(x, sa, y, sb) {
            return false;
        }
        if x.outer != y.outer {
            let mut b = b.clone();
            if let Some(clip) = b.clip_mut() {
                *clip = Some(x);
            }
            return same_in_clip(a, sa, &b, sb);
        }
    }
    same_in_clip(a, sa, b, sb)
}

/// [`same`], for two with one clip.
fn same_in_clip(a: &Prim, sa: &Scene, b: &Prim, sb: &Scene) -> bool {
    fn slice<T>(arena: &[T], span: Span) -> &[T] {
        arena.get(span.start as usize..(span.start + span.len) as usize).unwrap_or(&[])
    }
    fn gradient(g: &Option<GradientRef>, scene: &Scene) -> Option<(GradientRef, Vec<crate::scene::Stop>)> {
        g.map(|g| (GradientRef { stops: Span::default(), ..g }, slice(&scene.stops, g.stops).to_vec()))
    }
    match (a, b) {
        (Prim::Quad(x), Prim::Quad(y)) => {
            let bare = |q: &crate::scene::Quad| crate::scene::Quad {
                shadows: Span::default(),
                gradient: q.gradient.map(|g| GradientRef { stops: Span::default(), ..g }),
                border_gradient: q.border_gradient.map(|g| GradientRef { stops: Span::default(), ..g }),
                ..*q
            };
            bare(x) == bare(y)
                && slice(&sa.shadows, x.shadows) == slice(&sb.shadows, y.shadows)
                && gradient(&x.gradient, sa) == gradient(&y.gradient, sb)
                && gradient(&x.border_gradient, sa) == gradient(&y.border_gradient, sb)
        }
        (Prim::Text(x), Prim::Text(y)) => {
            let bare = |t: &crate::scene::Text| crate::scene::Text { inks: Span::default(), ..t.clone() };
            bare(x) == bare(y) && slice(&sa.inks, x.inks) == slice(&sb.inks, y.inks)
        }
        _ => a == b,
    }
}

/// Whether two clips, and every clip around each, are the same.
fn same_clip(mut a: Clip, sa: &Scene, mut b: Clip, sb: &Scene) -> bool {
    let outer = |clip: Clip, scene: &Scene| clip.outer.checked_sub(1).and_then(|at| scene.clips.get(at as usize)).copied();
    loop {
        if (Clip { outer: 0, ..a }) != (Clip { outer: 0, ..b }) {
            return false;
        }
        match (outer(a, sa), outer(b, sb)) {
            (Some(x), Some(y)) => (a, b) = (x, y),
            (x, y) => return x.is_none() && y.is_none(),
        }
    }
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
}

fn contains(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && a[0] + a[2] >= b[0] + b[2] && a[1] + a[3] >= b[1] + b[3]
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = (a[0] + a[2]).max(b[0] + b[2]);
    let y1 = (a[1] + a[3]).max(b[1] + b[3]);
    [x0, y0, x1 - x0, y1 - y0]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rect grown over a backdrop can still fail `contains` it by an
    /// ulp of rounding: that is not growth, and growing ends.
    #[test]
    fn growing_over_a_backdrop_ends_when_rounding_leaves_it_an_ulp_short() {
        let rect = [888.316_35, 415.422_88, 250.543_46, 123.280_64];
        let own = [670.167_54, 888.832_5, 92.295_64, 51.923_534];
        let around = union(rect, own);
        assert!(!contains(around, own), "the case: rounding leaves the union short of what it took in");
        let sees = [0.0, 0.0, 2000.0, 2000.0];
        let mut rects = vec![rect];
        assert!(grow(&mut rects, &[(own, sees)]), "it ends");
        assert_eq!(rects, vec![around]);
    }

    /// More changed primitives than are worth working out: drawn whole.
    #[test]
    fn a_frame_where_most_things_changed_is_drawn_whole() {
        let scene = |color: f32, n: usize| Scene {
            prims: (0..n).map(|i| Prim::Quad(crate::scene::Quad::new([(i % 40) as f32 * 12.0, (i / 40) as f32 * 12.0, 4.0, 4.0], [color, 0.0, 0.0, 1.0]))).collect(),
            ..Scene::default()
        };
        assert_eq!(damage(&scene(0.2, MOST_CHANGED + 8), &scene(0.8, MOST_CHANGED + 8)), Damage::All);
        assert!(matches!(damage(&scene(0.2, 8), &scene(0.8, 8)), Damage::Rects(_)));
    }

    /// Past the rounds a frame may take, it is drawn whole.
    #[test]
    fn growing_that_goes_on_too_long_draws_the_whole_frame() {
        // A chain of backdrops each seeing the next, last first: one more
        // taken in each round.
        let backdrops: Vec<_> = (0..MOST_ROUNDS + 4)
            .rev()
            .map(|i| {
                let own = [i as f32 * 20.0, 0.0, 10.0, 10.0];
                (own, [own[0] - 15.0, -5.0, 40.0, 20.0])
            })
            .collect();
        let mut rects = vec![[0.0, 0.0, 5.0, 5.0]];
        assert!(!grow(&mut rects, &backdrops));
        let mut short = vec![[0.0, 0.0, 5.0, 5.0]];
        assert!(grow(&mut short, &backdrops[backdrops.len() - 4..]));
    }
}
