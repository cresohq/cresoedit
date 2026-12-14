use std::path::Path;

use super::Grid;

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(12))]
    #[test]
    fn reassembles_across_character_boundaries(prefix in 0..8usize,n in 1..4usize){
        use creso_extension_api::editors::transfer::{Receiver,part};
        let json = format!("{}{}", " ".repeat(prefix), "🦀".repeat(n * 262_144));
        let mut r=Receiver::default();
        loop{
            let Ok(chunk)=part(&json,r.offset()) else{return Err(proptest::test_runner::TestCaseError::fail("missing chunk"));};
            match r.push(chunk){
                Ok(Some(data))=>{proptest::prop_assert_eq!(json,data);break;}
                Ok(None)=>{}
                Err(error)=>return Err(proptest::test_runner::TestCaseError::fail(error)),
            }
        }
    }
}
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
        view_page: None,
        clipboard_path: None,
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
fn split_snapshot_and_full_multiline_cell_round_trip() -> Result<(), String> {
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
    assert_eq!(grid.cell_text(Cell::default())?, "a\nb");
    let value = "a\n\"ä\",b".repeat(8192);
    let tx = grid
        .input(input(0, 0, submit("edit", &value)))?
        .transaction
        .ok_or("no edit")?;
    let edit = tx.edits.first().ok_or("missing range")?;
    grid.update(update(edit.range.start, edit.range.end, &edit.text, 2))?;
    assert_eq!(grid.cell_text(Cell::default())?, value);
    assert!(crate::grid::display(&value).ends_with('…'));
    assert!(
        grid.input(input(0, 0, submit("edit", &"x".repeat(1024 * 1024 + 1))))
            .is_err()
    );
    Ok(())
}

#[test]
fn restores_filter_group_range_and_top_by_record() -> Result<(), String> {
    let prefix = "x,".repeat(256);
    let text = format!("{prefix}blue\n{prefix}red\n{prefix}black\n");
    let mut before = grid(&text)?;
    before.header = false;
    before.first_col = 256;
    before.input(input(0, 0, submit("filter", "bl")))?;
    let selection = Selection {
        cursor: Cell { row: 1, column: 0 },
        anchor: Some(Cell::default()),
    };
    let token = before.capture((selection, 1))?;
    let (effect, top) = grid(&text)?.resume(&token)?;
    assert_eq!((effect.selection, top), (Some(selection), 1));
    let mut inserted = grid(&format!("{prefix}blond\n{text}"))?;
    let (effect, top) = inserted.resume(&token)?;
    let mapped = effect.selection.ok_or("lost selection")?;
    assert_eq!(
        (mapped.cursor.row, mapped.anchor.map(|c| c.row), top),
        (2, Some(1), 2)
    );
    assert_eq!(inserted.cell_text(mapped.cursor)?, "black");
    assert_eq!(inserted.filter, "bl");
    let (reset, top) = grid("unrelated")?.resume(&token)?;
    assert!(reset.message.is_some());
    assert_eq!(top, 0);
    Ok(())
}

#[test]
fn wide_text_tables_find_and_edit_source_columns_across_pages() -> Result<(), String> {
    let prefix = "x,".repeat(256);
    let text = format!("{prefix}penultimate,last\n");
    let mut grid = grid(&text)?;
    assert_eq!(grid.layout().columns.len(), 256);
    let found = grid.input(input(0, 0, submit("find", "last")))?;
    assert_eq!(found.layout.ok_or("no page")?.columns.len(), 2);
    assert_eq!(found.selection.map(|s| s.cursor.column), Some(1));
    let mut cut = input(0, 1, Input::Cut);
    cut.selection.anchor = Some(Cell::default());
    let result = grid.input(cut)?;
    assert_eq!(result.clipboard.as_deref(), Some("penultimate\tlast"));
    let tx = result.transaction.ok_or("no cut")?;
    assert_eq!(
        tx.edits.first().ok_or("no edit")?.text,
        format!("{prefix},")
    );
    let edit = grid.input(input(0, 0, submit("edit", "007")))?;
    let tx = edit.transaction.ok_or("no change")?;
    assert_eq!(
        tx.edits.first().ok_or("no edit")?.text,
        format!("{prefix}007,last")
    );
    let back = grid.input(input(0, 0, Input::Command { id: "left".into() }))?;
    assert_eq!(back.selection.map(|s| s.cursor.column), Some(255));
    let next = grid.input(input(
        0,
        255,
        Input::Key {
            key: "tab".into(),
            modifiers: creso_extension_api::editors::Modifiers::default(),
        },
    ))?;
    assert_eq!(next.selection.map(|s| s.cursor.column), Some(0));
    assert_eq!(
        grid.input(input(0, 0, Input::Copy))?.clipboard.as_deref(),
        Some("penultimate")
    );
    grid.update(update(0, text.len(), "a,b\n", 2))?;
    assert_eq!(grid.first_col, 0);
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
