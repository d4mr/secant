# Paint and glass

Gradients, shadows, soft corners and blur are all numbers on an element, and all of them can move.

## Fills, edges and shadows

A [`Gradient`](crate::paint::Gradient) goes wherever a color does. Shadows stack, and a [`Paint::Shade`](crate::theme::Paint::Shade) shadow is a deeper tone of whatever it falls on. Point at these:

```rust,live
use secant::prelude::*;

fn tiles(_: &mut Cx) -> El {
    let dusk = Gradient::linear(155.0)
        .stop(0.0, Oklch::new(0.80, 0.12, 62.0))
        .stop(0.5, Oklch::new(0.62, 0.17, 350.0))
        .stop(1.0, Oklch::new(0.42, 0.17, 285.0));
    let wheel = Gradient::conic([0.5, 0.5], 0.0)
        .stop(0.0, Tok::Accent).stop(0.5, Tok::Sunken).stop(1.0, Tok::Accent);
    let lift = [
        Shadow::drop(1.0, 2.0).paint(Paint::black(0.4)),
        Shadow::drop(12.0, 28.0).paint(Paint::Shade { dl: -0.2, chroma: 1.3, alpha: 0.7 }),
    ];

    row().gap(18.0).children([
        tile("Gradient").fill(dusk).grain(0.08),
        tile("Lifted").fill(Tok::Raised).shadows(lift).hairline(Paint::white(0.14)),
        tile("Conic").fill(wheel),
    ])
}

fn tile(name: &str) -> El {
    el().key(name).label(name).size(88.0, 112.0).radius(24.0).squircle()
        .hover(|el| el.translate(0.0, -6.0).rotate(-2.0))
        .animate(motion::BOUNCY)
}
```

`.hairline(..)` is one device pixel on every display. `.squircle()` eases into its corners the way the Mac's own windows do.

## Glass

[`.backdrop(..)`](crate::El::backdrop) works on whatever is painted behind an element. Blur alone leaves text to luck, so `.lightness(lo, hi)` squeezes what shows through into a band, and ink is solved against all of it. Drag the pane:

```rust,live
use secant::prelude::*;

fn pane(cx: &mut Cx) -> El {
    let at = cx.state("at", || (92.0f32, 34.0f32));
    let held = cx.state("held", || None::<(f32, f32)>);
    let (x, y) = at.get(cx);

    let glass = Backdrop::blur(18.0).saturate(1.6).lightness(0.16, 0.42).refract(2.0);
    let lamp = |x, y, size: f32, hue| {
        el().size(size, size).left(x).top(y).radius(size / 2.0).fill(Oklch::new(0.78, 0.15, hue))
    };

    el().size(340.0, 180.0).radius(20.0).squircle().clip().fill(Tok::Sunken)
        .child(lamp(20.0, 18.0, 96.0, 60.0))
        .child(lamp(128.0, 78.0, 84.0, 350.0))
        .child(lamp(226.0, 22.0, 100.0, 200.0))
        .child(
            column().size(160.0, 104.0).padding(16.0).gap(4.0)
                .left(0.0).top(0.0).translate(x, y)
                .radius(18.0).squircle().backdrop(glass).hairline(Paint::white(0.22))
                .cursor(Cursor::Grab).capture()
                .on_pointer_down(move |act, p| held.set(act, Some((p.x - x, p.y - y))))
                .on_pointer_move(move |act, p| if let Some((dx, dy)) = held.get(act) {
                    at.set(act, ((p.x - dx).clamp(8.0, 172.0), (p.y - dy).clamp(8.0, 68.0)));
                })
                .on_release(move |act, _| held.set(act, None))
                .child(text("Still readable").weight(650.0))
                .child(text("Over any of them.").ink(Ink::Quiet)),
        )
}
```

The pane moves by [`.translate(..)`](crate::El::translate), which takes everything inside along. Move a box by its place in the layout instead, and anything inside that has a spring of its own trails behind.

`secant-kit` has five kinds of glass ready made. See [`Material`](https://tangent.place/secant/framework/kit/material/).

## A hole to look through

[`.cut()`](crate::El::cut) erases the element's shape from everything painted before it. In an app that draws under Secant, that's a window. It's how a web page shows inside Tangent.
