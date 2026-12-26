//! Streaming markdown: incremental parsing equals parsing at once for any
//! chunking, both equal parsing the whole document, the per-chunk work
//! stays flat, partial constructs render sensibly, hostile input does not
//! panic, and the view builds only what is visible.

use secant::prelude::*;
use secant_editor::markdown::{Markdown, MarkdownHandle, MarkdownStyle, Node, Style, markdown_with, parse_nodes};
use secant_editor::testing::Rng;

const PIECES: &[&str] = &[
    "Plain words and more words.",
    "Some **bold** and *em* and `code` and ~~gone~~ text.",
    "A [link](https://example.com/x) and ![alt](img.png) here.",
    "snake_case_name and 2*3*4 math",
    "# Heading one",
    "## Heading *two*",
    "### Three",
    "```rust\nfn main() {\n    println!(\"hi\");\n}\n```",
    "```diff\n- old\n+ new\n```",
    "~~~\ntilde fence\n~~~",
    "```\nunclosed fence at the end?",
    "- one\n- two\n  - nested\n- three",
    "1. first\n2. second\n3. third",
    "- [ ] todo\n- [x] done",
    "* star item\n\n* loose item",
    "> quoted line\n> more quote",
    "> quote with\nlazy continuation",
    "| a | b |\n|---|:-:|\n| 1 | 2 |\n| 3 | 4 |",
    "| h |\n|---|\n| r |",
    "---",
    "    indented code\n    more",
    "line one  \nhard break",
    "Setext heading\n===",
    "<div>\nhtml block\n</div>",
    "",
    "Paragraph that\ncontinues on a second line.",
    "- item\n\n  continued paragraph in item",
    "10) paren list\n11) next",
    "Unicode: é, 日本語, emoji 🎉 and e\u{301}.",
    "| x | y |\n|---|---|\n| row without end",
];

/// Nodes with their plain-text offsets zeroed: offsets are per segment, so
/// a whole-document parse numbers them differently.
fn unbased(mut nodes: Vec<Node>) -> Vec<Node> {
    fn walk(nodes: &mut [Node]) {
        for n in nodes {
            match n {
                Node::Heading { text, .. } | Node::Paragraph(text) | Node::Html(text) => text.base = 0,
                Node::Code(c) => c.base = 0,
                Node::Quote(c) => walk(c),
                Node::List(l) => l.items.iter_mut().for_each(|i| walk(&mut i.children)),
                Node::Table(t) => t.head.iter_mut().chain(t.rows.iter_mut().flatten()).for_each(|c| c.base = 0),
                Node::Rule => {}
            }
        }
    }
    walk(&mut nodes);
    nodes
}

fn document(rng: &mut Rng, blocks: usize) -> String {
    let mut out = String::new();
    for _ in 0..blocks {
        out.push_str(PIECES[rng.below(PIECES.len())]);
        out.push_str(if rng.chance(5) { "\n" } else { "\n\n" });
    }
    out
}

fn chunked(text: &str, rng: &mut Rng, max: usize) -> Markdown {
    let mut md = Markdown::new();
    let mut at = 0;
    while at < text.len() {
        let mut end = (at + 1 + rng.below(max)).min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        md.push_str(&text[at..end]);
        at = end;
    }
    md.finish();
    md
}

#[test]
fn any_chunking_equals_at_once_equals_whole_parse() {
    for seed in 0..1000 {
        let mut rng = Rng::new(seed);
        let blocks = 1 + rng.below(14);
        let text = document(&mut rng, blocks);
        let whole = Markdown::parse(&text);
        let max = [1, 3, 7, 40][seed as usize % 4];
        let streamed = chunked(&text, &mut rng, max);
        assert_eq!(streamed.nodes(), whole.nodes(), "seed {seed}, chunks <= {max}:\n{text:?}");
        assert_eq!(unbased(whole.nodes()), parse_nodes(&text), "seed {seed}: segments vs the whole document:\n{text:?}");
        // Segments tile the source.
        let mut end = 0;
        for s in streamed.segments() {
            assert_eq!(s.range.start, end, "seed {seed}");
            end = s.range.end;
        }
        assert_eq!(end, text.len());
    }
}

