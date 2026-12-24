# Views and elements

Build a screen out of a few kinds of box, and split it into functions as it grows.

## Boxes

| Call | What you get |
| --- | --- |
| [`row()`](crate::row) | Children side by side |
| [`column()`](crate::column) | Children one under another |
| [`stack()`](crate::stack) | Children on top of each other |
| [`el()`](crate::el) | A plain box |
| [`text(..)`](crate::text()) | Words |
| [`icon(..)`](crate::icon), [`image(..)`](crate::image) | A vector shape or a picture |
| [`field(..)`](crate::field) | Text someone can edit |

Every one of them is an [`El`](crate::El), so every method works on every element. A view that got too long becomes two functions.

## Lists need a key

[`each`](crate::each) builds one element per item, and asks which item is which. A row's state belongs to its key, so it follows the row wherever it goes. Tick somebody, then shuffle.

```rust,live
use secant::prelude::*;

const GUESTS: [&str; 4] = ["Ada", "Grace", "Hedy", "Katherine"];

fn guests(cx: &mut Cx) -> El {
    let order = cx.state("order", || vec![0, 1, 2, 3]);

    let rows = each(cx, order.get(cx), |id| *id, |cx, id| {
        let here = cx.state("here", || false);
        row().fill_width().height(40.0).padding_xy(14.0, 0.0)
            .align(Align::Center).justify(Justify::Between)
            .radius(12.0).squircle()
            .fill(if here.get(cx) { Tok::Accent } else { Tok::Raised })
            .animate(motion::SMOOTH)
            .role(Role::Checkbox).selected(here.get(cx)).label(GUESTS[id])
            .cursor(Cursor::Pointer)
            .on_press(move |act| here.update(act, |here| *here = !*here))
            .child(text(GUESTS[id]).weight(550.0))
            .child(text(if here.get(cx) { "Here" } else { "Not yet" }).ink(Ink::Quiet))
    });

    column().width(300.0).gap(8.0).children(rows).child(
        row().padding(10.0).role(Role::Button).cursor(Cursor::Pointer)
            .child(text("Shuffle").weight(600.0).ink(Ink::Accent))
            .on_press(move |act| order.update(act, |order| {
                order.rotate_left(1);
                order.swap(0, 2);
            })),
    )
}
```

Nothing here moves a row. The view returns them in a new order, and `.animate(..)` does the rest.

## Under the pointer

`.hover(..)`, `.pressed(..)` and `.focused(..)` restyle an element while that's true. They take a function from the element to the element, and later ones win.

```rust
# use secant::prelude::*;
# let button =
el().fill(Tok::Raised)
    .hover(|el| el.fill(Tok::Accent))
    .pressed(|el| el.opacity(0.8))
    .animate(motion::SNAPPY);
```

A restyle doesn't run the view again. It can change how an element looks and where it's drawn, and it can't change its size or its content.
