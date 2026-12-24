//! Fonts named at run time, the installed families, and ink bounds.

use secant::text::{Font, families, has_family, ink_bounds, shape_line_in};

fn face(text: &str, font: Font) -> Option<(u64, u32)> {
    shape_line_in(text, font, 13.0, 400.0).runs.first().map(|r| (r.font.data.id(), r.font.index))
}

#[test]
fn a_family_named_at_run_time_is_kept_once() {
    let config = String::from("Menlo");
    let (Font::Family(a), Font::Family(b)) = (Font::named(&config), Font::named(&config.clone())) else { panic!("a named family") };
    assert!(std::ptr::eq(a, b), "the same name is stored once");
    assert_eq!(a, "Menlo");
    let Font::Family(other) = Font::named("Georgia") else { panic!() };
    assert!(!std::ptr::eq(a, other));
    if cfg!(target_os = "macos") {
        assert_eq!(face("MMMM", Font::named(&config)), face("MMMM", Font::Family("Menlo")));
        assert_ne!(face("MMMM", Font::named(&config)), face("MMMM", Font::System), "set in Menlo, not the UI font");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn installed_families_can_be_listed_and_asked_for() {
    let names = families();
    for name in ["Menlo", "Helvetica", "Georgia"] {
        assert!(names.iter().any(|n| n == name), "{name} in {} families", names.len());
        assert!(has_family(name), "{name}");
    }
    assert!(names.windows(2).all(|w| w[0] < w[1]), "sorted, once each");
    assert!(names.iter().all(|n| !n.starts_with('.')), "no hidden system families");
    assert!(!has_family("No Such Family 4417"));
    assert!(!names.iter().any(|n| n == "No Such Family 4417"));
}

#[test]
fn ink_bounds_are_where_the_glyphs_draw() {
    let size = 100.0;
    let shaped = shape_line_in("M", Font::System, size, 400.0);
    let baseline = shaped.decorations[0].baseline;
    let advance = shaped.width;
    let m = ink_bounds("M", Font::System, size, 400.0).expect("M is inked");
    assert!((m[1] + m[3] - baseline).abs() < 1.0, "M stands on the baseline: {m:?}, baseline {baseline}");
    assert!(m[3] > 0.6 * size && m[3] < 0.8 * size, "a capital's height: {m:?}");
    assert!(m[0] > 0.0 && m[0] + m[2] < advance, "inside its advance (side bearings): {m:?} of {advance}");

    let dot = ink_bounds(".", Font::System, size, 400.0).unwrap();
    assert!((dot[1] + dot[3] - baseline).abs() < 1.0 && dot[3] < 0.2 * size, "a period sits on the baseline: {dot:?}");
    let under = ink_bounds("_", Font::System, size, 400.0).unwrap();
    assert!(under[1] > baseline, "an underscore is below it: {under:?}");
    let o = ink_bounds("o", Font::System, size, 400.0).unwrap();
    assert!(o[1] + o[3] > baseline, "round letters overshoot the baseline: {o:?}");
    assert!(o[1] + o[3] - baseline < 0.03 * size, "by a little: {o:?}");

    // A run of glyphs unions; a space has no ink.
    let mo = ink_bounds("M.", Font::System, size, 400.0).unwrap();
    assert_eq!(mo[0], m[0]);
    assert!(mo[0] + mo[2] > m[0] + m[2]);
    assert_eq!(ink_bounds(" ", Font::System, size, 400.0), None);
    assert_eq!(ink_bounds("", Font::System, size, 400.0), None);
}

#[test]
fn unreadable_bundled_font_reports_its_alias() {
    use secant::prelude::*;
    let spec = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.), appearance: Appearance::Light };
    let ui = Ui::new_with_fonts(spec, |_| el(), &[("Missing", b"not an OpenType font")]);
    assert_eq!(ui.err(), Some("Missing"));
}

#[cfg(target_os = "macos")]
#[test]
fn bundled_family_is_private_to_one_ui() {
    use secant::prelude::*;
    let spec = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.), appearance: Appearance::Light };
    let bytes = std::fs::read("/System/Library/Fonts/SFNSMono.ttf").unwrap().leak();
    let root = |_: &mut Cx| text("Tidy").font(Font::Family("Private Test Family"));
    let mut custom = Ui::new_with_fonts(spec, root, &[("Private Test Family", bytes)]).unwrap();
    let mut other = Ui::new(spec, root);
    for (ui, bundled) in [(&mut custom, true), (&mut other, false)] {
        ui.frame(200., 60., 1. / 60.);
        let font = &ui.scene().texts().next().unwrap().shaped.runs[0].font;
        assert_eq!(font.data.data() == bytes, bundled);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_system_font_of_ones_own_is_what_plain_text_is_set_in() {
    use secant::prelude::*;
    let spec = ThemeSpec { seed: Seed::new(0.3, 0.6, 265.), appearance: Appearance::Light };
    let bytes = std::fs::read("/System/Library/Fonts/SFNSMono.ttf").unwrap().leak();
    let mut ui = Ui::new_with_fonts(spec, |_: &mut Cx| text("Tidy"), &[("House Face", bytes)]).unwrap();
    assert_eq!(ui.set_system_font(&["House Face", "No Such Family 4417"]), Err("No Such Family 4417"));
    ui.set_system_font(&["House Face"]).unwrap();
    ui.frame(200., 60., 1. / 60.);
    assert_eq!(ui.scene().texts().next().unwrap().shaped.runs[0].font.data.data(), &*bytes);
}
