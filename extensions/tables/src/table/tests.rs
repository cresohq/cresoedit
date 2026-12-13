#![expect(clippy::unwrap_used, reason = "test fixtures")]

mod edits;
mod properties;

use super::encode::encode_field;
use super::*;
use creso_core::Rope;

/// Every row's values.
pub(super) fn rows(table: &Table, rope: &Rope) -> Vec<Vec<String>> {
    (0..table.row_count())
        .map(|row| {
            let cells = table.record(row).map_or(0, |record| record.cells().len());
            (0..cells)
                .map(|column| table.value(rope, row, column))
                .collect()
        })
        .collect()
}

pub(super) fn parse(text: &str, delimiter: Delimiter) -> (Table, Rope) {
    let rope = Rope::from_str(text);
    (Table::parse(&rope, delimiter).unwrap(), rope)
}

fn values(text: &str, delimiter: Delimiter) -> Vec<Vec<String>> {
    let (table, rope) = parse(text, delimiter);
    rows(&table, &rope)
}

fn strings(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|&value| value.to_owned()).collect())
        .collect()
}

#[test]
fn reads_quoted_delimiters_escaped_quotes_and_multiline_fields() {
    let text = "name,note\n\"Doe, Jane\",\"said \"\"hi\"\"\"\n\"two\nlines\",x\n";
    assert_eq!(
        values(text, Delimiter::Comma),
        strings(&[
            &["name", "note"],
            &["Doe, Jane", "said \"hi\""],
            &["two\nlines", "x"]
        ])
    );
}

#[test]
fn keeps_empty_cells_uneven_rows_and_empty_lines() {
    let text = "a,,c\n\nd\ne,f,g,h";
    let (table, rope) = parse(text, Delimiter::Comma);
    assert_eq!(
        rows(&table, &rope),
        strings(&[&["a", "", "c"], &[""], &["d"], &["e", "f", "g", "h"]])
    );
    assert_eq!(table.column_count(), 4);
    assert_eq!(table.value(&rope, 2, 3), "");
    assert_eq!(table.value(&rope, 9, 0), "");
}

#[test]
fn a_final_line_break_adds_no_row_and_empty_text_has_none() {
    assert_eq!(values("a\nb\n", Delimiter::Comma).len(), 2);
    assert_eq!(values("a\nb\n\n", Delimiter::Comma).len(), 3);
    assert_eq!(values("", Delimiter::Comma).len(), 0);
}

#[test]
fn crlf_line_breaks_are_not_part_of_values() {
    let (table, rope) = parse("a,b\r\n\"c\"\r\nd", Delimiter::Comma);
    assert_eq!(rows(&table, &rope), strings(&[&["a", "b"], &["c"], &["d"]]));
    assert_eq!(table.record(0).unwrap().end(), 5);
}

#[test]
fn malformed_input_keeps_every_character() {
    // A stray quote inside a field, text after a closing quote, and a quote never closed.
    let text = "ab\"c,\"x\"yz,q\n\"open,still\nopen";
    assert_eq!(
        values(text, Delimiter::Comma),
        strings(&[&["ab\"c", "xyz", "q"], &["open,still\nopen"]])
    );
}

#[test]
fn semicolons_tabs_and_unicode() {
    assert_eq!(
        values("Größe;Preis\n\"1;5\";€ 3,50\n", Delimiter::Semicolon),
        strings(&[&["Größe", "Preis"], &["1;5", "€ 3,50"]])
    );
    assert_eq!(
        values("名前\t🎉\nx\ty", Delimiter::Tab),
        strings(&[&["名前", "🎉"], &["x", "y"]])
    );
}

#[test]
fn literal_values_stay_as_written() {
    let text = "007,12345678901234567890,=SUM(A1:A2),1e5\n";
    assert_eq!(
        values(text, Delimiter::Comma),
        strings(&[&["007", "12345678901234567890", "=SUM(A1:A2)", "1e5"]])
    );
}

#[test]
fn detects_delimiters_including_tabs() {
    let detect = |text: &str, hint| detect_delimiter(&Rope::from_str(text), hint);
    assert_eq!(detect("a,b,c\n1,2,3\n", None), Delimiter::Comma);
    assert_eq!(detect("a;b;c\n1,5;2;3\n", None), Delimiter::Semicolon);
    assert_eq!(detect("a\tb\n1\t2\n", None), Delimiter::Tab);
    assert_eq!(detect("a|b\n1|2\n", None), Delimiter::Pipe);
    // Commas inside quotes do not count.
    assert_eq!(detect("\"a,b\";c\n\"1,2\";3\n", None), Delimiter::Semicolon);
    // The extension's delimiter wins when it splits rows, and is the fallback otherwise.
    assert_eq!(
        detect("a\tb,c\n1\t2,3\n", Some(Delimiter::Tab)),
        Delimiter::Tab
    );
    assert_eq!(
        detect("single\ncolumn\n", Some(Delimiter::Tab)),
        Delimiter::Tab
    );
    assert_eq!(detect("single\ncolumn\n", None), Delimiter::Comma);
    assert_eq!(detect("", None), Delimiter::Comma);
}

