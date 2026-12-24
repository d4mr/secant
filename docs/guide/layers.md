# Menus, tooltips and dialogs

Draw something above everything else, and still write it next to the button that opens it.

## Open a menu

`.layer(..)` lifts an element out of its parent. [`Place::MENU`](crate::layer::Place::MENU) hangs it under its parent, flips it when there's no room, and keeps it on the surface.

```rust,live
use secant::prelude::*;

fn weather(cx: &mut Cx) -> El {
    let open = cx.state("open", || false);
    let pick = cx.state("pick", || "Drizzle");

    let menu = open.get(cx).then(|| {
        let items = ["Drizzle", "Proper rain", "Fog", "One cloud"].map(|name| {
            row().fill_width().padding_xy(12.0, 8.0).radius(8.0).child(text(name))
                .hover(|el| el.fill(Tok::Accent)).focusable()
                .role(Role::MenuItem).cursor(Cursor::Pointer)
                .on_press(move |act| {
                    pick.set(act, name);
                    open.set(act, false);
                })
        });
        column().layer(Place::MENU).width(170.0).padding(5.0)
            .radius(13.0).squircle().fill(Tok::Raised).hairline(Tok::Border)
            .shadow(Shadow::drop(10.0, 30.0))
            .role(Role::Menu)
            .animate(motion::SNAPPY)
            .enter(|el| el.opacity(0.0).translate(0.0, -6.0))
            .exit(|el| el.opacity(0.0))
            .on_dismiss(move |act| open.set(act, false))
            .children(items)
    });

    // Room below for the menu to open into.
    column().height(220.0).child(
        row().padding_xy(16.0, 11.0).gap(10.0).radius(12.0).squircle().fill(Tok::Raised)
            .role(Role::Button).label("Weather").expanded(open.get(cx))
            .cursor(Cursor::Pointer)
            .tooltip(|| {
                row().padding_xy(10.0, 6.0).radius(8.0).fill(Tok::Sunken).hairline(Tok::Border)
                    .child(text("Choose tonight's weather").font_size(12.0))
            })
            .on_press(move |act| open.update(act, |open| *open = !*open))
            .child(text(pick.get(cx)).weight(600.0))
            .child(text("↓").ink(Ink::Quiet))
            .children(menu),
    )
}
```

`.on_dismiss(..)` hears Escape and a press anywhere outside.

## Tooltips

`.tooltip(..)` shows a layer after the pointer has rested for half a second. Once one has shown, the next shows at once. Rest on the button above to see it.

## Dialogs

`.modal()` keeps Tab inside, blocks what's under it, takes focus when it appears and gives it back when it goes.

```rust
use secant::prelude::*;

fn confirm(done: impl Fn(&mut Act) + 'static) -> El {
    column().modal().label("Close every tab?")
        .left(80.0).top(60.0).width(280.0).padding(20.0).gap(14.0)
        .radius(18.0).fill(Tok::Raised)
        .child(text("Close every tab?").weight(650.0))
        .child(text("Close them").role(Role::Button).on_press(done))
}
```
