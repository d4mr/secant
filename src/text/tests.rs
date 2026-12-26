//! Where a long line is cut, the language it is in, and scripts that need
//! more room.

use super::*;

const ADDRESS: &str = "https://example.org/a/long/path/to/some/page.html";

fn cut(words: &str, cut: Cut, width: f32) -> Rc<ShapedText> {
    TextSystem::default().shape_truncated(words, TextStyle { truncate: true, cut, ..TextStyle::default() }, None, width)
}

#[test]
fn a_line_is_cut_where_it_is_told() {
    let [end, middle, start] = [Cut::End, Cut::Middle, Cut::Start].map(|how| {
        let shaped = cut(ADDRESS, how, 150.0);
        assert!(shaped.width <= 150.5 && shaped.width > 130.0, "{how:?}: {} {}", shaped.shown, shaped.width);
        shaped.shown.clone()
    });
    assert!(end.starts_with("https") && end.ends_with('…'), "{end}");
    assert!(middle.starts_with("https") && middle.ends_with(".html") && middle.contains('…'), "{middle}");
    assert!(start.starts_with('…') && start.ends_with(".html"), "{start}");
}

#[test]
fn what_fits_is_whole_and_no_room_is_no_panic() {
    for how in [Cut::Middle, Cut::Start] {
        assert_eq!(cut("abc", how, 150.0).shown, "abc");
        cut(ADDRESS, how, 0.0);
        cut("", how, 10.0);
        // A family is one character.
        let family = "👨‍👩‍👧‍👦";
        let shown = cut(&family.repeat(4), how, 50.0).shown.clone();
        assert!(shown.replace(family, "").trim() == "…", "{shown}");
    }
}

#[test]
#[cfg(target_os = "macos")]
fn han_characters_follow_the_language() {
    let shape = |lang: &str| {
        let style = TextStyle { lang: Language::parse(lang).ok(), size: 40.0, ..TextStyle::default() };
        let shaped = TextSystem::default().shape("直骨", style, None);
        let run = &shaped.runs[0];
        (run.font.data.id(), run.font.index, run.glyphs.iter().map(|glyph| glyph.0).collect::<Vec<_>>())
    };
    assert_ne!(shape("ja"), shape("zh-Hans"));
}

#[test]
#[cfg(target_os = "macos")]
fn tall_scripts_get_the_lines_they_need() {
    let mut system = TextSystem::default();
    let mut height = |words: &str| system.shape(words, TextStyle::default(), None).height;
    let latin = height("Ag");
    for (words, tall) in [("日本語", false), ("مرحبا", false), ("Привет", false), ("မြန်မာ", true), ("ខ្មែរ", true)] {
        assert_eq!(height(words) > latin, tall, "{words}: {} and {latin}", height(words));
    }
}
