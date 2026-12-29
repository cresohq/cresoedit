use proptest::prelude::*;
use ratatui::style::Modifier;
use ratatui::text::Line;

use super::{CODE, Streamed, blocks, children, parse};

/// The lines of the Markdown `source`, formatted in one go.
fn format(source: &str, width: usize) -> Vec<Line<'static>> {
    parse(source).map_or_else(Vec::new, |root| blocks(children(&root), width, true))
}

fn text(source: &str, width: usize) -> Vec<String> {
    format(source, width).iter().map(Line::to_string).collect()
}

fn streamed(view: &Streamed) -> Vec<Line<'static>> {
    view.lines(0..view.len()).cloned().collect()
}

/// The style of the first span that contains `needle`.
fn style_of(source: &str, needle: &str) -> Option<ratatui::style::Style> {
    let lines = format(source, 80);
    let mut spans = lines.iter().flat_map(|line| &line.spans);
    let span = spans.find(|span| span.content.contains(needle))?;
    Some(span.style)
}

#[test]
fn blocks_are_shown_without_their_marks() {
    for (source, expected) in [
        ("# Title\ntext", vec!["Title", "", "text"]),
        ("**bold** and `code`", vec!["bold and code"]),
        ("- a\n- b\n  - c", vec!["• a", "• b", "  • c"]),
        ("3. a\n4. b", vec!["3. a", "4. b"]),
        ("- [x] done\n- [ ] open", vec!["• [x] done", "• [ ] open"]),
        ("- a\n\n- b\n- c", vec!["• a", "", "• b", "• c"]),
        ("- a\n\n  more", vec!["• a", "  ", "  more"]),
        ("a\n\n```\n```\n\nb", vec!["a", "", "b"]),
        ("> quote", vec!["│ quote"]),
        ("a\nb", vec!["a", "b"]),
        ("[docs](https://a.b)", vec!["docs (https://a.b)"]),
        ("https://a.b", vec!["https://a.b"]),
        ("Vec<String> & <b>", vec!["Vec<String> & <b>"]),
    ] {
        assert_eq!(text(source, 40), expected, "{source:?}");
    }
}

#[test]
fn styles_tell_what_is_important() {
    let bold = |source, needle| {
        style_of(source, needle).is_some_and(|style| style.add_modifier.contains(Modifier::BOLD))
    };
    assert!(bold("# Title", "Title"));
    assert!(bold("a **b** c", "b"));
    assert!(!bold("a **b** c", "c"));
    assert_eq!(style_of("a `b` c", "b"), Some(CODE));
}

#[test]
fn code_blocks_keep_their_text_exactly() {
    let mut view = Streamed::markdown(40);
    view.update("Look:\n\n```rust\nfn a() {\n    b *c*;\n\n}\n```\nafter");
    let lines: Vec<String> = streamed(&view).iter().map(Line::to_string).collect();
    assert_eq!(
        lines,
        ["Look:", "", "fn a() {", "    b *c*;", "", "}", "", "after"]
    );
}

/// The text lines of `source` when it arrives character by character.
fn arriving(source: &str) -> Vec<String> {
    let mut view = Streamed::markdown(40);
    for (end, ch) in source.char_indices() {
        view.update(source.get(..end + ch.len_utf8()).unwrap_or_default());
    }
    streamed(&view).iter().map(Line::to_string).collect()
}

#[test]
fn only_a_real_fence_ends_a_code_block() {
    for (source, expected) in [
        (
            "```python\ndef f():\n    \"\"\"\n    ```\n    x\n    ```\n    \"\"\"\n    *a*\n```\nend",
            vec![
                "def f():",
                "    \"\"\"",
                "    ```",
                "    x",
                "    ```",
                "    \"\"\"",
                "    *a*",
                "",
                "end",
            ],
        ),
        (
            "1. ```bash\n   ls\n   ```\n\nThen:\n\n```\na\n\nb\n```\n\n**Done.**\n",
            vec!["1. ls", "", "Then:", "", "a", "", "b", "", "Done."],
        ),
        (
            "````md\n```\n*a*\n```\n````\n*b*\n",
            vec!["```", "*a*", "```", "", "b"],
        ),
    ] {
        assert_eq!(arriving(source), expected, "{source:?}");
    }
}

