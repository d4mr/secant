//! The inspector, for development: which element is under the pointer (its
//! path, size, padding, colors and state), what recent frames cost, and,
//! with hot reload, why the source does not compile.
//!
//! Command-Shift-I turns it on and off, or two fingers held still. While it
//! is on the pointer still works the app; fingers do not, they inspect.
//!
//! What it shows is a `Ui` of its own whose scene goes over this one's, so
//! the app's tree is the same with it and without it.

use std::collections::VecDeque;

use super::{Node, Painted, Ui};
use crate::color::Oklch;
use crate::input::{Input, Key, Modifiers, Touch, TouchPhase};
use crate::prelude::*;
use crate::store::slot_id;
use crate::theme::Resolved;

/// Frames the strip shows.
const FRAMES: usize = 120;
/// Two fingers this still for this long turn it on or off.
const HOLD: f64 = 0.6;
const STILL: f32 = 12.0;
/// A 120 Hz frame, and the strip's height for it.
const BUDGET_MS: f32 = 1000.0 / 120.0;
const BUDGET_H: f32 = 20.0;
const STRIP_H: f32 = 40.0;
const MARGIN: f32 = 12.0;
const PANEL_W: f32 = 300.0;

/// The inspector's part of a `Ui`.
#[derive(Default)]
pub(super) struct Dev {
    on: bool,
    /// Draws the overlay. It has none itself.
    overlay: Option<Box<Ui>>,
    is_overlay: bool,
    /// Milliseconds of each recent frame: views, layout, paint.
    frames: VecDeque<[f32; 3]>,
    /// Fingers down: id, where it began.
    fingers: Vec<(u64, [f32; 2])>,
    /// When the second finger landed, until they move or it is used.
    held_since: Option<f64>,
    /// The finger that inspects.
    finger: Option<[f32; 2]>,
}

/// What the overlay shows.
#[derive(Clone, Default, PartialEq)]
struct Shown {
    size: (f32, f32),
    problem: Option<String>,
    element: Option<Element>,
    frames: Vec<[f32; 3]>,
}

#[derive(Clone, Default, PartialEq)]
struct Element {
    rect: [f32; 4],
    padding: [f32; 4],
    name: String,
    around: String,
    rows: Vec<(&'static str, String, Option<Oklch>)>,
}

impl Ui {
    /// Turn the inspector on or off, as Command-Shift-I does.
    pub fn set_inspecting(&mut self, on: bool) {
        if self.dev.on != on {
            self.dev.on = on;
            self.dev.finger = None;
            self.repaint = true;
            // The app will not hear how these end.
            for id in self.dev.fingers.iter().map(|finger| finger.0).collect::<Vec<_>>() {
                self.touch(Touch::new(id, TouchPhase::Cancelled, 0.0, 0.0, 0.0));
            }
        }
    }

    /// Whether the inspector is on.
    pub fn inspecting(&self) -> bool {
        self.dev.on
    }

    /// Whether this one draws the overlay of another.
    #[cfg(all(unix, feature = "hot-reload"))]
    pub(crate) fn is_overlay(&self) -> bool {
        self.dev.is_overlay
    }

    /// See an input before the app does. True when it is the inspector's.
    pub(super) fn dev_input(&mut self, input: &Input) -> bool {
        match input {
            Input::Key(press) if press.is(Key::Char('i'), Modifiers::CMD | Modifiers::SHIFT) && !press.repeat => {
                self.set_inspecting(!self.dev.on);
                true
            }
            Input::Touch(touch) => self.dev_touch(touch),
            _ => false,
        }
    }

