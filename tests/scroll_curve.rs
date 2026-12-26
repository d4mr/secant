//! The core's scrolling held against UIKit's own.
//!
//! `curves/*.txt` are a real `UIScrollView` on the iOS 27.3 simulator: every
//! touch it had and every offset it showed, written down by the demo app
//! (`testRecordScrolling` and `testRecordBounces` in
//! `ios/examples/demo/tests`). The same touches go into a Secant scroll area
//! here, and its offset has to go the same way.

use secant::prelude::*;

struct Recording {
    /// Width, height and the content's height.
    view: [f32; 3],
    swipes: Vec<Swipe>,
}

struct Swipe {
    touches: Vec<Touch>,
    /// The time and offset of each frame that moved, until the next swipe.
    shown: Vec<(f64, f32)>,
}

impl Swipe {
    fn lifts(&self) -> f64 {
        self.touches.last().unwrap().time
    }

    /// What it did from the lift on: the offset at the last movement, then
    /// frame by frame.
    fn after(&self) -> impl Iterator<Item = &(f64, f32)> {
        self.shown.iter().filter(|(time, _)| *time > self.lifts() + 0.01)
    }
}

fn read(text: &str) -> Recording {
    let mut recording = Recording { view: [0.0; 3], swipes: Vec::new() };
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let n = |i: usize| words[i].parse::<f64>().unwrap();
        match words[0] {
            "view" => recording.view = [n(1) as f32, n(2) as f32, n(3) as f32],
            "touch" => {
                let phase = match words[3] {
                    "began" => TouchPhase::Began,
                    "moved" => TouchPhase::Moved,
                    "ended" => TouchPhase::Ended,
                    other => panic!("no phase {other}"),
                };
                if phase == TouchPhase::Began {
                    recording.swipes.push(Swipe { touches: Vec::new(), shown: Vec::new() });
                }
                recording.swipes.last_mut().unwrap().touches.push(Touch::new(n(2) as u64, phase, n(4) as f32, n(5) as f32, n(1)));
            }
            _ => {
                if let Some(swipe) = recording.swipes.last_mut() {
                    swipe.shown.push((n(1), n(2) as f32));
                }
            }
        }
    }
    recording
}

/// The same finger, coming down where both start to follow it at the same
/// point. UIKit drops what the finger went until it was sure, a whole sample
/// at once: in the recordings the second one, or the first to be over 10
/// points if that is later or was very far. The core is sure after
/// `SLOP * CLEARLY` = 6 points and follows from there, which is a choice of
/// its own and not what is compared here.
fn as_sure(touches: &[Touch]) -> Vec<Touch> {
    let gone = |t: &Touch| t.y - touches[0].y;
    let sure = (1..touches.len()).find(|&i| gone(&touches[i]).abs() > if i == 1 { 40.0 } else { 10.0 }).unwrap();
    let down = touches[sure].y - 6.0 * gone(&touches[sure]).signum();
    let mut same = vec![Touch { y: down, ..touches[0] }];
    same.extend(&touches[sure..]);
    same
}

/// A Secant scroll area given the same touches. Returns, for each swipe, its
/// offset at the lift and in every 60th of a second after it.
fn replay(recording: &Recording) -> Vec<Vec<f32>> {
    let [w, h, content] = recording.view;
    let mut ui = Ui::new(ThemeSpec { seed: Seed::new(0.3, 0.5, 265.0), appearance: Appearance::Light }, move |_| {
        column().key("list").fill_width().fill_height().scroll().child(el().size(w, content).cut().report("content"))
    });
    // Past an end too, where `scroll_state` says it is at the end.
    let offset = |ui: &Ui| -ui.reports()[0].rect[1];
    let step = 1.0 / 60.0;
    let mut now = recording.swipes[0].touches[0].time - 0.5;
    let mut all = Vec::new();
    for (i, swipe) in recording.swipes.iter().enumerate() {
        while now < swipe.touches[0].time - step {
            now += step;
            ui.frame_at(w, h, now);
        }
        let mut shown = Vec::new();
        for touch in &as_sure(&swipe.touches) {
            if touch.phase == TouchPhase::Ended {
                shown.push(offset(&ui));
            }
            ui.input(Input::Touch(*touch));
            now = touch.time;
            ui.frame_at(w, h, now);
        }
        shown.push(offset(&ui));
        let until = recording.swipes.get(i + 1).map_or(now + 4.0, |next| next.touches[0].time - 2.0 * step);
        while now < until {
            now += step;
            ui.frame_at(w, h, now);
            shown.push(offset(&ui));
        }
        all.push(shown);
    }
    all
}

/// Let go past its start, or thrown against it: frame by frame.
#[test]
fn it_comes_back_from_an_end_as_uiscrollview_does() {
    let slow = read(include_str!("curves/uiscrollview.txt"));
    let ends = read(include_str!("curves/uiscrollview-ends.txt"));
    let (slow_ours, ends_ours) = (replay(&slow), replay(&ends));
    let all = slow.swipes.iter().zip(&slow_ours).chain(ends.swipes.iter().zip(&ends_ours));
    let (mut released, mut thrown) = (0, 0);
    for (i, (swipe, ours)) in all.enumerate() {
        let theirs: Vec<f32> = swipe.shown.iter().filter(|(time, _)| *time > swipe.lifts() - 0.04).map(|(_, offset)| *offset).collect();
        let furthest = |offsets: &[f32]| offsets.iter().copied().fold(0.0, f32::min);
        if furthest(&theirs) == 0.0 {
            continue;
        }
        let pulled = theirs[0] < 0.0;
        *(if pulled { &mut released } else { &mut thrown }) += 1;
        let near = |a: f32, b: f32, by: f32, what: &str| assert!((a - b).abs() <= by, "swipe {i}, {what}: {a} is not {b}");
        near(furthest(ours), furthest(&theirs), furthest(&theirs).abs() * 0.03 + 1.5, "the furthest");
        // How long until a tenth of that is left. A frame that shows what
        // the one before did is not in the recording.
        let home = |offsets: &[f32]| {
            let far = furthest(offsets);
            let peak = offsets.iter().position(|o| *o == far).unwrap();
            offsets[peak..].iter().position(|o| *o > far / 10.0).unwrap() as f32
        };
        near(home(ours), home(&theirs), 1.0, "frames to come back in");
    }
    assert!(released >= 7 && thrown >= 2, "{released} and {thrown}");
}

/// Thrown: how far it goes in all from where the finger left it, which is
/// its first speed and how that dies away at once.
#[test]
fn a_throw_goes_as_far_as_uiscrollviews() {
    let recording = read(include_str!("curves/uiscrollview.txt"));
    let ours = replay(&recording);
    let mut thrown = 0;
    for (i, (swipe, ours)) in recording.swipes.iter().zip(&ours).enumerate() {
        let theirs = swipe.after().last().unwrap().1;
        if theirs <= 0.0 {
            continue;
        }
        // Where UIKit had it at the last movement before the lift.
        let held: Vec<_> = swipe.shown.iter().filter(|(time, _)| *time <= swipe.touches[swipe.touches.len() - 2].time + 1e-3).collect();
        let theirs = theirs - held.last().unwrap().1;
        let ours = ours.last().unwrap() - ours[0];
        // The fourth came while the third was hardly over, and went 4%
        // further than its fingers say.
        let share = if i == 3 { 0.06 } else { 0.05 };
        assert!((ours - theirs).abs() < theirs.abs() * share + 2.0, "swipe {i}: {ours} is not {theirs}");
        thrown += 1;
    }
    assert_eq!(thrown, 5);
}