#[test]
fn detects_a_header_row() {
    let header = |text: &str| {
        let (table, rope) = parse(text, Delimiter::Comma);
        detect_header(&table, &rope)
    };
    assert!(header("name,age\nAda,36\n"));
    assert!(!header("1,2\n3,4\n"));
    assert!(!header("name,\nAda,36\n"));
    assert!(!header("x,x\n1,2\n"));
    assert!(!header("name,age\n"));
}

#[test]
fn recognizes_delimited_paths() {
    use std::path::Path;
    assert!(is_delimited_path(Path::new("/a/data.CSV")));
    assert!(is_delimited_path(Path::new("b.tsv")));
    assert!(!is_delimited_path(Path::new("c.txt")));
    assert_eq!(path_delimiter(Path::new("b.tab")), Some(Delimiter::Tab));
    assert_eq!(path_delimiter(Path::new("b.csv")), None);
}

#[test]
fn encodes_fields_only_when_needed() {
    assert_eq!(encode_field("007", Delimiter::Comma, false), "007");
    assert_eq!(encode_field("a,b", Delimiter::Comma, false), "\"a,b\"");
    assert_eq!(encode_field("a,b", Delimiter::Semicolon, false), "a,b");
    assert_eq!(
        encode_field("say \"x\"", Delimiter::Comma, false),
        "\"say \"\"x\"\"\""
    );
    assert_eq!(
        encode_field("two\nlines", Delimiter::Tab, false),
        "\"two\nlines\""
    );
    assert_eq!(encode_field("plain", Delimiter::Comma, true), "\"plain\"");
}

#[test]
fn clipboard_blocks_round_trip_through_tsv() {
    let block = strings(&[&["a", "b\tc"], &["", "line\nbreak"]]);
    let text = block_to_tsv(&block);
    assert_eq!(parse_clipboard(&text), block);
    assert_eq!(
        parse_clipboard("one\ntwo\n"),
        strings(&[&["one"], &["two"]])
    );
    assert_eq!(parse_clipboard("x\ty\r\n"), strings(&[&["x", "y"]]));
}

#[test]
fn a_copied_single_column_pastes_back_unchanged() {
    let block = strings(&[&["line1\nline2"], &["say \"hi\""], &[""], &["5\" screen"]]);
    assert_eq!(parse_clipboard(&block_to_tsv(&block)), block);
    assert_eq!(parse_clipboard("5\" screen"), strings(&[&["5\" screen"]]));
}

#[test]
fn sorts_numbers_by_size_text_without_case_and_empty_values_last() {
    let (table, rope) = parse("h\n10\nb\n\n9\nA\n-1,5\n", Delimiter::Semicolon);
    let order = sort_permutation(&table, &rope, 0, SortOrder::Ascending, 1);
    let sorted: Vec<String> = order
        .iter()
        .map(|&row| table.value(&rope, row, 0))
        .collect();
    assert_eq!(sorted, ["-1,5", "9", "10", "A", "b", ""]);
    let order = sort_permutation(&table, &rope, 0, SortOrder::Descending, 1);
    let sorted: Vec<String> = order
        .iter()
        .map(|&row| table.value(&rope, row, 0))
        .collect();
    assert_eq!(sorted, ["b", "A", "10", "9", "-1,5", ""]);
}

#[test]
fn filters_rows_and_finds_cells_without_case() {
    let (table, rope) = parse(
        "name,city\nAda,London\nBob,Paris\nCy,london\n",
        Delimiter::Comma,
    );
    assert_eq!(filter_rows(&table, &rope, "LONDON", 1), [1, 3]);
    assert_eq!(filter_rows(&table, &rope, "", 1), [1, 2, 3]);
    let visible = [1, 2, 3];
    let find = |query, match_case, from, forward| {
        find_cell(&table, &rope, query, match_case, &visible, from, forward)
    };
    assert_eq!(find("london", false, (0, 1), true), Some((2, 1)));
    assert_eq!(find("london", false, (2, 1), true), Some((0, 1)));
    assert_eq!(find("london", false, (0, 1), false), Some((2, 1)));
    assert_eq!(find("London", true, (0, 1), true), Some((0, 1)));
    assert_eq!(find("nowhere", false, (0, 0), true), None);
}
