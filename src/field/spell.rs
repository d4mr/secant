//! Spelling: the host knows the words, a field marks the ones it does not
//! know, and an app's menu offers better ones.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use crate::store::{Act, Request};
use crate::text::ShapedText;
use crate::ui::Ui;

/// What knows how words are spelled: the platform's checker, given by the
/// host with [`Ui::set_speller`].
pub trait Speller {
    /// The byte ranges of the misspelled words of `text`, one paragraph.
    /// `None` when that is not known yet: start finding out, and
    /// [wake](crate::Waker::wake) the `Ui` when it is. The next frame asks
    /// again, and once told, not until the paragraph changes.
    fn check(&mut self, text: &str) -> Option<Vec<Range<usize>>>;
    /// Better words for the misspelled one at `word` of the paragraph
    /// `text`, best first.
    fn suggest(&mut self, text: &str, word: Range<usize>) -> Vec<String>;
}

/// A word a field marks as misspelled. An app's menu shows the suggestions
/// and hands the one chosen to [`Act::correct`].
#[derive(Clone, Debug, PartialEq)]
pub struct Misspelling {
    pub word: String,
    /// Better words, best first.
    pub suggestions: Vec<String>,
    pub(crate) path: String,
    pub(crate) range: Range<usize>,
}

/// What a field knows of its words' spelling.
#[derive(Default)]
pub(crate) struct Spelling {
    /// It has had focus: a field nobody typed in is not checked.
    met: bool,
    /// The misspelled words of each paragraph.
    paragraphs: HashMap<String, Rc<[Range<usize>]>>,
    /// The words of the text, and the glyphs that was checked with.
    words: Vec<Range<usize>>,
    of: Option<Rc<ShapedText>>,
    /// The word left alone because it is still being typed.
    typing: Option<Range<usize>>,
    /// The marks: `[x, y, width, thickness]` in text coordinates.
    pub marks: Vec<[f32; 4]>,
}

impl Spelling {
    pub fn forget(&mut self) {
        *self = Spelling { met: self.met, ..Spelling::default() };
    }

    /// Check what changed. `hold` is what is being typed or composed: a word
    /// it touches is not marked yet.
    pub fn refresh(&mut self, speller: &mut dyn Speller, shaped: &Rc<ShapedText>, text: &str, focused: bool, hold: Option<Range<usize>>) {
        self.met |= focused;
        if !self.met {
            return;
        }
        let checked = self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, shaped));
        if !checked {
            let mut known = true;
            self.words.clear();
            let mut before = std::mem::take(&mut self.paragraphs);
            let mut start = 0;
            for line in text.split_inclusive('\n') {
                let paragraph = line.trim_end_matches('\n');
                let words = match self.paragraphs.get(paragraph) {
                    Some(words) => words.clone(),
                    None => {
                        let told = before.remove_entry(paragraph).or_else(|| {
                            let mut words = if paragraph.trim().is_empty() { Vec::new() } else { speller.check(paragraph)? };
                            words.retain(|w| w.start < w.end && paragraph.get(w.clone()).is_some());
                            Some((paragraph.to_string(), words.into()))
                        });
                        let Some((key, words)) = told else {
                            known = false;
                            start += line.len();
                            continue;
                        };
                        self.paragraphs.insert(key, words.clone());
                        words
                    }
                };
                self.words.extend(words.iter().map(|w| start + w.start..start + w.end));
                start += line.len();
            }
            self.of = known.then(|| shaped.clone());
        }
        let typing = hold.and_then(|hold| self.words.iter().find(|w| w.start <= hold.end && hold.start <= w.end).cloned());
        if !checked || typing != self.typing {
            self.typing = typing;
            self.marks.clear();
            for word in self.words.iter().filter(|w| Some(*w) != self.typing.as_ref()) {
                // Heavier than an underline: it has to be seen, not read.
                shaped.decoration_rects(word.clone(), false, |[x, y, w, t]| self.marks.push([x, y, w, t * 1.35]));
            }
        }
    }

    fn at(&self, byte: usize) -> Option<Range<usize>> {
        self.words.iter().find(|w| w.contains(&byte) && Some(*w) != self.typing.as_ref()).cloned()
    }
}

impl Ui {
    /// Have fields check spelling with `speller`: multiline ones, and those
    /// that ask with [`El::spell_check`](crate::El::spell_check).
    pub fn set_speller(&mut self, speller: impl Speller + 'static) {
        self.speller = Some(Box::new(speller));
        self.recheck_spelling();
    }

    /// Check every field's words again: a word was learned, or the language
    /// is another one.
    pub fn recheck_spelling(&mut self) {
        for editor in self.editors.values_mut() {
            editor.spelling.forget();
        }
        self.repaint = true;
    }

    /// The misspelled word at a point, if a field marks one there.
    pub fn misspelling_at(&mut self, x: f32, y: f32) -> Option<Misspelling> {
        let index = self.hit(x, y, |_, _| true)?;
        let path = self.nodes[index].path.clone();
        let editor = self.editors.get(&path)?;
        let painted = &self.painted[index];
        let content = super::content_rect(painted.rect, self.nodes[index].padding);
        let [px, py] = painted.local(x, y);
        let (lx, ly) = editor.local(content, px, py);
        let layout = editor.editor.try_layout()?;
        let (cluster, _) = parley::Cluster::from_point_exact(layout, lx, ly)?;
        let range = editor.spelling.at(cluster.text_range().start)?;
        let text = editor.editor.raw_text();
        let from = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
        let to = text[range.end..].find('\n').map_or(text.len(), |at| range.end + at);
        let word = text[range.clone()].to_string();
        let suggestions = self.speller.as_mut()?.suggest(&text[from..to], range.start - from..range.end - from);
        Some(Misspelling { word, suggestions, path, range })
    }

    /// Put `better` where the misspelled word is, as [`Act::correct`] does:
    /// for a host that shows a menu of its own.
    pub fn correct(&mut self, wrong: &Misspelling, better: &str) {
        let there = self.editors.get(&wrong.path).is_some_and(|editor| {
            !editor.read_only && !editor.is_secure() && !editor.editor.is_composing() && editor.editor.raw_text().get(wrong.range.clone()) == Some(&wrong.word)
        });
        let Some(index) = self.index_of(&wrong.path).filter(|_| there) else { return };
        self.select_found(index, wrong.range.start, wrong.range.end, "`act.correct(..)`");
        self.edit_focused(Some(super::EditKind::Other), |editor, ts, _| {
            let better = super::clean(better, editor.multiline);
            editor.insert(ts, &better);
        });
    }
}

impl Act<'_> {
    /// The misspelled word under the menu press being answered
    /// (`.on_context_menu(..)` on a field or around it), with better words
    /// for the menu to offer.
    pub fn misspelling(&self) -> Option<Misspelling> {
        self.store.misspelling.clone()
    }

    /// Put `better` in place of a misspelled word, one step to undo.
    /// Nothing if the word is no longer there.
    pub fn correct(&mut self, wrong: &Misspelling, better: &str) {
        self.store.requests.push(Request::Correct(wrong.clone(), better.to_string()));
    }
}
