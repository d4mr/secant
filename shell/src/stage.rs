//! The stand-in desktop scripted runs put under translucent windows: dark,
//! with large soft blobs of warm and cool color, so the system's blur has
//! something to show. Drawn by Secant itself.

use secant::prelude::*;

fn blob(cx: f32, cy: f32, r: f32, color: Oklch) -> Gradient {
    Gradient::radial([cx, cy], [r, r * 1.6])
        .stop(0.0, Paint::Raw(color, 1.0))
        .stop(1.0, Paint::Raw(color, 0.0))
}

/// The stage, filling whatever size it is given.
pub fn view(_: &mut Cx) -> El {
    let layer = |g: Gradient| el().fill_width().fill_height().offset(0.0, 0.0).fill(g);
    stack().fill_width().fill_height().fill(Paint::Raw(Oklch::new(0.12, 0.03, 20.0), 1.0)).children([
        layer(blob(0.80, 0.05, 0.55, Oklch::new(0.78, 0.17, 65.0))),
        layer(blob(0.45, 0.40, 0.50, Oklch::new(0.35, 0.14, 25.0))),
        layer(blob(0.10, 0.95, 0.40, Oklch::new(0.62, 0.20, 40.0))),
        layer(blob(0.95, 0.80, 0.35, Oklch::new(0.32, 0.15, 305.0))),
        layer(blob(0.25, 0.10, 0.30, Oklch::new(0.40, 0.13, 255.0))),
    ])
}

/// `top` (straight alpha) over `bottom`, both the same size.
pub(crate) fn over(top: &secant::gpu::Image, bottom: &secant::gpu::Image) -> secant::gpu::Image {
    let mut rgba = bottom.rgba.clone();
    for (out, src) in rgba.chunks_exact_mut(4).zip(top.rgba.chunks_exact(4)) {
        let a = src[3] as f32 / 255.0;
        let b = out[3] as f32 / 255.0;
        let alpha = a + b * (1.0 - a);
        for c in 0..3 {
            let mixed = src[c] as f32 * a + out[c] as f32 * b * (1.0 - a);
            out[c] = if alpha > 0.0 { (mixed / alpha).round().min(255.0) as u8 } else { 0 };
        }
        out[3] = (alpha * 255.0).round() as u8;
    }
    secant::gpu::Image { width: bottom.width, height: bottom.height, rgba }
}
