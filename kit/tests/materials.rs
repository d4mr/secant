//! Thin, regular and thick glass are different materials, not one material
//! at three names: over the same stripes, each thicker one shows less of
//! the backdrop's detail. Measured on rendered pixels.

use secant::prelude::*;
use secant_kit::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn luma(p: [u8; 4]) -> f32 {
    (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0
}

/// The spread (standard deviation) of luma across the middle of a pane of
/// `material` laid over black and white stripes 40 points wide.
fn detail(material: Material, dark: bool) -> f32 {
    let spec = ThemeSpec { seed: Seed::new(0.3, 0.6, 250.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } };
    let mut ui = Ui::new(spec, move |cx| {
        let stripes = (0..6).map(|i| el().size(40.0, 200.0).offset(i as f32 * 80.0, 0.0).fill(Paint::white(1.0)));
        stack()
            .size(480.0, 200.0)
            .fill(Paint::black(1.0))
            .children(stripes)
            .child(el().size(400.0, 120.0).offset(40.0, 40.0).radius(16.0).material(cx, material))
    });
    ui.frame(480.0, 200.0, DT);
    let image = secant::gpu::snapshot(ui.scene(), 480.0, 200.0, 1.0).expect("a GPU");
    // Averaged down a band of rows, so the glass's grain does not count as
    // backdrop detail.
    let row: Vec<f32> = (80..400).map(|x| (85..115).map(|y| luma(image.pixel(x, y))).sum::<f32>() / 30.0).collect();
    let mean = row.iter().sum::<f32>() / row.len() as f32;
    (row.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / row.len() as f32).sqrt()
}

#[test]
fn each_thicker_glass_hides_more_of_the_backdrop() {
    for dark in [true, false] {
        let [thin, regular, thick] = [Material::Thin, Material::Regular, Material::Thick].map(|m| detail(m, dark));
        let name = if dark { "dark" } else { "light" };
        println!("{name}: thin {thin:.2}, regular {regular:.2}, thick {thick:.2}");
        assert!(thin > regular * 3.0, "{name}: thin ({thin:.2}) should show clearly more of the stripes than regular ({regular:.2})");
        assert!(regular > thick * 3.0, "{name}: regular ({regular:.2}) should show clearly more of the stripes than thick ({thick:.2})");
    }
}

/// How much of a plain, colorful backdrop's colorfulness (Oklch chroma)
/// survives under a pane of `material`, measured in the pane's middle.
fn kept(material: Material, dark: bool) -> f32 {
    let spec = ThemeSpec { seed: Seed::new(0.3, 0.6, 250.0), appearance: if dark { Appearance::Dark } else { Appearance::Light } };
    let backdrop = Oklch::new(0.62, 0.15, 40.0);
    let mut ui = Ui::new(spec, move |cx| {
        stack()
            .size(480.0, 200.0)
            .fill(Paint::Raw(backdrop, 1.0))
            .child(el().size(400.0, 120.0).offset(40.0, 40.0).radius(16.0).material(cx, material))
    });
    ui.frame(480.0, 200.0, DT);
    let image = secant::gpu::snapshot(ui.scene(), 480.0, 200.0, 1.0).expect("a GPU");
    let chroma = |x0: u32, y0: u32| {
        let mut sum = [0.0f32; 3];
        for y in y0..y0 + 10 {
            for x in x0..x0 + 10 {
                let p = image.pixel(x, y);
                for c in 0..3 {
                    sum[c] += p[c] as f32 / 255.0 / 100.0;
                }
            }
        }
        Oklch::from_srgb(sum[0], sum[1], sum[2]).c
    };
    chroma(235, 95) / chroma(5, 5)
}

/// The weights differ in how much of the backdrop's own color survives,
/// not only in blur: thin keeps most of it, regular about half, thick
/// little (it is mostly its own frosted tint).
#[test]
fn each_thicker_glass_keeps_less_of_the_backdrops_color() {
    for dark in [true, false] {
        let [thin, regular, thick] = [Material::Thin, Material::Regular, Material::Thick].map(|m| kept(m, dark));
        let name = if dark { "dark" } else { "light" };
        println!("{name} color kept: thin {thin:.2}, regular {regular:.2}, thick {thick:.2}");
        assert!(thin > 0.7, "{name}: thin glass keeps most of the backdrop's color ({thin:.2})");
        assert!(thin > regular + 0.2, "{name}: regular ({regular:.2}) keeps clearly less color than thin ({thin:.2})");
        assert!(regular > thick + 0.2, "{name}: thick ({thick:.2}) keeps clearly less color than regular ({regular:.2})");
    }
}
