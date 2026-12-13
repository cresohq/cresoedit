use super::super::*;
use super::{parse, rows, strings};

/// Applies sorted, disjoint edits to `text`.
pub(in crate::table) fn apply(text: &str, edits: &[TextEdit]) -> String {
    let mut out = text.to_owned();
    for edit in edits.iter().rev() {
        out.replace_range(edit.range.clone(), &edit.text);
    }
    out
}

fn changes(cells: &[(usize, usize, &str)]) -> CellChanges {
    let mut changes = CellChanges::new();
    for &(row, column, value) in cells {
        changes
            .entry(row)
            .or_default()
            .insert(column, value.to_owned());
    }
    changes
}

fn edit_cells(text: &str, delimiter: Delimiter, cells: &[(usize, usize, &str)]) -> String {
    let (table, rope) = parse(text, delimiter);
    apply(text, &set_cells(&table, &rope, &changes(cells)))
}

#[test]
fn a_cell_edit_touches_only_its_row_and_keeps_quoting() {
    let text = "id;name\n007;\"Ann\"\n008;Bob\r\n";
    let edited = edit_cells(text, Delimiter::Semicolon, &[(1, 1, "Anna; B.")]);
    assert_eq!(edited, "id;name\n007;\"Anna; B.\"\n008;Bob\r\n");
    let edited = edit_cells(text, Delimiter::Semicolon, &[(2, 1, "say \"hi\"\nthere")]);
    assert_eq!(
        edited,
        "id;name\n007;\"Ann\"\n008;\"say \"\"hi\"\"\nthere\"\r\n"
    );
    // Formula-like text and leading zeros are written as they are.
    let edited = edit_cells(
        text,
        Delimiter::Semicolon,
        &[(2, 0, "=1+2"), (1, 0, "0042")],
    );
    assert_eq!(edited, "id;name\n0042;\"Ann\"\n=1+2;Bob\r\n");
}

#[test]
fn edits_past_the_row_or_the_table_add_cells_and_rows() {
    assert_eq!(
        edit_cells("a\nb\n", Delimiter::Comma, &[(0, 2, "x")]),
        "a,,x\nb\n"
    );
    assert_eq!(
        edit_cells("a\nb", Delimiter::Comma, &[(3, 1, "x")]),
        "a\nb\n\n,x"
    );
    assert_eq!(
        edit_cells("a\n", Delimiter::Comma, &[(1, 0, "y")]),
        "a\ny\n"
    );
    assert_eq!(edit_cells("", Delimiter::Comma, &[(0, 0, "z")]), "z");
    // Clearing a cell the row does not have changes nothing.
    assert_eq!(edit_cells("a\n", Delimiter::Comma, &[(0, 3, "")]), "a\n");
}

#[test]
fn inserts_and_deletes_rows() {
    let text = "a,b\nc,d\ne,f";
    let (table, rope) = parse(text, Delimiter::Comma);
    assert_eq!(
        apply(text, &insert_rows(&table, &rope, 1, 2)),
        "a,b\n,\n,\nc,d\ne,f"
    );
    assert_eq!(
        apply(text, &insert_rows(&table, &rope, 9, 1)),
        "a,b\nc,d\ne,f\n,"
    );
    assert_eq!(apply(text, &delete_rows(&table, &rope, &[1])), "a,b\ne,f");
    // Deleting the last rows keeps the text without a final line break.
    assert_eq!(apply(text, &delete_rows(&table, &rope, &[2, 1])), "a,b");
    assert_eq!(apply(text, &delete_rows(&table, &rope, &[0, 1, 2])), "");
    let text = "a\nb\n";
    let (table, rope) = parse(text, Delimiter::Comma);
    assert_eq!(apply(text, &delete_rows(&table, &rope, &[1])), "a\n");
}

