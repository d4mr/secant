# Text and fields

Set words in one call, style parts of a line, and let people edit.

## Words

`text("Design review").weight(600.0).ink(Ink::Quiet)` is a line of text. `.wrap()` lets it take several. `.truncate()` ends it in an ellipsis when there's no room, and the tree still knows the full words.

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
| `.multiline()`, `.lines(1, 6)` | break lines, and grow up to a limit |
| `.secure()` | show bullets |
| `.read_only()` | allow selecting and copying only |
| `.select_on_focus()` | select everything when it's pressed |

## Faces

Text is set in the system's font. `.font(Font::Mono)` is for code, and `.font(Font::Family("Name"))` names an installed one. [`Font`](crate::text::Font) has the rest.
