//! Exercise the public protocol with the packaged program and text the host owns.
use creso_extension_api::editors::{Cell, Changed, Input, Selection};
use creso_extension_api::testing::{TestDocument, TestEditors, apply, validate_transaction};

#[test]
fn shared_buffer_mirrors_unsaved_changes_and_waits_for_host_acceptance()
-> Result<(), Box<dyn std::error::Error>> {
    let editors = TestEditors::new(env!("CARGO_BIN_EXE_creso-tables")).with_text_buffer();
    let (doc, _) = editors.open("table", "/unsaved.tsv")?;
    let original = "name\tid\nMünchen\t001\nBonn\t002\n";
    let layout = doc.set_text(7, original)?.layout.ok_or("no layout")?;
    assert_eq!((layout.rows, layout.columns.len()), (3, 2));
    let selection =
        Selection::new(Cell { row: 2, column: 1 }).with_anchor(Cell { row: 1, column: 1 });
    let copy = || {
        doc.input(Input::Copy, selection, 10)
            .map(|effect| effect.clipboard)
    };
    let before = copy()?;
    let tx = doc
        .input(Input::paste("007\n008"), selection, 10)?
        .transaction
        .ok_or("no transaction")?;
    assert_eq!(copy()?, before);
    assert_eq!(tx.edits.len(), 2);
    validate_transaction(&tx, 7, original)?;
    assert!(validate_transaction(&tx, 8, original).is_err());
    let mut text = original.to_owned();
    let edits = apply(&tx, 7, &mut text)?;
    let effect = doc.change_text(8, edits)?;
    assert_eq!(effect.changed, Changed::All);
    assert_eq!(text, "name\tid\nMünchen\t007\nBonn\t008\n");
    assert_ne!(copy()?, before);
    doc.set_text(9, original)?;
    assert_eq!(copy()?, before);
    assert!(doc.save(None).is_err());
    assert!(doc.reload().is_err());
    // Both the snapshot and one page of rows cross multiple messages.
    let wide_row = vec!["x".repeat(1024); 96].join("\t");
    let wide = format!("{wide_row}\n").repeat(48);
    doc.set_text(10, &wide)?;
    let page = doc.rows(0, 64)?;
    assert_eq!(page.rows.len(), 48);
    assert!(page.rows.iter().all(|row| row.cells.len() == 96));
    let token = doc.capture_view(selection, 1)?;
    let (restored, top) = doc.resume_view(&token)?;
    assert_eq!((restored.selection, top), (Some(selection), 1));
    let block = Selection::new(Cell { row: 47, column: 0 }).with_anchor(Cell::default());
    let effect = doc.input(Input::paste("updated"), block, 12)?;
    let tx = effect.transaction.ok_or("missing chunked transaction")?;
    validate_transaction(&tx, 10, &wide)?;
    assert!(validate_transaction(&tx, 11, &wide).is_err());
    let [edit] = tx.edits.as_slice() else {
        return Err("expected one replacement".into());
    };
    assert!(edit.text.len() > 4 * 1024 * 1024);
    assert_eq!(edit.text.matches("updated").count(), 48);
    assert_eq!(doc.cell_text(Cell::default())?, "x".repeat(1024));
    escaped_submission(&doc, &wide)?;
    drop(doc);
    assert!(editors.session().is_none(), "the last tab ends the process");
    Ok(())
}

fn escaped_submission(
    doc: &TestDocument,
    original: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    // Even escaped controls can cross MAX_LINE in both directions.
    let controls = "\u{b}".repeat(1024 * 1024);
    let params = Input::submit("edit", controls.clone(), false);
    let proposed = doc
        .input(params, Selection::default(), 10)?
        .transaction
        .ok_or("missing submission")?;
    validate_transaction(&proposed, 10, original)?;
    doc.set_text(11, &controls)?;
    assert_eq!(doc.cell_text(Cell::default())?, controls);
    Ok(())
}

/// Between the size of a whole message and the smaller one the host allows for an answer.
#[test]
fn answers_of_every_size_arrive() -> Result<(), Box<dyn std::error::Error>> {
    let editors = TestEditors::new(env!("CARGO_BIN_EXE_creso-tables")).with_text_buffer();
    let (doc, _) = editors.open("table", "/large.csv")?;
    for (revision, rows) in [(1, 10), (2, 30), (3, 40)] {
        let text = format!("{}\n", vec!["x".repeat(1000); 100].join(",")).repeat(rows);
        doc.set_text(revision, &text)?;
        assert_eq!(doc.rows(0, 64)?.rows.len(), rows, "rows");
        let block = Selection::new(Cell {
            row: rows as u64 - 1,
            column: 99,
        })
        .with_anchor(Cell::default());
        let copied = doc.input(Input::Copy, block, 10)?.clipboard;
        assert_eq!(copied, Some(text.trim_end().replace(',', "\t")), "copy");
    }
    Ok(())
}
