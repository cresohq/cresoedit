use proptest::prelude::*;
use ratatui::style::Style;
use ratatui::text::Line;

use super::Styled;

fn wrap(text: &str, width: usize) -> Vec<String> {
    let styled = Styled::new(text, Style::default());
    styled.wrap(width).iter().map(Line::to_string).collect()
}

#[test]
fn lines_break_at_spaces_and_long_words_at_the_edge() {
    for (text, width, expected) in [
        ("one two three", 7, vec!["one two", "three"]),
        ("one two", 3, vec!["one", "two"]),
        ("abcdefgh", 3, vec!["abc", "def", "gh"]),
        ("a abcdefgh", 4, vec!["a", "abcd", "efgh"]),
        ("  indented text", 10, vec!["  indented", "text"]),
        // Wide characters take two columns.
        ("日本語", 4, vec!["日本", "語"]),
        ("", 5, vec![""]),
    ] {
        assert_eq!(wrap(text, width), expected, "{text:?} at {width}");
    }
}

#[test]
fn code_keeps_every_space() {
    let styled = Styled::new("a  b\tc", Style::default());
    let lines: Vec<String> = styled.wrap_exact(3).iter().map(Line::to_string).collect();
    assert_eq!(lines, ["a  ", "b  ", "  c"]);
}

proptest! {
    #[test]
    fn no_line_is_too_wide_and_no_letter_is_lost(text in "[a-z日 ]{0,60}", width in 2usize..20) {
        let styled = Styled::new(&text, Style::default());
        let lines = styled.wrap(width);
        prop_assert!(lines.iter().all(|line| line.width() <= width));
        let letters = |text: &str| text.replace(' ', "");
        let joined: String = lines.iter().map(Line::to_string).collect();
        prop_assert_eq!(letters(&joined), letters(&text));
    }
}
