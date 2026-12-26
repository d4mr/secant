//! The demo app's Rust half: a list, a page of the host's own, type at
//! every size, and a field in a glass bar that rides the keyboard. The
//! Swift half is `App.swift`; `ios/run.sh` puts them together.
#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use secant::prelude::*;
use secant::text::Font;
use secant_kit::{FrostFallback, host_band};
use secant_kit::prelude::*;

/// What the demo shows. Shared with the host through commands.
#[derive(Clone, Debug, Default)]
struct Demo {
    screen: Screen,
    sent: Vec<String>,
    taps: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Screen {
    #[default]
    List,
    Page,
    Type,
    /// Several lines to write in, with their spelling checked.
    Notes,
    /// Fields the system fills in, and ones it types in from the right.
    Form,
    /// A cut that never rests, over a view of the host's: how well the two
    /// keep together.
    Moving,
    /// Something that repaints every frame, to measure frames with.
    Busy,
    /// The page in a card that swipes away sideways, with a swipe back from
    /// the edge: fingers that the page and Secant both want.
    Card,
    /// The page scaled down and round, in a list that cuts it.
    Shelf,
}

const TITLES: [&str; 8] = [
    "Hacker News",
    "The best croissants in Lisbon",
    "Rust 2027 edition guide",
    "Bus times, stop 414",
    "How swifts sleep in the air",
    "Invoices · September",
    "Ceramics studio, open hours",
    "Sourdough: hydration by feel",
];

const ROW: f32 = 60.0;
const ROWS: usize = 500;
const BAR: f32 = 116.0;

fn root(cx: &mut Cx) -> El {
    let demo = cx.read::<Demo>();
    let content = match demo.screen {
        Screen::List => cx.component("list", list),
        Screen::Page => el().fill_width().fill_height().cut().report("page"),
        Screen::Type => cx.component("type", specimen),
        Screen::Notes => cx.component("notes", notes),
        Screen::Form => return cx.component("form", form),
        Screen::Moving => return cx.component("moving", moving),
        Screen::Busy => cx.component("busy", busy),
        Screen::Card => return cx.component("card", card),
        Screen::Shelf => return shelf(),
    };
    stack().report("content").fill_width().fill_height().child(content).child(top_bar(cx, demo.screen)).child(cx.component("bar", bottom_bar))
}

fn top_bar(cx: &mut Cx, screen: Screen) -> El {
    let [top, right, _, left] = cx.safe_area();
    let index = match screen {
        Screen::Page => 1,
        Screen::Type => 2,
        _ => 0,
    };
    let pick = segmented(cx, &["List", "Page", "Type"], index, |act, at| {
        act.haptic(Haptic::Selection);
        act.update::<Demo>(|demo| demo.screen = [Screen::List, Screen::Page, Screen::Type][at]);
    });
    let bar = row().large_content().fill_width().padding_sides([left + 16.0, top + 6.0, right + 16.0, 8.0]).justify(Justify::Center).child(pick);
    let bar = if screen == Screen::Page { bar.fill(Tok::Surface) } else { bar.material(cx, Material::Regular) };
    column().fill_width().child(bar)
}

/// Rows a finger throws: only those near the view exist.
fn list(cx: &mut Cx) -> El {
    let [top, right, _, left] = cx.safe_area();
    let head = top + 56.0;
    let window = cx.scroll_window("list", 400.0);
    let first = (((window.start - head) / ROW).max(0.0) as usize).min(ROWS);
    let last = (((window.end - head) / ROW).ceil().max(12.0) as usize).min(ROWS);
    let rows = each(
        cx,
        first..last,
        |i| *i,
        |cx, i| {
            let hue = (i * 47 % 360) as f32;
            let dark = cx.theme().dark;
            row()
                .fill_width()
                .height(ROW)
                .padding_xy(16.0, 0.0)
                .gap(12.0)
                .align(Align::Center)
                .label(format!("Row {i}"))
                .identifier(format!("row-{i}"))
                .spoken_as([format!("Number {i}")])
                .action("Close", move |act| act.announce(format!("Closed {i}")))
                .on_press(|act| {
                    act.haptic(Haptic::Light);
                    act.update::<Demo>(|demo| demo.taps += 1);
                })
                .pressed(|s| s.fill(Tok::Sunken))
                .child(el().size(36.0, 36.0).radius(10.0).squircle().fill(Oklch::new(if dark { 0.62 } else { 0.72 }, 0.12, hue)))
                .child(
                    column()
                        .grow()
                        .gap(2.0)
                        .child(text(TITLES[i % TITLES.len()]).font_size(17.0).weight(500.0).truncate())
                        .child(text(format!("Tab {} · opened {} minutes ago", i + 1, i * 3 + 2)).font_size(13.0).ink(Ink::Quiet).truncate()),
                )
        },
    );
    column()
        .key("list")
        .role(Role::List)
        .label("Pages")
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .scroll()
        .padding_sides([left, head, right, BAR + 60.0])
        .child(el().height(first as f32 * ROW))
        .children(rows)
        .child(el().height((ROWS - last) as f32 * ROW))
}

/// Text at the sizes and weights the system's own text uses, in the scripts
/// that need other fonts, and colours to measure.
fn specimen(cx: &mut Cx) -> El {
    let [top, right, _, left] = cx.safe_area();
    let scale = cx.text_scale();
    let sizes = [(34.0, 700.0), (28.0, 400.0), (20.0, 600.0), (17.0, 400.0), (15.0, 400.0), (13.0, 400.0), (11.0, 400.0)]
        .map(|(size, weight)| text(format!("Hamburgefonstiv {size}")).font_size(size * scale).weight(weight));
    let on = cx.state("weights", || true);
    let weigh = toggle(cx, "Weights", on.get(cx), move |act, to| {
        act.haptic(Haptic::Selection);
        on.set(act, to);
    });
    let weights = row().gap(10.0).children(
        [100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 900.0].map(|w| text("Rg").font_size(22.0).weight(w)),
    );
    let swatches = row().gap(0.0).children(
        ["#ff0000", "#00ff00", "#0000ff", "#808080", "#ffffff", "#000000"]
            .map(|hex| el().size(44.0, 28.0).fill(Oklch::from_hex(hex).expect("a colour"))),
    );
    column()
        .key("type")
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .scroll()
        .gap(8.0)
        .padding_sides([left + 20.0, top + 64.0, right + 20.0, BAR + 60.0])
        .children(sizes)
        .child(weigh)
        .children(on.get(cx).then_some(weights))
        .child(text("let mono = 0xF1F0; // SF Mono").font_size(15.0).font(Font::Mono))
        .child(text("你好，世界 · こんにちは · 안녕하세요").font_size(17.0))
        .child(text("مرحبا بالعالم · नमस्ते दुनिया · สวัสดี").font_size(17.0))
        .child(text("👩🏽‍🚀 🇵🇹 ❤️ 🥐 1️⃣ ✅").font_size(28.0))
        .child(text("AV To fi ffl 0123456789 café naïve").font_size(17.0))
        .child(swatches)
}

/// The keyboard corrects nothing here, so that a wrong word stays to be
/// marked.
fn notes(cx: &mut Cx) -> El {
    let [top, right, _, left] = cx.safe_area();
    let page = field(cx.state("notes", String::new))
        .key("notes")
        .label("Notes")
        .placeholder("Write something")
        .multiline()
        .autocorrect(false)
        .font_size(20.0)
        .focus_ring(false)
        .fill_width()
        .height(240.0);
    column().fill_width().fill_height().fill(Tok::Surface).padding_sides([left + 20.0, top + 64.0, right + 20.0, 0.0]).child(page)
}

/// Signing in, a code, an address, and lines in a language read from the
/// right: `Next` goes from one to the next, and dragging pushes the keyboard
/// down.
fn form(cx: &mut Cx) -> El {
    let [top, right, bottom, left] = cx.safe_area();
    let line = |cx: &mut Cx, key: &'static str, label: &'static str, start: &'static str| {
        field(cx.state(key, move || start.to_string()))
            .key(key)
            .label(label)
            .placeholder(label)
            .font_size(17.0)
            .fill_width()
            .height(48.0)
            .padding_xy(14.0, 13.0)
            .radius(12.0)
            .fill(Tok::Sunken)
            .focus_ring(false)
            .return_key(ReturnKey::Next)
    };
    let long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen";
    let message = cx.state("message", String::new);
    column()
        .key("form")
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .scroll()
        .keyboard_dismiss(KeyboardDismiss::Interactive)
        .gap(12.0)
        .padding_sides([left + 20.0, top + 16.0, right + 20.0, cx.keyboard_inset().max(bottom) + 20.0])
        .child(text("Sign in").font_size(28.0).weight(700.0).heading(1))
        .child(line(cx, "user", "Email", "").content(FieldContent::Username).keyboard(Keyboard::Email))
        .child(line(cx, "password", "Password", "").content(FieldContent::Password).secure())
        .child(line(cx, "code", "Code", "").content(FieldContent::OneTimeCode).keyboard(Keyboard::Digits))
        .child(line(cx, "name", "Full name", "").content(FieldContent::Name))
        .child(line(cx, "street", "Street", "").content(FieldContent::AddressLine1))
        .child(line(cx, "long", "Long", long))
        .child(line(cx, "arabic", "Arabic", "مرحبا بالعالم"))
        .child(line(cx, "mixed", "Mixed", "abc שלום def"))
        .child(
            field(message)
                .key("message")
                .label("Message")
                .placeholder("Message")
                .multiline()
                .autocorrect(true)
                .font_size(17.0)
                .fill_width()
                .height(110.0)
                .padding_xy(14.0, 13.0)
                .radius(12.0)
                .fill(Tok::Sunken)
                .focus_ring(false),
        )
        .child(line(cx, "last", "Last", "").return_key(ReturnKey::Done))
}

