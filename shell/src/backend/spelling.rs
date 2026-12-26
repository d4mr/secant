//! `NSSpellChecker`, for the misspelled words Secant's fields mark.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::NSSpellChecker;
use objc2_foundation::{NSArray, NSInteger, NSOrthography, NSRange, NSString, NSTextCheckingResult, NSTextCheckingType};
use secant::macos_input::{bytes_to_utf16, utf16_to_bytes};
use secant::{Speller, Waker};

/// The person's own spelling settings: their languages and learned words.
/// Checking goes to another process, which takes up to a second to start:
/// it is asked, and answers later.
pub(super) struct Spelling {
    checker: Retained<NSSpellChecker>,
    waker: Waker,
    asked: HashSet<String>,
    answers: Arc<Mutex<HashMap<String, Vec<Range<usize>>>>>,
}

impl Spelling {
    pub fn new(waker: Waker) -> Self {
        Spelling { checker: NSSpellChecker::sharedSpellChecker(), waker, asked: HashSet::new(), answers: Default::default() }
    }
}

impl Speller for Spelling {
    fn check(&mut self, text: &str) -> Option<Vec<Range<usize>>> {
        if let Some(words) = self.answers.lock().unwrap_or_else(|e| e.into_inner()).remove(text) {
            self.asked.remove(text);
            return Some(words);
        }
        // Paragraphs typed past before their answer came are asked by nobody.
        if self.asked.len() > 200 {
            self.asked.clear();
            self.answers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        if self.asked.insert(text.to_string()) {
            let string = NSString::from_str(text);
            let (answers, waker, text) = (self.answers.clone(), self.waker.clone(), text.to_string());
            let answer = RcBlock::new(move |_: NSInteger, results: NonNull<NSArray<NSTextCheckingResult>>, _: NonNull<NSOrthography>, _: NSInteger| {
                // SAFETY: the array is the block's for the call.
                let results = unsafe { results.as_ref() };
                let words = results.iter().filter_map(|word| {
                    let range = word.range();
                    utf16_to_bytes(&text, range.location, range.length).map(|(start, end)| start..end)
                });
                let words = words.collect();
                answers.lock().unwrap_or_else(|e| e.into_inner()).insert(text.clone(), words);
                waker.wake();
            });
            let whole = NSRange::new(0, string.length());
            // SAFETY: no options, and a block that owns what it uses and can
            // run on any thread.
            unsafe {
                self.checker.requestCheckingOfString_range_types_options_inSpellDocumentWithTag_completionHandler(&string, whole, NSTextCheckingType::Spelling.0, None, 0, Some(&answer));
            }
        }
        None
    }

    fn suggest(&mut self, text: &str, word: Range<usize>) -> Vec<String> {
        let start = bytes_to_utf16(text, word.start);
        let range = NSRange::new(start, bytes_to_utf16(text, word.end) - start);
        let guesses = self.checker.guessesForWordRange_inString_language_inSpellDocumentWithTag(range, &NSString::from_str(text), None, 0);
        guesses.map(|guesses| guesses.iter().map(|guess| guess.to_string()).collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_systems_checker_answers_in_bytes_without_being_waited_for() {
        let ui = secant::Ui::new(secant::theme::ThemeSpec { seed: secant::color::Seed::new(0.5, 0.5, 0.0), appearance: secant::theme::Appearance::Dark }, |_| secant::el());
        let woken = Arc::new(Mutex::new(0));
        let count = woken.clone();
        let mut ui = ui;
        ui.set_wake_host(move || *count.lock().unwrap() += 1);
        let mut spelling = Spelling::new(ui.waker());
        let text = "The 😀 wrogn word is here, and anohter one";
        let started = Instant::now();
        assert_eq!(spelling.check(text), None, "asked");
        assert!(started.elapsed() < Duration::from_millis(400), "it waited {:?}", started.elapsed());
        while *woken.lock().unwrap() == 0 {
            assert!(started.elapsed() < Duration::from_secs(20), "no answer");
            // The answer comes through the run loop or on a thread of its own.
            objc2_foundation::NSRunLoop::currentRunLoop().runUntilDate(&objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(0.01));
            std::thread::sleep(Duration::from_millis(5));
        }
        let words = spelling.check(text).expect("answered");
        assert_eq!(words.iter().map(|w| &text[w.clone()]).collect::<Vec<_>>(), ["wrogn", "anohter"]);
        assert!(spelling.suggest(text, words[0].clone()).iter().any(|w| w == "wrong"));
        assert_eq!(spelling.check(text), None, "asked again after it is told, as when a word is learned");
    }
}
