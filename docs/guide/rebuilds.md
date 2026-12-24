# What runs again, and when

A frame where nothing changed runs no views at all. When something did change, you can keep the work to what it touched.

## What causes a build

Writing a state or a model, moving focus, starting or ending a drag, and a new size. Those run the root view again.

These never do: a spring moving, a list scrolling, a caret blinking, a hover restyle, a [`Cycle`](crate::motion::Cycle).

## Keep what didn't change

[`cx.memo(key, props, view)`](crate::Cx::memo) runs its view again only when `props` differ, or when something the view read through `cx` did. Press a square, open Inspect, and see how many views ran.

```rust,live
use secant::prelude::*;

#[derive(Clone, Default)]
struct Lit(Vec<usize>);

fn window_panes(cx: &mut Cx) -> El {
    let rows = (0..6).map(|y| {
        let panes: Vec<El> = (0..10).map(|x| pane(cx, y * 10 + x)).collect();
        row().key(y.to_string()).gap(5.0).children(panes)
    });
    column().gap(5.0).children(rows)
}

fn pane(cx: &mut Cx, i: usize) -> El {
    cx.memo(i, i, |cx, &i| {
        // This pane runs again when its own answer changes.
        let lit = cx.select::<Lit, _>(move |lit| lit.0.contains(&i));
        el().size(27.0, 27.0).radius(7.0).squircle()
            .fill(if lit { Oklch::new(0.83, 0.14, 78.0).into() } else { Paint::Tok(Tok::Raised) })
            .animate(motion::SMOOTH)
            .role(Role::Checkbox).label(format!("Window {i}")).selected(lit)
            .cursor(Cursor::Pointer)
            .on_press(move |act| act.update::<Lit>(|lit| {
                if lit.0.contains(&i) { lit.0.retain(|n| *n != i) } else { lit.0.push(i) }
            }))
    })
}
```

Sixty panes read the same model. One press runs one of them.

- Put everything the view uses in `props`, unless it reads it through `cx`. A value that's captured and left out goes stale.
- [`cx.select`](crate::Cx::select) reads one part of a model, so a change to the rest doesn't matter.

## Look at the numbers

[`ui.stats()`](crate::Ui::stats) counts builds, views run and reused, and texts shaped. [`ui.frame_times()`](crate::Ui::frame_times) says where the last frame spent its time. Inspect shows the counts here.
