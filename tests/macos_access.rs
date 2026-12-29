//! `a11y::macos::MacAccess` on a real `NSView`, asked the way VoiceOver
//! asks, in both of its forms: a view that forwards the accessibility
//! methods, and one it subclasses. No window or display is involved.
//!
//! `harness = false`: AppKit's objects belong to the main thread.

#[cfg(target_os = "macos")]
fn main() {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::rc::Rc;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use secant::a11y::macos::MacAccess;
    use secant::prelude::*;

    const W: f32 = 320.0;
    const H: f32 = 200.0;
    const DT: f32 = 1.0 / 120.0;

    #[derive(Clone, Default)]
    struct Said(Vec<String>);

    fn app(cx: &mut Cx) -> El {
        let count = cx.state("count", || 0u32);
        let n = count.get(cx);
        column().fill_width().fill_height().gap(8.0).children([
            el().size(120.0, 32.0).role(Role::Button).label("Count").focusable().on_press(move |act| count.set(act, n + 1)),
            text(format!("pressed {n}")),
            text("Heading").heading(2),
            el().size(80.0, 24.0).role(Role::Button).label("Tab").on_press(|_| {})
                .action("Close tab", |act| act.update::<Said>(|s| s.0.push("close".into())))
                .on_context_menu(|act, _| act.update::<Said>(|s| s.0.push("menu".into()))),
        ])
    }

    fn new_ui() -> Ui {
        let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
        let mut ui = Ui::new(theme, app);
        ui.provide(Said::default());
        ui.frame(W, H, DT);
        ui
    }

    fn attribute(object: &AnyObject, selector: &str) -> String {
        // SAFETY: an NSAccessibility getter returning an NSString or NSNumber.
        unsafe {
            let value: Option<Retained<AnyObject>> = match selector {
                "role" => msg_send![object, accessibilityRole],
                _ => msg_send![object, accessibilityValue],
            };
            value
                .map(|v| {
                    let description: Retained<AnyObject> = msg_send![&*v, description];
                    let utf8: *const std::ffi::c_char = msg_send![&*description, UTF8String];
                    std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned()
                })
                .unwrap_or_default()
        }
    }

    fn custom_actions(object: &AnyObject) -> Vec<Retained<AnyObject>> {
        // SAFETY: the custom actions of an accessibility element.
        unsafe {
            let allowed: bool = msg_send![object, isAccessibilitySelectorAllowed: objc2::sel!(accessibilityCustomActions)];
            if !allowed {
                return Vec::new();
            }
            let array: Option<Retained<AnyObject>> = msg_send![object, accessibilityCustomActions];
            let Some(array) = array else { return Vec::new() };
            let n: usize = msg_send![&*array, count];
            (0..n).map(|i| msg_send![&*array, objectAtIndex: i]).collect()
        }
    }

    fn action_name(action: &AnyObject) -> String {
        // SAFETY: a custom action's name.
        unsafe {
            let name: Retained<AnyObject> = msg_send![action, name];
            let utf8: *const std::ffi::c_char = msg_send![&*name, UTF8String];
            std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned()
        }
    }

    fn new_view() -> Retained<AnyObject> {
        let class = AnyClass::get(c"NSView").expect("AppKit is linked");
        // SAFETY: NSView's `new`, on the main thread.
        unsafe { msg_send![class, new] }
    }

    fn ptr(view: &Retained<AnyObject>) -> *mut c_void {
        Retained::as_ptr(view) as *mut c_void
    }

    fn class_name(object: &AnyObject) -> String {
        object.class().name().to_string_lossy().into_owned()
    }

    fn count(array: *mut c_void) -> usize {
        // SAFETY: an NSArray the adapter returned, autoreleased.
        unsafe { msg_send![array as *mut AnyObject, count] }
    }

    fn children(object: &AnyObject) -> Vec<Retained<AnyObject>> {
        // SAFETY: NSAccessibility's children, an array of elements.
        unsafe {
            let array: Option<Retained<AnyObject>> = msg_send![object, accessibilityChildren];
            let Some(array) = array else { return Vec::new() };
            let n: usize = msg_send![&*array, count];
            (0..n).map(|i| msg_send![&*array, objectAtIndex: i]).collect()
        }
    }

    fn title(object: &AnyObject) -> String {
        // SAFETY: NSAccessibility's title, an NSString or nil.
        unsafe {
            let title: Option<Retained<AnyObject>> = msg_send![object, accessibilityTitle];
            title.map_or(String::new(), |t| {
                let utf8: *const std::ffi::c_char = msg_send![&*t, UTF8String];
                std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned()
            })
        }
    }

    /// The element named `name` under `from`, depth first.
    fn find(from: &AnyObject, name: &str) -> Option<Retained<AnyObject>> {
        children(from).into_iter().find_map(|child| {
            if title(&child) == name { Some(child) } else { find(&child, name) }
        })
    }

    fn press(element: &AnyObject) -> bool {
        // SAFETY: NSAccessibility's press action.
        unsafe { msg_send![element, accessibilityPerformPress] }
    }

    let mut checks = 0;
    let mut check = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        assert!(ok, "{what}");
        checks += 1;
    };

    // ---- A view that forwards.
    {
        let view = new_view();
        let wakes = Rc::new(Cell::new(0));
        let waking = wakes.clone();
        // SAFETY: a live NSView on the main thread, outliving `access`.
        let access = unsafe { MacAccess::new(ptr(&view), true, move || waking.set(waking.get() + 1)) };
        let mut ui = new_ui();

        access.update(&ui, 2.0);
        access.raise_events();
        check(wakes.get() == 0, "nothing happens until a client asks");

        // The first ask arrives while the host is using its `Ui`.
        let held = access.view_children(|_read| {}).expect("an answer, even with the Ui busy");
        check(count(held) == 1, "a placeholder root while the Ui is busy");
        check(wakes.get() == 1, "and the host is asked for a frame");

        ui.frame(W, H, DT);
        access.update(&ui, 2.0);
        access.raise_events();
        let root = access.view_children(|_read| panic!("the tree is already there")).expect("children");
        check(count(root) == 1, "the owed tree arrived with the next frame");
        // SAFETY: the array just returned has one element.
        let root: Retained<AnyObject> = unsafe { msg_send![root as *mut AnyObject, objectAtIndex: 0usize] };
        let button = find(&root, "Count");
        check(button.is_some(), "the button is in the tree");
        let button = button.expect("checked");

        // A heading is AXHeading with its level as its value, as WebKit
        // gives one before macOS 26.
        let heading = find(&root, "Heading").expect("the heading is in the tree");
        check(attribute(&heading, "role") == "AXHeading", "the heading's role is AXHeading");
        check(attribute(&heading, "value") == "2", "and its level is its value");

        // An element's own actions, and its menu, are VoiceOver's custom
        // actions on it, and invoking one runs its handler.
        let tab = find(&root, "Tab").expect("the tab is in the tree");
        let actions = custom_actions(&tab);
        let names: Vec<String> = actions.iter().map(|action| action_name(action)).collect();
        check(names == ["Close tab", "Show menu"], "the tab lists its own actions");
        // SAFETY: the action's handler block takes no arguments.
        let handler: *mut block2::DynBlock<dyn Fn() -> objc2::runtime::Bool> = unsafe { msg_send![&*actions[0], handler] };
        let asked = unsafe { (*handler).call(()) }.as_bool();
        check(asked, "invoking a custom action is taken");
        access.apply_requests(&mut ui);
        ui.frame(W, H, DT);
        check(ui.read::<Said>().0.iter().any(|said| said == "close"), "the custom action ran its handler");

        // Re-entrancy: asked from inside the adapter's own request.
        let view2 = new_view();
        // SAFETY: as above.
        let inner = Rc::new(unsafe { MacAccess::new(ptr(&view2), true, || {}) });
        let again = inner.clone();
        let nested = Cell::new(false);
        let ui_ref = &ui;
        let outer = inner.view_children(|read| {
            nested.set(again.view_children(|_| {}).is_none());
            again.update(ui_ref, 1.0);
            read(ui_ref, 1.0);
        });
        check(outer.is_some(), "the outer ask is answered");
        check(nested.get(), "a re-entrant ask gets None rather than a panic");

        // A press waits for the next frame.
        let before = wakes.get();
        check(press(&button), "VoiceOver's press is taken");
        check(wakes.get() == before + 1, "a press asks for a frame");
        check(ui.tree_json().to_string().contains("pressed 0"), "and has not run yet");
        access.apply_requests(&mut ui);
        ui.frame(W, H, DT);
        access.update(&ui, 2.0);
        access.raise_events();
        check(ui.tree_json().to_string().contains("pressed 1"), "the press ran on_press");
        ui.frame(W, H, DT);
        access.apply_requests(&mut ui);
        ui.frame(W, H, DT);
        check(ui.tree_json().to_string().contains("pressed 1"), "and ran once");

        // The press focused the button; the view's own focus gates it.
        access.update(&ui, 2.0);
        access.raise_events();
        let focused = |access: &MacAccess| access.focused_element(|_read| panic!("the tree is already there"));
        let element = focused(&access);
        // SAFETY: an element the adapter just returned, or null.
        let name = unsafe { (element as *mut AnyObject).as_ref() }.map(title);
        check(name.as_deref() == Some("Count"), "the focused element is the button");
        access.set_view_focused(false);
        access.raise_events();
        check(focused(&access).is_null(), "no focused element while the view lacks focus");
        access.set_view_focused(true);
        access.raise_events();
        check(!focused(&access).is_null(), "focus comes back with the view's");
    }

    // ---- A view it subclasses.
    {
        let view = new_view();
        let before = class_name(&view);
        let ui = Rc::new(RefCell::new(new_ui()));
        let lent = ui.clone();
        let busy = Rc::new(Cell::new(true));
        let is_busy = busy.clone();
        let wakes = Rc::new(Cell::new(0));
        let waking = wakes.clone();
        // SAFETY: a live NSView on the main thread, outliving `access`.
        let access = unsafe {
            MacAccess::subclassing(
                ptr(&view),
                move |read| {
                    if !is_busy.get() {
                        read(&lent.borrow(), 2.0);
                    }
                },
                move || waking.set(waking.get() + 1),
            )
        };
        check(class_name(&view).starts_with("AccessKitSubclassOf"), "the view was subclassed");
        check(access.view_children(|_| {}).is_none(), "a subclassed view answers for itself");

        check(children(&view).len() == 1, "with the Ui busy: a placeholder");
        check(wakes.get() == 1, "and the host is asked for a frame");
        busy.set(false);
        ui.borrow_mut().frame(W, H, DT);
        access.update(&ui.borrow(), 2.0);
        access.raise_events();

        let button = find(&view, "Count");
        check(button.is_some(), "the view's own accessibilityChildren reach the button");
        check(press(&button.expect("checked")), "VoiceOver's press is taken");
        access.apply_requests(&mut ui.borrow_mut());
        ui.borrow_mut().frame(W, H, DT);
        access.update(&ui.borrow(), 2.0);
        access.raise_events();
        check(ui.borrow().tree_json().to_string().contains("pressed 1"), "the press ran on_press");

        drop(access);
        check(class_name(&view) == before, "dropping it puts the view's class back");
    }

    println!("macos access test: {checks} checks passed");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("macos access test: macOS only");
}
