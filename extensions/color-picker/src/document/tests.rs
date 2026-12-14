use creso_extension_api::language::{Change, ChangedParams};
use proptest::prelude::*;

use super::*;

fn ranges(document: &Document) -> Vec<Range<usize>> {
    document
        .colors
        .iter()
        .map(|color| color.range.clone())
        .collect()
}

/// Replaces `range` with `text` the way the host reports it.
fn edit(document: &mut Document, range: Range<usize>, text: &str) -> Result<(), String> {
    let length = (document.text.len() + text.len()).saturating_sub(range.len());
    document.apply(ChangedParams {
        changes: vec![Change {
            range,
            new_len: text.len(),
            text: Some(text.into()),
        }],
        length,
        text: None,
        visible: None,
    })
}

#[test]
fn edits_rescan_their_lines_and_move_later_colors() -> Result<(), String> {
    let mut document = Document::new("a: #fff;\nb: rgb(1, 2, 3);\nc: #000;\n".into());
    assert_eq!(ranges(&document), [3..7, 12..24, 29..33]);
    // Turn `#fff` into `#ffffff`: the first color grows, the others move.
    edit(&mut document, 7..7, "fff")?;
    assert_eq!(ranges(&document), [3..10, 15..27, 32..36]);
    assert_eq!(
        document.colors.first().map(|color| color.rgba),
        Some([255; 4])
    );
    // Break the rgb() call: its color disappears.
    edit(&mut document, 18..19, "")?;
    assert_eq!(ranges(&document), [3..10, 31..35]);
    Ok(())
}

#[test]
fn whole_text_and_out_of_step_changes() -> Result<(), String> {
    let mut document = Document::new("#fff".into());
    document.apply(ChangedParams {
        changes: Vec::new(),
        length: 8,
        text: Some("x #abcde".into()),
        visible: None,
    })?;
    assert_eq!(ranges(&document).len(), 0);
    let broken = ChangedParams {
        changes: Vec::new(),
        length: 3,
        text: None,
        visible: None,
    };
    assert!(document.apply(broken).is_err());
    assert!(edit(&mut document, 7..20, "").is_err());
    Ok(())
}

#[test]
fn large_files_get_no_colors_until_they_shrink() -> Result<(), String> {
    let filler = "x".repeat(MAX_SCAN_BYTES);
    let mut document = Document::new(format!("#fff\n{filler}"));
    assert_eq!(document.colors().len(), 0);
    edit(&mut document, 5..10, "")?;
    assert_eq!(ranges(&document), vec![0..4]);
    edit(&mut document, 0..0, "#000 ")?;
    assert_eq!(document.colors().len(), 0);
    Ok(())
}

#[test]
fn a_batch_that_crosses_the_limit_and_back_keeps_every_color() -> Result<(), String> {
    let mut document = Document::new("#fff\nx\n#000\n".into());
    let filler = "x".repeat(MAX_SCAN_BYTES);
    document.apply(ChangedParams {
        changes: vec![
            Change {
                range: 7..7,
                new_len: filler.len(),
                text: Some(filler.clone()),
            },
            Change {
                range: 7..7 + filler.len(),
                new_len: 0,
                text: Some(String::new()),
            },
        ],
        length: 12,
        text: None,
        visible: None,
    })?;
    assert_eq!(ranges(&document), vec![0..4, 7..11]);
    Ok(())
}

#[test]
fn reports_hold_at_most_the_color_limit() {
    let text = "#fff ".repeat(MAX_COLORS + 10);
    let document = Document::new(text);
    assert_eq!(document.colors().len(), MAX_COLORS);
}

#[test]
fn non_ascii_text_keeps_the_scan_linear() {
    // #223: mixed CJK and ASCII must not make each start position copy the rest of the text.
    let text = "名名a rgb(1,2,3)\n".repeat(MAX_SCAN_BYTES / 24);
    let started = std::time::Instant::now();
    let document = Document::new(text);
    assert_eq!(document.colors.len(), MAX_SCAN_BYTES / 24);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// Pieces that random texts are made of.
const PIECES: [&str; 10] = [
    "#fff",
    "#12345678",
    "rgb(1, 2, 3)",
    "hsla(120, 50%, 50%, 0.5)",
    " ",
    "\n",
    "x",
    "é",
    "(",
    "#",
];

fn text_strategy() -> impl Strategy<Value = String> {
    proptest::collection::vec(0..PIECES.len(), 0..40).prop_map(|pieces| {
        pieces
            .into_iter()
            .filter_map(|i| PIECES.get(i).copied())
            .collect()
    })
}

/// The largest character boundary at or below `at`.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

proptest! {
    /// Updating the colors edit by edit finds the same colors as scanning the result.
    #[test]
    fn incremental_updates_match_a_full_scan(
        initial in text_strategy(),
        edits in proptest::collection::vec((0usize..400, 0usize..20, text_strategy()), 1..6),
    ) {
        let mut document = Document::new(initial);
        for (start, removed, inserted) in edits {
            let start = floor(&document.text, start);
            let end = floor(&document.text, start + removed);
            prop_assert!(edit(&mut document, start..end, &inserted).is_ok());
            let expected = Document::new(document.text.clone());
            prop_assert_eq!(&document.colors, &expected.colors, "text {:?}", document.text);
        }
    }
}
