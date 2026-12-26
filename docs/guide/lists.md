# Scrolling and long lists

Any box can scroll. A long one builds only the rows you can see.

## Scroll a box

`.scroll()` makes a column scroll up and down, or a row sideways. It needs a size to scroll inside, such as `.height(..)` or `.grow()`. The offset is the runtime's to keep, so scrolling moves what's there and doesn't run the view. A wheel, a trackpad and a [finger](crate::guide::touch) each scroll it the way they do on their own system.

## A hundred thousand rows

[`virtual_list`](crate::list::virtual_list) knows how many rows there are and how tall each one is. It asks for the ones in view and a few either side.

```rust,live
use secant::list::{VirtualList, virtual_list};
use secant::prelude::*;

fn squares(cx: &mut Cx) -> El {
    let rows = VirtualList::uniform(100_000, 40.0);

    virtual_list(cx, "squares", rows, |_, i| {
        let n = i as u64 + 1;
        row().fill_width().height(40.0).padding_xy(18.0, 0.0)
            .align(Align::Center).justify(Justify::Between)
            .hover(|el| el.fill(Tok::Hover))
            .child(text(format!("{n} squared")).ink(Ink::Quiet))
            .child(text((n * n).to_string()).weight(550.0))
    })
    .size(330.0, 240.0).radius(18.0).squircle().fill(Tok::Raised)
}
```

Open Inspect under the example and scroll. However far you go, only a few dozen elements exist.

Rows of different heights take [`VirtualList::variable`](crate::list::VirtualList::variable). Give rows a [`.key(..)`](crate::list::VirtualList::key) when they can be added or removed above, and what's on screen stays put.

## Fade the edge

An [`OpacityMask`](crate::paint::OpacityMask) fades a list into whatever is behind it. The list still scrolls and hears presses all the way down.

```rust
# use secant::prelude::*;
# let list = column();
# let faded =
list.opacity_mask(OpacityMask::bottom(0.0, 60.0));
```

## Go to a row

A handler can call [`act.scroll_to("Tuesday")`](crate::Act::scroll_to) with a label or a key. Everything around it that scrolls moves by the least it has to.
