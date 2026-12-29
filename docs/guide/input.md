# Pointer and keyboard

Hear presses, keys and shortcuts on the element they're about. What nobody wants goes back to the host.

## Presses

`.on_press(..)` is a click, a tap, or Enter and Space when the element has focus. Give it a role and a label, and it works for assistive technology too.

A finger's tap presses too. Swipes, pinches and drags by finger are [gestures](crate::guide::touch); with a mouse or trackpad, a primary-button press and drag is one finger.

Need more? `.on_pointer_down(..)`, `.on_pointer_move(..)`, `.on_click(..)`, `.on_context_menu(..)` and `.on_release(..)` get a [`Pointer`](crate::Pointer) with the position, the button, the click count and the keys held down. They run on the element that was hit, then on each one around it, until a handler calls [`act.stop()`](crate::Act::stop). `.capture()` keeps the pointer for as long as the button is down.

## Keys

`.on_key(..)` hears keys while focus is on the element or inside it. Press a square, then use the arrow keys:

```rust,live
use secant::prelude::*;

const SIDE: i32 = 5;

fn board(cx: &mut Cx) -> El {
    let at = cx.state("at", || (2i32, 2i32));

    let rows = (0..SIDE).map(|y| {
        row().key(y.to_string()).gap(6.0).children((0..SIDE).map(move |x| {
            el().key(x.to_string()).size(30.0, 30.0).radius(9.0).squircle()
                .fill(Tok::Raised).hover(|el| el.fill(Tok::Hover)).animate(motion::STATE_OUT)
                .on_press(move |act| at.set(act, (x, y)))
        }))
    });
    let (x, y) = at.get(cx);

    column().gap(6.0).label("Board").focusable().focus_ring(false)
        .children(rows)
        .child(
            el().size(30.0, 30.0).left(x as f32 * 36.0).top(y as f32 * 36.0)
                .radius(9.0).squircle().fill(Tok::Accent)
                .pass_through().animate(motion::SNAPPY),
        )
        .on_key(move |act, press| {
            let (dx, dy) = match press.key {
                Key::Left => (-1, 0),
                Key::Right => (1, 0),
                Key::Up => (0, -1),
                Key::Down => (0, 1),
                _ => return Handled::No,
            };
            at.update(act, |at| {
                *at = ((at.0 + dx).clamp(0, SIDE - 1), (at.1 + dy).clamp(0, SIDE - 1));
            });
            Handled::Yes
        })
}
```

`Handled::No` matters. The key carries on to the element outside, and then to the host. That's how a browser can pass it to the page.

## Shortcuts

```rust
# use secant::prelude::*;
# fn app(cx: &mut Cx) -> El {
# let (address, content) = (cx.target("address"), el());
content.shortcut("cmd-l", move |act| address.focus(act))
# }
```

The nearest one to the focus wins, so a dialog can have its own Escape.

## Focus

`.focusable()` puts an element in the Tab order. `.focus_scope()` keeps Tab inside. `.keeps_focus_inside()` on a list or page hands focus to a neighbour when the focused element leaves it, and `.page_keys(area)` on a page lets Page Up and Down, Home, End and the arrows move its scroll area from anywhere in it. To move focus from a handler, hold a [`Target`](crate::Target):

```rust
use secant::prelude::*;

fn search(cx: &mut Cx) -> El {
    let query = cx.state("query", String::new);
    let input = cx.target("input");
    row()
        .child(field(query).target(input).label("Search"))
        .child(text("Clear").on_press(move |act| {
            query.set(act, String::new());
            input.focus(act);
        }))
}
```

The focus ring shows for the keyboard and stays away for the mouse.
