# Touch and gestures

Fingers hold things. What they hold goes with them point for point, and goes on at their speed when they let go.

## Taps

Nothing to do: `.on_press(..)`, `.on_click(..)`, links and fields answer a finger as they answer a click. A finger that scrolls away has pressed nothing, and a field takes the focus when the finger lifts. A press shows at once, or a moment later inside something that scrolls, so a flick doesn't flash the rows it starts on.

## A number under your finger

[`cx.live(name, start)`](crate::Cx::live) declares a [`Live`](crate::Live): a number that moves without running a view. Bind an element's place or look to it, and give it to the finger:

```rust
use secant::prelude::*;

fn card(cx: &mut Cx) -> El {
    let x = cx.live("x", 0.0);

    el().size(300.0, 180.0).radius(24.0).squircle().fill(Tok::Raised)
        .bind(Prop::X, x)
        .bind(Prop::Rotate, x.map_on([-300.0, 300.0], [-8.0, 8.0]))
        .bind(Prop::Opacity, x.with(|x| 1.0 - (x.abs() / 600.0).min(1.0)))
        .gesture(Gesture::drag(x, PanAxis::Horizontal).snap([-400.0, 0.0, 400.0]))
}
```

[`Gesture::drag`](crate::Gesture::drag) does what a hand expects. It takes the value from where it is, also in the middle of a motion. Past its outermost [`snap`](crate::Gesture::snap) it resists. Let go, it settles where it would be a third of a second later, starting at the speed the finger had, and a quick finger is never sent back against its way.

One number can drive many looks. [`Drive`](crate::live::Drive) derives them: `map`, `map_on`, `clamp`, `rubber_band`, `with`, `plus`. [`Driver::scroll("list")`](crate::live::Driver::scroll) is how far a list has scrolled, so a title can shrink as its list goes up.

Move a live value yourself with [`set`](crate::Live::set), [`spring_to(target, velocity)`](crate::Live::spring_to), [`animate_to(target)`](crate::Live::animate_to) and [`throw`](crate::Live::throw). [`then`](crate::Live::then) runs once it arrives, and not if a finger catches it first. A view that needs to know what the number means asks with [`select`](crate::Live::select), and runs again only when that answer changes.

## Your own gesture

```rust
# use secant::prelude::*;
# fn knob(cx: &mut Cx) -> El {
let turn = cx.live("turn", 0.0);
el().size(80.0, 80.0).radius(40.0).fill(Tok::Raised).bind(Prop::Rotate, turn).gesture(
    Gesture::pan(PanAxis::Vertical, move |act, pan| match pan.phase {
        GesturePhase::Began | GesturePhase::Changed => turn.set(act, -pan.translation.1),
        // On at the finger's speed, to the nearest quarter of where it is going.
        GesturePhase::Ended => {
            let to = turn.get(act) + motion::project(-pan.velocity.1);
            turn.spring_to(act, (to / 90.0).round() * 90.0, -pan.velocity.1);
        }
        GesturePhase::Cancelled => turn.animate_to(act, 0.0),
    }),
)
# }
```

The others are [`edge_pan`](crate::Gesture::edge_pan) and [`edge_drag`](crate::Gesture::edge_drag) from an edge of the screen, [`long_press`](crate::Gesture::long_press), which goes on following the finger, [`pinch`](crate::Gesture::pinch) and [`double_tap`](crate::Gesture::double_tap).

## Who gets the finger

Everything from the finger to the root that could want it is a candidate: gestures, scroll areas, and the tap. The first that is sure has it.

- A pan or a scroll area is sure after 10 points mostly along its axis, 6 when the finger goes clearly that way. A long press is sure after half a second in one place.
- Of two that are sure at once, the higher [`priority`](crate::Gesture::priority) wins, then the inner one.
- A tap loses only to one that won. A button on a card you can swipe is safe under a finger that trembles.
- [`together`](crate::Gesture::together) lets a gesture run beside the others: a pan with a pinch.
- [`when`](crate::Gesture::when) refuses a gesture once its direction is known, and leaves the finger to the next one.

## A sheet over a list

Pulling a list past its top should move the sheet it is on, under the same finger, and give the finger back to the list on the way up. That is [`over_scroll`](crate::Gesture::over_scroll):

