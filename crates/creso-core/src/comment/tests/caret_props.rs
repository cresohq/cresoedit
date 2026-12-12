use proptest::prelude::*;

use crate::{LanguageId, toggle_line_comment};

fn text_strategy() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "a", " ", "\t", "\n", "\n", "//", "# ", "<!--", "<!-- ", " -->", "-->", "/*", "/* ", " */",
        "*/", "é", "\r",
    ]);
    prop::collection::vec(piece, 0..30).prop_map(|pieces| pieces.concat())
}

fn language_strategy() -> impl Strategy<Value = LanguageId> {
    prop::sample::select(vec![
        LanguageId::Css,
        LanguageId::Html,
        LanguageId::Rust,
        LanguageId::Python,
    ])
}

/// Line index of `offset` in `text`.
fn line_of(text: &str, offset: usize) -> usize {
    text.get(..offset)
        .map_or(0, |head| head.bytes().filter(|&b| b == b'\n').count())
}

proptest! {
    #[test]
    fn toggling_never_moves_the_caret_to_another_line(
        text in text_strategy(),
        caret in 0usize..120,
        language in language_strategy(),
    ) {
        let caret = text.floor_char_boundary(caret.min(text.len()));
        let result = toggle_line_comment(&text, caret, caret, language)
            .ok_or_else(|| TestCaseError::fail("no toggle"))?;
        prop_assert_eq!(result.selection_start, result.selection_end);
        prop_assert_eq!(line_of(&result.text, result.selection_start), line_of(&text, caret));
    }
}
