//! Frames that come from outside the view: a camera, a video, another
//! process's page.
//!
//! Core paints a texture the host draws ([`secant::texture`]) and leaves
//! handing its pixels to the renderer to the host. In a shell window the
//! shell is the host, so it has to take them: this is where from.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use secant::ExternalTexture;

/// The frame on screen and those before it that the GPU may still be
/// reading: no more are ever on their way than a layer has drawables.
const HELD: usize = 3;

type Arrived = Box<dyn Fn() + Send>;

struct Frame {
    surface: *mut c_void,
    /// Keeps the surface alive, and whoever draws into it from doing so.
    _held: Box<dyn Send>,
}

// SAFETY: an IOSurface may be used from any thread; it is only handed on.
unsafe impl Send for Frame {}

enum Next {
    Show(Frame),
    Clear,
}

struct State {
    next: Option<Next>,
    /// What the renderer has, the latest last.
    bound: VecDeque<Frame>,
    texture: ExternalTexture,
    /// Whether the renderer has a frame of it.
    showing: bool,
    arrived: Option<Arrived>,
}

/// What a frame has to do about its feeds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum News {
    Nothing,
    /// Other pixels in the same place: present, but build nothing.
    Pixels,
    /// It came, went or changed size: the view is to build again.
    Shape,
}

/// Frames shown in one window, handed over from any thread. Cheap to clone;
/// every clone is of the same picture. Give it to the window with
/// [`Window::feed`](crate::Window::feed), and show it in the view with
/// [`secant::texture`].
///
/// * Only the latest frame is drawn. One that comes before the last was
///   drawn takes its place, and none are drawn while the window is out of
///   sight.
/// * A new frame presents the window again without building its view. The
///   view is woken ([`Cx::rebuild_on_wake`](secant::Cx::rebuild_on_wake))
///   when the picture comes, goes or changes size.
///
/// ```
/// use secant::prelude::*;
/// use secant_shell::{Feed, Window};
/// let feed = Feed::new();
/// let window = Window::new("Camera").feed(&feed);
/// let view = move |cx: &mut Cx| {
///     cx.rebuild_on_wake();
///     match feed.texture() {
///         Some(picture) => texture(&picture).fill_width().fill_height(),
///         None => text("Starting"),
///     }
/// };
/// # let _ = (window, view);
/// ```
#[derive(Clone)]
pub struct Feed(Arc<Mutex<State>>);

impl Default for Feed {
    fn default() -> Feed {
        Feed(Arc::new(Mutex::new(State { next: None, bound: VecDeque::new(), texture: ExternalTexture::new(1, 1).opaque(), showing: false, arrived: None })))
    }
}

impl Feed {
    pub fn new() -> Feed {
        Feed::default()
    }

    /// The picture, at its size in pixels; none before the first frame and
    /// after [`clear`](Feed::clear).
    pub fn texture(&self) -> Option<ExternalTexture> {
        let state = self.state();
        state.showing.then_some(state.texture)
    }

    /// Show an `IOSurface`, without copying it: 8-bit packed `'BGRA'` or
    /// `'RGBA'`, whose alpha is ignored. `held` is dropped when no frame
    /// reads the surface any more: put there what keeps its producer from
    /// drawing into it again, such as the pixel buffer it came in.
    ///
    /// # Safety
    /// `surface` must be a valid `IOSurfaceRef` for as long as `held` lives.
    pub unsafe fn show_io_surface(&self, surface: *mut c_void, held: impl Send + 'static) {
        self.hand(Next::Show(Frame { surface, _held: Box::new(held) }));
    }

