//! What a frame costs, for comparing before and after a change. Timings
//! depend on the machine, so nothing here asserts on them:
//!
//!   cargo test --release --test frame_cost -- --ignored --nocapture

use std::time::Instant;

use secant::a11y::Bridge;
use secant::gpu::Headless;
use secant::prelude::*;

/// Forty clipped cards in a list in a rounded sheet, a field, and prose:
/// clips in clips, text and an editor, all painted every frame.
fn sheet(cx: &mut Cx) -> El {
    let query = cx.state("query", || String::from("rust book chapters on ownership"));
    let note = cx.state("note", || "The quick brown fox jumps over the lazy dog. ".repeat(12));
    let card = |i: usize| {
        row()
            .key(i)
            .size(348.0, 44.0)
            .radius(10.0)
            .clip()
            .fill(Tok::Raised)
            .child(el().size(44.0, 44.0).fill(Tok::Accent))
            .child(text(format!("Card number {i}")).padding(8.0))
            .child(text("Wikipedia, the free encyclopedia").ink(Ink::Quiet))
    };
    column().size(400.0, 800.0).fill(Tok::Sunken).padding(20.0).child(
        column()
            .size(360.0, 760.0)
            .radius(24.0)
            .clip()
            .fill(Tok::Surface)
            .child(field(query).size(360.0, 32.0))
            .child(field(note).multiline().size(360.0, 90.0))
            .child(column().key("list").size(360.0, 638.0).scroll().gap(6.0).padding(6.0).children((0..40).map(card))),
    )
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

#[test]
#[ignore]
fn a_frame_of_clipped_cards() {
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark }, sheet);
    ui.frame(400.0, 800.0, 0.0);
    // Off a row boundary, so cards are cut at both ends of the list.
    ui.input(Input::Scroll { x: 200.0, y: 500.0, dx: 0.0, dy: -130.0, precise: true, phase: ScrollPhase::Changed });
    for _ in 0..60 {
        ui.frame(400.0, 800.0, 1.0 / 120.0);
    }
    let mut run = |what: &str, n: usize, f: &mut dyn FnMut(&mut Ui)| {
        let times = (0..n)
            .map(|_| {
                let started = Instant::now();
                f(&mut ui);
                started.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        println!("{what}: {:.1} us", median(times));
    };
    run("frame, nothing changed", 4000, &mut |ui| {
        ui.frame(400.0, 800.0, 1.0 / 120.0);
    });
    let mut dark = false;
    run("frame, built again", 1000, &mut |ui| {
        dark = !dark;
        ui.set_theme(ThemeSpec { seed: Seed::new(if dark { 0.26 } else { 0.27 }, 0.7, 265.0), appearance: Appearance::Dark });
        ui.frame(400.0, 800.0, 1.0 / 120.0);
    });
    run("hover hit test", 4000, &mut |ui| {
        ui.input(Input::PointerMove { x: 200.0, y: 500.0 });
    });
    let mut bridge = Bridge::new();
    run("accessibility update", 1000, &mut |ui| {
        bridge.update(ui);
    });
    let mut gpu = Headless::new().expect("a GPU");
    run("render and read back at 3x", 200, &mut |ui| {
        gpu.render(ui.scene(), 400.0, 800.0, 3.0).unwrap();
    });
    println!("{:?}", gpu.stats());
    if let Some(out) = std::env::var_os("SECANT_PICTURES") {
        gpu.render(ui.scene(), 400.0, 800.0, 2.0).unwrap().write_png(std::path::Path::new(&out).join("frame_cost.png")).unwrap();
    }
    let drawn = ui.scene().prims.len();
    println!("{drawn} things drawn");
    assert!(drawn > 40, "a bench that draws nothing measures nothing");
}
