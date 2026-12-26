# secant-ios

A Secant surface as a `UIView`. It draws with Metal at the display's rate, up to 120 Hz, and stops completely when nothing moves. It is transparent where the scene is, and lets touches through there, so web pages and other native views work under it.

Needs iOS 26. Builds for `aarch64-apple-ios` and `aarch64-apple-ios-sim`.

## In an app

The app's Rust library makes the view, in a C function of its own, with a root view function and its models:

```rust
#[unsafe(no_mangle)]
pub extern "C" fn my_view() -> *mut std::ffi::c_void {
    let theme = |look: secant_ios::Look| ThemeSpec {
        seed: Seed::new(0.3, 0.6, 265.0),
        appearance: if look.dark { Appearance::Dark } else { Appearance::Light },
    };
    secant_ios::view(secant_ios::Options::new(theme, root).models(&models()))
}
```

A bridging header declares it, next to `include/secant_ios.h`:

```c
#import "secant_ios.h"
UIView *_Nonnull my_view(void) NS_RETURNS_RETAINED;
```

Swift uses it as any other view:

```swift
let secant = my_view()
view.addSubview(secant)                                   // frame, constraints: as usual
secant_view_place(secant, "page", webView)                // under .cut().report("page")
secant_view_place(secant, "glass", UIVisualEffectView(effect: UIBlurEffect(style: .systemThinMaterial)))
```

Link `UIKit`, `QuartzCore`, `Metal`, `CoreText`, `CoreGraphics`, `IOSurface` and `libc++`. `ios/run.sh` is the whole build in one `swiftc` line. Call `secant_prewarm()` as the app starts: it sets the GPU up on another thread.

Two keys go in the app's Info.plist, both `true`: `CADisableMinimumFrameDurationOnPhone`, or a ProMotion iPhone stays at 60 Hz, and `UIApplicationSupportsIndirectInputEvents`, or a click on an iPad may come as a finger.

An app with a swipe from the edge of the screen says so in its view controller, or the first swipe there is the system's:

```swift
override var preferredScreenEdgesDeferringSystemGestures: UIRectEdge { secant_view_gesture_edges(secant) }

override func viewDidLoad() {
    super.viewDidLoad()
    secant_view_on_gesture_edges(secant) { [weak self] _ in self?.setNeedsUpdateOfScreenEdgesDeferringSystemGestures() }
}
```

From Rust, `secant_ios::view_at(pointer)` finds the `SecantView` again in the app's own C functions. `with_ui(|ui| ..)` changes the `Ui` and draws what changed, `peek(|ui| ..)` reads it, `wake()` asks for a frame after a shared model changed. A model or task that wakes the `Ui` from another thread starts the display link by itself.

## Views of the host's

`place(name, view)` keeps a view behind the element that has `.report(name)`: under Secant's drawing, with the element's box, corners and transform, cut by the scroll areas and round clips around the element, hidden while the element is. It keeps the size the element was laid out with, so a page that shrinks into a card is scaled and not laid out again. It gets a superview of Secant's: constraints between it and other views of yours go. The element shows it through `.cut()`. `on_places` tells a host whose views are elsewhere where every reporting element is.

A host view and the cut it shows through move in the same Core Animation transaction, so no frame shows one without the other. A frame that moves nothing of the host's is presented without waiting for a transaction.

Touches go to Secant where it has something that takes them, and to the views underneath everywhere else, from the first touch: a scroll, a pinch or a link in a web page works as without Secant.

Where only a gesture around the hole might want them, as on a card with a page in it that swipes away, they go to both. Once the gesture begins, UIKit cancels them for the page, and if the page's own begins first, Secant's gesture is cancelled. The recognizer Secant does this with is an ordinary one on the view. Yours can stand in relations to it.

## What the view keeps up to date

| The system | In a Secant view |
| --- | --- |
| Safe area | `cx.safe_area()`, `[top, right, bottom, left]` |
| Keyboard, on every frame of its own animation | `cx.keyboard_inset()` |
| Dynamic Type | `cx.font_size(TextKind::Body)`, `cx.scaled(kind, size)`; `cx.text_scale()`, body text's alone, 1 at the default size |
| An app language read from right to left | rows, grids, columns and text are mirrored; `.mirrored(false)`, `.turns()`, `cx.right_to_left()` |
| Bold Text | all text, `cx.preferences()` |
| Differentiate Without Colour, Button Shapes, On/Off Labels, cross-fades, Smart Invert, the app's language, P3 | `cx.preferences()`; the kit does nothing with them yet |
| Low Power Mode, a hot phone | 60 Hz, `cx.preferences().save_power` |
| Light, dark, Increase Contrast, Reduce Transparency | the theme function's `Look`, `cx.increased_contrast()`, `cx.reduced_transparency()` |
| Reduce Motion | `cx.reduced_motion()` |
| Folds and covered parts (iOS 27.1) | `cx.reserved()` |
| Size and scale | laid out and drawn in the same pass as the rest of the app |
| Memory warnings, the background | caches go; no Metal in the background, scene by scene |
| A lost GPU device | made again, and the frame drawn again |
| A tap on the status bar | the list Secant would scroll goes to its top |
| Mouse, trackpad | hover, buttons, wheel, momentum, the pointer's shape |

