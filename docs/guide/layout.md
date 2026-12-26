# Layout

Flexbox, in plain numbers. A row or a column hands out space, and its children say how much they'd like.

## Sharing space

`.gap(..)` goes between children and `.padding(..)` around them. Words don't have an inside, so pad the box around a text and not the text. `.justify(..)` places them along the box and `.align(..)` across it.

```rust,live
use secant::prelude::*;

const WAYS: [(&str, Justify); 4] = [
    ("Start", Justify::Start),
    ("Center", Justify::Center),
    ("End", Justify::End),
    ("Between", Justify::Between),
];

fn justify(cx: &mut Cx) -> El {
    let pick = cx.state("pick", || 1usize);

    let boxes = [36.0, 60.0, 44.0].map(|width| {
        el().size(width, 44.0).radius(12.0).squircle().fill(Tok::Accent).animate(motion::BOUNCY)
    });
    let choices = WAYS.iter().enumerate().map(|(i, way)| {
        row().padding_xy(11.0, 7.0).radius(9.0).child(text(way.0))
            .fill(if pick.get(cx) == i { Paint::Tok(Tok::Raised) } else { Paint::Clear })
            .role(Role::Radio).selected(pick.get(cx) == i)
            .cursor(Cursor::Pointer)
            .on_press(move |act| pick.set(act, i))
    });

    column().width(310.0).gap(16.0).children([
        row().fill_width().padding(12.0).gap(8.0)
            .justify(WAYS[pick.get(cx)].1)
            .radius(18.0).squircle().fill(Tok::Sunken)
            .children(boxes),
        row().fill_width().justify(Justify::Between).children(choices),
    ])
}
```

## How big

| Say | And the box is |
| --- | --- |
| nothing | as big as what's in it |
| `.width(240.0)`, `.size(80.0, 24.0)` | exactly that, in points |
| `.fill_width()` | as wide as its parent |
| `.grow()` | whatever's left over |
| `.width_pct(50.0)` | a share of its parent |
| `.min_width(..)`, `.max_width(..)` | held between limits |
| `.aspect(1.6)` | as tall as its width says |

## Pinned to an edge

`.left(..)`, `.top(..)`, `.right(..)` and `.bottom(..)` take an element out of the row and pin it to its parent. `.inset(0.0)` pins all four.

```rust
# use secant::prelude::*;
# fn avatar() -> El { el().size(32.0, 32.0) }
# let badge =
avatar().child(
    el().size(10.0, 10.0).radius(5.0).fill(Tok::Accent)
        .right(-2.0).top(-2.0),
);
```

## A view that knows its size

[`cx.size()`](crate::Cx::size) is the size the view was laid out at. Choose a layout from it, and the choice is made again in the same frame as a resize.

```rust
# use secant::prelude::*;
# fn list() -> El { el() }
# fn detail() -> El { el() }
fn mail(cx: &mut Cx) -> El {
    let narrow = cx.size().is_some_and(|(width, _)| width < 600.0);
    if narrow { list() } else { row().child(list()).child(detail()) }
}
```

## Languages read from the right

In an app whose language is read from right to left, everything is mirrored without a word from you: rows and grids start at the right, `Align::Start` and `TextAlign::Start` are the right edge. Sides that you name stay the sides they are, as in `.padding_sides(..)`, `.left(..)` and margins, and a row that scrolls sideways starts at the left.

| Add | To |
| --- | --- |
| `.turns()` | turn an icon that points along the text: back, forward, send |
| `.mirrored(false)` | leave a part as it is: a player's controls, a number pad, a chart |

[`cx.right_to_left()`](crate::Cx::right_to_left) says which it is, for what you place yourself. The host tells it with [`Preferences`](crate::Preferences).
