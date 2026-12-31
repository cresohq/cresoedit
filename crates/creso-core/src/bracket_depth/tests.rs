use std::error::Error;

use proptest::prelude::*;
use ropey::{LineType, Rope};

use super::{BracketDepthCache, BracketToken};
use crate::LanguageId;

type TestResult = Result<(), Box<dyn Error>>;
/// `(bracket, level, unmatched)`.
type Summary = Vec<(char, u32, bool)>;

#[test]
fn blood_ignores_brackets_in_comments_chars_and_block_strings() -> TestResult {
    let source =
        "fn main() { // }\nlet c = '['\nlet raw = r#\"\"]\"#\nlet s = \"\"\"\n(\n\"\"\"\n}";
    assert_eq!(brackets_only(LanguageId::Blood, source)?, "(){}");
    Ok(())
}

fn cache(language: LanguageId) -> Result<BracketDepthCache, Box<dyn Error>> {
    BracketDepthCache::for_language(language).ok_or_else(|| "no rules".into())
}

fn all_tokens(language: LanguageId, text: &str) -> Result<Vec<BracketToken>, Box<dyn Error>> {
    let rope = Rope::from(text);
    let mut out = Vec::new();
    cache(language)?.brackets_in(&rope, 0..rope.len(), &mut out);
    Ok(out)
}

/// `(byte, level, unmatched)` for every bracket, for compact assertions.
fn summary(language: LanguageId, text: &str) -> Result<Summary, Box<dyn Error>> {
    Ok(all_tokens(language, text)?
        .into_iter()
        .map(|token| {
            let ch = text
                .get(token.offset..)
                .and_then(|rest| rest.chars().next())
                .unwrap_or('?');
            (ch, token.level, token.unmatched)
        })
        .collect())
}

fn brackets_only(language: LanguageId, text: &str) -> Result<String, Box<dyn Error>> {
    Ok(summary(language, text)?.into_iter().map(|t| t.0).collect())
}

#[test]
fn pairs_share_a_level_and_nesting_increases_it() -> TestResult {
    assert_eq!(
        summary(LanguageId::Rust, "f(a[b{c}])")?,
        vec![
            ('(', 0, false),
            ('[', 1, false),
            ('{', 2, false),
            ('}', 2, false),
            (']', 1, false),
            (')', 0, false),
        ]
    );
    Ok(())
}

#[test]
fn closing_brackets_without_an_opener_are_unmatched() -> TestResult {
    assert_eq!(
        summary(LanguageId::Rust, ")(x))")?,
        vec![
            (')', 0, true),
            ('(', 0, false),
            (')', 0, false),
            (')', 0, true)
        ]
    );
    Ok(())
}

#[test]
fn rust_skips_strings_comments_chars_and_raw_strings_but_not_lifetimes() -> TestResult {
    let text = concat!(
        "fn f<'a>(x: &'a str) {\n",
        "    let s = \"(\"; // )\n",
        "    let c = '{'; let e = '\\''; let u = '\\u{28}';\n",
        "    /* ( /* nested ) */ still comment ] */\n",
        "    let r = r#\"[\"]\"#; let b = br\"(\";\n",
        "    'outer: loop { break 'outer; }\n",
        "}\n",
    );
    assert_eq!(brackets_only(LanguageId::Rust, text)?, "(){{}}");
    Ok(())
}

#[test]
fn block_comments_and_multiline_strings_carry_across_lines() -> TestResult {
    let text = "a(\n/* (\n ] */ b)\nlet s = \"{\n}\";\n[";
    assert_eq!(brackets_only(LanguageId::Rust, text)?, "()[");
    Ok(())
}

#[test]
fn single_line_strings_end_at_the_line_break() -> TestResult {
    // An unterminated C string must not swallow the following lines.
    assert_eq!(brackets_only(LanguageId::C, "x = \"oops(\n{}")?, "{}");
    Ok(())
}

#[test]
fn python_triple_quotes_and_hash_comments() -> TestResult {
    let text = "def f(x):  # (\n    \"\"\"doc (\n    ]\"\"\"\n    return [x]\n";
    assert_eq!(brackets_only(LanguageId::Python, text)?, "()[]");
    Ok(())
}

