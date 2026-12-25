//! The tests in one binary. Each file in this directory used to link its own
//! copy of the renderer, and macOS checks every new binary before it runs.
//!
//! One file on its own: `cargo test -p secant-kit --test elevation`, or
//! `cargo test -p secant-kit --test suite elevation::` to reuse this binary.

mod chrome;
mod components;
mod elevation;
mod gallery;
mod icon_sheet;
mod legibility;
mod materials;
mod notice;
mod parts;
mod peek_badge;
mod row_groups;
mod space_icons;
mod spaces;

/// A file listed in the manifest as `test = false` runs only from here, so
/// the two lists must match. A file in neither is a test binary of its own.
#[test]
fn every_file_left_out_of_cargo_test_runs_here() {
    let manifest = include_str!("../Cargo.toml");
    let left_out: Vec<&str> = manifest
        .lines()
        .filter(|line| line.contains("test = false"))
        .filter_map(|line| line.split("name = \"").nth(1)?.split('"').next())
        .collect();
    let here: Vec<&str> = include_str!("suite.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    assert_eq!(left_out, here);
}
