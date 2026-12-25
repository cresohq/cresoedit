use std::ops::Range;

use super::CommentScanner;
use crate::LanguageId;

/// The comment text of every line of `text`, scanned in order.
fn comments(scanner: &mut CommentScanner, text: &str) -> Vec<Vec<String>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    text.lines()
        .map(|line| {
            scanner.comments_in_line(line.as_bytes(), &mut ranges);
            ranges
                .iter()
                .map(|range| line.get(range.clone()).unwrap_or("").to_owned())
                .collect()
        })
        .collect()
}

#[test]
fn prose_has_no_scanner() {
    assert!(CommentScanner::for_language(LanguageId::Markdown).is_none());
    assert!(CommentScanner::for_language(LanguageId::PlainText).is_none());
}

#[test]
fn rust_line_and_block_comments_skip_strings() -> Result<(), String> {
    let mut scanner = CommentScanner::for_language(LanguageId::Rust).ok_or("no rules")?;
    let found = comments(
        &mut scanner,
        "let s = \"// TODO: not a comment\"; // TODO: real\n/* start\nmiddle\nend */ code /* x */",
    );
    assert_eq!(
        found,
        vec![
            vec!["// TODO: real".to_owned()],
            vec!["/* start".to_owned()],
            vec!["middle".to_owned()],
            vec!["end */".to_owned(), "/* x */".to_owned()],
        ]
    );
    Ok(())
}

#[test]
fn multi_line_strings_are_not_comments() -> Result<(), String> {
    let mut scanner = CommentScanner::for_language(LanguageId::Python).ok_or("no rules")?;
    let found = comments(
        &mut scanner,
        "x = \"\"\"\n# TODO: in a string\n\"\"\"  # FIXME",
    );
    assert_eq!(
        found,
        vec![Vec::<String>::new(), Vec::new(), vec!["# FIXME".to_owned()]]
    );
    Ok(())
}

#[test]
fn shell_and_markup_have_comment_rules() -> Result<(), String> {
    let mut shell = CommentScanner::for_language(LanguageId::Shell).ok_or("no shell rules")?;
    assert_eq!(
        comments(&mut shell, "echo $# 'a # b' # HACK"),
        vec![vec!["# HACK".to_owned()]]
    );
    let mut fish = CommentScanner::for_language(LanguageId::Fish).ok_or("no fish rules")?;
    assert_eq!(
        comments(&mut fish, "bind '#' \"# no\" # TODO"),
        vec![vec!["# TODO".to_owned()]]
    );
    let mut html = CommentScanner::for_language(LanguageId::Html).ok_or("no html rules")?;
    assert_eq!(
        comments(&mut html, "<p>Don't TODO</p> <!-- TODO: x -->"),
        vec![vec!["<!-- TODO: x -->".to_owned()]]
    );
    Ok(())
}

#[test]
fn generic_rules_cover_common_comment_styles() {
    let mut scanner = CommentScanner::generic();
    assert_eq!(
        comments(
            &mut scanner,
            "a = \"# no\" # yes\nurl(http://x) // also\n/* block */"
        ),
        vec![
            vec!["# yes".to_owned()],
            vec!["// also".to_owned()],
            vec!["/* block */".to_owned()],
        ]
    );
}
