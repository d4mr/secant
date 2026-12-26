//! Fingers on a phone, played back headless: a sheet over a list that share
//! one pull, rows that swipe, and a card that opens into its page and is
//! turned around halfway. Each scene is written as one strip of frames.
//!
//!   cargo run --example touch -- --out out/touch
//!
//! The numbers under each frame are what the finger and the runtime did;
//! `builds` stays where it was, because no view runs for any of it.

use secant::gpu::{Headless, Image};
use secant::prelude::*;

const W: f32 = 390.0;
const H: f32 = 780.0;
const DT: f64 = 1.0 / 120.0;

struct Tab {
    title: &'static str,
    site: &'static str,
    color: (u8, u8, u8),
}

const TABS: [Tab; 12] = [
    Tab { title: "Lighthouse", site: "en.wikipedia.org", color: (92, 126, 168) },
    Tab { title: "How to repair a bicycle chain", site: "ifixit.com", color: (72, 138, 104) },
    Tab { title: "Overnight oats, five ways", site: "seriouseats.com", color: (201, 129, 63) },
    Tab { title: "Night trains in Europe", site: "seat61.com", color: (84, 92, 158) },
    Tab { title: "The Rust Programming Language", site: "doc.rust-lang.org", color: (176, 92, 66) },
    Tab { title: "Weather for the weekend", site: "yr.no", color: (62, 143, 176) },
    Tab { title: "Secondhand cameras", site: "keh.com", color: (120, 100, 92) },
    Tab { title: "Learn to juggle", site: "wikihow.com", color: (150, 84, 140) },
    Tab { title: "Botanical garden opening hours", site: "kew.org", color: (88, 146, 78) },
    Tab { title: "Piano practice plan", site: "musicnotes.com", color: (70, 80, 96) },
    Tab { title: "Repotting a monstera", site: "rhs.org.uk", color: (66, 150, 120) },
    Tab { title: "Moon phases", site: "timeanddate.com", color: (108, 104, 170) },
];

const FULL: f32 = 70.0;
const HALF: f32 = 430.0;
const OPEN: f32 = -150.0;

fn article(at: usize) -> El {
    let Tab { title, site, color: (r, g, b) } = &TABS[at];
    column()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .child(el().fill_width().height(230.0).fill(Paint::rgb8(*r, *g, *b)))
        .child(
            column()
                .padding(22.0)
                .gap(12.0)
                .child(text(*site).font_size(13.0).ink(Ink::Quiet))
                .child(text(*title).font_size(28.0).weight(700.0))
                .children((0..22).map(|i| el().key(i).height(11.0).width(if i % 4 == 3 { 210.0 } else { 346.0 }).radius(5.5).fill(Tok::Sunken))),
        )
}

fn icon((r, g, b): (u8, u8, u8), size: f32) -> El {
    el().size(size, size).radius(size * 0.28).squircle().fill(Paint::rgb8(r, g, b))
}

/// One tab in the sheet: swiped left it shows what else it does.
fn tab_row(cx: &mut Cx, i: usize) -> El {
    let x = cx.live("x", 0.0);
    let tab = &TABS[i];
    // Both fill what the row uncovers, each its half; pulled further than
    // they need, the last one takes it all: that is what lifting does then.
    let uncovered = move |x: f32| -x.min(0.0);
    let last = move |x: f32| uncovered(x) * (0.5 + 0.5 * ((uncovered(x) - 200.0) / 70.0).clamp(0.0, 1.0));
    let action = |name: &'static str, color, wide: Driver| {
        row()
            .key(name)
            .left(0.0)
            .top(0.0)
            .width(W)
            .height(62.0)
            .align(Align::Center)
            .fill(color)
            .bind(Prop::X, wide.with(|wide| W - wide))
            .child(row().width(75.0).justify(Justify::Center).child(text(name).font_size(14.0).weight(600.0).ink(Paint::white(1.0))))
    };
    stack()
        .key(i)
        .fill_width()
        .height(62.0)
        .clip()
        .child(action("Pin", Paint::rgb8(110, 116, 132), x.with(uncovered)))
        .child(action("Close", Paint::rgb8(214, 69, 65), x.with(last)))
        .child(
            row()
                .key("row")
                .fill_width()
                .fill_height()
                .padding_xy(20.0, 0.0)
                .gap(14.0)
                .align(Align::Center)
                .fill(Tok::Raised)
                .label(tab.title)
                .bind(Prop::X, x)
                .gesture(Gesture::drag(x, PanAxis::Horizontal).snap([0.0, OPEN]).snap_dragged(-W).group("tabs"))
                .child(icon(tab.color, 34.0))
                .child(
                    column()
                        .gap(3.0)
                        .child(text(tab.title).font_size(15.5).weight(560.0))
                        .child(text(tab.site).font_size(12.5).ink(Ink::Quiet)),
                ),
        )
}