    /// Show nothing, and let go of every frame.
    pub fn clear(&self) {
        self.hand(Next::Clear);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hand(&self, next: Next) {
        let mut state = self.state();
        let passed = state.next.replace(next);
        if let Some(arrived) = &state.arrived {
            arrived();
        }
        // What it held may take its time to go, or come back here.
        drop(state);
        drop(passed);
    }

    /// Call `arrived` when there is something new, and now if there is.
    pub(crate) fn connect(&self, arrived: impl Fn() + Send + 'static) {
        let mut state = self.state();
        if state.next.is_some() {
            arrived();
        }
        state.arrived = Some(Box::new(arrived));
    }

    /// The window closed, and its renderer with it.
    pub(crate) fn disconnect(&self) {
        let mut state = self.state();
        state.arrived = None;
        state.showing = false;
        let gone = (state.next.take(), std::mem::take(&mut state.bound));
        drop(state);
        drop(gone);
    }

    /// Give the renderer what is new, with `bind`: a surface for the
    /// texture, or none to forget it.
    pub(crate) fn bind(&self, bind: impl FnOnce(&ExternalTexture, Option<*mut c_void>) -> Result<ExternalTexture, String>) -> News {
        let mut state = self.state();
        let Some(next) = state.next.take() else { return News::Nothing };
        let (was, mut gone) = (state.showing.then_some(state.texture), Vec::new());
        match next {
            Next::Clear => {
                let _ = bind(&state.texture, None);
                state.showing = false;
                gone.extend(state.bound.drain(..));
            }
            Next::Show(frame) => match bind(&state.texture, Some(frame.surface)) {
                Ok(sized) => {
                    (state.texture, state.showing) = (sized, true);
                    state.bound.push_back(frame);
                    let past = state.bound.len().saturating_sub(HELD);
                    gone.extend(state.bound.drain(..past));
                }
                Err(problem) => {
                    eprintln!("shell: a frame could not be shown: {problem}");
                    gone.push(frame);
                }
            },
        }
        let news = if state.showing.then_some(state.texture) == was { News::Pixels } else { News::Shape };
        drop(state);
        drop(gone);
        news
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Counts the frames that were let go of.
    struct Held(Arc<AtomicUsize>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn show(feed: &Feed, gone: &Arc<AtomicUsize>) {
        // SAFETY: no renderer here looks at it.
        unsafe { feed.show_io_surface(std::ptr::dangling_mut(), Held(gone.clone())) };
    }

    fn draw(feed: &Feed, width: u32) -> News {
        feed.bind(|texture, _| Ok(texture.with_size(width, 10)))
    }

    #[test]
    fn the_view_builds_for_another_size_and_not_for_another_frame() {
        let (feed, gone) = (Feed::new(), Arc::default());
        assert_eq!((draw(&feed, 20), feed.texture()), (News::Nothing, None));
        show(&feed, &gone);
        assert_eq!(draw(&feed, 20), News::Shape);
        show(&feed, &gone);
        assert_eq!(draw(&feed, 20), News::Pixels);
        show(&feed, &gone);
        assert_eq!(draw(&feed, 30), News::Shape);
        assert_eq!(feed.texture().map(|t| t.width()), Some(30));
        feed.clear();
        assert_eq!((draw(&feed, 0), feed.texture()), (News::Shape, None));
        assert_eq!(gone.load(Ordering::Relaxed), 3, "nothing is held once it is cleared");
    }

    #[test]
    fn a_frame_is_held_until_the_gpu_is_done_with_it_and_a_passed_one_is_not() {
        let (feed, gone) = (Feed::new(), Arc::default());
        for _ in 0..5 {
            show(&feed, &gone);
        }
        assert_eq!(gone.load(Ordering::Relaxed), 4, "never drawn, so let go of at once");
        for _ in 0..HELD {
            draw(&feed, 20);
            show(&feed, &gone);
        }
        assert_eq!(gone.load(Ordering::Relaxed), 4);
        draw(&feed, 20);
        assert_eq!(gone.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn a_frame_that_cannot_be_shown_leaves_the_last_one() {
        let (feed, gone) = (Feed::new(), Arc::default());
        show(&feed, &gone);
        draw(&feed, 20);
        show(&feed, &gone);
        assert_eq!(feed.bind(|_, _| Err("planes".into())), News::Pixels);
        assert_eq!((feed.texture().map(|t| t.width()), gone.load(Ordering::Relaxed)), (Some(20), 1));
    }

    #[test]
    fn a_frame_from_before_the_window_rings_when_it_opens() {
        let (feed, rang) = (Feed::new(), Arc::new(AtomicUsize::new(0)));
        show(&feed, &Arc::default());
        let bell = rang.clone();
        feed.connect(move || {
            bell.fetch_add(1, Ordering::Relaxed);
        });
        show(&feed, &Arc::default());
        assert_eq!(rang.load(Ordering::Relaxed), 2);
    }
}