#[test]
fn tables_line_up_and_fit() {
    let source = "| Name | Size |\n|:--|--:|\n| a | 1 |\n| long | 100 |";
    assert_eq!(
        text(source, 40),
        ["Name │ Size", "─────┼─────", "a    │    1", "long │  100",]
    );
    let wide = "| a | b |\n|--|--|\n| one two three four | five six seven |";
    for width in [8, 13, 20, 30] {
        let lines = format(wide, width);
        assert!(
            lines.iter().all(|line| line.width() <= width),
            "{width}: {lines:?}"
        );
        let joined: String = lines.iter().map(Line::to_string).collect();
        assert!(
            joined.contains("three") && joined.contains("seven"),
            "{joined}"
        );
    }
}

#[test]
fn finished_parts_are_not_formatted_again() {
    let mut source = String::new();
    let mut view = Streamed::markdown(60);
    for paragraph in 0..50 {
        source.push_str("Some **words** of the answer.\n\n");
        view.update(&source);
        source.push_str("## Next\n\n");
        view.update(&source);
        // Only the block that can still grow is open.
        assert!(source.len() - view.finished() < 60, "paragraph {paragraph}");
    }
    for item in 1..50 {
        source.push_str("1. an item\n");
        view.update(&source);
        assert!(source.len() - view.finished() < 60, "item {item}");
    }
    let last = streamed(&view).last().map(Line::to_string);
    assert_eq!(last.as_deref(), Some("49. an item"));
    source.push_str("\n```\n");
    for _ in 0..50 {
        source.push_str("a line of code\n");
        view.update(&source);
        assert_eq!(view.finished(), source.len());
    }
}

/// Blocks of a typical answer, in any order.
fn answer() -> impl Strategy<Value = String> {
    let block = prop::sample::select(vec![
        "A paragraph with **bold** and `code`.\n\n",
        "Two\nlines.\n\n",
        "# Heading\n\n",
        "- one\n- two\n\n  more of two\n\n",
        "1. first\n\n2. second\n\n",
        "3. a\n4. b\n\n   more\n5. c\n",
        "* other\n  1. nested\n\n  2. list\n* end\n",
        "1. ```\n   code\n   ```\n2. next\n\n",
        "```\n    ```\n  text\n```\n",
        "```\n```\n\n",
        "    indented code\n\n",
        "- item\n\n  ```\n  code in a list\n\n  more\n  ```\n\n",
        "```rust\nfn main() {}\n\n// end\n```\n\n",
        "~~~\n```\n~~~\n",
        "| a | b |\n|---|---|\n| 1 | 2 |\n\n",
        "> quote\n> goes on\n\n",
        "---\n\n",
        "日本語 text\n\n",
    ]);
    prop::collection::vec(block, 0..8).prop_map(|blocks| blocks.concat())
}

proptest! {
    #[test]
    fn the_pieces_an_answer_arrives_in_do_not_matter(
        source in answer(),
        cuts in prop::collection::vec(0usize..400, 0..12),
        width in 16usize..60,
    ) {
        let whole = format(&source, width);

        let mut cuts: Vec<usize> = cuts
            .into_iter()
            .filter(|cut| source.is_char_boundary(*cut))
            .collect();
        cuts.sort_unstable();
        let mut pieces = Streamed::markdown(width);
        for cut in cuts {
            pieces.update(source.get(..cut).unwrap_or(&source));
        }
        pieces.update(&source);
        prop_assert_eq!(streamed(&pieces), whole.clone());
        prop_assert!(whole.iter().all(|line| line.width() <= width));
    }

    #[test]
    fn any_text_can_be_formatted(source in "[-#>|`~*_\\[\\]() \n0-9a-z.]{0,80}", width in 1usize..30) {
        let mut view = Streamed::markdown(width);
        view.update(&source);
        prop_assert_eq!(view.lines(0..view.len()).count(), view.len());
    }
}
