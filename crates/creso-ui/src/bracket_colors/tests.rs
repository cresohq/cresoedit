use std::rc::Rc;

use creso_core::theme::{DEFAULT_DARK, TerminalAnsiPalette};
use creso_core::{BracketToken, LanguageId, Rope};
use creso_kit::base::input::VisibleStyleProvider as _;
use creso_kit::{Hsla, rgb};

use super::{BracketColorizer, BracketPalette};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn token(level: u32, unmatched: bool) -> BracketToken {
    BracketToken {
        offset: 0,
        level,
        unmatched,
    }
}

fn hsla(value: u32) -> Hsla {
    rgb(value).into()
}

#[test]
fn palette_cycles_theme_terminal_colors_and_marks_unmatched_in_red() {
    let ansi = TerminalAnsiPalette([
        0,
        0x00aa_0000,
        2,
        0x00cc_cc00,
        0x0000_00dd,
        0x00ee_00ee,
        6,
        7,
        8,
        9,
        10,
        11,
        12,
        13,
        14,
        15,
    ]);
    let palette = BracketPalette::from_ansi(&ansi);
    assert_eq!(palette.color_for(&token(0, false)), hsla(0x00cc_cc00));
    assert_eq!(palette.color_for(&token(1, false)), hsla(0x00ee_00ee));
    assert_eq!(palette.color_for(&token(2, false)), hsla(0x0000_00dd));
    assert_eq!(palette.color_for(&token(3, false)), hsla(0x00cc_cc00));
    assert_eq!(palette.color_for(&token(7, true)), hsla(0x00aa_0000));
}

#[test]
fn colorizer_exists_only_for_code_languages() {
    let palette = Rc::new(BracketPalette::from_ansi(&DEFAULT_DARK.ansi));
    assert!(BracketColorizer::new(LanguageId::Rust, palette.clone(), 0).is_some());
    assert!(BracketColorizer::new(LanguageId::Markdown, palette.clone(), 0).is_none());
    assert!(BracketColorizer::new(LanguageId::PlainText, palette, 0).is_none());
}

#[test]
fn colorizer_styles_one_byte_per_bracket_and_follows_edits() -> TestResult {
    let palette = Rc::new(BracketPalette::from_ansi(&DEFAULT_DARK.ansi));
    let mut rope = Rope::from("f(x)\ng[y]\n");
    let colorizer = BracketColorizer::new(LanguageId::Rust, palette.clone(), rope.len())
        .ok_or("no colorizer")?;

    let second_line = 5..rope.len();
    let styles = colorizer.styles(&rope, second_line);
    let ranges: Vec<_> = styles.iter().map(|(range, _)| range.clone()).collect();
    assert_eq!(ranges, vec![6..7, 8..9]);
    let level0 = palette.color_for(&token(0, false));
    assert!(styles.iter().all(|(_, style)| style.color == Some(level0)));

    // Opening a bracket on the first line pushes the second line one level deeper.
    rope.insert(0, "{");
    colorizer.edited(0, rope.len());
    let styles = colorizer.styles(&rope, 6..rope.len());
    let level1 = palette.color_for(&token(1, false));
    let colors: Vec<_> = styles.iter().map(|(_, style)| style.color).collect();
    assert_eq!(colors, vec![Some(level1), Some(level1)]);
    Ok(())
}

#[test]
fn colorizer_recovers_when_the_text_changes_without_an_edit_event() -> TestResult {
    let palette = Rc::new(BracketPalette::from_ansi(&DEFAULT_DARK.ansi));
    let rope = Rope::from("(\n)\n");
    let colorizer =
        BracketColorizer::new(LanguageId::Rust, palette.clone(), rope.len()).ok_or("none")?;
    assert_eq!(colorizer.styles(&rope, 2..4).len(), 1);

    // Replaced wholesale (for example reloaded from disk): no unmatched bracket left behind.
    let replaced = Rope::from("x\n(\n)\n");
    let styles = colorizer.styles(&replaced, 4..replaced.len());
    let level0 = palette.color_for(&token(0, false));
    assert_eq!(styles.len(), 1);
    assert_eq!(styles.first().and_then(|(_, s)| s.color), Some(level0));
    Ok(())
}

#[test]
fn set_palette_reports_only_real_changes() -> TestResult {
    let dark = Rc::new(BracketPalette::from_ansi(&DEFAULT_DARK.ansi));
    let colorizer = BracketColorizer::new(LanguageId::Rust, dark.clone(), 0).ok_or("none")?;
    assert!(!colorizer.set_palette(Rc::new((*dark).clone())));
    let other = TerminalAnsiPalette([0x0012_3456; 16]);
    assert!(colorizer.set_palette(Rc::new(BracketPalette::from_ansi(&other))));
    Ok(())
}
