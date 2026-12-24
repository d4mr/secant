//! `NSTextInputClient` on the shell's real view, called the way an input
//! method calls it: the selection, a composition's marked range, a
//! substring, and a replacement range (the accent menu's swap). A
//! composition ends when focus moves or its field finishes it, and nothing
//! the input method says afterwards can commit it a second time.
//!
//! `harness = false` (AppKit runs on the main thread). Needs
//! `SECANT_OFFSCREEN_DISPLAY` (tools/vdisplay/ensure.sh), like
//! tests/a11y_window.rs; without it the test fails and says so.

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
    use objc2_foundation::{NSAttributedString, NSNotFound, NSRange, NSRunLoop, NSString, NSUInteger};
    use secant::prelude::*;
    use secant_shell::{Host, Script, Shell, Window};

    if std::env::var("SECANT_OFFSCREEN_DISPLAY").is_err() {
        eprintln!(
            "text input window test: SECANT_OFFSCREEN_DISPLAY is not set, so there is nowhere to open a window. Run\n\n  \
             export SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*\"display\":\\([0-9]*\\).*/\\1/')\n\n\
             first."
        );
        std::process::exit(1);
    }

    const TITLE: &str = "Text input window test";
    const NONE: NSRange = NSRange { location: NSNotFound as NSUInteger, length: 0 };

    fn view(cx: &mut Cx) -> El {
        let name = cx.state("name", || "é😀x".to_string());
        let other = cx.state("other", String::new);
        column()
            .fill_width()
            .fill_height()
            .padding(40.0)
            .gap(8.0)
            .child(field(name).key("name").label("Name").width(200.0))
            .child(field(other).key("other").label("Other").width(200.0))
            // A document of its own: Secant sees only what is sent to it.
            .child(el().key("canvas").label("Canvas").size(200.0, 30.0).focusable().on_text(|_, _| Handled::Yes))
    }

    fn content_view() -> Retained<AnyObject> {
        let mtm = MainThreadMarker::new().expect("main thread");
        let windows = NSApplication::sharedApplication(mtm).windows();
        let window = windows.iter().find(|w| w.title().to_string() == TITLE).expect("the test window is open");
        let view = window.contentView().expect("a content view");
        Retained::into_super(Retained::into_super(Retained::into_super(view)))
    }

    fn selected() -> NSRange {
        // SAFETY: NSTextInputClient's selectedRange.
        unsafe { msg_send![&*content_view(), selectedRange] }
    }

    fn marked() -> NSRange {
        // SAFETY: NSTextInputClient's markedRange.
        unsafe { msg_send![&*content_view(), markedRange] }
    }

    fn has_marked() -> bool {
        // SAFETY: NSTextInputClient's hasMarkedText.
        unsafe { msg_send![&*content_view(), hasMarkedText] }
    }

    fn unmark() {
        // SAFETY: NSTextInputClient's unmarkText.
        let _: () = unsafe { msg_send![&*content_view(), unmarkText] };
    }

    fn all_text() -> Option<String> {
        substring(NSRange::new(0, 99)).0
    }

    fn substring(range: NSRange) -> (Option<String>, NSRange) {
        let mut actual = NONE;
        let pointer: *mut NSRange = &mut actual;
        // SAFETY: NSTextInputClient's substring; `actual` outlives the call.
        let text: Option<Retained<NSAttributedString>> =
            unsafe { msg_send![&*content_view(), attributedSubstringForProposedRange: range, actualRange: pointer] };
        (text.map(|t| t.string().to_string()), actual)
    }

    fn set_marked(text: &str, selection: NSRange) {
        let text = NSString::from_str(text);
        let object: &AnyObject = &text;
        // SAFETY: NSTextInputClient's setMarkedText, with an NSString.
        let _: () = unsafe { msg_send![&*content_view(), setMarkedText: object, selectedRange: selection, replacementRange: NONE] };
    }

    fn insert(text: &str, replacement: NSRange) {
        let text = NSString::from_str(text);
        let object: &AnyObject = &text;
        // SAFETY: NSTextInputClient's insertText, with an NSString.
        let _: () = unsafe { msg_send![&*content_view(), insertText: object, replacementRange: replacement] };
    }

    /// Nothing is marked, by either of the input method's questions.
    fn ended(c: &dyn Fn(bool, String), when: &str) {
        c(!has_marked(), format!("{when}: hasMarkedText is false"));
        let range = marked();
        c(range.location == NSNotFound as NSUInteger, format!("{when}: markedRange is NSNotFound: {range:?}"));
    }

    /// A script step that runs `f` from the run loop once the step's tick
    /// is over. Steps run with the shell's state borrowed; an input method
    /// calls the view with it free.
    fn from_run_loop(f: impl Fn() + 'static) -> impl Fn(&mut Host) + 'static {
        let f = Rc::new(f);
        move |_: &mut Host| {
            let f = f.clone();
            let block = block2::RcBlock::new(move || f());
            // SAFETY: NSRunLoop's performBlock: copies the block and runs it
            // on this (the main) run loop.
            let _: () = unsafe { msg_send![&*NSRunLoop::mainRunLoop(), performBlock: &*block] };
        }
    }

    let log: Rc<RefCell<Vec<(bool, String)>>> = Rc::default();
    let check = {
        let log = log.clone();
        move |ok: bool, what: String| log.borrow_mut().push((ok, what))
    };
    let (c1, c2, c3, c4) = (check.clone(), check.clone(), check.clone(), check.clone());
    let checked = |f: fn(&dyn Fn(bool, String))| {
        let check = check.clone();
        from_run_loop(move || f(&check))
    };
    let script = Script::new()
        .timeout(Duration::from_secs(15))
        .frames(3)
        .key(Key::Tab, Modifiers::NONE)
        .settle()
        .key(Key::End, Modifiers::NONE)
        .settle()
        .with(from_run_loop(move || {
            let at = selected();
            c1((at.location, at.length) == (4, 0), format!("the caret is after é😀x, four units in: {at:?}"));
            let (text, actual) = substring(NSRange::new(1, 2));
            c1(text.as_deref() == Some("😀"), format!("units 1..3 are the emoji: {text:?}"));
            c1((actual.location, actual.length) == (1, 2), format!("the actual range is filled in: {actual:?}"));
            let (text, actual) = substring(NSRange::new(3, 99));
            c1(text.as_deref() == Some("x"), format!("a long range stops at the end: {text:?}"));
            c1((actual.location, actual.length) == (3, 1), format!("and says so: {actual:?}"));
            let (text, _) = substring(NSRange::new(2, 1));
            c1(text.is_none(), format!("half an emoji is no text: {text:?}"));
            let none = marked();
            c1(none.location == NSNotFound as NSUInteger, format!("nothing is marked: {none:?}"));
            set_marked("か", NSRange::new(1, 0));
        }))
        .frames(3)
        .with(from_run_loop(move || {
            let range = marked();
            c2((range.location, range.length) == (4, 1), format!("the composition is marked where it sits: {range:?}"));
            let at = selected();
            c2((at.location, at.length) == (5, 0), format!("the caret is inside it, in the document: {at:?}"));
            insert("か", NONE);
        }))
        .frames(3)
        .with(from_run_loop(move || {
            let range = marked();
            c3(range.location == NSNotFound as NSUInteger, format!("committed, nothing is marked: {range:?}"));
            let (text, _) = substring(NSRange::new(0, 99));
            c3(text.as_deref() == Some("é😀xか"), format!("the commit reached the field: {text:?}"));
            // The accent menu: the emoji is replaced by what it sends.
            insert("e", NSRange::new(1, 2));
        }))
        .frames(3)
        .with(from_run_loop(move || {
            let (text, _) = substring(NSRange::new(0, 99));
            c4(text.as_deref() == Some("éexか"), format!("the replacement range was replaced: {text:?}"));
            let at = selected();
            c4((at.location, at.length) == (2, 0), format!("the caret follows the replacement: {at:?}"));
            set_marked("ん", NSRange::new(1, 0));
        }))
        .frames(3)
        .with(checked(|c| {
            c(has_marked(), "composing in Name: hasMarkedText".to_string());
            let range = marked();
            c((range.location, range.length) == (2, 1), format!("and it is marked where it sits: {range:?}"));
        }))
        .frames(3)
        // Focus moves mid-composition: the field keeps what was composed.
        .key(Key::Tab, Modifiers::NONE)
        .settle()
        .with(checked(|c| {
            ended(c, "focus moved to Other");
            unmark();
        }))
        .frames(3)
        .with(checked(|c| {
            let text = all_text();
            c(text.as_deref() == Some(""), format!("a late unmarkText commits nothing into Other: {text:?}"));
        }))
        .frames(3)
        .key(Key::Tab, Modifiers::SHIFT)
        .settle()
        .key(Key::End, Modifiers::NONE)
        .settle()
        .with(checked(|c| {
            let text = all_text();
            c(text.as_deref() == Some("éeんxか"), format!("Name kept the composition, once: {text:?}"));
            c(!has_marked(), "back in Name, nothing is marked".to_string());
            set_marked("も", NSRange::new(1, 0));
        }))
        .frames(3)
        .with(checked(|c| c(has_marked(), "composing at Name's end".to_string())))
        .frames(3)
        // A press inside the field finishes it with focus staying put.
        .click("Name")
        .settle()
        .with(checked(|c| {
            c(!has_marked(), "a press in the field finished it".to_string());
            unmark();
        }))
        .frames(3)
        .with(checked(|c| {
            let text = all_text();
            c(text.as_deref() == Some("éeんxかも"), format!("unmarkText does not commit it twice: {text:?}"));
        }))
        .frames(3)
        .key(Key::End, Modifiers::NONE)
        .settle()
        .with(from_run_loop(|| set_marked("ね", NSRange::new(1, 0))))
        .frames(3)
        // Focus goes nowhere: a press on the bare window.
        .press_at(360.0, 250.0)
        .release()
        .settle()
        .with(checked(|c| {
            ended(c, "focus blurred");
            unmark();
        }))
        .frames(3)
        .click("Name")
        .settle()
        .with(checked(|c| {
            let text = all_text();
            c(text.as_deref() == Some("éeんxかもね"), format!("blurring kept it, once: {text:?}"));
        }))
        .frames(3)
        // An `.on_text` view: the view's copy is the only record.
        .click("Canvas")
        .settle()
        .with(from_run_loop(|| set_marked("あ", NSRange::new(1, 0))))
        .frames(3)
        .with(checked(|c| {
            c(has_marked(), "composing in the canvas: hasMarkedText".to_string());
            let range = marked();
            c((range.location, range.length) == (0, 1), format!("counted in its own document: {range:?}"));
        }))
        .frames(3)
        .key(Key::Tab, Modifiers::NONE)
        .settle()
        .with(checked(|c| {
            ended(c, "focus left the canvas");
            unmark();
        }))
        .frames(3)
        .with(checked(|c| {
            let text = all_text();
            c(text.as_deref() == Some("éeんxかもね"), format!("its composition never reaches Name: {text:?}"));
        }))
        .frames(3);
    let window = Window::new(TITLE).size(400.0, 280.0).at(40.0, 40.0);
    let theme = ThemeSpec { seed: Seed::new(0.2, 0.8, 283.0), appearance: Appearance::Dark };
    if let Err(problem) = Shell::new().window(window, theme, view).script(script).run() {
        eprintln!("text input window test: {problem}");
        std::process::exit(1);
    }
    let log = log.borrow();
    let mut failed = 0;
    for (ok, what) in log.iter() {
        println!("{} {what}", if *ok { "ok  " } else { "FAIL" });
        failed += !ok as usize;
    }
    if log.len() != 31 {
        eprintln!("text input window test: expected 31 checks, ran {}", log.len());
        std::process::exit(1);
    }
    if failed > 0 {
        eprintln!("text input window test: {failed} failed");
        std::process::exit(1);
    }
    println!("text input window test: passed");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("text input window test: macOS only");
}
