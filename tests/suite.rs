//! The tests in one binary. Each file in this directory used to link its own
//! copy of the renderer, and macOS checks every new binary before it runs.
//!
//! One file on its own: `cargo test -p secant --test paint`, or
//! `cargo test -p secant --test suite paint::` to reuse this binary.
//!
//! `alloc` (a counting allocator), `symbol_fallback` (a global setting) and
//! `macos_access` (needs the main thread) stay in processes of their own.

mod a11y;
mod color;
mod context;
mod core;
mod custom;
mod damage_chrome;
mod damage_text;
mod drag;
mod embed;
mod field;
mod field_parity;
mod field_utf16;
mod focus;
mod focus_change;
mod font_fallback;
mod fonts;
mod gpu;
mod incremental_layout;
mod io_surface;
mod keep;
mod keys;
mod layers;
mod layout;
mod macos_input;
mod memo;
mod mono_upright;
mod needs;
mod paint;
mod pixel_scale;
mod pixels;
mod pointer;
mod press;
mod redraw;
mod rich_spans;
mod rich_text;
mod rings;
mod rounding;
mod scopes;
mod scroll;
mod targets;
mod tasks;
mod text_breadth;
mod text_parity;
mod theme_scope;
mod timers;
mod transitions;
mod vector;
mod waker;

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
