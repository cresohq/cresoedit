use std::error::Error;

use proptest::prelude::*;

use super::super::replace::replace_literal;
use super::{SearchOptions, SearchPattern};

const REGEX: SearchOptions = SearchOptions {
    case_sensitive: true,
    regex: true,
    whole_word: false,
};
const WHOLE_WORD: SearchOptions = SearchOptions {
    case_sensitive: true,
    regex: false,
    whole_word: true,
};

fn ranges(query: &str, options: SearchOptions, text: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let pattern = SearchPattern::new(query, options)?;
    Ok(pattern
        .find_ranges(text)
        .into_iter()
        .map(|range| text.get(range).unwrap_or_default().to_owned())
        .collect())
}

#[test]
fn regex_matches_per_line_and_anchors_at_line_starts() -> Result<(), Box<dyn Error>> {
    let text = "let a = 1;\r\nlet bb = 22;\nconst c = 3;";
    assert_eq!(ranges(r"\d+", REGEX, text)?, ["1", "22", "3"]);
    assert_eq!(ranges(r"^let \w+", REGEX, text)?, ["let a", "let bb"]);
    // `$` sits before `\r\n`, and no match crosses a line break.
    assert_eq!(ranges(r"\d;$", REGEX, text)?, ["1;", "2;", "3;"]);
    assert_eq!(ranges(r"1;\s*let", REGEX, text)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn regex_case_folding_follows_the_case_option() -> Result<(), Box<dyn Error>> {
    let insensitive = SearchOptions {
        case_sensitive: false,
        ..REGEX
    };
    assert_eq!(ranges("straße", insensitive, "STRASSE Straße")?, ["Straße"]);
    assert_eq!(
        ranges("foo", insensitive, "Foo FOO foo")?,
        ["Foo", "FOO", "foo"]
    );
    assert_eq!(ranges("foo", REGEX, "Foo FOO foo")?, ["foo"]);
    Ok(())
}

#[test]
fn empty_regex_matches_are_skipped() -> Result<(), Box<dyn Error>> {
    assert_eq!(ranges("x*", REGEX, "ab xx c x")?, ["xx", "x"]);
    assert_eq!(ranges("^", REGEX, "a\nb")?, Vec::<String>::new());
    assert_eq!(ranges("", REGEX, "abc")?, Vec::<String>::new());
    Ok(())
}

#[test]
fn whole_word_rejects_matches_inside_words() -> Result<(), Box<dyn Error>> {
    let text = "foo foobar barfoo foo_x (foo) foo";
    assert_eq!(ranges("foo", WHOLE_WORD, text)?, ["foo", "foo", "foo"]);
    let pattern = SearchPattern::new("foo", WHOLE_WORD)?;
    let starts: Vec<usize> = pattern
        .find_ranges(text)
        .into_iter()
        .map(|r| r.start)
        .collect();
    assert_eq!(starts, [0, 25, 30]);
    Ok(())
}

#[test]
fn whole_word_treats_unicode_letters_as_word_characters() -> Result<(), Box<dyn Error>> {
    // `ü`, `é`, and CJK characters continue a word; punctuation and spaces do not.
    let text = "über überall Müller über- 東京über café über";
    assert_eq!(ranges("über", WHOLE_WORD, text)?, ["über", "über", "über"]);
    assert_eq!(ranges("caf", WHOLE_WORD, text)?, Vec::<String>::new());
    assert_eq!(ranges("café", WHOLE_WORD, text)?, ["café"]);
    Ok(())
}

#[test]
fn whole_word_allows_queries_that_start_or_end_with_punctuation() -> Result<(), Box<dyn Error>> {
    // Only the word characters at the edges of a match must not continue a word.
    assert_eq!(ranges(".len", WHOLE_WORD, "x.len() x.length")?, [".len"]);
    assert_eq!(ranges("(", WHOLE_WORD, "f(a)")?, ["("]);
    Ok(())
}

#[test]
fn whole_word_works_with_regex_and_ignores_case() -> Result<(), Box<dyn Error>> {
    let options = SearchOptions {
        case_sensitive: false,
        regex: true,
        whole_word: true,
    };
    assert_eq!(
        ranges(r"id\d", options, "id1 ID2 kid3 id4x Id5")?,
        ["id1", "ID2", "Id5"]
    );
    Ok(())
}

#[test]
fn literal_whole_word_keeps_ascii_case_folding() -> Result<(), Box<dyn Error>> {
    let options = SearchOptions {
        case_sensitive: false,
        ..WHOLE_WORD
    };
    assert_eq!(ranges("Foo", options, "FOO foobar fOo")?, ["FOO", "fOo"]);
    // Literal search folds ASCII only, as it always has.
    assert_eq!(ranges("ÄB", options, "äb ÄB")?, ["ÄB"]);
    Ok(())
}

#[test]
fn capture_groups_expand_in_replacements() -> Result<(), Box<dyn Error>> {
    let pattern = SearchPattern::new(r"(\w+)=(?P<value>\d+)", REGEX)?;
    let (text, count) = pattern.replace_all("a=1, bb=22\nc=3", "${value}:$1 $$");
    assert_eq!(text, "1:a $, 22:bb $\n3:c $");
    assert_eq!(count, 3);

    let line = b"let x=42;";
    assert_eq!(pattern.expand_replacement(line, 4..8, "$2<-$1"), "42<-x");
    Ok(())
}

#[test]
fn literal_patterns_insert_the_replacement_unchanged() -> Result<(), Box<dyn Error>> {
    let pattern = SearchPattern::new("a", WHOLE_WORD)?;
    let (text, count) = pattern.replace_all("a ab a\r\na", "$1");
    assert_eq!(text, "$1 ab $1\r\n$1");
    assert_eq!(count, 3);
    assert_eq!(pattern.expand_replacement(b"a", 0..1, "$1"), "$1");
    Ok(())
}

#[test]
fn replacing_without_matches_returns_the_text_unchanged() -> Result<(), Box<dyn Error>> {
    let pattern = SearchPattern::new(r"\d", REGEX)?;
    assert_eq!(
        pattern.replace_all("no digits\n", "x"),
        ("no digits\n".to_owned(), 0)
    );
    Ok(())
}

#[test]
fn invalid_regex_reports_a_one_line_error() -> Result<(), Box<dyn Error>> {
    let message = SearchPattern::new("(foo", REGEX)
        .err()
        .ok_or("an unclosed group must not compile")?
        .to_string();
    assert!(message.starts_with("Invalid regex: "), "{message}");
    assert!(!message.contains('\n'), "{message}");
    assert!(message.contains("unclosed group"), "{message}");

    let too_large = SearchPattern::new(r"\w{1000}{1000}", REGEX)
        .err()
        .ok_or("a huge repetition must not compile")?;
    assert_eq!(too_large.to_string(), "Regex is too large");

    // The same text is fine as a literal query.
    assert!(SearchPattern::new("(foo", SearchOptions::literal(true)).is_ok());
    Ok(())
}

proptest! {
    /// With both new options off, Replace All behaves exactly as before.
    #[test]
    fn literal_patterns_replace_like_before(
        text in "[aAbB \\n\\r]{0,40}",
        query in "[aAbB]{1,3}",
        replacement in "[xy$1]{0,3}",
        case_sensitive in any::<bool>(),
    ) {
        let pattern = SearchPattern::new(&query, SearchOptions::literal(case_sensitive))
            .map_err(|err| TestCaseError::fail(err.to_string()))?;
        prop_assert_eq!(
            pattern.replace_all(&text, &replacement),
            replace_literal(&text, &query, &replacement, case_sensitive)
        );
    }

    /// Regex matches of an escaped literal are the literal's matches.
    #[test]
    fn escaped_regex_matches_like_the_literal(
        text in "[ab.() \\n]{0,40}",
        query in "[ab.()]{1,3}",
    ) {
        let literal = SearchPattern::new(&query, SearchOptions::literal(true))
            .map_err(|err| TestCaseError::fail(err.to_string()))?;
        let regex = SearchPattern::new(&regex::escape(&query), REGEX)
            .map_err(|err| TestCaseError::fail(err.to_string()))?;
        prop_assert_eq!(literal.find_ranges(&text), regex.find_ranges(&text));
    }
}

#[test]
fn byte_regexes_never_match_inside_a_character() -> Result<(), Box<dyn Error>> {
    // `ä` is C3 A4: `(?-u)\xA4` would hit its second byte.
    let pattern = SearchPattern::new(r"(?-u)\xA4|b", REGEX)?;
    assert_eq!(ranges(r"(?-u)\xA4|b", REGEX, "äb")?, ["b"]);
    assert_eq!(pattern.replace_all("äb ä", "x"), ("äx ä".to_owned(), 1));
    Ok(())
}

#[test]
fn field_queries_trim_literals_but_keep_regex_spaces() -> Result<(), Box<dyn Error>> {
    let text = "foo  \nfoobar";
    let literal = SearchPattern::from_field(" foo ", SearchOptions::literal(true))?;
    assert_eq!(literal.find_ranges(text), [0..3, 6..9]);
    let regex = SearchPattern::from_field(" +$", REGEX)?;
    let trailing: Vec<_> = regex
        .find_ranges(text)
        .into_iter()
        .map(|r| r.start)
        .collect();
    assert_eq!(trailing, [3]);
    Ok(())
}

#[test]
fn literal_replace_all_uses_the_query_as_compiled() -> Result<(), Box<dyn Error>> {
    // `new` keeps the spaces, so Replace All must not trim them away either.
    let pattern = SearchPattern::new(" foo ", SearchOptions::literal(true))?;
    assert_eq!(
        ranges(" foo ", SearchOptions::literal(true), "a foo b foobar")?,
        [" foo "]
    );
    assert_eq!(
        pattern.replace_all("a foo b foobar", "_"),
        ("a_b foobar".to_owned(), 1)
    );
    Ok(())
}
