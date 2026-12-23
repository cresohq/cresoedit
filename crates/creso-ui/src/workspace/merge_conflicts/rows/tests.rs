use std::ops::Range;

use creso_core::Rope;
use creso_core::merge_conflict::scan_conflicts;

use super::{BlockRows, Metrics, Tint, TintedRows, bar_rows};

fn rows_for(line_height: f32, ui_scale: f32, has_note: bool) -> usize {
    let metrics = Metrics {
        line_height,
        ui_scale,
    };
    bar_rows(metrics, has_note)
}

fn rows(text: &str) -> Vec<BlockRows> {
    let rope = Rope::from_str(text);
    scan_conflicts(text)
        .blocks
        .iter()
        .map(|block| BlockRows::new(&rope, block))
        .collect()
}

fn tints(text: &str, replaced: bool, visible: Range<usize>) -> Vec<(usize, Tint)> {
    let mut tinted = TintedRows::default();
    for rows in rows(text) {
        tinted.push(&rows, replaced);
    }
    tinted.within(&visible).collect()
}

#[test]
fn every_part_of_a_block_has_its_tint() {
    let text = "x\n<<<<<<< a\n1\n||||||| b\n0\n=======\n2\n2\n>>>>>>> c\ny\n";
    assert_eq!(
        tints(text, false, 0..20),
        [
            (1, Tint::CurrentMarker),
            (2, Tint::Current),
            (3, Tint::Base),
            (4, Tint::Base),
            (6, Tint::Incoming),
            (7, Tint::Incoming),
            (8, Tint::IncomingMarker),
        ]
    );
}

#[test]
fn empty_sides_and_a_missing_last_line_break_keep_the_rows_right() {
    let text = "<<<<<<< a\n=======\n>>>>>>> b";
    let block = rows(text);
    assert_eq!(
        block.iter().map(|b| (b.first, b.last)).collect::<Vec<_>>(),
        [(0, 2)]
    );
    assert_eq!(
        tints(text, false, 0..3),
        [(0, Tint::CurrentMarker), (2, Tint::IncomingMarker)]
    );
}

#[test]
fn only_visible_rows_are_tinted() {
    let text = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n".repeat(3);
    assert_eq!(
        tints(&text, false, 8..11),
        [
            (8, Tint::Incoming),
            (9, Tint::IncomingMarker),
            (10, Tint::CurrentMarker)
        ]
    );
    assert_eq!(
        tints(&text, true, 4..6),
        [(4, Tint::Replaced), (5, Tint::Replaced)]
    );
    assert_eq!(tints(&text, false, 15..30), []);
}

#[test]
fn a_bar_takes_the_rows_it_needs() {
    assert_eq!(rows_for(21.0, 1.0, false), 1);
    assert_eq!(rows_for(21.0, 1.0, true), 2);
    assert_eq!(rows_for(12.0, 1.0, false), 2);
    assert_eq!(rows_for(42.0, 2.0, false), 1);
}

#[test]
fn both_sides_and_the_base_look_different_in_every_theme() -> Result<(), serde_json::Error> {
    for (name, theme) in crate::theme::tests::builtin_themes()? {
        let seen = |tint: Tint| {
            let color = theme.background.blend(tint.color(&theme)).to_rgb();
            [color.r, color.g, color.b].map(|channel| channel * 255.0)
        };
        let distance = |a: [f32; 3], b: [f32; 3]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max)
        };
        let plain = theme.background.to_rgb();
        let plain = [plain.r, plain.g, plain.b].map(|channel| channel * 255.0);
        let sides = [Tint::Current, Tint::Base, Tint::Incoming].map(seen);
        for (index, side) in sides.iter().enumerate() {
            assert!(
                distance(*side, plain) >= 10.0,
                "{name}: {index} is invisible"
            );
            for (other, against) in sides.iter().enumerate().skip(index + 1) {
                let distance = distance(*side, *against);
                assert!(
                    distance >= 10.0,
                    "{name}: {index} and {other}: {distance:.1}"
                );
            }
        }
    }
    Ok(())
}
