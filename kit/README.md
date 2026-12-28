# Secant Kit

Materials, elevation, finishes and controls for Secant, and the parts of a
browser window.

Core `secant` is mechanism: its capabilities take plain numbers, such as a blur
radius or a shadow's offset. The kit is taste: which blur, which tint and which
shadows, for which theme. It uses only core's public API, so anything the kit
does, an app can do itself.

```rust
use secant::prelude::*;
use secant_kit::prelude::*;

fn sheet(cx: &mut Cx) -> El {
    panel(cx, Material::Regular).padding(20.0).gap(12.0).children([
        text("Glass").font_size(17.0).weight(700.0),
        button(cx, "Continue").primary().elevation(2).on_press(|_act| { /* .. */ }).into(),
    ])
}
```

## Flat in the surface, depth above it

A resting control sits flat in its surface: a wash of the surface's own ink and a
hairline, deeper on hover and press. That is `in_surface(el, theme)`. Depth, gloss
and shadow are for what floats: menus, tooltips, toasts, and the one call to
action that asks for it.

## Materials

`el.material(cx, m)` makes any element a sheet of glass.

- `Material::System` cuts through to the host's own blur (`NSVisualEffectView` on
  macOS) and adds a tint and a rim. `host_band(dark)` is the band of lightness that
  blur must stay inside; pass it to `ui.set_host_backdrop`.
- `Thin`, `Regular`, `Thick` and `Deep` are Secant's own glass: a blur, saturation, a
  band of lightness, a tint of the theme's hue and a rim.

Each material declares the band of lightness it can show over any backdrop, and
inks are solved against the whole band. `tests/legibility.rs` checks every ink on
every material across 14,400 themes.

## Elevation

`el.elevation(cx, 0..=5)` puts three shadows under an element, from one light:
contact, key and ambient. Each is a deeper tone of whatever it falls on. On dark
themes a raised surface is also lighter. `elevation_shadows(theme, n)` gives the
shadows alone, and `lifted(theme, n)` the surface color.

## Finishes

`el.finish(cx, finish, base)` is what a control's body is made of. Every color
comes from `base`, which controls take from the theme.

- `Finish::Sheen`: flat, with a soft glow of light. Primary, danger and positive
  buttons use it unless told otherwise.
- `Finish::Matte`: a slight gradient, grain and a contact shadow.
- `Finish::Candy(gloss)`: glossy, at a `Gloss` of `Subtle`, `Regular`
  (`Finish::CANDY`) or `Lush`. It is always asked for.

A finish owns the element's shadows. To raise a finished control, use
`el.finish_elevated(cx, finish, base, level)` or `button(..).elevation(n)`.

`button(..).drift(still)` moves a band of a second hue slowly across the button.
It rests under Reduce Motion.

## Controls

Each is a builder that turns into an `El`, with its role, label and keys.

| Control | |
| --- | --- |
| `button(cx, label)` | primary, secondary, ghost, danger or glass, in three sizes |
| `icon_button(cx, glyph, label)` | clear at rest |
| `text_field(cx, state)` | the look around core's `field` |
| `toggle`, `checkbox`, `segmented` | with arrow keys where they apply |
| `list_row(cx, title)`, `tab_item(cx, name, title)` | rows with icons, details and close buttons |
| `menu(cx)`, `tooltip(cx, line)`, `toast(cx, title, detail)` | float them with core's layers |
| `keycaps(cx, &["⌘", ","], height)`, `shortcut(cx, "⇧⌘J", height)` | a shortcut as the keys it is, each symbol in the middle of its cap |
| `badge`, `progress`, `spinner`, `scroll_thumb` | |
| `card(cx)`, `panel(cx, material)`, `divider(cx)` | |
| `notice(cx, name, title)` | a pill that opens into a panel |

The notice opens under the pointer or keyboard focus, and closes shortly after
both have left. Its panel moves on one spring and does not rebuild while it does.

## Browser chrome

`secant_kit::chrome` has the parts of a browser window: the frame and sidebar, tab
rows and folders, spaces, the page card with its top bar, the command bar, the
site menu, find, downloads and splits. A part takes facts as plain values and
answers through callbacks, and holds no browser logic.

## See it

```sh
cargo run -p secant-shell --example gallery    # every control, in a window
cargo run -p secant-shell --example chrome     # the browser chrome, in a window
cargo run -p secant-kit --example gallery      # PNGs in target/gallery/
cargo run -p secant-kit --example chrome       # PNGs in out/kit/chrome/
```

`kit/examples/gallery-mac/build.sh && target/gallery-host` runs the gallery from an
Objective-C host.

## Icons

Most of `chrome::glyph`'s icons are drawn here. Some are Lucide's, or drawn after
Tabler's and Phosphor's, and
`chrome::phosphor` offers the Phosphor set. [THIRD_PARTY.md](../THIRD_PARTY.md) has
their licences.
