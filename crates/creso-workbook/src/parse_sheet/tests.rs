use super::*;

fn sheet(rows: &str, strings: &[Arc<str>]) -> Result<Sheet, WorkbookError> {
    parse(
        Arc::from(crate::tests::fixture::worksheet(rows, "")),
        strings,
    )
}

#[test]
fn reads_every_value_type_and_fills_in_missing_references() -> Result<(), WorkbookError> {
    let strings: Vec<Arc<str>> = vec![Arc::from("shared")];
    let rows = concat!(
        r#"<row><c t="s"><v>0</v></c><c t="b"><v>1</v></c><c t="e"><v>#DIV/0!</v></c></row>"#,
        r#"<row r="4"><c r="B4" t="str"><f>"a"&amp;"b"</f><v>ab</v></c><c><v>1.25</v></c><c t="inlineStr"><is><r><t>x &lt; </t></r><r><t>y</t></r></is></c></row>"#,
    );
    let parsed = sheet(rows, &strings)?;
    let value = |row, column| parsed.cell(row, column).map(|cell| cell.value.clone());
    assert_eq!(value(0, 0), Some(Value::Text(Arc::from("shared"))));
    assert_eq!(value(0, 1), Some(Value::Bool(true)));
    assert_eq!(value(0, 2), Some(Value::Error(Arc::from("#DIV/0!"))));
    assert_eq!(value(3, 1), Some(Value::Text(Arc::from("ab"))));
    assert_eq!(value(3, 2), Some(Value::Number(1.25)));
    assert_eq!(value(3, 3), Some(Value::Text(Arc::from("x < y"))));
    assert_eq!(
        parsed
            .cell(3, 1)
            .and_then(|cell| cell.formula.as_ref())
            .map(|formula| &*formula.text),
        Some(r#""a"&"b""#)
    );
    assert_eq!((parsed.row_count(), parsed.column_count()), (4, 4));
    Ok(())
}

#[test]
fn records_row_and_cell_positions() -> Result<(), WorkbookError> {
    let rows = r#"<row r="2" ht="9"><c r="A2"><v>1</v></c></row><row r="3"/>"#;
    let parsed = sheet(rows, &[])?;
    let row = parsed
        .rows
        .get(&1)
        .and_then(|row| row.origin)
        .ok_or(WorkbookError::TooLarge)?;
    assert_eq!(
        row.span.text(&parsed.xml),
        rows.split("<row r=\"3\"").next().unwrap_or_default()
    );
    assert_eq!(row.tag.text(&parsed.xml), r#"<row r="2" ht="9">"#);
    let empty = parsed
        .rows
        .get(&2)
        .and_then(|row| row.origin)
        .ok_or(WorkbookError::TooLarge)?;
    assert_eq!(empty.span.text(&parsed.xml), r#"<row r="3"/>"#);
    match parsed.cell(1, 0).map(|cell| cell.origin) {
        Some(Origin::Xml { span, .. }) => {
            assert_eq!(span.text(&parsed.xml), r#"<c r="A2"><v>1</v></c>"#);
        }
        other => panic_free_fail(&format!("{other:?}")),
    }
    Ok(())
}

fn panic_free_fail(message: &str) {
    assert!(message.is_empty(), "unexpected origin: {message}");
}
