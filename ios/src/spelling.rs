//! `UITextChecker`, for the misspelled words Secant's fields mark: the view
//! UIKit types into draws nothing, so neither do its own marks.

use std::cell::Cell;
use std::ops::Range;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::{NSNotFound, NSRange, NSString, NSTimer};
use objc2_ui_kit::UITextChecker;
use secant::macos_input::{bytes_to_utf16, utf16_to_bytes};
use secant::{Speller, Waker};

use crate::casing::Casing;

/// Seconds after the view is made that the words are loaded, unless
/// something is being scrolled then.
const SETTLED: f64 = 1.5;

/// Checks in the first of the person's languages the system has words for.
///
/// UIKit's checker belongs to the main thread, and its first answer waits
/// for the language's words to load: hundreds of milliseconds. That is done
/// once, soon after the view is made, so it is not the end of somebody's
/// first word. Until then nothing is known to be wrong.
pub struct Spelling {
    checker: Retained<UITextChecker>,
    language: Option<Retained<NSString>>,
    ready: Rc<Cell<bool>>,
    timer: Retained<NSTimer>,
}

impl Spelling {
    pub fn new(mtm: MainThreadMarker, waker: Waker) -> Self {
        let checker = UITextChecker::new(mtm);
        // In the order the person prefers them.
        let language = UITextChecker::availableLanguages(mtm).firstObject();
        let ready = Rc::new(Cell::new(false));
        let load = {
            let (checker, language, ready) = (checker.clone(), language.clone(), ready.clone());
            RcBlock::new(move |_: NonNull<NSTimer>| {
                if let Some(language) = &language {
                    misspelled(&checker, language, &NSString::from_str("wrogn"), 0);
                }
                ready.set(true);
                waker.wake();
            })
        };
        // SAFETY: the block runs on the main run loop, whose thread this is.
        // (The default mode: a timer in it waits out a scroll.)
        let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(SETTLED, false, &load) };
        Spelling { checker, language, ready, timer }
    }
}

impl Drop for Spelling {
    fn drop(&mut self) {
        self.timer.invalidate();
    }
}

/// The next misspelled word of `string` at or after the UTF-16 unit `from`.
fn misspelled(checker: &UITextChecker, language: &NSString, string: &NSString, from: usize) -> Option<NSRange> {
    let whole = NSRange::new(0, string.length());
    if from >= whole.length {
        return None;
    }
    let found = checker.rangeOfMisspelledWordInString_range_startingAt_wrap_language(string, whole, from as isize, false, language);
    (found.location != NSNotFound as usize && found.length > 0 && found.location >= from).then_some(found)
}

impl Speller for Spelling {
    fn check(&mut self, text: &str) -> Option<Vec<Range<usize>>> {
        if !self.ready.get() {
            return None;
        }
        let mut words = Vec::new();
        let Some(language) = &self.language else { return Some(words) };
        let string = NSString::from_str(text);
        let mut from = 0;
        while let Some(found) = misspelled(&self.checker, language, &string, from) {
            from = found.location + found.length;
            words.extend(utf16_to_bytes(text, found.location, found.length).map(|(start, end)| start..end));
        }
        Some(words)
    }

    fn suggest(&mut self, text: &str, word: Range<usize>) -> Vec<String> {
        let Some(language) = &self.language else { return Vec::new() };
        let casing = Casing::of(&text[word.clone()]);
        // The words around it count: only this one is asked in small letters.
        let asked = match casing {
            Casing::AsIs => text[word.clone()].to_string(),
            _ => text[word.clone()].to_lowercase(),
        };
        let context = format!("{}{asked}{}", &text[..word.start], &text[word.end..]);
        let start = bytes_to_utf16(&context, word.start);
        let range = NSRange::new(start, asked.encode_utf16().count());
        let guesses = self.checker.guessesForWordRange_inString_language(range, &NSString::from_str(&context), language);
        let mut better: Vec<String> = Vec::new();
        for guess in guesses.iter().flat_map(|guesses| guesses.iter()) {
            let guess = casing.write(&guess.to_string());
            if !better.contains(&guess) {
                better.push(guess);
            }
        }
        better
    }
}
