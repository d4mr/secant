// What a Swift or Objective-C app calls on a SecantView, beyond UIView's own
// methods. Main thread only.
//
// The app's Rust library makes the view, in a function of its own:
//
//     #[unsafe(no_mangle)]
//     pub extern "C" fn my_view() -> *mut std::ffi::c_void {
//         secant_ios::view(secant_ios::Options::new(theme, root))
//     }
//
// declared for Swift, in a header of the app's, as
//
//     UIView *_Nonnull my_view(void) NS_RETURNS_RETAINED;

#pragma once
#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

/// Where an element with `.report(name)` is.
typedef struct {
    /// UTF-8, `name_length` bytes, not terminated. Good during the call.
    const char *name;
    size_t name_length;
    /// x, y, width and height in the view, in points.
    float rect[4];
    /// Top left, top right, bottom right, bottom left.
    float radii[4];
    bool visible;
    /// Its corners are squircles, not circles.
    bool squircle;
    /// The box before the element's transform, and the transform, as a
    /// CGAffineTransform's a, b, c, d, tx, ty in the view. `rect` is what
    /// they make. A view that is given `layout`'s size and turned about its
    /// middle is not laid out again while the element scales.
    float layout[4];
    float transform[6];
} SecantPlace;

#ifdef __cplusplus
extern "C" {
#endif

/// Set the GPU up on another thread. Call it as the app starts.
void secant_prewarm(void);

/// Draw a frame: for a host that changed what the view shows.
void secant_view_wake(UIView *view);

/// Keep `placed` behind the element that reports `name`: under the drawing,
/// with the element's box, corners and transform, cut by what cuts the
/// element, moved in the same transaction as the frame that moves the element,
/// and hidden with it. The element shows it through `.cut()`. It gets the
/// touches the drawing does not take; those a gesture of the drawing might
/// still want go to both, until that gesture begins.
///
/// The view is retained, and gets a new superview.
void secant_view_place(UIView *view, const char *name, UIView *placed);
void secant_view_unplace(UIView *view, const char *name);

/// Hear where every reporting element is, whenever one moves. What the block
/// moves lands on the glass with the frame that moved the element.
void secant_view_on_places(UIView *view, void (^hear)(const SecantPlace *places, size_t count));

/// The edges a gesture of the drawing can start from. A view controller
/// returns them as `preferredScreenEdgesDeferringSystemGestures`, or the first
/// swipe there may be the system's.
UIRectEdge secant_view_gesture_edges(UIView *view);

/// Hear when those change, and what they are now: the place to call
/// `setNeedsUpdateOfScreenEdgesDeferringSystemGestures`.
void secant_view_on_gesture_edges(UIView *view, void (^hear)(UIRectEdge edges));

/// Whether the view's display link runs. It stops when nothing moves.
bool secant_view_ticking(UIView *view);

/// Time every frame and touch from now on, or stop.
void secant_view_measure(UIView *view, bool on);

/// What was measured, as a line of text cut to `size` bytes. Returns the
/// length it needs without its terminator, 0 when nothing is measured.
size_t secant_view_frame_report(UIView *view, char *_Nullable buffer, size_t size);

#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
