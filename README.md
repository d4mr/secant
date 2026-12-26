# Secant

Secant is a GPU-rendered UI framework for Rust that draws inside an app you
already have. A tangent touches a curve; a secant cuts through it.

You write plain functions that return what should be on screen. Secant lays
them out, animates between one state and the next, and draws them into a
surface you own. [Tangent](https://tangent.place), a web browser, is built
with it.

This is a pre-release: the API changes, and it runs on macOS and iOS (Metal)
today.

```rust
use secant::prelude::*;

#[derive(Clone, PartialEq)]
struct Tab { id: u32, title: String }

#[derive(Clone, Default)]
struct Tabs { open: Vec<Tab>, active: u32 }

fn tab_strip(cx: &mut Cx) -> El {
    let tabs = cx.read::<Tabs>(); // shared state, found by its type
    column().gap(4.0).children(each(cx, &tabs.open, |tab| tab.id, |_, tab| {
        let id = tab.id;
        row().padding_xy(12.0, 8.0).radius(8.0)
            .role(Role::Tab).selected(id == tabs.active)
            .fill(if id == tabs.active { Paint::Tok(Tok::Raised) } else { Paint::Clear })
            .hover(|el| el.fill(Tok::Hover))
            .animate(motion::SNAPPY)
            .on_press(move |act| act.update::<Tabs>(|tabs| tabs.active = id))
            .child(text(tab.title.clone()))
    }))
}
```

## How it works

- **A view is a function**, `fn(&mut Cx) -> El`. There is no macro and no
  trait to implement.
- **State has a name and lives outside views.** `cx.state("open", ..)` is found
  by its path in the tree, not by the order of calls.
- **Views read and handlers write.** Handlers run between frames, never during
  a build.
- **Views say where things belong; springs take them there.** Animation frames
  do not run the view again.
- **Views name color roles, not colors.** Text is solved against the surface it
  sits on, so it stays readable on every theme.
- **The host owns the surface and the clock.** There is no run loop to hand
  over: send input, ask for a frame, draw the scene.
- **Everything on screen can be read as data**: tests, agents and assistive
  technology use the same tree.
- **An edit shows while the program runs.** Save a view and it changes in
  place, with its state kept.

## Try it

Secant needs Rust 1.95 or later. Add it to an app:

```sh
cargo add secant secant-kit secant-shell
```

Or clone it and run an example:

```sh
cargo run --example tabs -- --out tabs.png       # headless, writes a PNG
cargo run -p secant-shell --example gallery      # the kit's controls in a window
cargo run -p secant-shell --example depth        # translucent windows
```

## Hot reload

```sh
tools/dev.sh gallery -p secant-shell
```

This builds a program, runs it on the Mac or in the iPhone simulator, and puts
each saved edit to a view into it while it runs. States, models, focus and
scroll offsets stay. An edit that doesn't compile shows its error in the
program until it does. Command-Shift-I shows the element under the pointer and
what each frame costs. It needs a Mac with Apple silicon, Xcode's command line
tools and a clone of this repository; call the script by its path from your own
app's directory. The [hot reload guide](docs/guide/hot-reload.md) says what an
edit keeps and what restarts the program.

## What is here

| Crate | What it is |
| --- | --- |
| `secant` | the core: views, state, layout, text, color, input, motion and the renderer |
| [`secant-kit`](kit/README.md) | materials, finishes, controls and browser chrome, on the core's public API |
| [`secant-shell`](shell/README.md) | a macOS window host, so an app is one `cargo run` |
| [`secant-ios`](ios/README.md) | a `UIView` for a UIKit or SwiftUI app |
| [`secant-editor`](editor/README.md) | a code editor, streaming markdown and a terminal |

## Learn it

The guide reads best [on the site](https://tangent.place/secant/), where its examples run and its links to the API
work. These are its pages:

- [Your first view](docs/guide/first-view.md),
  [views and elements](docs/guide/views.md), [state](docs/guide/state.md),
  [layout](docs/guide/layout.md)
- [Text and fields](docs/guide/text.md), [color](docs/guide/color.md),
  [paint and glass](docs/guide/paint.md), [motion](docs/guide/motion.md)
- [Pointer and keyboard](docs/guide/input.md),
  [touch and gestures](docs/guide/touch.md),
  [scrolling and long lists](docs/guide/lists.md),
  [drag and drop](docs/guide/drag.md), [layers](docs/guide/layers.md)
- [Work that takes time](docs/guide/tasks.md),
  [what runs again](docs/guide/rebuilds.md),
  [testing](docs/guide/testing.md),
  [hot reload](docs/guide/hot-reload.md),
  [accessibility](docs/guide/accessibility.md)
- [Put Secant in your app](docs/guide/hosting.md), and the longer notes in
  [embedding](docs/embedding.md)

The guide is also at <https://tangent.place/secant/framework/>, where its
examples run on the page.

## Limits

- Only macOS and iOS (Metal) have a host and an accessibility adapter. The core
  also compiles to WebAssembly. Windows and Linux have not been run.
- A field sets all its text in one font and weight.
- Gestures answer fingers, not yet a mouse or trackpad.
- On macOS, VoiceOver hears a heading without its level and does not list an
  element's own actions.
- Colors blend in gamma-encoded sRGB, as in browsers, not in linear light.

## Tests

```sh
cargo test -p secant -p secant-kit -p secant-editor
cargo test -p secant-shell --lib --test headless --test tables
```

The other tests open real windows. They use a virtual display, so nothing appears on
yours, and they stop with instructions when there is none:

```sh
export SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*"display":\([0-9]*\).*/\1/')
cargo test --workspace --exclude secant-term
tools/vdisplay/stop.sh
```

The terminal's own tests need libghostty-vt, which you [build once](editor/README.md#the-terminal).

## License

MIT, see [LICENSE](LICENSE). Work from other projects is credited in
[THIRD_PARTY.md](THIRD_PARTY.md).