/// The field and its buttons: on glass, above the home indicator or the
/// keyboard, whichever is higher.
fn bottom_bar(cx: &mut Cx) -> El {
    let [_, right, bottom, left] = cx.safe_area();
    let demo = cx.read::<Demo>();
    let over_page = demo.screen == Screen::Page;
    let query = cx.state("query", String::new);
    let lift = (cx.keyboard_inset() + 8.0).max(bottom);
    let send = move |act: &mut Act| {
        let line = query.get(act);
        if !line.is_empty() {
            act.haptic(Haptic::Success);
            act.update::<Demo>(|demo| demo.sent.push(line));
            query.set(act, String::new());
        }
        act.blur();
    };
    let input = field(query)
        .key("field")
        .label("Address")
        .placeholder("Search or type an address")
        .keyboard(Keyboard::WebSearch)
        .return_key(ReturnKey::Go)
        .return_needs_text()
        .autocorrect(true)
        .font_size(17.0)
        .fill_width()
        .height(44.0)
        .padding_xy(14.0, 11.0)
        .radius(14.0)
        .squircle()
        .fill(Tok::Sunken)
        .focus_ring(false)
        .on_submit(send);
    // The buttons ride the bar, which moves with the keyboard: a spring of
    // their own on where they are would trail it.
    let riding = |button: secant_kit::Button| El::from(button).animate_look(motion::SNAPPY);
    let last = demo.sent.last().map_or(format!("{} taps", demo.taps), |line| format!("Went to {line}"));
    let buttons = row()
        .fill_width()
        .gap(8.0)
        .align(Align::Center)
        .child(text(last).font_size(13.0).ink(Ink::Quiet).truncate().grow())
        .child(riding(button(cx, "Cancel").on_press(|act| act.blur())))
        .child(riding(button(cx, "Go").primary().on_press(send)));
    let panel = column().fill_width().padding(10.0).gap(8.0).radius(24.0).squircle().child(input).child(buttons);
    // Over the page the glass is the host's own; over what Secant draws it
    // is Secant's.
    let panel = if over_page {
        panel.cut().report("glass").material(cx, Material::System)
    } else {
        panel.material(cx, Material::Regular).elevation(cx, 3)
    };
    column()
        .fill_width()
        .fill_height()
        .justify(Justify::End)
        .padding_sides([left + 12.0, 0.0, right + 12.0, lift])
        .child(panel)
}

