//! The space rail and the space swipe against values
//! computed separately from the same formulas (f32 for the spring). Each
//! table here is a frame sequence they produce.

use secant::color::{self, Oklch, Seed};
use secant_kit::chrome::*;

fn hex(c: Oklch) -> String {
    let (r, g, b) = c.to_srgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

/// Release at 0.55 with no velocity commits and settles in 18 ticks of
/// 1/60 s, frame for frame.
#[test]
fn a_release_past_half_settles_frame_for_frame() {
    let want = [
        0.550000, 0.655332, 0.736009, 0.797802, 0.845131, 0.881381, 0.909147, 0.930413, 0.946701, 0.959177, 0.968732, 0.976051, 0.981657,
        0.985951, 0.989239, 0.991758, 0.993687, 0.995165, 0.996297,
    ];
    assert_eq!(release_target(0.55, 0.0, true), 1.0);
    let (mut p, mut v) = (0.55f32, 0.0f32);
    for (n, &w) in want.iter().enumerate() {
        assert!(close(p, w, 2e-6), "tick {n}: {p} (expected {w})");
        assert_eq!(spring_done(p, 1.0), n == 18, "done only at tick 18 (tick {n})");
        p = spring_step(p, 1.0, &mut v, 1.0 / 60.0);
    }
    // The columns at w = 200, tick 4: anchor -169.026, neighbour 30.974.
    let p4 = want[4];
    assert!(close(-p4 * 200.0, -169.026, 1e-3) && close((1.0 - p4) * 200.0, 30.974, 1e-3));
}

/// On the swipe's own 16 ms ticks the same release reads 0.55, 0.651636,
/// 0.730317, 0.791227 and takes 19 ticks; [`Swipe`] samples it there.
#[test]
fn the_settle_runs_on_16_ms_ticks() {
    let mut s = Swipe::begin(0, false, true, 0.0, false);
    s.progress = 0.55;
    assert_eq!(s.release(10.0), 1.0);
    for (n, w) in [0.55f32, 0.651636, 0.730317, 0.791227].into_iter().enumerate() {
        // Between ticks the sheet holds still.
        for into in [0.0, 0.008, 0.0159] {
            let at = 10.0 + n as f64 * SETTLE_TICK + into;
            assert!(close(s.progress_at(at), w, 3e-6), "tick {n} +{into}: {} (expected {w})", s.progress_at(at));
        }
    }
    assert!(!s.done(10.0 + 18.0 * SETTLE_TICK + 0.001));
    assert!(s.done(10.0 + 19.0 * SETTLE_TICK + 0.001));
}

/// A flick at 0.2 with 3 widths/s commits and carries its velocity,
/// done at tick 11.
#[test]
fn a_flick_commits_and_carries_its_velocity() {
    let want = [
        (0.200000, 3.000000),
        (0.425554, 2.456192),
        (0.591370, 2.010960),
        (0.712689, 1.646435),
        (0.800958, 1.347987),
        (0.864756, 1.103638),
        (0.910501, 0.903582),
        (0.942985, 0.739791),
        (0.965774, 0.605689),
        (0.981517, 0.495896),
        (0.992174, 0.406006),
        (0.999189, 0.332409),
    ];
    assert_eq!(release_target(0.2, 3.0, true), 1.0);
    let (mut p, mut v) = (0.2f32, 3.0f32);
    for (n, &(wp, wv)) in want.iter().enumerate() {
        assert!(close(p, wp, 3e-6) && close(v, wv, 3e-6), "tick {n}: ({p}, {v}) (expected ({wp}, {wv}))");
        assert_eq!(spring_done(p, 1.0), n == 11, "tick {n}");
        p = spring_step(p, 1.0, &mut v, 1.0 / 60.0);
    }
}

/// Short of half, without a flick, it springs back.
#[test]
fn a_short_release_springs_back() {
    let want = [
        0.300000, 0.229778, 0.175994, 0.134799, 0.103246, 0.079079, 0.060569, 0.046391, 0.035533, 0.027215, 0.020845, 0.015966, 0.012229,
        0.009366, 0.007174, 0.005495, 0.004209, 0.003223,
    ];
    assert_eq!(release_target(0.3, 0.0, true), 0.0);
    let (mut p, mut v) = (0.3f32, 0.0f32);
    for (n, &w) in want.iter().enumerate() {
        assert!(close(p, w, 2e-6), "tick {n}: {p} (expected {w})");
        assert_eq!(spring_done(p, 0.0), n == 17);
        p = spring_step(p, 0.0, &mut v, 1.0 / 60.0);
    }
}

/// Against a rail end the sheet rubber-bands: the spring runs on the raw
/// progress while the display shows the band.
#[test]
fn a_rail_end_rubber_bands() {
    for (x, b) in [(0.05, 0.040741), (0.10, 0.068750), (0.22, 0.110000), (0.50, 0.152778), (1.00, 0.180328)] {
        assert!(close(band(x), b, 1e-6), "band({x}) = {} (expected {b})", band(x));
    }
    let mut s = Swipe::begin(3, true, false, 0.0, false);
    s.progress = 0.9;
    assert_eq!(s.release(0.0), 0.0, "no neighbour: always back");
    assert!(close(s.display(0.0), 0.176786, 1e-6));
    let want = [(0, 0.900000, 0.176786), (1, 0.689335, 0.166774), (4, 0.309738, 0.128634), (9, 0.081646, 0.059547), (21, 0.003328, 0.003278)];
    let mut v = 0.0;
    let mut p = 0.9f32;
    let mut n = 0;
    for (tick, raw, shown) in want {
        while n < tick {
            p = spring_step(p, 0.0, &mut v, 1.0 / 60.0);
            n += 1;
        }
        assert!(close(p, raw, 3e-6) && close(band(p), shown, 3e-6), "tick {tick}: raw {p}, display {}", band(p));
    }
    assert!(spring_done(p, 0.0));
    // Past the end there is no neighbour column.
    assert_eq!(s.neighbour(0.1), None);
    assert_eq!(s.neighbour(-0.1), Some(2));
}

/// The release rules and the done threshold.
#[test]
fn release_rules_and_the_done_threshold() {
    assert_eq!(release_target(0.2, 0.0, true), 0.0, "20% without momentum settles back");
    assert_eq!(release_target(0.55, 0.0, true), 1.0, "55% commits");
    assert_eq!(release_target(-0.55, 0.0, true), -1.0);
    assert_eq!(release_target(0.2, 3.0, true), 1.0, "20% with a flick commits");
    assert_eq!(release_target(0.2, -3.0, true), 0.0, "a flick the wrong way settles back");
    assert_eq!(release_target(0.1, 10.0, true), 0.0, "below the flick floor");
    assert_eq!(release_target(0.2, 2.0, true), 0.0, "below the flick speed");
    assert_eq!(release_target(0.9, 10.0, false), 0.0, "no neighbour");
    assert!(spring_done(0.9961, 1.0) && spring_done(0.003, 0.0));
    assert!(!spring_done(0.9959, 1.0) && !spring_done(0.005, 0.0));
}

/// A new gesture is stamped after the event's time is read, so the
/// first move's interval clamps to 1 ms: 8 points left at 200 wide reads
/// 40 widths/s and seeds the velocity at 10. Later moves use real time.
#[test]
fn the_first_move_seeds_an_inflated_velocity() {
    let mut s = Swipe::begin(0, false, true, 5.0, false);
    s.drag(-8.0, 200.0, 5.0);
    assert!(close(s.progress, 0.04, 1e-6) && close(s.velocity, 10.0, 1e-4), "{s:?}");
    s.drag(-8.0, 200.0, 5.016);
    assert!(close(s.velocity, 0.75 * 10.0 + 0.25 * (0.04 / 0.016), 1e-3), "{s:?}");
    // One space per gesture.
    for i in 0..40 {
        s.drag(-40.0, 200.0, 5.1 + i as f64 * 0.016);
    }
    assert_eq!(s.progress, 1.0);
}

/// Reduce Motion lands the settle at once.
#[test]
fn reduce_motion_lands_the_settle_in_one_step() {
    let mut s = Swipe::begin(0, false, true, 0.0, true);
    s.progress = 0.3;
    s.release(0.0);
    assert_eq!(s.progress_at(0.0), 0.0);
    assert!(s.done(0.0));
    assert_eq!(slide_progress(0.0, true), 1.0);
}

/// The rail's fit: guarantees `RAIL_FLANK_GAP` on both sides of the space run,
/// smoothly compresses icons first, then breaks into
/// dots whose pitch keeps shrinking progressively as available width narrows.
#[test]
fn the_rail_keeps_its_flanks_and_breaks_into_dots() {
    let check = |w: f32, n: usize, tier: &str, run_max: f32| {
        let avail = rail_available(w);
        let l = rail_layout(avail, n);
        let name = match l.tier {
            RailTier::Roomy => "roomy",
            RailTier::Tight { .. } => "tight",
            RailTier::Cramped => "cramped",
        };
        assert_eq!(name, tier, "w {w} n {n} (avail {avail}): {l:?}");
        assert!(l.run <= avail + 1e-3 && l.run <= run_max + 1e-3, "w {w} n {n} run {} exceeds avail {avail}: {l:?}", l.run);
    };
    // 200 - 2*2 (pad) - 2*24 (Downloads + New Space) - 2*8 (flank gaps) = 132.
    assert_eq!(rail_available(200.0), 132.0);
    // 4 spaces: roomy at 200, smoothly compressed at 160, dots below 146.
    check(200.0, 4, "roomy", 117.0);
    check(160.0, 4, "tight", 92.0);
    check(140.0, 4, "cramped", 72.0);
    // 8 spaces: wide roomy -> medium tight -> narrower wide-dots -> very narrow tight-dots.
    check(300.0, 8, "roomy", 232.0);
    check(250.0, 8, "tight", 182.0);
    check(210.0, 8, "cramped", 142.0);
    check(160.0, 8, "cramped", 92.0);
    let dots_wide = rail_layout(rail_available(210.0), 8);
    let dots_narrow = rail_layout(rail_available(160.0), 8);
    assert!(dots_wide.item > dots_narrow.item + 4.0, "dots shrink progressively with width: {dots_wide:?} vs {dots_narrow:?}");
    check(420.0, 1, "roomy", 24.0);
    // Room to spare opens the gap, evenly, no further than 7 points.
    for (w, n, gap) in [(200.0, 3, 7.0), (244.0, 3, 7.0), (420.0, 3, 7.0), (300.0, 8, 40.0 / 9.0), (420.0, 8, 7.0), (472.0, 14, 4.533), (560.0, 14, 7.0)] {
        let l = rail_layout(rail_available(w), n);
        assert!(l.tier == RailTier::Roomy && close(l.gap, gap, 1e-2), "w {w} n {n}: {l:?}");
        assert_eq!((l.item, l.glyph), (RAIL_ITEM_FULL, 14.0), "the icons stay as they are");
    }
    // Boundaries are inclusive on the roomier side.
    let roomy = 4.0 * RAIL_ITEM_FULL + 3.0 * 4.0;
    assert_eq!(rail_layout(roomy, 4).tier, RailTier::Roomy);
    assert_eq!((rail_layout(roomy, 4).gap, rail_layout(roomy, 4).run), (4.0, roomy), "no jump where the squeeze begins");
    let tight = 4.0 * RAIL_ITEM_TIGHT + 3.0 * 2.0;
    assert_eq!(rail_layout(tight, 4).tier, RailTier::Tight { pressure: 1.0 });
    assert_eq!(rail_layout(tight - 0.5, 4).tier, RailTier::Cramped);
}

/// A rail click's slide: ease-out cubic over 200 ms.
#[test]
fn the_discrete_slide_eases_out_over_200_ms() {
    for (ms, want) in [(0.0, 0.0), (16.0, 0.22131), (50.0, 0.57812), (100.0, 0.875), (150.0, 0.98438), (183.0, 0.99939), (200.0, 1.0), (260.0, 1.0)] {
        assert!(close(slide_progress(ms / 1000.0, false), want, 1e-4), "{ms} ms: {}", slide_progress(ms / 1000.0, false));
    }
}

/// The frame's colour travels Midnight to Deep Sea through OKLCH the
/// shorter way round.
#[test]
fn the_frame_colour_travels_through_oklch() {
    let (a, b) = (Oklch::new(0.18, 0.0700, 288.0), Oklch::new(0.27, 0.0498, 235.0));
    assert_eq!(hex(a), "#12092e");
    assert_eq!(hex(b), "#082a3b");
    for (t, want) in [(0.25, "#0f1233"), (0.5, "#0b1b37"), (0.75, "#08233a")] {
        let c = color::lerp(a, b, t);
        assert_eq!(hex(c), want, "t {t}: {c:?}");
    }
    // Endpoints exact; the hue takes the shorter arc (288 -> 152 passes 220).
    assert_eq!(color::lerp(a, b, 0.0), a);
    assert_eq!(color::lerp(a, b, 1.0), b);
    let pine = Oklch::new(0.28, 0.0604, 152.0);
    assert!(close(color::lerp(a, pine, 0.5).h_deg, 220.0, 0.5));
}

/// Marks: the primary ink, separated by alpha rather than lightness, so
/// they read the same on a dark frame and a light one; the space's hue only
/// under the pointer.
#[test]
fn rail_marks_separate_by_alpha_on_dark_and_light() {
    for primary in [Oklch::new(0.9609, 0.0, 0.0), Oklch::new(0.1875, 0.0, 0.0)] {
        let (rest, a) = rail_ink(primary, 0.0, None);
        assert!(rest == primary && close(a, RAIL_INK_REST, 1e-6), "inactive: {rest:?} at {a}");
        assert_eq!(RAIL_INK_REST, 0.42);
        let (on, a) = rail_ink(primary, 1.0, None);
        assert!(on == primary && close(a, 1.0, 1e-6), "active: {on:?} at {a}");
        let (mid, a) = rail_ink(primary, 0.5, None);
        assert!(mid == primary && close(a, 0.71, 1e-5), "mid-swipe: {a}");
    }
}

/// Under the pointer a mark shows at 75% in its space's identity colour,
/// chroma within what that lightness holds; an active one stays at full.
#[test]
fn a_hovered_mark_takes_its_spaces_hue() {
    let deep_sea = Seed { l: 0.27, s: 0.90, h_deg: 235.0 };
    let midnight = Seed { l: 0.18, s: 1.0, h_deg: 288.0 };
    for (seed, primary, surface) in [(deep_sea, Oklch::new(0.9609, 0.0, 0.0), 0.18), (midnight, Oklch::new(0.1875, 0.0, 0.0), 0.90)] {
        for (p, alpha) in [(0.0, RAIL_INK_HOVER), (1.0, 1.0)] {
            let tint = identity_mark(seed, surface, p);
            let (lit, a) = rail_ink(primary, p, Some(tint));
            assert!(close(a, alpha, 1e-5), "{a} at {p}");
            assert!(close(lit.h_deg, seed.h_deg, 0.5) && lit.c > 0.03, "its hue, visibly: {lit:?}");
            assert!(lit.c <= color::c_max(lit.l, lit.h_deg) + 1e-5, "within gamut's budget: {lit:?}");
        }
    }
}

#[test]
fn an_empty_icon_takes_the_default() {
    assert_eq!(default_space_emoji("a"), "\u{1F30A}", "97 % 8 = 1");
    assert_eq!(default_space_emoji(""), "\u{1FA90}");
}
