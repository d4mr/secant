# Secant Shell

A window host, so a Secant app or demo is one `cargo run`.

```rust,no_run
use secant::prelude::*;
use secant_shell::{Translucency, Window};

fn app(_: &mut Cx) -> El {
    column().padding(24.0).child(text("Hello"))
}

fn main() {
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    secant_shell::run(Window::new("Depth").size(900.0, 700.0).translucent(Translucency::SystemBlur), theme, app);
}
```

An app that owns its views does not need this crate. The shell is one host built
on core's public API; `examples/host` is another, in Objective-C.

## Demos

```sh
cargo run -p secant-shell --example gallery               # the kit's controls
cargo run -p secant-shell --example gallery -- --light --seed 2
cargo run -p secant-shell --example chrome                # the kit's browser chrome
cargo run -p secant-shell --example depth                 # three translucent windows
cargo run -p secant-shell --example depth -- --window glass   # the system glass, where macOS has it
```

`--help` lists the flags.

## What the shell owns

- **Windows**: a transparent title bar with the traffic lights where the app says,
  sizes, and any number of windows (`Shell::new().window(..).window(..)`).
- **The clock**: a display link that runs while something moves and stops when
  nothing does.
- **Pacing**: `gpu::Pacing::default()`. `SECANT_PACING` picks another
  configuration, `SECANT_BENCH=pacing` compares them on your display, and
  `SECANT_FRAME_LOG=1` prints input-to-glass latency each second.
- **Input**: pointer, scroll phases, keys, the input method, cursors and the
  clipboard. A press on bare chrome moves the window.
- **Light and dark**: follows the system, or `.appearance(AppearanceMode::Light)`.
- **Translucency**: `None`, `SystemBlur` (an `NSVisualEffectView` behind the
  surface) or `Glass` (`NSGlassEffectView`, with the blur where it is missing).
  `.host_band(secant_kit::host_band)` tells the ink solver what that blur can show.
- **VoiceOver**, through core's adapter.

## Scripted runs

A `Script` drives the windows for tests and agents, then exits:

```rust,no_run
use secant::prelude::*;
use secant_shell::Script;

let script = Script::new()
    .stage()                       // a colorful backdrop under translucent windows
    .settle()
    .click("Count")                // input by accessibility label
    .type_text("hello")
    .key(Key::Escape, Modifiers::NONE)
    .capture("out/window.png")     // the window, its blur and what is behind
    .tree("out/tree.json");
```

A scripted run opens its windows on the off-screen display that
`SECANT_OFFSCREEN_DISPLAY` names, never takes focus, and ignores real pointer
events. Without that variable it stops and says how to start a display:

```sh
export SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*"display":\([0-9]*\).*/\1/')
```

`--onscreen` uses the real screen. `SECANT_SHELL=headless` runs the same script with
no window server, and draws a stand-in for the system's blur.

## Why AppKit directly

What these windows need sits under a cross-platform window library: the blur under
a transparent Metal view, the traffic lights, a display link that pauses, the input
method's candidate window, and drags decided press by press. The shell talks to
AppKit through `objc2` for them. `Backend` is a trait, so another platform is one
more implementation.
