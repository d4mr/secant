//! Phosphor's fill icons, the set offered for spaces (`phosphor:house`
//! and the rest), on their 256-unit box.
//!
//! `phosphor.txt` is generated from
//! phosphor-icons/core@2b75f3ad (MIT: Copyright (c) 2023 Phosphor Icons),
//! one line per icon: its name, a tab, then its shapes separated by `|`,
//! each `F <path>` (filled) or `S<width> <path>` (stroked). Lines are
//! sorted by name.
//!
//! `drawn.txt` holds the kit's own drawings of the icons people give their
//! spaces, one family with [`HOUSE`]: a name, a tab, then one filled path. A
//! drawn icon shows wherever its name does; names never change, so a stored
//! `phosphor:bookmarks` stays valid (and shows the single bookmark). Their
//! sizes and centres are balanced against the house, which
//! `kit/tests/space_icons.rs` checks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::LazyLock;

use secant::vector::{Icon, Path, Shape};

// Keep the persisted house identifier and the generated catalog intact.
// Broader roof shoulders, rounded feet and an arched door stay legible at 16pt.
const HOUSE: &str = "M28 130 C28 114 32 105 45 94 L105 42 Q128 22 151 42 L211 94 C224 105 228 114 228 130 V187 Q228 226 189 226 H169 Q157 226 157 214 V177 C157 138 99 138 99 177 V214 Q99 226 87 226 H67 Q28 226 28 187 Z";

static DATA: &str = include_str!("phosphor.txt");
static DRAWN: &str = include_str!("drawn.txt");

/// The kit's own drawings by name.
static OURS: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| DRAWN.lines().filter_map(|line| line.split_once('\t')).chain([("house", HOUSE)]).collect());

/// Each icon's shapes by name, borrowed from `DATA`: indexed once per
/// process, so a lookup neither scans the file nor allocates.
static SHAPES: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| DATA.lines().filter_map(|line| line.split_once('\t')).collect());

fn line(name: &str) -> Option<&'static str> {
    SHAPES.get(name).copied()
}

thread_local! {
    static MADE: RefCell<HashMap<String, Option<Icon>>> = RefCell::new(HashMap::new());
}

/// Every icon's name, in order.
pub fn phosphor_names() -> impl Iterator<Item = &'static str> {
    DATA.lines().filter_map(|l| l.split('\t').next())
}

/// The Phosphor icon called `name` (`"house"`, not `"phosphor:house"`),
/// made once per thread; `None` for a name Phosphor does not have.
pub fn phosphor(name: &str) -> Option<Icon> {
    MADE.with(|made| {
        made.borrow_mut()
            .entry(name.to_string())
            .or_insert_with(|| {
                if let Some(ours) = OURS.get(name) {
                    return Some(Icon::new([0.0, 0.0, 256.0, 256.0], vec![Path::parse(ours).ok()?.fill()]));
                }
                let shapes: Vec<Shape> = line(name)?
                    .split('|')
                    .filter_map(|shape| {
                        let (how, d) = shape.split_once(' ')?;
                        let path = Path::parse(d).ok()?;
                        Some(match how.strip_prefix('S') {
                            Some(width) => path.stroke(width.parse().unwrap_or(16.0)),
                            None => path.fill(),
                        })
                    })
                    .collect();
                (!shapes.is_empty()).then(|| Icon::new([0.0, 0.0, 256.0, 256.0], shapes))
            })
            .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_file_is_found_under_its_own_name() {
        let mut count = 0;
        for entry in DATA.lines() {
            let (name, shapes) = entry.split_once('\t').expect("a name, a tab, then shapes");
            assert_eq!(line(name), Some(shapes), "{name}");
            let icon = phosphor(name).unwrap_or_else(|| panic!("{name} did not parse"));
            let want = if OURS.contains_key(name) { 1 } else { shapes.split('|').count() };
            assert_eq!(icon.shapes().len(), want, "{name} lost a shape");
            count += 1;
        }
        assert_eq!(count, 1512, "the generated set");
        assert_eq!(SHAPES.len(), count, "no two lines share a name");
        assert_eq!(phosphor_names().count(), count);
    }

    #[test]
    fn every_drawing_replaces_an_icon_of_the_set() {
        assert_eq!(OURS.len(), DRAWN.lines().count() + 1, "no two drawings share a name, and the house is HOUSE");
        for (name, path) in OURS.iter() {
            assert!(line(name).is_some(), "{name} is no name the picker offers");
            assert!(Path::parse(path).is_ok(), "{name} did not parse");
        }
        assert_eq!(OURS["bookmarks"], OURS["bookmark-simple"], "one bookmark, not two");
        assert_eq!(OURS["bookmark"], OURS["bookmark-simple"]);
    }

    #[test]
    fn names_it_does_not_have_are_none() {
        for name in ["", "phosphor:house", "House", "house ", "not-an-icon"] {
            assert_eq!(line(name), None, "{name:?}");
            assert!(phosphor(name).is_none(), "{name:?}");
        }
    }

    #[test]
    fn a_lookup_returns_the_file_s_own_text() {
        let shapes = line("house").expect("Phosphor has a house");
        let start = shapes.as_ptr() as usize;
        let file = DATA.as_ptr() as usize..DATA.as_ptr() as usize + DATA.len();
        assert!(file.contains(&start), "borrowed from the file, not copied");
    }
}
