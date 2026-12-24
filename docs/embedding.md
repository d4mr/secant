# Embedding Secant

Notes for an app that hosts Secant itself, beyond what
[Put Secant in your app](guide/hosting.md) covers. The Mac parts are what
`secant-shell` does; `examples/host` does the same from Objective-C.

## Surface and pacing

`gpu::Surface::from_core_animation_layer(layer, w, h)` draws into a
`CAMetalLayer` the host owns, transparent wherever the scene is. It starts on
`gpu::Pacing::default()`: three drawables and no display sync. Each frame is
copied into a drawable and presented as soon as the GPU is done, so a frame does
not wait for the display. The window server composites the layer into the window,
so it does not tear. `surface.set_pacing(..)` picks another configuration.

Drive it from the view's `CADisplayLink`, one frame for each tick, with the
tick's target time as `now` in `ui.frame_at(w, h, now)`. A timer, or a link from
another display, misses or doubles frames.

- Leave the layer's drawable count, display sync and `framebufferOnly` as
  `set_pacing` sets them. The default copies into the drawable, so the layer
  cannot be framebuffer-only.
- A host that commits its own layer changes in a `CATransaction` that Secant has
  to match, such as a resize, uses `Pacing { transaction: true, .. }` for those
  frames, and waits for the commit.
- A window that is occluded, minimized or on another space gets no drawables, so
  every present returns false. Check `NSWindow.occlusionState`.

`gpu::Renderer` works one level lower and draws into any texture view on the
host's own device.

Several `Ui`s over one window share the host's models through
`Ui::with_models(&models)`. `texture(&ExternalTexture::new(w, h))` places a
texture the host draws, such as a page or a video, in the tree. A new frame of
it does not rebuild anything. `ui.set_host_backdrop(lo, hi)` tells the ink
solver how light or dark the host's own blur under a `.cut()` can be.

## Input

`ui.input(..)` returns `Handled::No` for anything Secant did not use. It belongs
to the host.

A press on the keyboard goes, in order, to:

1. `.on_key(..)` from the focused element up to the root;
2. the focused field's editing commands;
3. `.shortcut(..)` from the focused element up to the root;
4. Page Up, Page Down, Home and End on the innermost scroll area that can move,
   around the focus or under the pointer;
5. Tab traversal, and Enter or Space on a focused pressable.

Scrolls carry a phase. `Wheel` with `precise: false` is a mouse wheel and moves
in animated lines. `Began`, `Changed` and `Ended` are a trackpad gesture: the
content follows the fingers and springs back from an end. `Momentum` carries on
after the fingers lift. `Input::Scroll` over nothing that scrolls comes back as
`Handled::No`.

`ui.pressable_at(x, y)` tells a host with a bare title bar whether a drag should
move the window.

## Text input on macOS

A key with cmd or ctrl, or any key while no field has focus, goes to Secant as a
key. Everything else goes through `interpretKeyEvents:`, so text arrives through
`NSTextInputClient`: `insertText:` is `Input::Commit`, `setMarkedText:` is
`Input::Compose`, and `firstRectForCharacterRange:` answers with
`ui.text_input_rect()`.

`secant::macos_input` has the tables for this (`mac_key`, `modifiers`,
`scroll_phase`, `cursor`, `button`) and the conversions between `NSRange`'s
UTF-16 and Secant's bytes. For `NSTextInputClient`:

| AppKit asks for | Answer with |
| --- | --- |
| `selectedRange` | `ui.focused_field_selection_utf16()` |
| `markedRange`, `hasMarkedText` | `ui.focused_field_marked_utf16()` |
| `attributedSubstringForProposedRange:` | `ui.focused_field_substring_utf16(location, length)` |
| a replacement range | `ui.focused_field_select_utf16(location, length)`, then send the text |

They all count the text as shown: a composition in place, and the bullets of a
`.secure()` field, never its value.

## Accessibility on macOS

`secant::a11y::macos::MacAccess` (feature `macos-embed`) serves a surface's tree
to VoiceOver from any `NSView`. Nothing is computed until a client asks. A view
class the host defines uses `MacAccess::new` and forwards
`accessibilityChildren`, `accessibilityFocusedUIElement` and
`accessibilityHitTest:`. A view whose class it does not control uses
`MacAccess::subclassing`, made before the view is first shown.

Each frame is `access.apply_requests(&mut ui)`, `ui.frame(..)`,
`access.update(&ui, scale)`, then `access.raise_events()` once the `Ui` is no
longer borrowed.

## What a frame costs

- A scene with no backdrop and no group opacity draws straight into the target:
  one render pass, and one draw call for each run of primitives with the same
  blend.
- A backdrop or a group opacity moves the frame onto an offscreen canvas, which
  is copied to the target at the end: one more full-screen pass.
- Backdrops with the same radius share one blur when nothing was painted over
  their neighborhood in between, so a sidebar of glass tiles costs one.
- The CPU fills one instance buffer, one gradient-stop buffer and one buffer of
  blur parameters each frame, and reuses their memory.

`Surface::stats()` and `Headless::stats()` count the passes, draw calls,
instances and layers of the last frame.

## Measuring input to glass

What matters is the time from a person's input to the frame that shows it. It
has four stages:

1. **Event to handler.** Stamp each input with the event's own time
   (`NSEvent.timestamp`, the clock `CACurrentMediaTime` uses) and note when it
   reaches `ui.input(..)`.
2. **Handler to frame start.** The wait until the next tick.
3. **The frame.** `Surface::timing()` splits it into `acquire` (waiting for a
   drawable), `encode` and `submit`. `surface.measure_gpu(true)` adds the GPU's
   own time, at the cost of two small passes a frame.
4. **Frame end to glass.** Keep `timing().frame` with the newest input that
   frame drew. `surface.take_presented()` later returns `(frame, shown_at)`. A
   frame shown at 0 was dropped.

`ui.changed()` says whether a frame needs presenting at all. The input of a
frame that was not presented carries over to the next one that is.

`secant-shell` measures the same way: `SECANT_BENCH=pacing` compares the pacing
configurations on the display the window is on, and `SECANT_FRAME_LOG=1` prints
the latency each second.
