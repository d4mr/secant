# Testing and agents

A test needs no window, no GPU and no coordinates. Neither does an agent.

## Drive it by name

[`ui.find_label(..)`](crate::Ui::find_label) says where something is. [`ui.settle(..)`](crate::Ui::settle) runs frames until nothing is moving.

```rust
use secant::prelude::*;

fn switch(cx: &mut Cx) -> El {
    let on = cx.state("on", || false);
    let word = if on.get(cx) { "On" } else { "Off" };
    row().size(80.0, 32.0).role(Role::Button).label("Lamp")
        .on_press(move |act| on.update(act, |on| *on = !*on))
        .child(text(word))
}

let theme = ThemeSpec { seed: Seed::new(0.24, 0.6, 281.0), appearance: Appearance::Light };
let mut ui = Ui::new(theme, switch);
ui.settle(200.0, 100.0, 1.0 / 60.0, 100);

let (x, y) = ui.find_label("Lamp").unwrap();
ui.input(Input::PointerDown { x, y });
ui.input(Input::PointerUp { x, y });
ui.settle(200.0, 100.0, 1.0 / 60.0, 100);

let tree = ui.tree_json();
assert!(tree["nodes"].as_array().unwrap().iter().any(|node| node["text"] == "On"));
assert!(ui.diagnostics().is_empty());
```

## Read the whole screen

[`ui.tree_json()`](crate::Ui::tree_json) has every element's path, role, label, place on screen and resolved color, every live state, the focus and the theme. It's what an agent looks at instead of a picture. It's also what Inspect shows under the examples in these docs.

## Fix what it tells you

[`ui.diagnostics()`](crate::Ui::diagnostics) collects mistakes, such as two rows with one key, a scroll box with no height or a shortcut that doesn't parse. Each one says what to do about it. Assert that it's empty, and a test catches them all.

## Take a picture

[`gpu::snapshot`](crate::gpu::snapshot()) draws a scene to a PNG with no window. The still pictures in these docs are made this way, from the same code that runs on the page.
