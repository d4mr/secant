# Motion

A view says where things belong. Springs take them there.

## Say where, not how

Add `.animate(spring)` to an element. When its place, size, fill or opacity comes out different, it moves. Send these across, and change your mind halfway:

```rust,live
use secant::prelude::*;

fn race(cx: &mut Cx) -> El {
    let over = cx.state("over", || false);
    let lanes = [
        ("Snappy", motion::SNAPPY),
        ("Smooth", motion::SMOOTH),
        ("Bouncy", motion::BOUNCY),
        ("Slow and loose", Spring::new(0.9, 0.45)),
    ];

    column().width(320.0).gap(10.0)
        .role(Role::Button).label("Send them across")
        .cursor(Cursor::Pointer)
        .on_press(move |act| over.update(act, |over| *over = !*over))
        .children(lanes.map(|(name, spring)| {
            row().key(name).fill_width().height(38.0).padding(5.0)
                .justify(if over.get(cx) { Justify::End } else { Justify::Start })
                .radius(19.0).fill(Tok::Sunken)
                .child(
                    row().height(28.0).padding_xy(13.0, 0.0).align(Align::Center)
                        .radius(14.0).fill(Tok::Accent).animate(spring)
                        .child(text(name).font_size(12.5).weight(600.0)),
                )
        }))
}
```

A spring starts from where the element is and how fast it's going, so an interruption bends the motion instead of restarting it. The view runs once for each press. The frames in between don't run it at all.

[`Spring::new(duration, bounce)`](crate::motion::Spring::new) makes one of your own, and [`Spring::response(response, damping)`](crate::motion::Spring::response) takes the two numbers Apple's designers use. [`.animate_paint(..)`](crate::El::animate_paint) gives color and opacity a spring apart from the one that moves things.

When a finger moves something, use a [live value](crate::guide::touch): it goes on at the finger's speed.

## Coming and going

`.enter(..)` is the look an element arrives from. `.exit(..)` is the look it leaves toward, and it stays on screen until it gets there.

```rust,live
use secant::prelude::*;

fn notes(cx: &mut Cx) -> El {
    let next = cx.state("next", || 3u32);
    let open = cx.state("open", || vec![1u32, 2]);

    let chips = each(cx, open.get(cx), |id| *id, |_, id| {
        row().padding_xy(14.0, 10.0).gap(10.0).radius(12.0).squircle().fill(Tok::Raised)
            .animate(motion::BOUNCY)
            .enter(|el| el.opacity(0.0).scale(0.7))
            .exit(|el| el.opacity(0.0).translate(0.0, 14.0))
            .role(Role::Button).label(format!("Close note {id}")).cursor(Cursor::Pointer)
            .on_press(move |act| open.update(act, |open| open.retain(|n| *n != id)))
            .child(text(format!("Note {id}")).weight(550.0))
            .child(text("×").ink(Ink::Faint))
    });

    let add = row().padding_xy(12.0, 10.0).child(text("+ Add").weight(600.0).ink(Ink::Accent))
        .role(Role::Button).cursor(Cursor::Pointer).animate(motion::SMOOTH)
        .on_press(move |act| {
            let id = next.get(act);
            next.set(act, id + 1);
            open.update(act, |open| open.push(id));
        });

    row().width(330.0).height(96.0).wrap().gap(8.0).align(Align::Center).children(chips).child(add)
}
```

## Over and over

A [`Cycle`](crate::motion::Cycle) repeats for as long as its element is on screen: a spinner, a pulse, a sweep. It's worked out as the frame is painted, so it doesn't run the view.

## Less motion, please

When the person has asked for reduced motion, the host calls [`ui.set_reduced_motion(true)`](crate::Ui::set_reduced_motion) and springs stop moving things. Read [`cx.reduced_motion()`](crate::Cx::reduced_motion) where a view should do something different altogether.