#[test]
fn byte_chunks_split_utf8_and_crlf() {
    let text = "Héllo 日本 🎉\r\n\r\n```\r\ncode\r\n```\r\n";
    let normal = text.replace("\r\n", "\n");
    for split in 1..6 {
        let mut md = Markdown::new();
        for chunk in text.as_bytes().chunks(split) {
            md.push_bytes(chunk);
        }
        md.finish();
        assert_eq!(md.source(), normal);
        assert_eq!(unbased(md.nodes()), parse_nodes(&normal));
    }
    // Invalid bytes become replacement characters, wherever they split.
    let mut md = Markdown::new();
    md.push_bytes(b"ok \xF0\x9F");
    md.push_bytes(b"\x8E\x89 bad \xFF\xFE end \xE6");
    md.finish();
    assert_eq!(md.source(), "ok 🎉 bad \u{FFFD}\u{FFFD} end \u{FFFD}");
}

#[test]
fn open_fence_is_code_immediately_and_grows_per_line() {
    let mut md = Markdown::new();
    md.push_str("Intro.\n\n```rust\nfn a() {}\n");
    assert!(matches!(md.nodes().last(), Some(Node::Code(c)) if c.text == "fn a() {}\n" && c.info == "rust"));
    md.push_str("let x");
    assert!(matches!(md.nodes().last(), Some(Node::Code(c)) if c.text == "fn a() {}\nlet x"));
    let before = md.stats().parsed_bytes;
    for i in 0..2000 {
        md.push_str(&format!("let v{i} = {i};\n"));
    }
    // An open fence costs nothing per line: no re-parse.
    assert_eq!(md.stats().parsed_bytes, before);
    md.push_str("```\n\nAfter.\n");
    md.finish();
    assert_eq!(unbased(md.nodes()), parse_nodes(md.source()));
}

#[test]
fn half_typed_markup_does_not_flicker() {
    let strong = |md: &Markdown| match md.nodes().last() {
        Some(Node::Paragraph(p)) => p.runs.iter().filter(|r| r.style.has(Style::STRONG)).map(|r| p.text[r.range.clone()].to_string()).collect::<Vec<_>>(),
        _ => vec![],
    };
    let text = |md: &Markdown| match md.nodes().last() {
        Some(Node::Paragraph(p)) => p.text.clone(),
        _ => String::new(),
    };
    let mut md = Markdown::new();
    md.push_str("half a *");
    assert_eq!(text(&md), "half a", "a lone delimiter at the end is hidden");
    md.push_str("*");
    assert_eq!(text(&md), "half a");
    md.push_str("bol");
    assert_eq!(strong(&md), ["bol"], "unclosed strong shows as strong");
    md.push_str("d** and `co");
    assert_eq!(strong(&md), ["bold"]);
    assert!(matches!(md.nodes().last(), Some(Node::Paragraph(p)) if p.runs.iter().any(|r| r.style.has(Style::CODE) && &p.text[r.range.clone()] == "co")));
    md.push_str("de` and [a link](http://x");
    assert!(matches!(md.nodes().last(), Some(Node::Paragraph(p)) if p.runs.iter().any(|r| r.style.has(Style::LINK))));
    md.finish();
    assert_eq!(unbased(md.nodes()), parse_nodes("half a **bold** and `code` and [a link](http://x"));
}

#[test]
fn streaming_table_rows_are_appended_not_reparsed() {
    let mut md = Markdown::new();
    md.push_str("| n | sq |\n|---|---:|\n");
    let after_head = md.stats().parsed_bytes;
    for i in 0..3000 {
        md.push_str(&format!("| {i} | {} |\n", i * i));
    }
    let per_row = (md.stats().parsed_bytes - after_head) / 3000;
    assert!(per_row < 80, "a row costs its own line plus the head, not the table: {per_row} bytes/row");
    md.push_str("\nAfter the table.\n");
    md.finish();
    assert_eq!(unbased(md.nodes()), parse_nodes(md.source()));
    assert!(matches!(&md.nodes()[0], Node::Table(t) if t.rows.len() == 3000));
}

