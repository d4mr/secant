# Put Secant in your app

Secant doesn't open a window or run a loop. Your app keeps both, and gives Secant three things: what happened, what time it is, and somewhere to draw.

## What a host does

| When | Call |
| --- | --- |
| something happens | [`ui.input(..)`](crate::Ui::input), and look at whether it was [`Handled`](crate::Handled) |
| the display wants a frame | [`ui.frame_at(width, height, now)`](crate::Ui::frame_at) |
| the frame changed | [`Renderer::render`](crate::gpu::Renderer::render) into your texture |
| the frame is done | [`ui.animating()`](crate::Ui::animating) and [`ui.wake_in()`](crate::Ui::wake_in) say when to come back |

Here is one frame, drawn with the app's own `wgpu` device:

```rust
use secant::gpu::{Renderer, wgpu};
use secant::prelude::*;

struct Host {
    ui: Ui,
    renderer: Renderer,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Host {
    /// Draws over what the app has painted already. Returns whether to
    /// ask the display for another frame.
    fn draw(&mut self, view: &wgpu::TextureView, size: (f32, f32), scale: f32, now: f64) -> bool {
        self.ui.set_pixel_scale(scale);
        self.ui.frame_at(size.0, size.1, now);

        if self.ui.changed() {
            let mut encoder = self.device.create_command_encoder(&Default::default());
            self.renderer.render(&self.device, &self.queue, &mut encoder, view, size, scale, self.ui.scene(), None);
            self.queue.submit([encoder.finish()]);
        }
        self.ui.animating()
    }
}
```

When nothing is moving, nothing is drawn, and the host can sleep.

## Hand back what isn't yours

`ui.input(..)` answers [`Handled::No`](crate::Handled::No) for a press on empty space, a key nobody asked for, or a scroll over something that doesn't scroll. Do with it whatever your app would have done without Secant.

## What only you can reach

| Give | So that |
| --- | --- |
| [`ui.set_clipboard(..)`](crate::Ui::set_clipboard) | fields can copy and paste |
| [`ui.set_wake_host(..)`](crate::Ui::set_wake_host) | another thread can ask for a frame |
| [`ui.set_speller(..)`](crate::Ui::set_speller) | fields can mark misspelled words |
| [`ui.set_window_active(..)`](crate::Ui::set_window_active) | the caret goes while another window is used |
| [`ui.set_preferences(..)`](crate::Ui::set_preferences) | text is bold, and views can ask what else the person has set |
| [`ui.set_reduced_motion(..)`](crate::Ui::set_reduced_motion), [`ui.set_text_scale(..)`](crate::Ui::set_text_scale) and the like | the same settings reach the core's own motion and text |

A speller doesn't have to know at once. It answers `None`, finds out on its own time and wakes the `Ui`. Until then the word just has no mark.

## On a Mac

[`Surface::from_core_animation_layer`](crate::gpu::Surface::from_core_animation_layer) draws into a `CAMetalLayer` that you own, and leaves it transparent wherever the scene is. Run it from the view's `CADisplayLink`, one frame for each tick. The [`macos_input`](crate::macos_input) module turns an `NSEvent` into an [`Input`](crate::Input).

## On a phone

A phone takes the GPU away from an app in the background, and may end one that goes on. Stop asking for frames, and call [`wait_until_scheduled`](crate::gpu::Surface::wait_until_scheduled) before you tell the system you are done. [`trim`](crate::gpu::Surface::trim) gives back what the next frame can make again.

`wgpu` panics on an error nobody hears. [`outlive_errors`](crate::gpu::GpuContext::outlive_errors) turns a failed frame, or a device that is gone, into an answer from [`take_failure`](crate::gpu::Surface::take_failure): draw again, or make a new context. The `secant-ios` crate does all of this, and is the example to read.

## On the web

Every example in these docs is a Secant view compiled to WebAssembly. Turn on the `web` feature for that: it gives frames a clock that works in a browser. The page around it is the host: it passes on pointer events, calls for frames with `requestAnimationFrame`, and owns the canvas. A browser has no fonts to offer Secant, so the page brings its own with [`Ui::new_with_fonts`](crate::Ui::new_with_fonts) and [`ui.set_system_font`](crate::Ui::set_system_font).

## More than one

Two `Ui`s can share their models through [`ui.with_models(..)`](crate::Ui::with_models). Tangent has one above the web page and one below it, and both read the same tabs. To place something your app draws, like a video, inside the tree, use [`texture`](crate::texture()).
