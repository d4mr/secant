//! The accessibility tree in a real AppKit window, asked for the way
//! VoiceOver asks: the view's `accessibilityChildren`, each element's role,
//! label and value, the focused element, and `accessibilityPerformPress`
//! reaching the button's `on_press`.
//!
//! `harness = false` (AppKit runs on the main thread). Needs
//! `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay/ensure.sh), like
//! tests/window.rs; without it the test fails and says so.

#[cfg(target_os = "macos")]
fn main() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use objc2::MainThreadMarker;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSArray, NSString};
    use secant::prelude::*;
    use secant_shell::{Host, Script, Shell, Window};

    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!(
            "a11y window test: SECANT_OFFSCREEN_DISPLAY is not set, so there is nowhere to open a window. Run\n\n  \
             export SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*\"display\":\\([0-9]*\\).*/\\1/')\n\n\
             first."
        );
        std::process::exit(1);
    }

    const TITLE: &str = "A11y window test";

    fn view(cx: &mut Cx) -> El {
        let count = cx.state("count", || 0u32);
        let name = cx.state("name", || "Ada".to_string());
        let n = count.get(cx);
        column().fill_width().fill_height().padding(40.0).gap(10.0).children([
            row().key("count").size(120.0, 32.0).radius(8.0).fill(Tok::Accent).role(Role::Button).focusable()
                .on_press(move |act| count.set(act, n + 1)).child(text("Count")),
            text(format!("pressed {n}")),
            field(name).key("name").label("Name").width(200.0),
        ])
    }

    /// One accessibility element as VoiceOver reads it.
    #[derive(Debug, Clone)]
    struct Seen {
        role: String,
        label: String,
        value: String,
        element: Retained<AnyObject>,
    }

    fn string(object: &AnyObject, selector: &str) -> String {
        // AccessKit names elements with `accessibilityTitle`, as VoiceOver
        // reads them.
        // SAFETY: NSAccessibility getters returning an NSString (or, for a
        // value, any object, described).
        unsafe {
            let value: Option<Retained<AnyObject>> = match selector {
                "role" => msg_send![object, accessibilityRole],
                "label" => msg_send![object, accessibilityTitle],
                _ => msg_send![object, accessibilityValue],
            };
            value.map(|v| match v.downcast_ref::<NSString>() {
                Some(s) => s.to_string(),
                None => {
                    let d: Retained<NSString> = msg_send![&*v, description];
                    d.to_string()
                }
            })
            .unwrap_or_default()
        }
    }

    fn children(object: &AnyObject) -> Vec<Retained<AnyObject>> {
        // SAFETY: NSAccessibility's children, an array of elements.
        let children: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![object, accessibilityChildren] };
        children.map(|c| c.to_vec()).unwrap_or_default()
    }

    fn content_view() -> Retained<AnyObject> {
        let mtm = MainThreadMarker::new().expect("main thread");
        let windows = NSApplication::sharedApplication(mtm).windows();
        let window = windows.iter().find(|w| w.title().to_string() == TITLE).expect("the test window is open");
        let view = window.contentView().expect("a content view");
        Retained::into_super(Retained::into_super(Retained::into_super(view)))
    }

    /// Every element under the view, depth first.
    fn read_tree() -> Vec<Seen> {
        let mut out = Vec::new();
        let mut stack = children(&content_view());
        stack.reverse();
        while let Some(element) = stack.pop() {
            out.push(Seen { role: string(&element, "role"), label: string(&element, "label"), value: string(&element, "value"), element: element.clone() });
            let mut inner = children(&element);
            inner.reverse();
            stack.extend(inner);
        }
        out
    }

    let log: Rc<RefCell<Vec<(bool, String)>>> = Rc::default();
    let first: Rc<RefCell<Vec<Seen>>> = Rc::default();
    let check = {
        let log = log.clone();
        move |ok: bool, what: String| log.borrow_mut().push((ok, what))
    };
    let (c1, c2, c3) = (check.clone(), check.clone(), check.clone());
    let seen = first.clone();
    let script = Script::new()
        .timeout(Duration::from_secs(15))
        .frames(3)
        // The first ask may come while the shell is drawing: AccessKit
        // shows a placeholder, and the next frame sends the whole tree.
        .with(|_: &mut Host| drop(read_tree()))
        .frames(3)
        .with(move |_: &mut Host| {
            let tree = read_tree();
            let summary: Vec<String> = tree.iter().map(|s| format!("{} {:?} {:?}", s.role, s.label, s.value)).collect();
            let button = tree.iter().find(|s| s.label == "Count");
            c1(button.is_some_and(|b| b.role == "AXButton"), format!("a button named Count: {summary:?}"));
            c1(tree.iter().any(|s| s.role == "AXStaticText" && s.value == "pressed 0"), format!("the text reads pressed 0: {summary:?}"));
            let field = tree.iter().find(|s| s.label == "Name");
            c1(field.is_some_and(|f| f.role == "AXTextField" && f.value == "Ada"), format!("a text field named Name holding Ada: {summary:?}"));
            *seen.borrow_mut() = tree;
        })
        .with(move |_: &mut Host| {
            let tree = first.borrow();
            let Some(button) = tree.iter().find(|s| s.label == "Count") else { return c2(false, "no button to press".into()) };
            // SAFETY: NSAccessibility's press action.
            let pressed: bool = unsafe { msg_send![&*button.element, accessibilityPerformPress] };
            c2(pressed, "VoiceOver's press was taken".into());
        })
        .settle()
        .with(move |host: &mut Host| {
            let json = host.ui().tree_json().to_string();
            c3(json.contains("pressed 1"), "the press ran the button's on_press".into());
            let tree = read_tree();
            c3(tree.iter().any(|s| s.value == "pressed 1"), "the tree reads pressed 1 after the update".into());
        })
        .key(Key::Tab, Modifiers::NONE)
        .settle()
        .with(move |_: &mut Host| {
            let view = content_view();
            // SAFETY: NSAccessibility's focused element of the view.
            let focused: Option<Retained<AnyObject>> = unsafe { msg_send![&*view, accessibilityFocusedUIElement] };
            let label = focused.as_deref().map(|f| string(f, "label")).unwrap_or_default();
            // The press focused Count (it is focusable), so Tab moved on.
            check(label == "Name", format!("focus is on Name after Tab (got {label:?})"));
        });
    let window = Window::new(TITLE).size(400.0, 300.0).at(40.0, 40.0);
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    if let Err(problem) = Shell::new().window(window, theme, view).script(script).run() {
        eprintln!("a11y window test: {problem}");
        std::process::exit(1);
    }
    let log = log.borrow();
    let mut failed = 0;
    for (ok, what) in log.iter() {
        println!("{} {what}", if *ok { "ok  " } else { "FAIL" });
        failed += !ok as usize;
    }
    if log.len() != 7 {
        eprintln!("a11y window test: expected 7 checks, ran {}", log.len());
        std::process::exit(1);
    }
    if failed > 0 {
        eprintln!("a11y window test: {failed} failed");
        std::process::exit(1);
    }
    println!("a11y window test: passed");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("a11y window test: macOS only");
}