#[test]
fn javascript_template_strings_span_lines() -> TestResult {
    let text = "f(`(\n[`, '{', \"}\")";
    assert_eq!(brackets_only(LanguageId::JavaScript, text)?, "()");
    Ok(())
}

#[test]
fn yaml_hash_only_starts_a_comment_after_whitespace() -> TestResult {
    assert_eq!(
        brackets_only(LanguageId::Yaml, "a: [x#y, {b: 1}] # )")?,
        "[{}]"
    );
    Ok(())
}

#[test]
fn csharp_verbatim_strings_ignore_backslashes() -> TestResult {
    let text = "Path.Combine(@\"C:\\temp\\\", name);\nf(\"a\\\"(\")";
    assert_eq!(brackets_only(LanguageId::CSharp, text)?, "()()");
    Ok(())
}

#[test]
fn php_attributes_are_code_but_hash_comments_are_not() -> TestResult {
    let text = "#[Route(\n  '/x',\n)]\nf(); # (";
    assert_eq!(brackets_only(LanguageId::Php, text)?, "[()]()");
    Ok(())
}

#[test]
fn css_urls_are_not_line_comments() -> TestResult {
    assert_eq!(
        brackets_only(LanguageId::Css, "a { b: url(http://x/y.png); } // (")?,
        "{()}"
    );
    Ok(())
}

#[test]
fn less_and_scss_skip_line_comments_but_count_interpolation() -> TestResult {
    assert_eq!(
        brackets_only(LanguageId::Scss, ".m-#{$i} { a: url(//x); } // (")?,
        "{}{()}"
    );
    assert_eq!(
        brackets_only(LanguageId::Less, ".@{n} { .mix(1); } // (")?,
        "{}{()}"
    );
    Ok(())
}

#[test]
fn lua_block_comments_take_precedence_over_line_comments() -> TestResult {
    assert_eq!(
        brackets_only(LanguageId::Lua, "--[[ (\n ]] t = {1} -- )")?,
        "{}"
    );
    Ok(())
}

#[test]
fn markup_and_prose_have_no_bracket_colors() {
    for language in [
        LanguageId::PlainText,
        LanguageId::Markdown,
        LanguageId::Html,
        LanguageId::Xml,
        LanguageId::Xliff,
        LanguageId::Shell,
        LanguageId::Fish,
    ] {
        assert!(BracketDepthCache::for_language(language).is_none());
    }
}

#[test]
fn queries_only_return_brackets_in_the_range_but_keep_depth_from_above() -> TestResult {
    let rope = Rope::from("{\n  (\n    [x]\n  )\n}\n");
    let mut cache = cache(LanguageId::Rust)?;
    let third_line = rope.line_to_byte_idx(2, LineType::LF);
    let fourth_line = rope.line_to_byte_idx(3, LineType::LF);
    let mut out = Vec::new();
    cache.brackets_in(&rope, third_line..fourth_line, &mut out);
    let levels: Vec<u32> = out.iter().map(|token| token.level).collect();
    assert_eq!(levels, vec![2, 2]);
    assert!(
        out.iter()
            .all(|t| (third_line..fourth_line).contains(&t.offset))
    );
    // Lines up to the end of the query are known; nothing below was scanned.
    assert_eq!(cache.known_lines(), 4);
    Ok(())
}

#[test]
fn invalidation_keeps_the_start_of_the_edited_line() -> TestResult {
    let rope = Rope::from("(\n(\n(\n(\n");
    let mut cache = cache(LanguageId::Rust)?;
    cache.brackets_in(&rope, 0..rope.len(), &mut Vec::new());
    assert_eq!(cache.known_lines(), 5);
    cache.invalidate_from_line(2);
    assert_eq!(cache.known_lines(), 3);
    cache.clear();
    assert_eq!(cache.known_lines(), 1);
    Ok(())
}

#[test]
fn ranges_past_the_end_are_clamped() -> TestResult {
    let rope = Rope::from("()");
    let mut out = Vec::new();
    cache(LanguageId::Rust)?.brackets_in(&rope, 1..99, &mut out);
    assert_eq!(out.len(), 1);
    cache(LanguageId::Rust)?.brackets_in(&rope, 5..9, &mut out);
    assert_eq!(out.len(), 1);
    Ok(())
}

