//! Every core paint capability on one sheet, rendered headless to
//! `target/probe/paint@1x.png` and `@2x.png`.
//!
//! `cargo run --example paint_probe`

use secant::prelude::*;

fn raw(l: f32, c: f32, h: f32) -> Paint {
    Paint::Raw(Oklch::new(l, c, h), 1.0)
}

fn checker() -> Bitmap {
    let (w, h) = (64u32, 64u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let on = ((x / 8) + (y / 8)) % 2 == 0;
            let (r, g, b) = if on { (250, 190, 60) } else { (40, 90, 200) };
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    Bitmap::from_rgba(w, h, rgba).unwrap()
}

fn tile(label: &str, body: El) -> El {
    column().gap(6.0).align(Align::Center).child(body).child(text(label).font_size(11.0).ink(Ink::Quiet))
}

fn busy() -> El {
    // Colorful blobs for the backdrop to blur.
    stack()
        .size(150.0, 100.0)
        .child(el().size(150.0, 100.0).fill(Gradient::linear(30.0).stop(0.0, raw(0.7, 0.18, 30.0)).stop(1.0, raw(0.6, 0.15, 250.0))))
        .child(el().size(40.0, 40.0).offset(20.0, 10.0).radius(20.0).fill(raw(0.85, 0.17, 120.0)))
        .child(el().size(30.0, 60.0).offset(90.0, 30.0).fill(raw(0.3, 0.1, 300.0)))
        .child(text("Blur me").font_size(20.0).weight(800.0).offset(30.0, 60.0).ink(Paint::white(1.0)))
}

fn sheet(cx: &mut Cx) -> El {
    let _ = cx;
    let picture = checker();
    column().fill_width().fill_height().fill(Tok::Surface).padding(24.0).gap(28.0).children([
        row().gap(24.0).children([
            tile(
                "linear oklab",
                el().size(120.0, 70.0).radius(12.0).fill(Gradient::horizontal().stop(0.0, raw(0.6, 0.2, 260.0)).stop(1.0, raw(0.85, 0.17, 90.0))),
            ),
            tile(
                "radial",
                el().size(70.0, 70.0).radius(35.0).fill(
                    Gradient::radial([0.35, 0.3], [0.8, 0.8]).stop(0.0, raw(0.95, 0.05, 80.0)).stop(1.0, raw(0.45, 0.2, 20.0)),
                ),
            ),
            tile(
                "conic",
                el().size(70.0, 70.0).radius(35.0).fill(
                    Gradient::conic([0.5, 0.5], 0.0)
                        .stop(0.0, raw(0.7, 0.18, 0.0))
                        .stop(0.33, raw(0.7, 0.18, 120.0))
                        .stop(0.66, raw(0.7, 0.18, 240.0))
                        .stop(1.0, raw(0.7, 0.18, 360.0)),
                ),
            ),
            tile(
                "dark ramp",
                el().size(120.0, 70.0).radius(8.0).fill(Gradient::horizontal().stop(0.0, raw(0.13, 0.03, 283.0)).stop(1.0, raw(0.17, 0.03, 300.0))),
            ),
            tile(
                "gradient border",
                el().size(90.0, 70.0).radius(16.0).fill(Tok::Raised).border(
                    2.0,
                    Gradient::vertical().stop(0.0, Paint::white(0.7)).stop(1.0, Paint::white(0.05)),
                ),
            ),
        ]),
        row().gap(24.0).children([
            tile(
                "layered drop",
                el().size(90.0, 60.0).radius(14.0).fill(Tok::Raised).shadows([
                    Shadow::drop(1.0, 2.0).paint(Paint::black(0.3)),
                    Shadow::drop(6.0, 16.0).paint(Paint::black(0.25)),
                    Shadow::drop(18.0, 40.0).paint(Paint::black(0.2)),
                ]),
            ),
            tile(
                "per-corner",
                el().size(90.0, 60.0).radii([24.0, 4.0, 24.0, 0.0]).fill(Tok::Accent).shadow(Shadow::drop(8.0, 20.0)),
            ),
            tile("squircle", el().size(70.0, 70.0).radius(20.0).squircle().fill(Tok::Accent).shadow(Shadow::drop(6.0, 14.0))),
            tile("inner", el().size(90.0, 60.0).radius(14.0).fill(Tok::Sunken).shadow(Shadow::inner(3.0, 8.0).paint(Paint::black(0.5)))),
            tile(
                "translucent",
                el().size(90.0, 60.0).radius(14.0).fill(Paint::white(0.15)).shadow(Shadow::drop(8.0, 18.0).paint(Paint::black(0.6))),
            ),
        ]),
        row().gap(24.0).children([
            tile("hairline", el().size(90.0, 60.0).radius(10.0).fill(Tok::Raised).hairline(Paint::white(0.4))),
            tile(
                "inside/center/outside",
                row().gap(10.0).children([BorderPlace::Inside, BorderPlace::Center, BorderPlace::Outside].map(|place| {
                    el().size(26.0, 50.0).radius(6.0).fill(Tok::Accent).border(4.0, Paint::white(0.5)).border_place(place)
                })),
            ),
            tile("grain", el().size(90.0, 60.0).radius(14.0).fill(Tok::Raised).grain(0.08)),
            tile(
                "group opacity",
                stack().size(90.0, 60.0).opacity(0.5).children([
                    el().size(60.0, 40.0).radius(8.0).fill(raw(0.7, 0.2, 30.0)),
                    el().size(60.0, 40.0).offset(30.0, 20.0).radius(8.0).fill(raw(0.7, 0.2, 250.0)),
                ]),
            ),
            tile("rotate + scale", el().size(60.0, 40.0).radius(8.0).fill(Tok::Accent).rotate(15.0).scale(1.1)),
        ]),
        row().gap(24.0).children([
            tile(
                "backdrop blur",
                stack().size(150.0, 100.0).child(busy()).child(
                    el().size(110.0, 60.0)
                        .offset(20.0, 20.0)
                        .radius(16.0)
                        .squircle()
                        .backdrop(Backdrop::blur(12.0).saturate(1.6).tint(Paint::white(0.12)))
                        .hairline(Paint::white(0.35)),
                ),
            ),
            tile(
                "nested backdrops",
                stack().size(150.0, 100.0).child(busy()).child(
                    el().size(120.0, 76.0)
                        .offset(15.0, 12.0)
                        .radius(18.0)
                        .backdrop(Backdrop::blur(6.0).tint(Paint::black(0.15)))
                        .child(el().size(60.0, 30.0).offset(30.0, 23.0).radius(10.0).backdrop(Backdrop::blur(20.0).brightness(1.3))),
                ),
            ),
            tile("image cover", image(&picture).size(80.0, 50.0).fit(Fit::Cover).radius(12.0)),
            tile("image contain", image(&picture).size(80.0, 50.0).fit(Fit::Contain).radius(4.0)),
            tile("squircle image", image(&picture).size(50.0, 50.0).radius(14.0).squircle()),
        ]),
    ])
}

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probe");
    std::fs::create_dir_all(&dir).unwrap();
    for (appearance, name) in [(Appearance::Dark, "dark"), (Appearance::Light, "light")] {
        let theme = ThemeSpec { seed: Seed::new(0.3, 0.6, 270.0), appearance };
        let mut ui = Ui::new(theme, sheet);
        let (w, h) = (820.0, 600.0);
        ui.frame(w, h, 0.0);
        for scale in [1.0, 2.0] {
            let image = secant::gpu::snapshot(ui.scene(), w, h, scale).expect("a GPU");
            let path = dir.join(format!("paint-{name}@{scale}x.png"));
            image.write_png(&path).unwrap();
            println!("{}", path.display());
        }
        for d in ui.diagnostics() {
            println!("diagnostic: {d}");
        }
    }
}
