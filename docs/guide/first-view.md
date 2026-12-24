# Your first view

A view is a function that returns what should be on screen. This page builds one, puts it in a window and checks it in a test.

## Write it

A view takes a [`Cx`](crate::Cx) and returns an [`El`](crate::El). There's no macro to learn and no trait to implement.

```rust,live
use secant::prelude::*;

fn counter(cx: &mut Cx) -> El {
    let count = cx.state("count", || 0);

    row().gap(16.0).align(Align::Center).children([
        round("−", "Take one away", move |act| count.update(act, |n| *n -= 1)),
        text(count.get(cx).to_string())
            .font_size(40.0).weight(650.0)
            .width(96.0).text_align(TextAlign::Center),
        round("+", "Add one", move |act| count.update(act, |n| *n += 1)),
    ])
}

fn round(sign: &str, label: &str, press: impl Fn(&mut Act) + 'static) -> El {
    row().size(44.0, 44.0).radius(22.0)
        .align(Align::Center).justify(Justify::Center)
        .fill(Tok::Raised)
        .hover(|el| el.fill(Tok::Accent))
        .press_scale(0.92)
        .animate(motion::SNAPPY)
        .role(Role::Button).label(label)
        .cursor(Cursor::Pointer)
        .on_press(press)
        .child(text(sign).font_size(20.0))
}
```

Three things to notice:

- `cx.state("count", ..)` keeps the number outside the function. The view reads it and the handlers change it.
- `Tok::Raised` and `Tok::Accent` are roles. The [theme](crate::guide::color) decides which colors they are.
- `.animate(..)` is all the motion there is to write. The view says what the button looks like under the pointer, and a spring takes it there.

## Put it in a window

`secant-shell` opens a window and runs the clock, so an app of your own is one `cargo run`:

```rust,ignore
use secant::prelude::*;
use secant_shell::Window;

fn main() {
    let theme = ThemeSpec { seed: Seed::new(0.24, 0.6, 281.0), appearance: Appearance::Dark };
    secant_shell::run(Window::new("Counter").size(480.0, 320.0), theme, counter);
}
```

An app that already has a window doesn't need the shell. See [Put Secant in your app](crate::guide::hosting).

## Check it

A [`Ui`](crate::Ui) runs without a window or a GPU. Find things by their label and press them, as a person would.

```rust
use secant::prelude::*;

# fn counter(cx: &mut Cx) -> El {
#     let count = cx.state("count", || 0);
#     row().children([
#         text(count.get(cx).to_string()),
#         el().size(44.0, 44.0).role(Role::Button).label("Add one").on_press(move |act| count.update(act, |n| *n += 1)),
#     ])
# }
let theme = ThemeSpec { seed: Seed::new(0.24, 0.6, 281.0), appearance: Appearance::Dark };
let mut ui = Ui::new(theme, counter);
ui.frame(480.0, 320.0, 0.0);

let (x, y) = ui.find_label("Add one").unwrap();
ui.input(Input::PointerDown { x, y });
ui.input(Input::PointerUp { x, y });
ui.frame(480.0, 320.0, 1.0 / 120.0);

assert!(ui.find_label("1").is_some());
```
