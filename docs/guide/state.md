# State

Views read. Handlers write. State has a name and lives outside both.

## State that belongs to a view

[`cx.state(name, init)`](crate::Cx::state) finds the state called `name` in the current view, or makes it. It's looked up by its path in the tree, like `tabs/42/open`, and never by the order of the calls. So you can put one inside an `if`.

Wrap a reusable part in [`cx.component(..)`](crate::Cx::component) and its names are its own. These two both keep an `open`:

```rust,live,height=250
use secant::prelude::*;

fn disclosure(cx: &mut Cx, title: &str, body: &str) -> El {
    cx.component(title, |cx| {
        let open = cx.state("open", || false);
        column().key(title).fill_width().padding(14.0).gap(8.0)
            .radius(14.0).squircle().fill(Tok::Raised).clip()
            .animate(motion::SMOOTH)
            .role(Role::Button).label(title).expanded(open.get(cx))
            .cursor(Cursor::Pointer)
            .on_press(move |act| open.update(act, |open| *open = !*open))
            .child(text(title).weight(620.0))
            .children(open.get(cx).then(|| {
                text(body).ink(Ink::Quiet).wrap().enter(|el| el.opacity(0.0))
            }))
    })
}

fn answers(cx: &mut Cx) -> El {
    column().width(320.0).gap(10.0).children([
        disclosure(cx, "Where does it live?", "In a store beside the tree, under this view's path."),
        disclosure(cx, "When does it go?", "When the view that named it leaves the tree."),
    ])
}
```

## State everybody shares

A model is any type that is `Clone` and `Default`. Views find it by its type, and nobody passes it down.

```rust
use secant::prelude::*;

#[derive(Clone, Default)]
struct Player { playing: bool, volume: f32 }

fn play_button(cx: &mut Cx) -> El {
    let player = cx.read::<Player>();
    text(if player.playing { "Pause" } else { "Play" })
        .on_press(|act| act.update::<Player>(|p| p.playing = !p.playing))
}
```

The host reads and writes the same models with [`ui.read`](crate::Ui::read) and [`ui.update`](crate::Ui::update), and hands over the first one with [`ui.provide`](crate::Ui::provide). When there are several of one kind, a [`ModelHandle`](crate::ModelHandle) says which.

## Values for everything below

[`cx.provide(value, ..)`](crate::Cx::provide) sets a value for the views built inside it, and [`cx.context()`](crate::Cx::context) reads the nearest one.

```rust
use secant::prelude::*;

#[derive(Clone, Copy, Default, PartialEq)]
enum Density { #[default] Regular, Compact }

fn line(cx: &mut Cx) -> El {
    el().height(if *cx.context::<Density>() == Density::Compact { 24.0 } else { 32.0 })
}

fn sidebar(cx: &mut Cx) -> El {
    cx.provide(Density::Compact, |cx| line(cx))
}
```

Nothing else flows down. An element looks the way its own view says, wherever you put it.

## Who may write

A view gets a [`Cx`](crate::Cx), which can't change anything. A handler gets an [`Act`](crate::Act), and runs between frames. So a frame never sees half a change, and a view can't set off another build by being built.
