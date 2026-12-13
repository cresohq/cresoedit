use std::path::Path;

use super::Grid;
use creso_extension_api::editors::{
    Cell, Changed, Input, InputParams, Replacement, Selection, TextUpdate,
};

fn update(start: usize, end: usize, text: &str, revision: u64) -> TextUpdate {
    TextUpdate {
        revision,
        reset: revision == 1,
        last: true,
        edits: vec![Replacement {
            range: start..end,
            text: text.into(),
        }],
    }
}

fn grid(text: &str) -> Result<Grid, String> {
    let mut grid = Grid::new(Path::new("cities.csv"))?;
    grid.update(update(0, 0, text, 1))?;
    Ok(grid)
}

fn input(row: u64, column: u16, input: Input) -> InputParams {
    InputParams {
        input,
        selection: Selection {
            cursor: Cell { row, column },
            anchor: None,
        },
        visible_rows: 12,
    }
}

fn submit(id: &str, text: &str) -> Input {
    Input::Submit {
        id: id.into(),
        text: text.into(),
        backwards: false,
    }
}

#[test]
fn filter_and_find_preserve_source_row_numbers() -> Result<(), String> {
    let mut grid = grid("City,Number\nBerlin,001\nParis,002\nBonn,003\n")?;
    grid.header = true;
    grid.input(input(0, 0, submit("filter", "B")))?;
    assert_eq!(grid.count(), 3);
    let found = grid.input(input(0, 0, submit("find", "003")))?;
    assert_eq!(
        found.selection.map(|s| s.cursor),
        Some(Cell { row: 2, column: 1 })
    );
    let effect = grid.input(input(2, 0, submit("edit", "Bonn, West")))?;
    let tx = effect.transaction.ok_or("missing change")?;
    assert_eq!(
        tx.edits,
        vec![Replacement {
            range: 33..41,
            text: "\"Bonn, West\",003".into()
        }]
    );
    assert!(
        grid.input(input(
            2,
            0,
            Input::Paste {
                text: "a\nb".into()
            }
        ))
        .is_err()
    );
    Ok(())
}

#[test]
fn incremental_edit_invalidates_only_one_row_and_sort_keeps_header() -> Result<(), String> {
    let mut grid = grid("City,Number\nParis,002\nBonn,001\n")?;
    grid.header = true;
    assert_eq!(
        grid.update(update(12, 17, "Zürich", 2))?.changed,
        Changed::Rows { start: 1, count: 1 }
    );
    let effect = grid.input(input(1, 0, Input::Command { id: "asc".into() }))?;
    let tx = effect.transaction.ok_or("missing change")?;
    assert_eq!(tx.revision, 2);
    assert_eq!(
        tx.edits.first().map(|edit| edit.text.as_str()),
        Some("Bonn,001\nZürich,002\n")
    );
    Ok(())
}

#[test]
fn split_snapshot_and_lossy_display_never_replace_a_multiline_cell() -> Result<(), String> {
    let mut grid = Grid::new(Path::new("notes.csv"))?;
    let mut part = update(0, 0, "\"a\n", 1);
    part.last = false;
    assert_eq!(
        grid.update(part)?,
        creso_extension_api::editors::Effect::default()
    );
    let mut last = update(3, 3, "b\",42", 1);
    last.reset = false;
    grid.update(last)?;
    assert_eq!(grid.table.value(&grid.rope, 0, 0), "a\nb");
    assert!(grid.input(input(0, 0, submit("edit", "a b"))).is_err());
    Ok(())
}

#[test]
fn empty_file_accepts_first_edit_and_rejects_bad_offsets() -> Result<(), String> {
    let mut grid = grid("")?;
    let tx = grid
        .input(input(0, 0, submit("edit", "first")))?
        .transaction
        .ok_or("missing insert")?;
    assert_eq!(
        tx.edits,
        vec![Replacement {
            range: 0..0,
            text: "first".into()
        }]
    );
    assert!(grid.update(update(1, 2, "", 2)).is_err());
    Ok(())
}
