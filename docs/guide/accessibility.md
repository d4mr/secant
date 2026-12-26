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
| `.heading(2)` | a heading, and its level, to jump between |
| `.role(Role::Link)` | something that goes elsewhere |
| `.lang("ja")` | words in another language than the app's: the voice that reads them, and the shapes of the characters |
| `.spoken_as(["Reload"])` | what else someone may call it when they speak to it (Voice Control) |
| `.identifier("reload")` | a name for UI tests, that nobody hears |
| `.decorative()` | an ornament, to be left out |

A button without a label is named by the words inside it. The controls in Secant Kit do all of this themselves. On a phone, a debug build prints each control that has no name at all; `ui.unnamed_controls()` has them for a test of your own.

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

## Values that change

A slider is an element with a value and a way to change it. [`.on_adjust(..)`](crate::El::on_adjust) hears one step up or down from the arrow keys, a screen reader's swipe or its own number:

```rust,live
use secant::prelude::*;

fn volume(cx: &mut Cx) -> El {
    let volume = cx.state("volume", || 40.0f64);
    let now = volume.get(cx);

    el().size(260.0, 28.0).radius(14.0).fill(Tok::Sunken).clip()
        .role(Role::Slider).label("Volume")
        .value(format!("{now:.0}%")).range(now, 0.0, 100.0)
        .on_adjust(move |act, by| {
            volume.update(act, |v| {
                *v = match by {
                    Adjust::Increment => *v + 5.0,
                    Adjust::Decrement => *v - 5.0,
                    Adjust::To(value) => value,
                }
                .clamp(0.0, 100.0)
            })
        })
        .child(el().size(2.6 * now as f32, 28.0).fill(Tok::Accent).animate(motion::SNAPPY))
}
```

## More than one thing to do

Whatever a row shows on hover, a drag or a menu, someone who can't see it needs by name. `.action("Close", ..)` adds one to the list a screen reader offers for the element. An `.on_context_menu(..)` is in that list already.

## Screens and ways around them

| Say | And |
| --- | --- |
| `.screen("Settings")` | a reader starts at its first element when it comes, and is back where it was when it goes. A `.modal()` layer does this by itself |
| `.rotor("Tabs")` | all with that name can be gone through with VoiceOver's rotor. Headings and links have theirs already |
| `.on_magic_tap(..)` | two fingers tapped twice do the one thing the screen is for |
| `.large_content()` | a bar whose words stay small shows them large under a finger, at the largest text sizes |
| `act.read_from(target)` | a reader goes there after what the handler did |

An element with `.cut()` and `.report("page")` is a hole that a view of the host's shows through. That view is read where the hole is in the tree: a web page between the bars around it.

## Say what happened

[`act.announce("Copied")`](crate::Act::announce) is read out once the reader is done with its sentence, and [`act.announce_now(..)`](crate::Act::announce_now) at once. Say what nobody could notice otherwise. Words that stay on screen go in an element with `Role::Status` or `Role::Alert`, which is read when it changes.

## Connect a screen reader

[`a11y::Bridge`](crate::a11y::Bridge) turns the tree into [AccessKit](https://accesskit.dev) updates, and carries out what assistive technology asks for through the same paths as a click or a key. After the first one, an update holds only what changed. On a Mac, the `macos-embed` feature serves it to VoiceOver from any `NSView`.

iOS wants a flat list instead of a tree. [`bridge.elements(&ui)`](crate::a11y::Bridge::elements) gives one element for each thing a finger can stop on, in reading order, with its traits, actions and place. `secant-ios` serves it.
