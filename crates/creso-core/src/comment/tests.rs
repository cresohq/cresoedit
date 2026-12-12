use std::error::Error;

use super::*;

#[test]
fn toggles_php_single_line_and_roundtrips() -> Result<(), Box<dyn Error>> {
    let src = "<?php\n    $total = $a + $b;\n";
    let cursor = "<?php\n    $to".len();

    let commented =
        toggle_line_comment(src, cursor, cursor, LanguageId::Php).ok_or("expected PHP comment")?;
    assert_eq!(commented.text, "<?php\n    // $total = $a + $b;\n");
    assert_eq!(commented.selection_start, cursor + 3);
    assert_eq!(commented.selection_end, cursor + 3);

    let uncommented = toggle_line_comment(
        &commented.text,
        commented.selection_start,
        commented.selection_end,
        LanguageId::Php,
    )
    .ok_or("expected PHP uncomment")?;
    assert_eq!(uncommented.text, src);
    assert_eq!(uncommented.selection_start, cursor);
    Ok(())
}

#[test]
fn toggles_multiline_selection_at_common_indent_and_skips_blank_lines() -> Result<(), Box<dyn Error>>
{
    let src = "fn demo() {\n    let a = 1;\n\n        let b = 2;\n}\n";
    let start = "fn demo() {\n".len();
    let end = "fn demo() {\n    let a = 1;\n\n        let b = 2;\n".len();

    // Trailing newline at column 0 of `}` must NOT comment `}`.
    let commented =
        toggle_line_comment(src, start, end, LanguageId::Rust).ok_or("expected Rust comment")?;
    assert_eq!(
        commented.text,
        "fn demo() {\n    // let a = 1;\n\n    //     let b = 2;\n}\n"
    );

    let uncommented = toggle_line_comment(
        &commented.text,
        commented.selection_start,
        commented.selection_end,
        LanguageId::Rust,
    )
    .ok_or("expected Rust uncomment")?;
    assert_eq!(uncommented.text, src);
    Ok(())
}

#[test]
fn mixed_commented_and_uncommented_lines_comment_all_first() -> Result<(), Box<dyn Error>> {
    let src = "# already\nprint('hi')\n";
    let commented = toggle_line_comment(src, 0, src.len(), LanguageId::Python)
        .ok_or("expected Python comment")?;
    assert_eq!(commented.text, "# # already\n# print('hi')\n");

    let uncommented =
        toggle_line_comment(&commented.text, 0, commented.text.len(), LanguageId::Python)
            .ok_or("expected Python uncomment")?;
    assert_eq!(uncommented.text, src);
    Ok(())
}

#[test]
fn toggles_block_comments_for_html_and_css() -> Result<(), Box<dyn Error>> {
    let html = "  <div>Hello</div>\n";
    let c_html =
        toggle_line_comment(html, 4, 4, LanguageId::Html).ok_or("expected HTML comment")?;
    assert_eq!(c_html.text, "  <!-- <div>Hello</div> -->\n");
    let u_html = toggle_line_comment(&c_html.text, 4, 4, LanguageId::Html)
        .ok_or("expected HTML uncomment")?;
    assert_eq!(u_html.text, html);

    let css = "  color: red;\n";
    let c_css = toggle_line_comment(css, 2, 2, LanguageId::Css).ok_or("expected CSS comment")?;
    assert_eq!(c_css.text, "  /* color: red; */\n");
    let u_css =
        toggle_line_comment(&c_css.text, 2, 2, LanguageId::Css).ok_or("expected CSS uncomment")?;
    assert_eq!(u_css.text, css);
    Ok(())
}

#[test]
fn less_and_scss_use_line_comments() -> Result<(), Box<dyn Error>> {
    for language in [LanguageId::Less, LanguageId::Scss] {
        let commented =
            toggle_line_comment("  color: red;\n", 2, 2, language).ok_or("expected comment")?;
        assert_eq!(commented.text, "  // color: red;\n");
    }
    Ok(())
}