/// Reference: an explicit stack of open brackets.
fn reference_levels(text: &str) -> Vec<(usize, u32, bool)> {
    let mut stack: Vec<u8> = Vec::new();
    let mut out = Vec::new();
    for (offset, byte) in text.bytes().enumerate() {
        match byte {
            b'(' | b'[' | b'{' => {
                out.push((
                    offset,
                    u32::try_from(stack.len()).unwrap_or(u32::MAX),
                    false,
                ));
                stack.push(byte);
            }
            b')' | b']' | b'}' => {
                if stack.pop().is_some() {
                    out.push((
                        offset,
                        u32::try_from(stack.len()).unwrap_or(u32::MAX),
                        false,
                    ));
                } else {
                    out.push((offset, 0, true));
                }
            }
            _ => {}
        }
    }
    out
}

/// Builds a balanced string from push/pop choices, with filler and line breaks in between.
fn balanced(steps: &[(u8, u8)]) -> String {
    const OPEN: [char; 3] = ['(', '[', '{'];
    const CLOSE: [char; 3] = [')', ']', '}'];
    const FILL: [&str; 4] = ["", "a", " ", "\n"];
    let mut stack: Vec<usize> = Vec::new();
    let mut text = String::new();
    for &(action, extra) in steps {
        let kind = usize::from(action % 3);
        if action % 2 == 0 || stack.is_empty() {
            text.extend(OPEN.get(kind));
            stack.push(kind);
        } else if let Some(open) = stack.pop() {
            text.extend(CLOSE.get(open));
        }
        text.push_str(FILL.get(usize::from(extra % 4)).copied().unwrap_or(""));
    }
    while let Some(open) = stack.pop() {
        text.extend(CLOSE.get(open));
    }
    text
}

const LANGUAGES: [LanguageId; 6] = [
    LanguageId::Rust,
    LanguageId::Python,
    LanguageId::JavaScript,
    LanguageId::Yaml,
    LanguageId::Sql,
    LanguageId::Lua,
];

fn noisy_text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop::sample::select(vec![
            "(", ")", "[", "]", "{", "}", "\"", "'", "`", "/", "*", "#", "-", "\\", "r", "\n", "a",
            " ", "é",
        ]),
        0..80,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    #[test]
    fn balanced_code_matches_a_reference_stack(
        steps in proptest::collection::vec((any::<u8>(), any::<u8>()), 0..120),
        language in prop::sample::select(LANGUAGES.to_vec()),
    ) {
        let text = balanced(&steps);
        let tokens = all_tokens(language, &text).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let got: Vec<(usize, u32, bool)> =
            tokens.iter().map(|t| (t.offset, t.level, t.unmatched)).collect();
        prop_assert_eq!(got, reference_levels(&text));
    }

    #[test]
    fn edits_keep_the_cache_equal_to_a_full_recompute(
        text in noisy_text(),
        insert in noisy_text(),
        language in prop::sample::select(LANGUAGES.to_vec()),
        warm_end in any::<prop::sample::Index>(),
        edit_a in any::<prop::sample::Index>(),
        edit_b in any::<prop::sample::Index>(),
    ) {
        let fail = |e: Box<dyn Error>| TestCaseError::fail(e.to_string());
        let mut rope = Rope::from(text.as_str());
        let mut incremental = cache(language).map_err(fail)?;
        // Warm part of the cache, as a viewport would.
        incremental.brackets_in(&rope, 0..warm_end.index(rope.len() + 1), &mut Vec::new());

        // Edit at char boundaries.
        let chars = rope.len_chars();
        let (a, b) = (edit_a.index(chars + 1), edit_b.index(chars + 1));
        let (start_char, end_char) = (a.min(b), a.max(b));
        let start = rope.char_to_byte_idx(start_char);
        let end = rope.char_to_byte_idx(end_char);
        let edit_line = rope.byte_to_line_idx(start, LineType::LF);
        rope.remove(start..end);
        rope.insert(start, &insert);
        incremental.invalidate_from_line(edit_line);

        let mut got = Vec::new();
        incremental.brackets_in(&rope, 0..rope.len(), &mut got);
        let mut fresh = cache(language).map_err(fail)?;
        let mut want = Vec::new();
        fresh.brackets_in(&rope, 0..rope.len(), &mut want);
        prop_assert_eq!(got, want);
        prop_assert_eq!(incremental.starts(), fresh.starts());
    }
}