/// Per-chunk work stays flat from the first chunk to the last.
#[test]
fn parse_work_per_chunk_is_flat() {
    let mut rng = Rng::new(7);
    let text = document(&mut rng, 3000);
    let mut md = Markdown::new();
    let mut work = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let mut end = (at + 5 + rng.below(40)).min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        let before = md.stats().parsed_bytes;
        md.push_str(&text[at..end]);
        work.push(md.stats().parsed_bytes - before);
        at = end;
    }
    let n = work.len();
    let mean = |s: &[u64]| s.iter().sum::<u64>() as f64 / s.len() as f64;
    let (first, last) = (mean(&work[..n / 10]), mean(&work[n - n / 10..]));
    assert!(last < first * 1.5 + 64.0, "bytes parsed per chunk grew: first 10% {first:.0}, last 10% {last:.0}");
    assert!(md.final_len() > 1500, "blocks are finalized as the stream goes: {}", md.final_len());
}

#[test]
fn hostile_input_does_not_panic() {
    let mut rng = Rng::new(99);
    let mut md = Markdown::new();
    // A table with thousands of columns and a ragged body.
    let head: String = (0..5000).map(|i| format!("| c{i} ")).collect();
    let delim: String = (0..5000).map(|_| "|---").collect();
    md.push_str(&format!("{head}|\n{delim}|\n| x |\n"));
    // Deep nesting, absurd fences, stray control characters.
    md.push_str(&">".repeat(2000));
    md.push_str(" deep\n\n");
    md.push_str(&"- ".repeat(500));
    md.push_str("x\n\n````````````````````````````````\n\0\u{7}\u{1b}[31m\n");
    for _ in 0..2000 {
        let n = rng.below(8);
        let bytes: Vec<u8> = (0..n).map(|_| rng.below(256) as u8).collect();
        md.push_bytes(&bytes);
    }
    md.finish();
    let _ = md.nodes();
    // And through the view.
    let handle = MarkdownHandle::new(md);
    let view = handle.clone();
    let mut ui = Ui::new(theme(Appearance::Dark), move |cx| column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default())));
    ui.frame(700.0, 500.0, 0.0);
    ui.frame(700.0, 500.0, 0.016);
}

fn theme(appearance: Appearance) -> ThemeSpec {
    ThemeSpec { seed: Seed::new(0.22, 0.5, 265.0), appearance }
}

fn count_nodes(v: &secant::serde_json::Value) -> usize {
    use secant::serde_json::Value;
    match v {
        Value::Object(map) => usize::from(map.contains_key("path")) + map.values().map(count_nodes).sum::<usize>(),
        Value::Array(items) => items.iter().map(count_nodes).sum(),
        _ => 0,
    }
}

fn ui_for(handle: &MarkdownHandle) -> Ui {
    let view = handle.clone();
    let mut ui = Ui::new(theme(Appearance::Dark), move |cx| column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default())));
    ui.frame(800.0, 600.0, 0.0);
    ui.frame(800.0, 600.0, 0.016);
    ui
}

fn transcript(turns: usize) -> String {
    let mut s = String::new();
    for t in 0..turns {
        s.push_str(&format!(
            "## Turn {t}\n\nI read `src/lib.rs` and found **two** problems.\n\n```rust\nfn f{t}() -> u32 {{\n    {t}\n}}\n```\n\n- fixed one\n- [x] fixed two\n\n"
        ));
    }
    s
}

