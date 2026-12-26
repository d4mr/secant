# Color

Give Secant one color. Every surface, line and word follows from it, and stays readable.

## Ask for a role

A view never names a color. It asks for a surface with [`Tok`](crate::theme::Tok) and for text with [`Ink`](crate::theme::Ink).

```rust
# use secant::prelude::*;
# let card =
column().padding(16.0).fill(Tok::Raised)
    .child(text("Rain by evening"))
    .child(text("Take the boat").ink(Ink::Quiet));
```

## One seed

A theme is a [`Seed`](crate::color::Seed), which is a lightness, a fullness and a hue, plus light or dark. Pick a hue:

```rust,live
use secant::prelude::*;
use secant::theme::Theme;

fn swatches(cx: &mut Cx) -> El {
    let hue = cx.state("hue", || 30.0f32);
    let theme = Theme::resolve(ThemeSpec {
        seed: Seed::new(0.30, 0.8, hue.get(cx)),
        appearance: Appearance::Dark,
    });

    let dots = [30.0, 80.0, 150.0, 210.0, 281.0, 340.0].map(|h| {
        el().size(28.0, 28.0).radius(14.0)
            .fill(Oklch::new(0.72, 0.13, h))
            .scale(if hue.get(cx) == h { 1.2 } else { 1.0 })
            .animate(motion::BOUNCY)
            .role(Role::Radio).label(format!("Hue {h}")).selected(hue.get(cx) == h)
            .cursor(Cursor::Pointer)
            .on_press(move |act| hue.set(act, h))
    });

    // Everything in here is built and painted in the theme above.
    let card = cx.themed(&theme, |_| {
        column().width(300.0).padding(20.0).gap(6.0)
            .radius(20.0).squircle().fill(Tok::Surface).hairline(Tok::Border)
            .children([
                text("Rain by evening").font_size(19.0).weight(650.0),
                text("Bring the good umbrella.").ink(Ink::Quiet),
                row().padding_xy(14.0, 9.0).margin_sides([0.0, 12.0, 0.0, 0.0])
                    .radius(11.0).squircle().fill(Tok::Accent).justify(Justify::Center)
                    .child(text("Take the boat").weight(600.0)),
            ])
    });

    column().gap(20.0).align(Align::Center).child(card).child(row().gap(12.0).children(dots))
}
```

The words on the button and the words on the card are both `Ink::Primary`. They come out different, because each is solved for what it sits on.

## Why it stays readable

Contrast is measured with an approximation of [APCA](https://git.apcacontrast.com/), which works on how light a color looks. Primary, quiet and accent ink reach 60 on that scale on every surface of every theme. Secant's tests go through more than 17,000 themes to hold it to that. [`Theme::audit`](crate::theme::Theme::audit) runs the same check on one of yours.

Code has inks of its own, told apart by hue: `.ink(Syntax::Keyword)`, `Syntax::String`, `Syntax::Comment` and the rest of [`Syntax`](crate::theme::Syntax). They are solved the same way, and the same check covers them..

A seed asks for a share of the color available at its lightness, never for an amount. So no theme can go neon.

## Your own colors

A favicon or a chart brings its own color. [`Paint::rgb8`](crate::theme::Paint::rgb8) and [`Oklch`](crate::color::Oklch) paint exactly what they say. Ink on top is still solved against it.
