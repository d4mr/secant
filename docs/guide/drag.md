# Drag and drop

Put things in order, or carry a value from one place to another.

## Reorder a list

Give the list a name with `.sortable(..)`, and show it in the order [`reorder`](crate::reorder) says. The others step aside while you drag.

```rust,live
use secant::prelude::*;

#[derive(Clone)]
struct Day(Vec<&'static str>);

impl Default for Day {
    fn default() -> Self {
        Day(vec![
            "Water the plants",
            "Find the other boot",
            "Call the lighthouse",
            "Post the letter",
        ])
    }
}

fn day(cx: &mut Cx) -> El {
    let day = cx.read::<Day>();
    let shown = secant::reorder(&day.0, cx.sorting("day"));

    let rows = each(cx, shown, |job| *job, |_, job| {
        row().fill_width().height(42.0).padding_xy(14.0, 0.0).align(Align::Center)
            .radius(12.0).squircle().fill(Tok::Raised)
            .hover(|el| el.fill(Tok::Accent))
            .animate(motion::SNAPPY).cursor(Cursor::Grab).label(job)
            .child(text(job).weight(550.0))
    });

    column().width(300.0).gap(8.0).children(rows)
        .sortable("day")
        .on_reorder(|act, from, to| act.update::<Day>(|day| {
            let job = day.0.remove(from);
            day.0.insert(to, job);
        }))
}
```

## Carry something

`.draggable(payload)` lifts any value that is `Clone`. `.on_drop::<T>(..)` takes only what it knows, so a tab can't land in a box for colors.

```rust,live
use secant::prelude::*;

#[derive(Clone, Copy)]
struct Hue(f32);

fn paintbox(cx: &mut Cx) -> El {
    let wall = cx.state("wall", || 250.0f32);
    let over = cx.state("over", || false);

    let pots = [25.0, 95.0, 160.0, 330.0].map(|hue| {
        let pot = move || el().size(46.0, 46.0).radius(23.0).fill(Oklch::new(0.74, 0.14, hue));
        pot().key(hue.to_string()).label("Paint pot").cursor(Cursor::Grab)
            .draggable(Hue(hue))
            .drag_preview(move || pot().scale(1.15).shadow(Shadow::drop(8.0, 18.0)))
    });

    column().gap(18.0).align(Align::Center).children([
        row().size(300.0, 104.0).radius(20.0).squircle()
            .align(Align::Center).justify(Justify::Center)
            .fill(Oklch::new(0.55, 0.12, wall.get(cx)))
            .scale(if over.get(cx) { 1.04 } else { 1.0 })
            .animate(motion::SMOOTH)
            .on_drag_enter::<Hue>(move |act| over.set(act, true))
            .on_drag_leave::<Hue>(move |act| over.set(act, false))
            .on_drop::<Hue>(move |act, Hue(hue), _| {
                wall.set(act, hue);
                over.set(act, false);
            })
            .child(text("Drop some paint on me").weight(620.0)),
        row().gap(14.0).children(pots),
    ])
}
```

A press becomes a drag once the pointer has moved four points. Until then it's an ordinary press. Escape puts everything back.
