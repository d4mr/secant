//! Selecting past a view's edge: while the pointer is held above or below
//! the view, the text scrolls under it, faster the further out it is.

/// A drag that may have left its view.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EdgeDrag {
    /// Where the pointer is held outside, in the view's pixels.
    at: Option<(f32, f32)>,
    last: Option<f64>,
}

impl EdgeDrag {
    /// The pointer moved, held, over a view `height` tall. Returns the
    /// nearest point inside it, which is what the drag reaches.
    pub fn moved(&mut self, x: f32, y: f32, height: f32) -> (f32, f32) {
        if (0.0..=height).contains(&y) {
            *self = EdgeDrag::default();
            return (x, y);
        }
        self.at = Some((x, y));
        (x, y.clamp(1.0, (height - 1.0).max(1.0)))
    }

    pub fn held(&self) -> bool {
        self.at.is_some()
    }

    /// How far to scroll this frame (positive toward the end) and where the
    /// pointer is held. `None` while it is not outside.
    pub fn step(&mut self, now: f64, height: f32) -> Option<(f32, (f32, f32))> {
        let (x, y) = self.at?;
        let seconds = self.last.replace(now).map_or(0.0, |last| (now - last).clamp(0.0, 0.05)) as f32;
        let over = if y < 0.0 { y } else { y - height };
        let speed = over.signum() * (over.abs() * 12.0).clamp(60.0, 1800.0);
        Some((speed * seconds, (x, y)))
    }
}