fn card(cx: &mut Cx) -> El {
    let (width, height) = cx.size().unwrap_or((400.0, 800.0));
    let top = cx.safe_area()[0];
    let (away, back) = (cx.live("away", 0.0), cx.live("back", 0.0));
    let page = el().fill_width().grow().radius(28.0).squircle().cut().report("page");
    let close = button(cx, "Close").on_press(|act| act.update::<Demo>(|demo| demo.taps += 1));
    let card = column()
        .key("card")
        .size(width - 40.0, height - top - 80.0)
        .offset(20.0, top + 20.0)
        .gap(8.0)
        .bind(Prop::X, away)
        .gesture(Gesture::drag(away, PanAxis::Horizontal).range(-width, width).snap([-width, 0.0, width]))
        .child(page)
        .child(row().fill_width().height(44.0).justify(Justify::Center).child(close));
    stack()
        .fill_width()
        .fill_height()
        .fill(Tok::Sunken)
        .bind(Prop::X, back)
        .gesture(Gesture::edge_drag(ScreenEdge::Left, back).range(0.0, width).snap([0.0, width]))
        .child(card)
}

fn shelf() -> El {
    let card = |name: &'static str| el().size(360.0, 480.0).radius(40.0).cut().report(name).scale(0.5).origin(0.0, 0.0);
    column()
        .key("shelf")
        .fill_width()
        .fill_height()
        .fill(Tok::Surface)
        .scroll()
        .child(el().height(200.0))
        .child(stack().size(360.0, 200.0).radius(20.0).clip().child(card("page")))
        .child(el().height(2000.0))
}

