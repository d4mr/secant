# Secant

Secant is a GPU-rendered UI framework for Rust that draws inside an app you
already have. A tangent touches a curve; a secant cuts through it.

You write plain functions that return what should be on screen. Secant lays
them out, animates between one state and the next, and draws them into a
surface you own. [Tangent](https://tangent.place), a web browser, is built
with it.

This is a pre-release: the API changes, and only macOS (Metal) has a window
host today.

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

## Try it

Secant is not on crates.io. It needs Rust 1.95 or later. Clone it and run an
example:

```sh
cargo run --example tabs -- --out tabs.png       # headless, writes a PNG
cargo run -p secant-shell --example gallery      # the kit's controls in a window
cargo run -p secant-shell --example depth        # translucent windows
```

To use it, depend on the clone by path:

```toml
[dependencies]
secant = { path = "../secant" }
secant-shell = { path = "../secant/shell" }
```

## What is here

| Crate | What it is |
| --- | --- |
| `secant` | the core: views, state, layout, text, color, input, motion and the renderer |
| [`secant-kit`](kit/README.md) | materials, finishes, controls and browser chrome, on the core's public API |
| [`secant-shell`](shell/README.md) | a macOS window host, so an app is one `cargo run` |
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
  [scrolling and long lists](docs/guide/lists.md),
  [drag and drop](docs/guide/drag.md), [layers](docs/guide/layers.md)
- [Work that takes time](docs/guide/tasks.md),
  [what runs again](docs/guide/rebuilds.md),
  [testing](docs/guide/testing.md),
  [accessibility](docs/guide/accessibility.md)
- [Put Secant in your app](docs/guide/hosting.md), and the longer notes in
  [embedding](docs/embedding.md)

The guide is also at <https://tangent.place/secant/framework/>, where its
examples run on the page.

## Limits

- Only macOS (Metal) has a window host and an accessibility adapter. The core
  also compiles to WebAssembly. Windows and Linux have not been run.
- Fields edit plain text. There is no spell checker, and no justified text.
- Assistive technology gets the bounds of a field, not of each character.
- Nested clips intersect as rectangles that keep the inner radius.
- Colors blend in gamma-encoded sRGB, as in browsers, not in linear light.
- There is no hot reload.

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
