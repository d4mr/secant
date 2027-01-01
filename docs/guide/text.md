# Text and fields

Set words in one call, style parts of a line, and let people edit.

## Words

`text("Design review").weight(600.0).ink(Ink::Quiet)` is a line of text. `.wrap()` lets it take several. `.truncate()` ends it in an ellipsis when there's no room, and the tree still knows the full words. `.truncate_at(Cut::Middle)` leaves both ends, for a file's name or an address.

`.text_align(..)` sets where each line sits: `TextAlign::Center`, `End`, or `Justify`, which widens the spaces of wrapped lines to fill the width.

Sizes that follow the person's setting come from [`cx.font_size(TextKind::Body)`](crate::Cx::font_size): each kind of text grows as the system grows it, a caption by more than a title. [`cx.scaled(kind, size)`](crate::Cx::scaled) is for a size of your own, and both work with any font.

`.lang("ja")` says which language a text is in. Chinese and Japanese write some of the same characters differently, so names from elsewhere need it.

## Parts of a line

[`rich_text`](crate::rich_text) takes ranges with their own ink, weight or background. The line is still shaped as one piece. Type into this one:

```rust,live
use secant::prelude::*;

const TITLES: [&str; 5] = [
    "After the rain",
    "A tower of teacups",
    "Two windows",
    "Clouds with nowhere to be",
    "Inside a pocket watch",
];

fn finder(cx: &mut Cx) -> El {
    let query = cx.state("query", || "to".to_string());
    let words = query.get(cx).to_lowercase();

    let found = TITLES.iter().filter_map(|title| {
        let at = title.to_lowercase().find(&words)?;
        let hit = Span::new(at..at + words.len()).weight(750.0).ink(Ink::Accent);
        let line = rich_text(*title, vec![hit]).key(*title).font_size(15.0);
        Some(line.enter(|el| el.opacity(0.0)))
    });

    column().size(320.0, 218.0).gap(16.0).children([
        field(query).label("Search").placeholder("Search the paintings")
            .fill_width().padding_xy(14.0, 11.0).font_size(15.0)
            .radius(12.0).squircle().fill(Tok::Sunken).hairline(Tok::Border),
        column().padding_xy(14.0, 0.0).gap(10.0).children(found),
    ])
}
```

## Fields

A [`field`](crate::field) edits a `State<String>`. The text is yours to read and to change, and the field takes care of the caret, selection, undo, copy and paste, and input methods.

| Add | To |
| --- | --- |
| `.on_submit(..)` | hear Enter |
| `.completes_to(text, over_selection)` | what the arrow past the end puts in, one step to undo |
| `.multiline()`, `.lines(1, 6)` | break lines, and grow up to a limit |
| `.secure()` | show bullets |
| `.read_only()` | allow selecting and copying only |
| `.select_on_focus()` | select everything when it's pressed |
| `.spans(..)` | color parts of the text as it's typed |
| `.spell_check(true)` | mark misspelled words in a single line; a multiline field does already |

`.spans(..)` is given the text and answers with the same [`Span`](crate::text::Span)s. A field paints their ink, background and lines. Weight and font would move the letters under the caret, so those stay the field's own. Tag something:

```rust,live
use secant::prelude::*;

fn note(cx: &mut Cx) -> El {
    let text = cx.state("text", || "Paint the #harbour, then the #sky".to_string());

    field(text).label("Note").multiline()
        .size(320.0, 110.0).padding(14.0).font_size(15.0)
        .radius(12.0).squircle().fill(Tok::Sunken).hairline(Tok::Border)
        .spans(|text| {
            text.match_indices('#')
                .map(|(at, _)| {
                    let word = text[at + 1..].find(|c: char| !c.is_alphanumeric());
                    let end = word.map_or(text.len(), |n| at + 1 + n);
                    Span::new(at..end).ink(Ink::Accent)
                })
                .collect()
        })
}
```

On a phone, the keyboard is told what a field is for:

| Add | To |
| --- | --- |
| `.keyboard(Keyboard::Email)` | pick the keys |
| `.return_key(ReturnKey::Next)` | name the return key. `Next` goes to the next field by itself |
| `.content(FieldContent::Username)` | let the system fill it in, along with the fields beside it |
| `.password_rules(..)` | have it make a password the site takes |
| `.autocorrect(false)`, `.capitals(..)` | leave words as they are typed |
| `.keyboard_dismiss(KeyboardDismiss::Interactive)` on a scroll area | push the keyboard away with the finger that scrolls |

A scroll area makes room for the keyboard and keeps the caret in sight. There is nothing to add for that.

The host knows how words are spelled: see [`Speller`](crate::Speller). In a menu opened on a marked word, [`act.misspelling()`](crate::Act::misspelling) has the word and better ones, and [`act.correct(..)`](crate::Act::correct) puts one in.

## Faces

Text is set in the system's font. `.font(Font::Mono)` is for code, and `.font(Font::Family("Name"))` names an installed one. [`Font`](crate::text::Font) has the rest.