    fn dev_touch(&mut self, touch: &Touch) -> bool {
        let at = [touch.x, touch.y];
        let dev = &mut self.dev;
        match touch.phase {
            TouchPhase::Began => {
                dev.fingers.retain(|finger| finger.0 != touch.id);
                dev.fingers.push((touch.id, at));
                dev.held_since = (dev.fingers.len() == 2).then_some(self.time);
            }
            TouchPhase::Moved => {
                let from = dev.fingers.iter().find(|finger| finger.0 == touch.id).map(|finger| finger.1);
                if from.is_some_and(|from| (at[0] - from[0]).hypot(at[1] - from[1]) > STILL) {
                    dev.held_since = None;
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                dev.fingers.retain(|finger| finger.0 != touch.id);
                dev.held_since = None;
            }
        }
        if !self.dev.on {
            return false;
        }
        if self.dev.fingers.len() == 1 {
            self.dev.finger = Some(at);
        }
        self.repaint = true;
        true
    }

    /// Draw the overlay over the frame just made.
    pub(super) fn dev_frame(&mut self) {
        if self.dev.is_overlay {
            return;
        }
        if let Some(since) = self.dev.held_since {
            // Nothing else may be moving: ask for the frames until then.
            self.animating = true;
            if self.time - since >= HOLD {
                self.dev.held_since = None;
                self.set_inspecting(!self.dev.on);
            }
        }
        let ms = |time: std::time::Duration| time.as_secs_f32() * 1e3;
        self.dev.frames.push_back([ms(self.times.view), ms(self.times.layout), ms(self.times.paint + self.times.handlers)]);
        if self.dev.frames.len() > FRAMES {
            self.dev.frames.pop_front();
        }
        #[cfg(all(unix, feature = "hot-reload"))]
        let problem = self.store.hot_problem();
        #[cfg(not(all(unix, feature = "hot-reload")))]
        let problem = None;
        if !self.dev.on && problem.is_none() {
            // The scene was compared with the last one, overlay and all, so
            // taking it away has been noticed.
            self.dev.overlay = None;
            return;
        }
        let shown = Shown {
            size: self.size,
            problem,
            element: self.dev.on.then(|| self.inspected()).flatten(),
            frames: if self.dev.on { self.dev.frames.iter().copied().collect() } else { Vec::new() },
        };
        let overlay = self.dev.overlay.get_or_insert_with(|| {
            let theme = ThemeSpec { seed: Seed::new(0.2, 0.02, 270.0), appearance: Appearance::Dark };
            let mut ui = Ui::new(theme, overlay);
            ui.dev.is_overlay = true;
            Box::new(ui)
        });
        if *overlay.read::<Shown>() != shown {
            overlay.provide(shown);
        }
        overlay.store.pixel_scale = self.store.pixel_scale;
        let [top, right, bottom, left] = self.store.device.safe_area;
        overlay.set_safe_area([top, right, bottom.max(self.store.device.keyboard), left]);
        self.scene.append(overlay.frame(self.size.0, self.size.1, 0.0));
        self.changed = true;
    }

    fn inspected(&self) -> Option<Element> {
        let (x, y) = self.dev.finger.map(|[x, y]| (x, y)).or(self.pointer)?;
        let index = self.hit(x, y, |node, _| !node.ghost)?;
        Some(self.describe(&self.nodes[index], &self.painted[index]))
    }

    fn describe(&self, node: &Node, painted: &Painted) -> Element {
        let mut rows: Vec<(&'static str, String, Option<Oklch>)> = Vec::new();
        let mut row = |name, value: String| rows.push((name, value, None));
        let rect = painted.on_screen();
        row("size", format!("{} × {}  at {}, {}", num(rect[2]), num(rect[3]), num(rect[0]), num(rect[1])));
        if node.padding != [0.0; 4] {
            row("padding", node.padding.map(num).join(" "));
        }
        if node.look.radii != [0.0; 4] {
            let [a, rest @ ..] = node.look.radii;
            row("radius", if rest == [a; 3] { num(a) } else { node.look.radii.map(num).join(" ") });
        }
        if let Some(text) = &node.text {
            let mut content: String = text.content.chars().take(40).collect();
            if content.len() < text.content.len() {
                content.push('…');
            }
            row("text", format!("“{content}”"));
            row("font", format!("{} pt, weight {}", num(text.style.size), num(text.style.weight)));
        }
        if painted.opacity < 1.0 {
            row("opacity", num(painted.opacity));
        }
        let mut is: Vec<&str> = Vec::new();
        let here = |path: &Option<String>| path.as_deref() == Some(node.path.as_str());
        for (yes, word) in [
            (self.hovered.iter().any(|(path, _)| *path == node.path), "hovered"),
            (here(&self.pressed), "pressed"),
            (here(&self.focused), "focused"),
            (node.on_press.is_some() || node.on_press_down.is_some(), "pressable"),
            (node.focusable, "focusable"),
            (node.disabled, "disabled"),
            (node.selected == Some(true), "selected"),
            (node.expanded == Some(true), "expanded"),
            (node.scroll.is_some(), "scrolls"),
            (node.clip, "clips"),
            (node.cut, "cut"),
            (node.kept, "kept"),
        ] {
            if yes {
                is.push(word);
            }
        }
        if !is.is_empty() {
            row("is", is.join(", "));
        }
        if let Some(role) = node.role {
            row("role", role.name().to_string());
        }
        if let Some(label) = &node.label {
            row("label", label.clone());
        }
        let mut color = |name, color: Resolved| {
            let alpha = if color.alpha < 1.0 { format!("  {} %", num(color.alpha * 100.0)) } else { String::new() };
            rows.push((name, format!("{}{alpha}", color.hex()), Some(color.color)));
        };
        if painted.fill.alpha > 0.0 {
            color("fill", painted.fill);
        }
        if let Some(ink) = painted.ink {
            color("ink", ink);
        }
        // The states of the view that built it. Its components' are told
        // apart by name only, as an element does not know which built it:
        // those the path mentions come first.
        let mut states: Vec<_> = self.store.state_paths().into_iter().filter_map(|(path, ty)| Some((own_state(&node.scope, &path)?.to_string(), path, ty))).collect();
        states.sort_by_key(|(name, ..)| {
            let components = name.split('/').filter(|part| part.starts_with('<'));
            components.filter(|part| !node.path.split('/').any(|key| key == &part[1..part.len() - 1])).count()
        });
        for (name, path, ty) in states.into_iter().take(6) {
            rows.push(("state", format!("{name} = {}", self.state_text(&path, ty)), None));
        }
        let (around, name) = node.path.rsplit_once('/').unwrap_or(("", &node.path));
        Element { rect, padding: node.padding, name: name.to_string(), around: around.to_string(), rows }
    }

    /// A state's value where it is a plain one, else its type.
    fn state_text(&self, path: &str, ty: &str) -> String {
        let id = slot_id(path);
        macro_rules! plain {
            ($($t:ty),*) => {$(
                if let Some(value) = self.store.get_ref::<$t>(id) {
                    return format!("{value:?}");
                }
            )*};
        }
        plain!(bool, i32, u32, usize, u64, i64, u8, f32, f64, String, &'static str, Option<usize>, Option<u64>, Option<String>);
        short_type(ty)
    }
}

/// `alloc::vec::Vec<app::Tab>` as `Vec<Tab>`.
fn short_type(name: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in name.chars() {
        match c {
            ':' => word.clear(),
            c if c.is_alphanumeric() || c == '_' => word.push(c),
            c => {
                out.push_str(&word);
                word.clear();
                out.push(c);
            }
        }
    }
    out + &word
}

/// What the state at `path` is called in the view at `scope`: with the names
/// of the components it is in, and nothing when another view declared it.
fn own_state<'a>(scope: &str, path: &'a str) -> Option<&'a str> {
    let name = if scope.is_empty() { path } else { path.strip_prefix(scope)?.strip_prefix('/')? };
    let (components, _) = name.rsplit_once('/').unwrap_or(("", name));
    components.split('/').all(|part| part.is_empty() || part.starts_with('<')).then_some(name)
}

fn num(v: f32) -> String {
    let v = (v * 10.0).round() / 10.0;
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

fn raw(l: f32, c: f32, h: f32, alpha: f32) -> Paint {
    Paint::Raw(Oklch::new(l, c, h), alpha)
}

const INK: Paint = Paint::Raw(Oklch::new(0.95, 0.0, 0.0), 1.0);
const DIM: Paint = Paint::Raw(Oklch::new(0.70, 0.01, 270.0), 1.0);

fn mono(content: impl Into<String>, ink: Paint) -> El {
    text(content.into()).font(Font::Mono).font_size(11.0).ink(ink)
}

fn panel() -> El {
    column().radius(8.0).fill(raw(0.17, 0.008, 270.0, 1.0)).border(1.0, raw(1.0, 0.0, 0.0, 0.12))
}

fn overlay(cx: &mut Cx) -> El {
    let shown = cx.read::<Shown>();
    let (w, h) = shown.size;
    let [top, right, bottom, left] = cx.safe_area().map(|inset| inset + MARGIN);
    let mut layers = stack().fill_width().fill_height().pass_through();
    if let Some(element) = &shown.element {
        layers = layers.children(outline(element));
        // On the other side from the element.
        let [x, y, ew, eh] = element.rect;
        let width = PANEL_W.min(w - left - right);
        let left = if x + ew / 2.0 > w / 2.0 { left } else { w - width - right };
        let card = details(element).width(width).left(left);
        layers = layers.child(if y + eh / 2.0 > h / 2.0 { card.top(top) } else { card.bottom(bottom) });
    }
    if !shown.frames.is_empty() {
        let strip = strip(&shown.frames);
        let low = shown.element.as_ref().is_some_and(|e| e.rect[1] + e.rect[3] / 2.0 > h / 2.0) || shown.element.is_none();
        let left = (w - FRAMES as f32 * 2.0 - 16.0) / 2.0;
        layers = layers.child(if low { strip.left(left).bottom(bottom) } else { strip.left(left).top(top) });
    }
    if let Some(problem) = &shown.problem {
        layers = layers.child(trouble(problem, w - left - right).left(left).bottom(bottom));
    }
    layers
}

/// The element's box, and its padding shaded inside it.
fn outline(element: &Element) -> Vec<El> {
    let [x, y, w, h] = element.rect;
    let [left, top, right, bottom] = element.padding;
    let shade = raw(0.78, 0.17, 150.0, 0.28);
    let strip = |x: f32, y: f32, w: f32, h: f32| el().size(w.max(0.0), h.max(0.0)).left(x).top(y).fill(shade);
    let mut parts = vec![el().size(w, h).left(x).top(y).fill(raw(0.70, 0.15, 250.0, 0.12)).border(1.0, raw(0.72, 0.17, 250.0, 1.0))];
    let inner = h - top - bottom;
    for (size, part) in [
        (top, strip(x, y, w, top)),
        (bottom, strip(x, y + h - bottom, w, bottom)),
        (left, strip(x, y + top, left, inner)),
        (right, strip(x + w - right, y + top, right, inner)),
    ] {
        if size > 0.0 {
            parts.push(part);
        }
    }
    parts
}

fn details(element: &Element) -> El {
    let rows = element.rows.iter().enumerate().map(|(i, (name, value, color))| {
        let swatch = color.map(|color| el().size(10.0, 10.0).radius(3.0).fill(Paint::Raw(color, 1.0)).border(1.0, raw(1.0, 0.0, 0.0, 0.25)));
        row()
            .key(i)
            .gap(8.0)
            // A long value wraps, and its name stays with the first line.
            .align(if color.is_some() { Align::Center } else { Align::Start })
            .child(mono(*name, DIM).width(52.0))
            .children(swatch)
            .child(mono(value.clone(), INK).wrap().grow())
    });
    panel()
        .padding(10.0)
        .gap(4.0)
        .child(mono(element.around.clone(), DIM).wrap())
        .child(text(element.name.clone()).font(Font::Mono).font_size(13.0).weight(600.0).ink(INK).wrap())
        .child(el().height(2.0))
        .children(rows)
}

/// What each recent frame cost: views, then layout, then paint, against a
/// 120 Hz frame.
fn strip(frames: &[[f32; 3]]) -> El {
    let scale = BUDGET_H / BUDGET_MS;
    let mut bars = stack().size(FRAMES as f32 * 2.0, STRIP_H).clip();
    let missing = FRAMES - frames.len().min(FRAMES);
    for (i, frame) in frames.iter().enumerate() {
        let mut y = STRIP_H;
        for (cost, color) in frame.iter().zip([raw(0.72, 0.15, 250.0, 1.0), raw(0.80, 0.15, 85.0, 1.0), raw(0.78, 0.16, 150.0, 1.0)]) {
            let height = (cost * scale).min(y);
            y -= height;
            if height >= 0.1 {
                bars = bars.child(el().size(1.5, height).left((missing + i) as f32 * 2.0).top(y).fill(color));
            }
        }
    }
    let mut totals: Vec<f32> = frames.iter().map(|frame| frame.iter().sum()).collect();
    totals.sort_by(f32::total_cmp);
    let at = |share: f32| totals[((totals.len() - 1) as f32 * share) as usize];
    let budget = el().size(FRAMES as f32 * 2.0, 1.0).left(0.0).top(STRIP_H - BUDGET_H).fill(raw(1.0, 0.0, 0.0, 0.25));
    panel()
        .padding(8.0)
        .gap(6.0)
        .child(bars.child(budget))
        .child(mono(format!("frame {:.1} ms, slowest 1 % {:.1}", at(0.5), at(0.99)), INK))
        .child(row().gap(10.0).children([("views", 250.0), ("layout", 85.0), ("paint", 150.0)].map(|(name, hue)| {
            row().gap(4.0).align(Align::Center).child(el().size(6.0, 6.0).radius(3.0).fill(raw(0.76, 0.16, hue, 1.0))).child(mono(name, DIM))
        })))
}

/// Why the last edit is not on screen.
fn trouble(problem: &str, w: f32) -> El {
    let (title, rest) = problem.split_once('\n').unwrap_or((problem, ""));
    let lines: Vec<&str> = rest.lines().collect();
    let more = lines.len().saturating_sub(16);
    panel()
        .max_width(w.min(720.0))
        .padding(12.0)
        .gap(6.0)
        .border(1.0, raw(0.65, 0.20, 25.0, 0.8))
        .child(text(title.to_string()).font(Font::Mono).font_size(12.0).weight(600.0).ink(raw(0.76, 0.16, 25.0, 1.0)).wrap())
        .child(column().children(lines.iter().take(16).map(|line| mono(if line.is_empty() { " " } else { *line }, INK).truncate())))
        .child(match more {
            0 => el(),
            more => mono(format!("{more} more lines in the terminal"), DIM),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> ThemeSpec {
        ThemeSpec { seed: Seed::new(0.3, 0.6, 265.0), appearance: Appearance::Dark }
    }

    fn app(cx: &mut Cx) -> El {
        let count = cx.state("count", || 3usize);
        count.get(cx);
        column().padding(20.0).child(el().key("box").size(100.0, 40.0).padding(6.0).fill(Tok::Accent).role(Role::Button).label("Go").on_press(|_| {}))
    }

    fn toggle(ui: &mut Ui) -> crate::Handled {
        ui.input(Input::Key(KeyPress::new(Key::Char('i'), Modifiers::CMD | Modifiers::SHIFT)))
    }

    fn words(ui: &mut Ui) -> Vec<String> {
        let overlay = ui.dev.overlay.as_ref().map(|overlay| overlay.tree_json());
        let nodes = overlay.map(|tree| tree["nodes"].as_array().cloned().unwrap_or_default()).unwrap_or_default();
        nodes.iter().filter_map(|node| node["text"].as_str().map(str::to_string)).collect()
    }

    #[test]
    fn it_says_what_is_under_the_pointer_and_leaves_the_tree_alone() {
        let mut ui = Ui::new(theme(), app);
        ui.frame(800.0, 600.0, 0.016);
        let (plain, before) = (ui.scene().prims.len(), ui.tree_json()["nodes"].clone());
        assert_eq!(toggle(&mut ui), crate::Handled::Yes);
        ui.input(Input::PointerMove { x: 50.0, y: 40.0 });
        ui.frame(800.0, 600.0, 0.016);
        let words = words(&mut ui);
        for word in ["box", "root", "100 × 40  at 20, 20", "6 6 6 6", "count = 3", "button", "Go"] {
            assert!(words.iter().any(|w| w == word), "no {word:?} in {words:?}");
        }
        assert!(ui.scene().prims.len() > plain, "the overlay is in the scene");
        assert_eq!(ui.tree_json()["nodes"].as_array().map(Vec::len), before.as_array().map(Vec::len));
        toggle(&mut ui);
        ui.frame(800.0, 600.0, 0.016);
        assert!(ui.changed(), "taking it away is a change");
        ui.frame(800.0, 600.0, 0.016);
        assert_eq!(ui.scene().prims.len(), plain);
    }

    #[test]
    fn two_fingers_held_still_turn_it_on_and_a_moving_pair_does_not() {
        let touch = |ui: &mut Ui, id, phase, x| ui.input(Input::Touch(Touch::new(id, phase, x, 40.0, 0.0)));
        let mut ui = Ui::new(theme(), app);
        ui.frame(400.0, 800.0, 0.016);
        for travel in [30.0, 2.0] {
            touch(&mut ui, 1, TouchPhase::Began, 100.0);
            touch(&mut ui, 2, TouchPhase::Began, 200.0);
            touch(&mut ui, 2, TouchPhase::Moved, 200.0 + travel);
            for _ in 0..60 {
                ui.frame(400.0, 800.0, 0.016);
            }
            assert_eq!(ui.inspecting(), travel < STILL);
            // Straight to the app's own: does it still hold this finger?
            let held = ui.touch(Touch::new(1, TouchPhase::Moved, 100.0, 40.0, 0.0));
            assert_eq!(held == crate::Handled::Yes, !ui.inspecting(), "the app's touch ends when the inspector takes it");
            touch(&mut ui, 1, TouchPhase::Ended, 100.0);
            touch(&mut ui, 2, TouchPhase::Ended, 200.0);
        }
        assert_eq!(touch(&mut ui, 3, TouchPhase::Began, 40.0), crate::Handled::Yes, "fingers inspect while it is on");
        ui.frame(400.0, 800.0, 0.016);
        assert!(ui.dev.finger.is_some());
    }

    #[test]
    fn a_state_is_its_own_views_or_one_of_its_components() {
        assert_eq!(own_state("", "count"), Some("count"));
        assert_eq!(own_state("", "<type>/weights"), Some("<type>/weights"));
        assert_eq!(own_state("card", "card/<a>/<b>/open"), Some("<a>/<b>/open"));
        assert_eq!(own_state("", "card/open"), None);
        assert_eq!(own_state("card", "cards/open"), None);
    }

    #[test]
    fn types_are_named_by_their_last_segment() {
        assert_eq!(short_type("alloc::vec::Vec<app::model::Tab>"), "Vec<Tab>");
        assert_eq!(short_type("(core::option::Option<u8>, app::X)"), "(Option<u8>, X)");
    }
}