#[test]
fn inserts_and_deletes_columns_in_uneven_rows() {
    let text = "a,b,c\nd\n\"e,1\",f\n";
    let (table, rope) = parse(text, Delimiter::Comma);
    assert_eq!(
        apply(text, &insert_column(&table, &rope, 1)),
        "a,,b,c\nd,\n\"e,1\",,f\n"
    );
    assert_eq!(
        apply(text, &insert_column(&table, &rope, 3)),
        "a,b,c,\nd\n\"e,1\",f\n"
    );
    assert_eq!(
        apply(text, &insert_column(&table, &rope, 0)),
        ",a,b,c\n,d\n,\"e,1\",f\n"
    );
    assert_eq!(
        apply(text, &delete_columns(&table, &rope, 0..1)),
        "b,c\n\nf\n"
    );
    assert_eq!(
        apply(text, &delete_columns(&table, &rope, 1..2)),
        "a,c\nd\n\"e,1\"\n"
    );
    assert_eq!(
        apply(text, &delete_columns(&table, &rope, 1..3)),
        "a\nd\n\"e,1\"\n"
    );
}

#[test]
fn sorting_moves_whole_rows_and_keeps_the_header_and_final_line_break() {
    let text = "n,v\n\"b\",2\nA,\"1,0\"\nc,3\n";
    let (table, rope) = parse(text, Delimiter::Comma);
    let order = sort_permutation(&table, &rope, 0, SortOrder::Ascending, 1);
    let edit = sort_rows(&table, &rope, &order, 1).unwrap();
    assert_eq!(apply(text, &[edit]), "n,v\nA,\"1,0\"\n\"b\",2\nc,3\n");
    assert!(sort_rows(&table, &rope, &[1, 2, 3], 1).is_none());
    assert!(sort_rows(&table, &rope, &[1, 1, 3], 1).is_none());
    assert!(sort_rows(&table, &rope, &[1, 2], 1).is_none());
}

#[test]
fn sorting_preserves_literal_cr_and_empty_records_at_line_boundaries() {
    for (before, expected) in [
        ("\na\r\r\na,,a\n", "\na,,a\r\na\r\r\n"),
        ("h\nb\na\r", "h\na\r\r\nb"),
        ("h\n\nx\n", "h\nx\n\n"),
        ("h\r\nb\r\na\r\n", "h\r\na\r\nb\r\n"),
    ] {
        let (table, rope) = parse(before, Delimiter::Comma);
        let edit = sort_rows(&table, &rope, &[2, 1], 1).unwrap();
        assert_eq!(apply(before, &[edit]), expected);
    }
}

#[test]
fn many_edits_become_one_that_gives_the_same_text() {
    let text: String = (0..100)
        .flat_map(|row| [row.to_string(), ",x\n".into()])
        .collect();
    let (table, rope) = parse(&text, Delimiter::Comma);
    let edits = insert_column(&table, &rope, 1);
    assert_eq!(edits.len(), 1);
    let edited = apply(&text, &edits);
    let expected: String = (0..100)
        .flat_map(|row| [row.to_string(), ",,x\n".into()])
        .collect();
    assert_eq!(edited, expected);
}

#[test]
fn round_trips_semicolons_unicode_quoted_newlines_and_malformed_input() {
    let text = "Größe;\"Notiz\nzwei\";x\n\"kaputt\"x;\"offen";
    let (table, rope) = parse(text, Delimiter::Semicolon);
    let before = rows(&table, &rope);
    // Writing every value back changes nothing a reader sees.
    let mut all = CellChanges::new();
    for (row, values) in before.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            all.entry(row).or_default().insert(column, value.clone());
        }
    }
    let edited = apply(text, &set_cells(&table, &rope, &all));
    let (again, again_rope) = parse(&edited, Delimiter::Semicolon);
    assert_eq!(rows(&again, &again_rope), before);
    // Untouched cells keep their bytes even when they are malformed.
    let edited = apply(text, &set_cells(&table, &rope, &one(0, 2, "y")));
    assert_eq!(edited, "Größe;\"Notiz\nzwei\";y\n\"kaputt\"x;\"offen");
    let (again, again_rope) = parse(&edited, Delimiter::Semicolon);
    assert_eq!(
        rows(&again, &again_rope),
        strings(&[&["Größe", "Notiz\nzwei", "y"], &["kaputtx", "offen"]])
    );
}

fn one(row: usize, column: usize, value: &str) -> CellChanges {
    changes(&[(row, column, value)])
}