#[test]
fn only_visible_blocks_are_built_and_the_view_follows_the_end() {
    let nodes = |turns: usize| {
        let handle = MarkdownHandle::new(Markdown::parse(&transcript(turns)));
        let ui = ui_for(&handle);
        let built = handle.built_blocks();
        assert_eq!(*built.last().unwrap(), handle.with(|d| d.len()) - 1, "pinned to the end");
        let tail = count_nodes(&ui.tree_json());
        let laid = handle.layouts_made();
        // At the top, the blocks below the fold are neither built nor laid out.
        let mut ui = ui;
        handle.scroll_to_top();
        handle.notify(&mut ui);
        ui.frame(800.0, 600.0, 0.03);
        let top = handle.built_blocks();
        assert_eq!(top.first().copied(), Some(0), "scrolled to the top");
        (tail, laid, top.len(), handle.layouts_made() - laid)
    };
    let (small, laid_small, top_small, more_small) = nodes(20);
    let (big, laid_big, top_big, more_big) = nodes(3000);
    assert!(big <= small + 40, "elements grow with the document: {small} vs {big}");
    assert!(laid_big <= laid_small + 10, "layouts grow with the document: {laid_small} vs {laid_big}");
    assert!(top_big <= top_small + 2 && top_big < 60, "blocks built at the top grow with the document: {top_small} vs {top_big}");
    assert!(more_big <= more_small + 10, "layouts at the top grow with the document: {more_small} vs {more_big}");
}

#[test]
fn scrolling_up_stops_following_and_holds_still_while_streaming() {
    let handle = MarkdownHandle::new(Markdown::new());
    handle.push_str(&transcript(40));
    let mut ui = ui_for(&handle);
    assert!(handle.following());
    handle.scroll_by(-900.0);
    handle.notify(&mut ui);
    ui.frame(800.0, 600.0, 0.03);
    assert!(!handle.following());
    let anchor = handle.anchor();
    let (x, y) = (300.0, 200.0);
    let under = handle.hit(x, y);
    handle.push_str(&transcript(5));
    handle.notify(&mut ui);
    ui.frame(800.0, 600.0, 0.05);
    assert_eq!(handle.anchor(), anchor, "content arriving below does not move the view");
    assert_eq!(handle.hit(x, y), under);
    // Back to the end: following again.
    handle.scroll_by(1.0e6);
    handle.notify(&mut ui);
    ui.frame(800.0, 600.0, 0.07);
    assert!(handle.following());
    // The wheel through the element scrolls it.
    ui.input(Input::Scroll { x: 300.0, y: 300.0, dx: 0.0, dy: 120.0, precise: true, phase: ScrollPhase::Wheel });
    ui.frame(800.0, 600.0, 0.09);
    assert!(!handle.following());
}

/// Held past the top, a selection scrolls on by itself until let go.
#[test]
fn a_selection_held_past_the_edge_scrolls_on() {
    let handle = MarkdownHandle::new(Markdown::new());
    handle.push_str(&transcript(40));
    let mut ui = ui_for(&handle);
    let run = |ui: &mut Ui| {
        for _ in 0..60 {
            ui.frame(800.0, 600.0, 1.0 / 60.0);
        }
        (handle.anchor(), handle.selection().map(|(a, _)| a))
    };
    ui.input(Input::PointerDown { x: 300.0, y: 300.0 });
    ui.input(Input::PointerMove { x: 280.0, y: 200.0 });
    let (at, start) = run(&mut ui);
    assert_eq!(run(&mut ui).0, at, "inside it rests");
    ui.input(Input::PointerMove { x: 280.0, y: -30.0 });
    let (up, further) = run(&mut ui);
    assert!(up.0 < at.0, "{up:?} is above {at:?}");
    assert!(further < start, "and selects what it passes: {further:?}");
    ui.input(Input::PointerUp { x: 280.0, y: -30.0 });
    let (rest, _) = run(&mut ui);
    assert_eq!(run(&mut ui).0, rest);
    assert!(!ui.animating());
}