/// The page, and the tabs in a sheet over it.
fn sheet_scene(cx: &mut Cx) -> El {
    let y = cx.live("y", HALF);
    let rows: Vec<El> = (0..TABS.len()).map(|i| cx.scope(format!("tab-{i}"), |cx| tab_row(cx, i))).collect();
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        // The page steps back as the sheet comes up.
        .child(el().inset(0.0).clip().child(article(0)).bind(Prop::Scale, y.map([H, FULL], [1.0, 0.94])).bind(Prop::Radius, y.map([H, HALF], [0.0, 26.0])))
        .child(el().inset(0.0).fill(Paint::black(1.0)).bind(Prop::Opacity, y.map([H, FULL], [0.0, 0.45])))
        .child(
            column()
                .key("sheet")
                .fill_width()
                .height(H + 60.0)
                .radius(26.0)
                .squircle()
                .clip()
                .fill(Tok::Raised)
                .bind(Prop::Y, y)
                .gesture(Gesture::drag(y, PanAxis::Vertical).snap([FULL, HALF, H]).over_scroll(ScrollEdge::Before))
                .child(row().fill_width().height(22.0).align(Align::Center).justify(Justify::Center).child(el().size(38.0, 5.0).radius(2.5).fill(Tok::Border)))
                .child(row().padding_xy(20.0, 0.0).height(44.0).align(Align::Center).child(text("Tabs").font_size(22.0).weight(700.0)))
                .child(column().label("tabs").fill_width().height(H - FULL - 66.0).scroll().children(rows)),
        )
}

/// Tabs as cards; one opens into its page.
fn cards_scene(cx: &mut Cx) -> El {
    let open = cx.live("open", 0.0);
    let card = |i: usize| {
        let tab = &TABS[i];
        let el = column()
            .key(i)
            .size(167.0, 210.0)
            .radius(20.0)
            .squircle()
            .clip()
            .fill(Tok::Raised)
            .label(tab.title)
            .on_press(move |act| open.animate_to(act, 1.0))
            .child(el().fill_width().height(98.0).fill(Paint::rgb8(tab.color.0, tab.color.1, tab.color.2)))
            .child(
                column().fill_width().padding(13.0).gap(5.0).child(text(tab.site).font_size(11.5).ink(Ink::Quiet)).child(text(tab.title).fill_width().truncate().font_size(14.5).weight(640.0)),
            );
        if i == 3 { el.hero("page") } else { el }
    };
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Sunken)
        .child(
            column()
                .inset(0.0)
                .padding_xy(20.0, 60.0)
                .gap(16.0)
                .bind(Prop::Scale, open.map([0.0, 1.0], [1.0, 0.92]))
                .bind(Prop::Opacity, open.map([0.2, 1.0], [1.0, 0.0]))
                .children((0..3).map(|r| row().key(format!("cards {r}")).gap(16.0).child(card(r * 2)).child(card(r * 2 + 1)))),
        )
        .child(
            el().key("page")
                .fill_width()
                .fill_height()
                .clip()
                .fill(Tok::Raised)
                .shadow(Shadow::drop(12.0, 40.0))
                .hero_to("page", open)
                .gesture(Gesture::drag(open, PanAxis::Vertical).over(-520.0).snap([0.0, 1.0]))
                .child(article(3)),
        )
}

/// A finger and the frames it is played into.
struct Player {
    ui: Ui,
    now: f64,
    at: (f32, f32),
    down: bool,
    gpu: Headless,
    strip: Vec<Image>,
}

impl Player {
    fn new(theme: Appearance, root: fn(&mut Cx) -> El) -> Result<Player, String> {
        let mut ui = Ui::new(ThemeSpec { seed: Seed::new(if theme == Appearance::Dark { 0.2 } else { 0.96 }, 0.25, 255.0), appearance: theme }, root);
        for _ in 0..3 {
            ui.frame(W, H, DT as f32);
        }
        for problem in ui.diagnostics() {
            eprintln!("diagnostic: {problem}");
        }
        Ok(Player { ui, now: 1.0, at: (0.0, 0.0), down: false, gpu: Headless::new()?, strip: Vec::new() })
    }

