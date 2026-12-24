# Accessibility

Say what an element is, and VoiceOver, your tests and your shortcuts all know.

## Name things

| Say | For |
| --- | --- |
| `.role(Role::Button)` | what it is |
| `.label("New tab")` | its name, when the words inside don't say it |
| `.description(..)` | what it does |
| `.value("40%")`, `.range(0.4, 0.0, 1.0)` | what it's set to |
| `.selected(true)`, `.expanded(false)` | the state it's in |
| `.decorative()` | an ornament, to be left out |

A button without a label is named by the words inside it. The controls in Secant Kit do all of this themselves.

## A control of your own

Three things make it whole: a role for the group and each choice, the arrow keys, and one stop for Tab. Press a star, then use the arrows, and open Inspect to see what a screen reader gets.

```rust,live
use secant::prelude::*;

fn rating(cx: &mut Cx) -> El {
    let stars = cx.state("stars", || 3usize);
    let given = stars.get(cx);

    row().gap(4.0).padding(8.0).radius(14.0)
        .role(Role::RadioGroup).label("Rating").value(format!("{given} of 5"))
        .focusable()
        .on_key(move |act, press| {
            match press.key {
                Key::Right => stars.update(act, |n| *n = (*n + 1).min(5)),
                Key::Left => stars.update(act, |n| *n = (*n - 1).max(1)),
                _ => return Handled::No,
            }
            Handled::Yes
        })
        .children((1..=5).map(|n| {
            text("★").font_size(34.0)
                .ink(if n <= given { Oklch::new(0.84, 0.15, 82.0).into() } else { Paint::Ink(Ink::Faint) })
                .scale(if n == given { 1.12 } else { 1.0 })
                .animate(motion::BOUNCY)
                .role(Role::Radio).label(format!("{n} stars")).selected(n == given)
                .cursor(Cursor::Pointer)
                .on_press(move |act| stars.set(act, n))
        }))
}
```

## Connect a screen reader

[`a11y::Bridge`](crate::a11y::Bridge) turns the tree into [AccessKit](https://accesskit.dev) updates, and carries out what assistive technology asks for through the same paths as a click or a key. After the first one, an update holds only what changed. On a Mac, the `macos-embed` feature serves it to VoiceOver from any `NSView`.