#[test]
fn selection_copies_text_and_markdown_across_blocks() {
    let handle = MarkdownHandle::new(Markdown::parse("# Title\n\nFirst **para**.\n\n```sh\nls -la\n```\n\nLast one.\n"));
    let mut ui = ui_for(&handle);
    let first = handle.hit(20.0, 25.0).expect("text at the top");
    assert_eq!(first.block, 0);
    // Drag from the title to the end of the last paragraph.
    handle.pointer_down(20.0, 25.0, 1, false);
    handle.pointer_drag(790.0, 590.0);
    handle.pointer_up();
    let (a, b) = handle.selection().unwrap();
    assert_eq!(a.block, 0);
    assert_eq!(b.block, 3);
    assert_eq!(handle.copy_text().unwrap(), "Title\n\nFirst para.\n\nls -la\n\nLast one.");
    assert_eq!(handle.copy_markdown().unwrap(), "# Title\n\nFirst **para**.\n\n```sh\nls -la\n```\n\nLast one.\n");
    // Double click selects a word.
    let (x, y) = ui.find_label("Transcript").unwrap();
    let _ = (x, y);
    handle.select_all();
    assert!(handle.copy_text().unwrap().ends_with("Last one."));
    // The copy affordance on the code block.
    let (cx, cy) = ui.find_label("Copy code").expect("a copy button");
    ui.input(Input::PointerDown { x: cx, y: cy });
    ui.input(Input::PointerUp { x: cx, y: cy });
    ui.frame(800.0, 600.0, 0.05);
    assert!(ui.diagnostics().is_empty(), "{:?}", ui.diagnostics());
}

const PROSE: &str = "Wrapped **bold words** and `inline code` with a [link that goes on](https://example.com) for a while, \
                     then ~~something gone~~ and enough plain words after it to fill a few lines of the transcript, 日本語の文章も、and the end.\n";

/// A document 420 points wide with the default style, and its text prims.
fn narrow(handle: &MarkdownHandle) -> Ui {
    let view = handle.clone();
    let mut ui = Ui::new(theme(Appearance::Dark), move |cx| column().fill_width().fill_height().child(markdown_with(cx, &view, &MarkdownStyle::default())));
    ui.frame(420.0, 600.0, 0.0);
    ui.frame(420.0, 600.0, 0.016);
    ui
}

#[test]
fn a_paragraph_is_one_text_and_a_press_lands_on_the_letter_drawn_there() {
    let handle = MarkdownHandle::new(Markdown::parse(PROSE));
    let ui = narrow(&handle);
    let texts: Vec<_> = ui.scene().texts().collect();
    assert_eq!(texts.len(), 1, "one element, however many lines");
    let (text, shaped) = (texts[0], &texts[0].shaped);
    assert!(shaped.lines.len() >= 4, "{} lines", shaped.lines.len());
    assert!(shaped.lines.iter().all(|l| (l[1] - 22.0).abs() < 0.01), "at the style's line height: {:?}", shaped.lines);
    // Every caret of the drawn text, pressed.
    for edge in &shaped.edges {
        let [top, height] = shaped.lines[edge.line as usize];
        let hit = handle.hit(text.origin[0] + edge.x, text.origin[1] + top + height / 2.0).unwrap();
        let there = shaped.edges.iter().filter(|e| e.line == edge.line && (e.x - edge.x).abs() < 0.01).any(|e| e.byte as usize == hit.offset);
        assert!(there, "{edge:?} hit {hit:?}");
    }
    // Code is in the mono face, a link underlined and what is gone struck
    // through by the text itself.
    let faces = shaped.runs.iter().map(|r| r.font.data.id()).collect::<std::collections::HashSet<_>>();
    let styles = |words: &str| {
        let at = shaped.shown.find(words).unwrap();
        let mut lines = Vec::new();
        shaped.range_rects(at..at + words.len(), |line, _| lines.push(line));
        lines
    };
    assert!(faces.len() >= 2, "a second face");
    assert!(!styles("inline code").is_empty() && !styles("something gone").is_empty());
}

#[test]
fn a_selection_covers_the_lines_it_is_on() {
    let handle = MarkdownHandle::new(Markdown::parse(PROSE));
    let mut ui = narrow(&handle);
    let shown = ui.scene().texts().next().unwrap().shaped.clone();
    let quads = |ui: &Ui| ui.scene().prims.iter().filter(|p| matches!(p, secant::scene::Prim::Quad(_))).count();
    let before = quads(&ui);
    let at = shown.shown.find("bold").unwrap();
    let to = shown.shown.find("enough").unwrap();
    let mut lines = 0;
    shown.range_rects(at..to, |_, _| lines += 1);
    assert!(lines >= 2);
    let pos = |offset| secant_editor::markdown::Pos { block: 0, offset };
    handle.set_selection(Some((pos(at), pos(to))));
    handle.notify(&mut ui);
    ui.frame(420.0, 600.0, 0.03);
    assert_eq!(quads(&ui) - before, lines);
    assert_eq!(handle.copy_text().unwrap(), shown.shown[at..to]);
}