#[test]
fn plain_text_returns_none_and_sql_uses_double_dash() -> Result<(), Box<dyn Error>> {
    assert!(toggle_line_comment("hello", 0, 0, LanguageId::PlainText).is_none());
    let sql =
        toggle_line_comment("SELECT 1;", 0, 0, LanguageId::Sql).ok_or("expected SQL comment")?;
    assert_eq!(sql.text, "-- SELECT 1;");
    Ok(())
}

/// Toggles with a caret (empty selection) and returns the new text and caret.
fn toggle_caret(
    text: &str,
    caret: usize,
    language: LanguageId,
) -> Result<(String, usize), Box<dyn Error>> {
    let result = toggle_line_comment(text, caret, caret, language).ok_or("expected a toggle")?;
    assert_eq!(result.selection_start, result.selection_end);
    Ok((result.text, result.selection_start))
}

#[test]
fn css_block_comment_keeps_the_caret_on_its_character() -> Result<(), Box<dyn Error>> {
    // Regression for #235: the caret moved by both delimiters and landed before `; */`.
    let src = "a {\n  color: red;\n}";
    let caret = src.find("red").ok_or("missing red")?;

    let (commented, caret) = toggle_caret(src, caret, LanguageId::Css)?;
    assert_eq!(commented, "a {\n  /* color: red; */\n}");
    assert_eq!(Some(caret), commented.find("red"));

    let (uncommented, caret) = toggle_caret(&commented, caret, LanguageId::Css)?;
    assert_eq!(uncommented, src);
    assert_eq!(Some(caret), src.find("red"));
    Ok(())
}

#[test]
fn html_uncomment_keeps_the_caret_on_its_line() -> Result<(), Box<dyn Error>> {
    // Regression for #235: the caret moved back by both delimiters, onto the line above.
    let src = "x\n<!-- a -->";
    let (uncommented, caret) = toggle_caret(src, 7, LanguageId::Html)?;
    assert_eq!(uncommented, "x\na");
    assert_eq!(caret, 2);

    let (commented, caret) = toggle_caret(&uncommented, caret, LanguageId::Html)?;
    assert_eq!(commented, src);
    assert_eq!(caret, 7);
    Ok(())
}

#[test]
fn block_comment_caret_at_the_edges_of_the_line() -> Result<(), Box<dyn Error>> {
    // At the end of the text the caret stays before the closing delimiter.
    let (text, caret) = toggle_caret("  p {}", 6, LanguageId::Css)?;
    assert_eq!(text, "  /* p {} */");
    assert_eq!(caret, "  /* p {}".len());

    // Inside a removed delimiter, the caret moves to where that delimiter started.
    let (text, caret) = toggle_caret("  <!-- p -->", 4, LanguageId::Html)?;
    assert_eq!((text.as_str(), caret), ("  p", 2));
    let (text, caret) = toggle_caret("  <!-- p -->", 11, LanguageId::Html)?;
    assert_eq!((text.as_str(), caret), ("  p", 3));

    // On a blank line the caret lands between the delimiters.
    let (text, caret) = toggle_caret("a\n\nb", 2, LanguageId::Css)?;
    assert_eq!((text.as_str(), caret), ("a\n/* */\nb", 5));
    Ok(())
}

#[test]
fn block_comment_selection_spans_the_same_text() -> Result<(), Box<dyn Error>> {
    let src = "<p>\n<b>\n";
    let commented =
        toggle_line_comment(src, 0, "<p>\n<b>".len(), LanguageId::Html).ok_or("no comment")?;
    assert_eq!(commented.text, "<!-- <p> -->\n<!-- <b> -->\n");
    let selected = commented
        .text
        .get(commented.selection_start..commented.selection_end)
        .ok_or("selection out of range")?;
    assert_eq!(selected, "<p> -->\n<!-- <b>");
    Ok(())
}

#[test]
fn line_uncomment_with_the_caret_inside_the_prefix() -> Result<(), Box<dyn Error>> {
    let (text, caret) = toggle_caret("x\n    // y", 7, LanguageId::Rust)?;
    assert_eq!((text.as_str(), caret), ("x\n    y", 6));
    Ok(())
}

mod caret_props;