`act.haptic(Haptic::Selection)` plays a haptic; the same one again within 30 ms is left out. The clipboard is `UIPasteboard`.

## Text

The focused field is a `UITextInput`, with the system's caret, handles, loupe, floating cursor, edit menu, autocorrection, predictions, marked text and dictation. A hardware keyboard's keys go to the app's handlers and shortcuts first, then to UIKit. What the keyboard looks like is set on the field:

```rust
field(query)
    .keyboard(Keyboard::WebSearch)
    .return_key(ReturnKey::Go)
    .return_needs_text()
    .capitals(Capitals::None)
    .content(FieldContent::Url)
    .autocorrect(false)
```

Say `.content(..)` for every field of a form (`Username`, `Password`, `OneTimeCode`, `AddressLine1`, ..): the system fills in the others together with the one that has the focus. Passwords from the keychain need the app's associated domains. `ReturnKey::Next` goes to the next field, and the keyboard stays.

Every scroll area makes room for the keyboard and scrolls the caret into it. One with `.keyboard_dismiss(KeyboardDismiss::Interactive)` lets the finger push the keyboard down; `OnDrag` puts it away as soon as the area scrolls.

A field of several lines marks misspelled words, and the edit menu offers better ones. `SecantView::set_edit_actions` adds commands to the edit menu (Paste and Go).

## Accessibility

`secant_ios::a11y` serves every named element to VoiceOver, Voice Control, Switch Control and UI tests: `app.buttons["Go"]` works in XCUITest, and `.identifier("go")` gives an element a name for tests alone. A view placed with `secant_view_place` is read where its hole is in the tree; the host's other views come after Secant's elements. Lists, landmarks and tab lists are containers. Debug builds print each control that has no name, once. An app in another language than English passes its own words: `view.set_access(a11y::access(Words { .. }))`.

## The demo and its tests

```bash
ios/run.sh                                        # build, install, launch in the simulator, screenshot to out/ios.png
ios/run.sh --release -- -screen busy -measure 8   # and print a frame report
ios/run.sh --device --release                     # build for an iPhone; does not sign or install
ios/test.sh                                       # taps, drags, typing, rotation, VoiceOver's elements
ios/test.sh testSelectCopyPaste                   # one of them
```

`-screen` takes `list`, `page`, `card`, `shelf`, `type`, `notes`, `form`, `moving` or `busy`. A demo that fails writes the reason to its `Documents/errors.txt` and leaves without a crash report. The system can still end it with one, for a launch that takes longer than it allows.

## Measured

`secant_view_measure(view, true)` times every frame, `secant_view_frame_report` prints it. `ios/test.sh --release testMeasureScrolling` and `testMeasureMovingAView` print the two reports below.

These numbers are from the iPhone 18 Pro simulator (iOS 27.3) on an Apple silicon laptop with other builds running, in a release build. They say what the CPU side costs there. **They are not an iPhone's**: its processor and GPU differ, the simulator's display link runs at 60 Hz, and the simulator reports neither GPU time nor when a frame reached the glass. Input to glass has not been measured.

| | Frames / ticks | Secant's own work, p50 / p99 | Whole frame on the main thread, p50 / p99 / max | Late, dropped or skipped |
| --- | --- | --- | --- | --- |
| A finger scrolling a list of 500 rows | 341 / 367 | 0.08 / 0.84 ms | 1.29 / 3.02 / 3.32 ms | 0 |
| A cut moving over a host's view, in a transaction | 488 / 488 | 0.09 / 0.14 ms | 3.09 / 4.83 / 6.49 ms | 0 |

A touch reached the `Ui` 14.6 ms (p50) and 16.8 ms (p99) after its own timestamp, 168 touches made by XCUITest. A list at rest has no ticks.

Cuts and host views together: a red view under a moving white cut, recorded from the simulator's display on the iPad Pro 11, where the cut moves up to 22 points a frame. `ios/examples/demo/tests/hole.swift` looks for the gap in every frame of the recording: 0 of 650 frames had one. With the transaction taken out, 353 of 1133 did. A screenshot is no judge of this: about one in 200 showed a gap that no recording did.
