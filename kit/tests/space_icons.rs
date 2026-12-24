//! The kit's own space icons, weighed as the rail shows them: 14 points at
//! 2x. The eye reads a row of icons as even when they carry about as much
//! ink and that ink sits in the middle of the box, so each drawing is held
//! to the house's ink and to its own centre.

use secant::gpu::Headless;
use secant::prelude::*;
use secant_kit::chrome::{PALETTES, phosphor};

static DRAWN: &str = include_str!("../src/chrome/drawn.txt");
const POINTS: f32 = 14.0;
const SCALE: f32 = 2.0;
/// How much ink a drawing may carry, as a share of the house's.
const BAND: std::ops::RangeInclusive<f32> = 0.76..=1.10;
/// How far, in points, its centre of ink may sit from the box's.
const OFF_CENTRE: f32 = 0.3;

#[derive(Debug)]
struct Ink {
    /// Points covered.
    area: f32,
    /// The centre of the ink from the centre of the box, in points.
    dx: f32,
    dy: f32,
    /// The widest extent, in points.
    extent: f32,
}

/// `name` in white on black, its box in the middle of a 20-point square.
fn weigh(gpu: &mut Headless, name: &str) -> Ink {
    const ROOM: f32 = 20.0;
    let glyph = phosphor(name).unwrap_or_else(|| panic!("no icon {name}"));
    let mut ui = Ui::new(PALETTES[0].spec(Appearance::Dark), move |_| {
        column().size(ROOM, ROOM).fill(Paint::rgb8(0, 0, 0)).align(Align::Center).justify(Justify::Center)
            .child(icon(&glyph).size(POINTS, POINTS).ink(Paint::rgb8(255, 255, 255)).decorative())
    });
    ui.frame(ROOM, ROOM, 0.0);
    let image = gpu.render(ui.scene(), ROOM, ROOM, SCALE).unwrap();
    let (w, h) = (image.width as usize, image.height as usize);
    let (mut sum, mut x, mut y) = (0.0f32, 0.0f32, 0.0f32);
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for py in 0..h {
        for px in 0..w {
            let ink = image.pixel(px as u32, py as u32)[0] as f32 / 255.0;
            let at = [(px as f32 + 0.5) / SCALE, (py as f32 + 0.5) / SCALE];
            sum += ink;
            x += ink * at[0];
            y += ink * at[1];
            if ink > 0.5 {
                for axis in 0..2 {
                    lo[axis] = lo[axis].min(at[axis] - 0.5 / SCALE);
                    hi[axis] = hi[axis].max(at[axis] + 0.5 / SCALE);
                }
            }
        }
    }
    Ink { area: sum / (SCALE * SCALE), dx: x / sum - ROOM / 2.0, dy: y / sum - ROOM / 2.0, extent: (hi[0] - lo[0]).max(hi[1] - lo[1]) }
}

#[test]
fn every_drawn_icon_weighs_what_the_house_does_and_sits_in_the_middle() {
    let mut gpu = Headless::new().expect("a GPU");
    let house = weigh(&mut gpu, "house");
    println!("{:18} {:5.1} pt² 100% centre {:+.2} {:+.2} extent {:.1}", "house", house.area, house.dx, house.dy, house.extent);
    let mut wrong = Vec::new();
    for name in DRAWN.lines().filter_map(|line| line.split('\t').next()) {
        let ink = weigh(&mut gpu, name);
        let share = ink.area / house.area;
        println!("{name:18} {:5.1} pt² {:3.0}% centre {:+.2} {:+.2} extent {:.1}", ink.area, share * 100.0, ink.dx, ink.dy, ink.extent);
        if !BAND.contains(&share) {
            wrong.push(format!("{name} carries {:.0}% of the house's ink", share * 100.0));
        }
        if ink.dx.abs() > OFF_CENTRE || ink.dy.abs() > OFF_CENTRE {
            wrong.push(format!("{name}'s ink sits {:+.2} {:+.2} points off", ink.dx, ink.dy));
        }
        if ink.extent > POINTS {
            wrong.push(format!("{name} leaves its box: {:.1} points", ink.extent));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A space saved with the double bookmark keeps its name and shows the
/// single one.
#[test]
fn a_space_saved_with_bookmarks_shows_the_single_bookmark() {
    let shown = |name: &str| format!("{:?}", phosphor(name).unwrap().shapes());
    assert_eq!(shown("bookmarks"), shown("bookmark-simple"));
    assert_eq!(shown("bookmark"), shown("bookmark-simple"));
}
