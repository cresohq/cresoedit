use super::{UserBodyDisplay, markdown_renders_blank, user_body_display};

#[test]
fn shows_markdown_only_prompts_as_raw_text() {
    for text in [
        "1.", "1)", "10.", "-", "*", "+", "#", "######", ">", "---", "***", "___", "```", "~~~",
        "```rust", "- - -", "> 1.", ">>", "1. -", "# ", "",
    ] {
        assert_eq!(user_body_display(text), UserBodyDisplay::Raw, "{text:?}");
        let spaced = format!("{text}   ");
        assert_eq!(
            user_body_display(&spaced),
            UserBodyDisplay::Raw,
            "{spaced:?}"
        );
    }
}

#[test]
fn shows_multiline_markdown_only_prompts_as_raw_text() {
    assert!(markdown_renders_blank("1.\n2."));
    assert!(markdown_renders_blank("-\n\n*\n+"));
    assert!(markdown_renders_blank("```\n```"));
    assert!(markdown_renders_blank("```\n\n```"));
    assert!(markdown_renders_blank("#\n---"));
}

#[test]
fn keeps_markdown_for_messages_with_content() {
    for text in [
        "1. Fix the bug",
        "- item",
        "# Heading",
        "> quoted",
        "hello",
        "1",
        "1.5",
        "#hashtag",
        "-flag",
        "*emphasis*",
        "**",
        "`",
        "``",
        "1234567890.",
        "--",
        "-*-",
        "=",
        "[link](https://example.com)",
        "Look at `code`",
        "1.\nmore text",
        "-\n- item",
    ] {
        assert_eq!(
            user_body_display(text),
            UserBodyDisplay::Markdown,
            "{text:?}"
        );
    }
}

#[test]
fn keeps_markdown_for_fenced_code_with_content() {
    assert!(!markdown_renders_blank("```\nlet x = 1;\n```"));
    assert!(!markdown_renders_blank("```\n1.\n```"));
    assert!(!markdown_renders_blank("```\n~~~\n```"));
    assert!(!markdown_renders_blank("~~~\n#\n"));
}
