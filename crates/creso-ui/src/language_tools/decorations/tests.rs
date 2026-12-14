use std::fmt::Write as _;

use creso_core::Rope;
use creso_extension_api::language::decorations::{
    DecorationItems, DecorationSet, GutterIcon, GutterMark, Highlight, HintSide, InlineHint, Tone,
    Underline, UnderlineStyle,
};
use creso_extensions::language_tools::DocumentDecorations;

use super::providers::{gutter_rows, hint_list};
use super::{HighlightSpec, highlight_specs, icon_path};

fn set(id: &str, items: DecorationItems) -> DecorationSet {
    DecorationSet {
        id: id.into(),
        title: None,
        command: None,
        items,
    }
}

fn hint(offset: usize, text: &str) -> InlineHint {
    InlineHint {
        offset,
        text: text.into(),
        side: HintSide::After,
        tone: Tone::Muted,
        tooltip: None,
        id: None,
    }
}

fn model(text: &Rope, sets: Vec<DecorationSet>) -> DocumentDecorations {
    let mut model = DocumentDecorations::default();
    assert!(model.accept(sets, text, |_| false));
    model
}

#[test]
fn only_gutter_icons_of_the_visible_rows_are_returned_one_per_row() {
    let text = Rope::from(
        (0..100)
            .fold(String::new(), |mut text, row| {
                let _ = writeln!(text, "line {row}");
                text
            })
            .as_str(),
    );
    let marks = (0..100)
        .flat_map(|line| {
            [GutterIcon::Flag, GutterIcon::Star].map(|icon| GutterMark {
                line,
                icon,
                tone: Tone::Info,
                tooltip: None,
                id: None,
            })
        })
        .collect();
    let model = model(&text, vec![set("g", DecorationItems::Gutter(marks))]);
    let rows: Vec<usize> = gutter_rows(&model, &text, 10..13)
        .into_iter()
        .map(|(row, item, _)| {
            assert_eq!(item.icon, GutterIcon::Flag);
            row
        })
        .collect();
    assert_eq!(rows, [10, 11, 12]);
    assert_eq!(gutter_rows(&model, &text, 200..210).len(), 0);
}

#[test]
fn hints_are_listed_by_offset_across_sets_inside_the_range() {
    let text = Rope::from("let a = 1;\nlet b = 2;\n");
    let model = model(
        &text,
        vec![
            set(
                "types",
                DecorationItems::InlineHint(vec![hint(16, ": u8"), hint(5, ": i32")]),
            ),
            set("notes", DecorationItems::InlineHint(vec![hint(10, "end")])),
        ],
    );
    let all: Vec<(usize, String)> = hint_list(&model, 0..text.len())
        .into_iter()
        .map(|(offset, hint, _)| (offset, hint.text.clone()))
        .collect();
    assert_eq!(
        all,
        [(5, ": i32".into()), (10, "end".into()), (16, ": u8".into())]
    );
    // The first line only, with its end included.
    assert_eq!(hint_list(&model, 0..10).len(), 2);
}

#[test]
fn highlights_and_underlines_keep_their_tone_and_style() {
    let text = Rope::from("abcdef");
    let model = model(
        &text,
        vec![
            set(
                "bg",
                DecorationItems::Background(vec![Highlight {
                    range: 0..2,
                    tone: Tone::Success,
                }]),
            ),
            set(
                "ul",
                DecorationItems::Underline(vec![Underline {
                    range: 3..5,
                    tone: Tone::Error,
                    style: UnderlineStyle::Dotted,
                }]),
            ),
            set("hints", DecorationItems::InlineHint(vec![hint(1, "x")])),
        ],
    );
    assert_eq!(
        highlight_specs(&model),
        vec![
            (0..2, HighlightSpec::Background(Tone::Success)),
            (
                3..5,
                HighlightSpec::Underline(Tone::Error, UnderlineStyle::Dotted)
            ),
        ]
    );
}

#[test]
fn every_icon_is_bundled() {
    for icon in [
        GutterIcon::Circle,
        GutterIcon::Check,
        GutterIcon::Cross,
        GutterIcon::Warning,
        GutterIcon::Info,
        GutterIcon::Star,
        GutterIcon::Bookmark,
        GutterIcon::Flag,
        GutterIcon::Bug,
        GutterIcon::Lightbulb,
        GutterIcon::Plus,
        GutterIcon::Minus,
    ] {
        let path = icon_path(icon);
        let loaded = gpui_kit::AssetSource::load(&crate::assets::CresoAssets, path);
        assert!(matches!(loaded, Ok(Some(_))), "{path} is not bundled");
    }
}