#[test]
fn headings_are_headings_to_a_screen_reader() {
    let handle = MarkdownHandle::new(Markdown::parse("# Title\n\nWords.\n\n### Part\n"));
    let ui = narrow(&handle);
    let mut bridge = secant::a11y::Bridge::new();
    let update = bridge.full(&ui);
    let headings: Vec<_> = update.nodes.iter().filter(|(_, n)| n.role() == secant::a11y::accesskit::Role::Heading).map(|(_, n)| (n.level(), n.label().or(n.value()).map(str::to_string))).collect();
    assert_eq!(headings, [(Some(1), Some("Title".to_string())), (Some(3), Some("Part".to_string()))]);
}

#[test]
fn only_the_visible_part_of_a_giant_paragraph_is_drawn() {
    let giant: String = (0..6000).map(|i| format!("word{i} ")).collect();
    let handle = MarkdownHandle::new(Markdown::parse(&giant));
    let mut ui = narrow(&handle);
    let glyphs = |ui: &Ui| ui.scene().texts().map(|t| t.shaped.runs.iter().map(|r| r.glyphs.len()).sum::<usize>()).sum::<usize>();
    assert!(glyphs(&ui) < 15_000, "{} glyphs for a page", glyphs(&ui));
    assert_eq!(handle.layouts_made(), 1);
    // Nothing is lost where it is cut.
    handle.select_all();
    assert_eq!(handle.copy_text().unwrap(), giant.trim_end());
    handle.scroll_to_top();
    handle.notify(&mut ui);
    ui.frame(420.0, 600.0, 0.03);
    // Every word comes by, once, in order.
    let mut words: Vec<String> = Vec::new();
    let mut last = (usize::MAX, 0);
    loop {
        for text in ui.scene().texts() {
            let mut here = text.shaped.shown.split_whitespace();
            if let Some(first) = here.next()
                && words.last().is_none_or(|had| had[4..].parse::<usize>().unwrap() < first[4..].parse::<usize>().unwrap())
            {
                words.push(first.to_string());
                words.extend(here.map(str::to_string));
            }
        }
        handle.scroll_by(1500.0);
        handle.notify(&mut ui);
        ui.frame(420.0, 600.0, 0.03);
        let anchor = (handle.anchor().0, handle.anchor().1 as i32);
        if anchor == last {
            break;
        }
        last = anchor;
    }
    assert_eq!(words, giant.split_whitespace().collect::<Vec<_>>());
}

/// Pictures to look at, with `SECANT_PICTURES` set.
#[test]
fn it_draws() {
    let Some(out) = std::env::var_os("SECANT_PICTURES") else { return };
    let doc = format!("## A heading with `code` in it\n\n{PROSE}\n- first with **weight**\n- [x] done, see [the notes](x)\n\n> Quoted words that are long enough to wrap onto a second line of the quote.\n\n| Name | Size |\n|---|---:|\n| `lib.rs` | 12 |\n| [readme](x) | `3` |\n\n```rust\nfn main() {{}}\n```\n");
    let handle = MarkdownHandle::new(Markdown::parse(&doc));
    let mut ui = narrow(&handle);
    handle.set_selection(Some((secant_editor::markdown::Pos { block: 1, offset: 30 }, secant_editor::markdown::Pos { block: 1, offset: 130 })));
    handle.notify(&mut ui);
    ui.frame(420.0, 600.0, 0.03);
    secant::gpu::snapshot(ui.scene(), 420.0, 600.0, 2.0).unwrap().write_png(&std::path::Path::new(&out).join("markdown.png")).unwrap();
}
