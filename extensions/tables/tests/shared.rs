//! Exercise the public protocol with the packaged program and a host-owned rope.
use std::sync::Arc;

use creso_core::Rope;
use creso_extensions::editors::{
    Cell, Changed, EditorContribution, ExtensionEditors, Input, Selection, TextDelta, TextSync,
    validate_transaction,
};
use creso_extensions::session::{SessionProgram, SessionRegistry};

#[test]
fn shared_buffer_mirrors_unsaved_changes_and_waits_for_host_acceptance()
-> Result<(), Box<dyn std::error::Error>> {
    let registry = Arc::new(SessionRegistry::default());
    let editors = ExtensionEditors::new(
        1,
        "example.grid",
        SessionProgram::from_binary(std::fs::read(env!("CARGO_BIN_EXE_creso-tables"))?),
        &[EditorContribution {
            id: "table".into(),
            title: "Table".into(),
            extensions: vec!["tsv".into()],
            text_buffer: true,
            binary: false,
            default: false,
            surface: creso_extensions::editors::Surface::Grid,
        }],
        Arc::clone(&registry),
    );
    let (doc, _) = editors.open("table", "/unsaved.tsv")?;
    let original = Rope::from("name\tid\nMünchen\t001\nBonn\t002\n");
    let layout = doc
        .sync_text(7, &TextSync::Snapshot(original.clone()))?
        .layout
        .ok_or("no layout")?;
    assert_eq!((layout.rows, layout.columns.len()), (3, 2));
    let selection = Selection {
        cursor: Cell { row: 2, column: 1 },
        anchor: Some(Cell { row: 1, column: 1 }),
    };
    let copy = || {
        doc.input(Input::Copy, selection, 10)
            .map(|effect| effect.clipboard)
    };
    let before = copy()?;
    let tx = doc
        .input(
            Input::Paste {
                text: "007\n008".into(),
            },
            selection,
            10,
        )?
        .transaction
        .ok_or("no transaction")?;
    assert_eq!(copy()?, before);
    assert_eq!(tx.edits.len(), 2);
    validate_transaction(&tx, 7, &original)?;
    assert!(validate_transaction(&tx, 8, &original).is_err());
    let mut rope = original.clone();
    let mut changes = Vec::new();
    for edit in tx.edits.into_iter().rev() {
        rope.remove(edit.range.clone());
        rope.insert(edit.range.start, &edit.text);
        changes.push(TextDelta {
            new_end: edit.range.start + edit.text.len(),
            range: edit.range,
            after: rope.clone(),
        });
    }
    let effect = doc.sync_text(8, &TextSync::Changes(changes))?;
    assert_eq!(effect.changed, Changed::All);
    assert_eq!(rope.to_string(), "name\tid\nMünchen\t007\nBonn\t008\n");
    assert_ne!(copy()?, before);
    doc.sync_text(9, &TextSync::Snapshot(original))?;
    assert_eq!(copy()?, before);
    assert!(doc.save(None).is_err());
    assert!(doc.reload().is_err());
    // Both the snapshot and one page of rows cross multiple messages.
    let wide_row = vec!["x".repeat(1024); 96].join("\t");
    let wide = format!("{wide_row}\n").repeat(48);
    doc.sync_text(10, &TextSync::Snapshot(Rope::from(wide.as_str())))?;
    let page = doc.rows(0, 64)?;
    assert_eq!(page.rows.len(), 48);
    assert!(page.rows.iter().all(|row| row.cells.len() == 96));
    drop(doc);
    assert_eq!(registry.running(), 0);
    Ok(())
}