```rust
use secant::prelude::*;

fn sheet(cx: &mut Cx) -> El {
    let y = cx.live("y", 500.0);

    stack().fill_width().fill_height()
        .child(el().inset(0.0).fill(Paint::black(0.4)).pass_through().bind(Prop::Opacity, y.map([800.0, 100.0], [0.0, 1.0])))
        .child(
            column().fill_width().height(700.0).radius(28.0).squircle().fill(Tok::Raised)
                .bind(Prop::Y, y)
                .gesture(
                    Gesture::drag(y, PanAxis::Vertical)
                        .snap([100.0, 500.0, 800.0])
                        .over_scroll(ScrollEdge::Before),
                )
                .child(column().fill_width().grow().scroll().children((0..40).map(|i| text(format!("Row {i}")).key(i)))),
        )
}
```

## Rows that swipe

```rust
# use secant::prelude::*;
# fn message(cx: &mut Cx) -> El {
let x = cx.live("x", 0.0);
stack().fill_width().height(64.0)
    .child(text("Archive").key("under").bind(Prop::Opacity, x.map([0.0, -120.0], [0.0, 1.0])))
    .child(
        el().key("row").fill_width().fill_height().fill(Tok::Surface).bind(Prop::X, x).gesture(
            Gesture::drag(x, PanAxis::Horizontal)
                .snap([0.0, -160.0])
                .snap_dragged(-390.0)
                .group("messages")
                .on_rest(|act, at| if at == -390.0 { /* it is gone: remove it */ }),
        ),
    )
# }
```

A flick opens the row. Only a drag all the way across reaches [`snap_dragged`](crate::Gesture::snap_dragged). Of a [`group`](crate::Gesture::group) one row is open at a time, and a touch anywhere else closes it.

A list you can [sort](crate::guide::drag) needs nothing more: a finger that rests on a row lifts it.

## From here to there

A thumbnail opens into a page: one thing in two places. Mark where it comes from with [`.hero(id)`](crate::El::hero) and where it goes with [`.hero_to(id, along)`](crate::El::hero_to). It is wherever `along` says, from 0 to 1, so a finger can scrub it, let go anywhere, and turn it around at any time.

```rust
use secant::prelude::*;

fn photo(cx: &mut Cx) -> El {
    let open = cx.live("open", 0.0);

    stack().fill_width().fill_height()
        .child(
            el().key("small").size(110.0, 110.0).radius(16.0).fill(Tok::Accent).hero("photo")
                .on_press(move |act| open.animate_to(act, 1.0)),
        )
        .child(
            el().key("large").fill_width().height(420.0).fill(Tok::Accent).hero_to("photo", open)
                .gesture(Gesture::drag(open, PanAxis::Vertical).over(-420.0).snap([0.0, 1.0])),
        )
}
```

Both ends are looked up on screen in every frame, so the thumbnail may scroll meanwhile. What is inside the large one scales with its width.

## Scrolling

A scroll area follows the finger, coasts, stretches past its end and comes back as one on iOS does, and a finger catches it at any moment. An inner area at its end passes the pull, or what is left of a throw, to the one around it. [`.scroll_snap(Snap::Page)`](crate::El::scroll_snap) turns pages, and other [`Snap`](crate::Snap)s stop at children, steps or places. [`cx.scroll_motion("list")`](crate::Cx::scroll_motion) tells a finger from momentum and from the app, for a toolbar that hides only when a person scrolls. A tap on the status bar is [`ui.scroll_to_top()`](crate::Ui::scroll_to_top).

## For hosts

Send every finger as [`Input::Touch`](crate::Input::Touch), with the time the hardware gave it. Send all the samples between two frames (on iOS, `coalescedTouches`): the speed at release comes from them. Mark guesses about the future as `predicted`, or leave them out.

A host with views of its own under the drawing asks three things. Before a finger lands, [`ui.takes_touch_at(x, y)`](crate::Ui::takes_touch_at) says whether it is Secant's, and [`ui.shares_touch_at(x, y)`](crate::Ui::shares_touch_at) whether a gesture around the hole might still want it: then both get it. After each input, [`ui.touch_claim()`](crate::Ui::touch_claim) says whether something has the fingers for good, and then the host cancels them for its own view. [`ui.gesture_edges()`](crate::Ui::gesture_edges) are the sides of the screen that a gesture starts from, for a system that has gestures there too.

A trackpad and a mouse answer gestures too: the primary button is one finger, so a press, drag and release pan, drag, hold for a long press and double tap as one does. Presses, drag sources and the wheel keep to the pointer, and a pinch still needs two fingers on glass.