    fn send(&mut self, phase: TouchPhase) {
        self.ui.input(Input::Touch(Touch::new(1, phase, self.at.0, self.at.1, self.now)));
    }

    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / DT).round() as usize {
            self.now += DT;
            self.ui.frame(W, H, DT as f32);
        }
    }

    fn touch(&mut self, x: f32, y: f32) {
        self.at = (x, y);
        self.down = true;
        self.send(TouchPhase::Began);
    }

    /// Move by (dx, dy), slow at both ends or at a steady speed.
    fn drag(&mut self, dx: f32, dy: f32, seconds: f64) {
        let from = self.at;
        let n = (seconds / DT).round() as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            self.at = (from.0 + dx * t, from.1 + dy * t);
            self.now += DT;
            self.send(TouchPhase::Moved);
            self.ui.frame(W, H, DT as f32);
        }
    }

    fn lift(&mut self) {
        self.down = false;
        self.send(TouchPhase::Ended);
    }

    /// Keep this frame, with the finger drawn on it.
    fn keep(&mut self, says: &str) -> Result<(), String> {
        let mut image = self.gpu.render(self.ui.scene(), W, H, 2.0)?;
        if self.down {
            let (cx, cy) = (self.at.0 * 2.0, self.at.1 * 2.0);
            for y in 0..image.height {
                for x in 0..image.width {
                    let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                    let a = 0.55 * (45.0 - d).clamp(0.0, 1.0) + 0.45 * (1.0 - (d - 44.0).abs() / 2.0).clamp(0.0, 1.0);
                    let i = ((y * image.width + x) * 4) as usize;
                    for (c, v) in image.rgba[i..i + 3].iter_mut().zip([255.0, 80.0, 60.0]) {
                        *c = (*c as f32 * (1.0 - a) + v * a) as u8;
                    }
                }
            }
        }
        println!("  {says:<44} builds {}", self.ui.stats().builds);
        self.strip.push(image);
        Ok(())
    }

    /// Side by side in one picture.
    fn write(&self, path: &str) -> Result<(), String> {
        let gap = 32;
        let (w, h) = (self.strip[0].width, self.strip[0].height);
        let width = self.strip.len() as u32 * (w + gap) + gap;
        let mut out = Image { width, height: h + 2 * gap, rgba: [128, 128, 132, 255].repeat((width * (h + 2 * gap)) as usize) };
        for (n, image) in self.strip.iter().enumerate() {
            for y in 0..h {
                let from = (y * w * 4) as usize;
                let to = (((y + gap) * width + gap + n as u32 * (w + gap)) * 4) as usize;
                out.rgba[to..to + (w * 4) as usize].copy_from_slice(&image.rgba[from..from + (w * 4) as usize]);
            }
        }
        out.write_png(path)
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let out = value("--out").unwrap_or_else(|| "out/touch".into());
    let theme = if value("--theme").as_deref() == Some("dark") { Appearance::Dark } else { Appearance::Light };
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;

    println!("one pull, from the sheet to its list and back");
    let mut p = Player::new(theme, sheet_scene)?;
    p.touch(200.0, 640.0);
    p.keep("the finger lands on the list")?;
    p.drag(0.0, -180.0, 0.25);
    p.keep("the sheet comes up with it")?;
    p.drag(0.0, -360.0, 0.4);
    p.keep("the sheet is up, and the list scrolls")?;
    p.drag(0.0, 260.0, 0.4);
    p.keep("back: the list first, then the sheet")?;
    p.drag(0.0, 100.0, 0.05);
    p.lift();
    p.wait(0.07);
    p.keep("thrown down")?;
    p.wait(1.0);
    p.keep("at rest")?;
    p.write(&format!("{out}/sheet.png"))?;

    println!("a row that swipes");
    let mut p = Player::new(theme, sheet_scene)?;
    p.touch(330.0, 590.0);
    p.drag(-90.0, 8.0, 0.2);
    p.keep("sideways it is the row's finger")?;
    p.drag(-40.0, 0.0, 0.04);
    p.lift();
    p.wait(0.6);
    p.keep("a flick opens it")?;
    p.touch(330.0, 650.0);
    p.drag(-120.0, 0.0, 0.2);
    p.keep("another one closes the first")?;
    p.drag(-190.0, 0.0, 0.3);
    p.keep("further than its actions")?;
    p.wait(0.1);
    p.lift();
    p.wait(0.8);
    p.keep("dragged across, it goes across")?;
    p.write(&format!("{out}/swipe.png"))?;

    println!("a card that opens into its page");
    let mut p = Player::new(theme, cards_scene)?;
    p.keep("cards")?;
    p.touch(290.0, 400.0);
    p.wait(0.03);
    p.lift();
    p.wait(0.09);
    p.keep("tapped: on its way")?;
    p.wait(0.8);
    p.keep("open")?;
    p.touch(200.0, 260.0);
    p.drag(0.0, 200.0, 0.3);
    p.keep("a finger takes it back")?;
    p.drag(0.0, 160.0, 0.3);
    p.keep("further")?;
    p.drag(0.0, -60.0, 0.08);
    p.lift();
    p.wait(0.06);
    p.keep("changes its mind")?;
    p.wait(1.0);
    p.keep("open again")?;
    p.write(&format!("{out}/hero.png"))?;
    Ok(())
}