fn moving(cx: &mut Cx) -> El {
    let (w, h) = cx.size().unwrap_or((400.0, 800.0));
    // The clock counts from the device's start: an f32 of it moves in steps.
    let t = (cx.now() % 1000.0) as f32;
    cx.animate_while(true);
    let x = (w - 160.0) * (0.5 + 0.5 * (t * 4.0).sin());
    let y = (h - 160.0) * (0.5 + 0.4 * (t * 1.7).sin());
    stack()
        .fill_width()
        .fill_height()
        .fill(Oklch::from_hex("#ffffff").expect("a colour"))
        .child(el().size(160.0, 160.0).offset(x, y).cut().report("moving"))
}

fn busy(cx: &mut Cx) -> El {
    let t = (cx.now() % 1000.0) as f32;
    cx.animate_while(true);
    let columns = 12;
    let cells = (0..columns * 20).map(|i| {
        let (x, y) = ((i % columns) as f32, (i / columns) as f32);
        let wave = 0.5 + 0.5 * (t * 3.0 + x * 0.5 + y * 0.3).sin();
        el().size(28.0, 28.0).radius(8.0).squircle().offset(8.0 + x * 32.0, 120.0 + y * 32.0).fill(Oklch::new(0.5 + 0.3 * wave, 0.13, x * 20.0 + y * 9.0))
    });
    stack().fill_width().fill_height().fill(Tok::Surface).children(cells)
}

#[cfg(target_os = "ios")]
mod app {
    use std::ffi::{CStr, c_char, c_void};

    use super::*;

    #[unsafe(no_mangle)]
    extern "C" fn demo_view() -> *mut c_void {
        let theme = |look: secant_ios::Look| ThemeSpec {
            seed: Seed::new(0.3, 0.6, 265.0),
            appearance: if look.dark { Appearance::Dark } else { Appearance::Light },
        };
        let models = secant::Models::default();
        models.provide(Demo::default());
        secant_ios::view(secant_ios::Options::new(theme, root).models(&models).on_look(|ui, look| {
            let (lo, hi) = host_band(look.dark);
            ui.set_host_backdrop(lo, hi);
            ui.provide(FrostFallback(look.solid || look.contrast));
        }))
    }

    /// What the demo shows, as a line for its tests to read:
    /// `selection|text|sent|taps|list offset|width x height|page x,y`.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn demo_state(view: *const c_void, buffer: *mut c_char, size: usize) {
        // SAFETY: the Swift half passes its view and `size` writable bytes.
        let Some(view) = (unsafe { secant_ios::view_at(view) }) else { return };
        let line = view.peek(|ui| {
            let (at, len) = ui.focused_field_selection_utf16().unwrap_or((0, 0));
            let text = ui.focused_field_substring_utf16(0, usize::MAX);
            let demo = ui.models().read::<Demo>();
            let offset = ui.scroll_state("list").map_or(0.0, |scroll| scroll.offset);
            let [w, h] = ui.reports().iter().find(|report| report.name == "content").map_or([0.0; 2], |report| [report.rect[2], report.rect[3]]);
            let sent = demo.sent.last().map_or("", String::as_str);
            let [x, y] = ui.reports().iter().find(|report| report.name == "page").map_or([0.0; 2], |report| [report.rect[0], report.rect[1]]);
            format!("{at}+{len}|{}|{sent}|{}|{offset:.0}|{w:.0}x{h:.0}|{x:.0},{y:.0}", text.as_deref().unwrap_or("-"), demo.taps)
        });
        let line = line.unwrap_or_default();
        let n = line.len().min(size.saturating_sub(1));
        // SAFETY: as above; `n` leaves room for the terminator.
        unsafe {
            buffer.copy_from_nonoverlapping(line.as_ptr().cast(), n);
            *buffer.add(n) = 0;
        }
    }

    /// What the app's launch arguments ask for, one at a time.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn demo_command(view: *const c_void, command: *const c_char) {
        // SAFETY: the Swift half passes its view and a string.
        let (Some(view), command) = (unsafe { secant_ios::view_at(view) }, unsafe { CStr::from_ptr(command) }.to_string_lossy()) else { return };
        let screen = match &*command {
            "list" => Screen::List,
            "page" => Screen::Page,
            "type" => Screen::Type,
            "notes" => Screen::Notes,
            "form" => Screen::Form,
            "moving" => Screen::Moving,
            "busy" => Screen::Busy,
            "card" => Screen::Card,
            "shelf" => Screen::Shelf,
            "focus" => {
                view.with_ui(|ui| ui.focus_key("field"));
                return;
            }
            other => return eprintln!("demo: no command `{other}`"),
        };
        view.with_ui(|ui| ui.update::<Demo>(|demo| demo.screen = screen));
    }
}
