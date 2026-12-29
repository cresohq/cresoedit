use std::fs;
use std::path::Path;

use creso_extension_api::editors::{
    Effect, Input, InputParams, Modifiers, RecoveryAction, RestoreParams, RestoreStep, RowsParams,
};

use super::{Bytes, Document, cell, parse_offset};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn open(path: &Path) -> std::io::Result<Document> {
    Ok(Document {
        bytes: Bytes::open(path)?,
        half: None,
        recovery: true,
    })
}

/// Types each of `digits` where the cursor is by then and returns the steps to repeat it.
fn type_digits(
    document: &mut Document,
    offset: u64,
    digits: &str,
) -> Result<Vec<RestoreStep>, String> {
    let mut selection = cell(offset);
    let mut steps = Vec::new();
    for digit in digits.chars() {
        let params = InputParams::new(Input::text(digit.to_string()), selection);
        let effect = document.input(&params)?;
        selection = effect.selection.ok_or("the cursor did not move")?;
        steps.push(recorded(params, effect)?);
    }
    Ok(steps)
}

fn recorded(params: InputParams, effect: Effect) -> Result<RestoreStep, String> {
    match effect.recovery {
        Some(RecoveryAction::Record { context }) => Ok(RestoreStep::edit(params, context)),
        other => Err(format!("not recorded: {other:?}")),
    }
}

#[test]
fn two_digits_replace_a_byte_and_undo_takes_them_back() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.bin");
    fs::write(&path, [0x11; 20])?;
    let mut document = open(&path)?;
    type_digits(&mut document, 17, "aBc")?;
    assert_eq!(document.bytes.read(16, 9)?, [0x11, 0xab, 0xc1, 0x11]);
    assert!(document.bytes.dirty());
    let rows = document.rows(&RowsParams::new(1, 5))?.rows;
    let [row] = rows.as_slice() else {
        return Err("one row".into());
    };
    assert_eq!(row.header.as_deref(), Some("00000010"));
    assert_eq!(row.cells.get(1).map(|c| c.text.as_str()), Some("AB"));
    for _ in 0..3 {
        document.input(&InputParams::new(Input::Undo, cell(0)))?;
    }
    assert!(!document.bytes.dirty());
    assert_eq!(document.bytes.read(0, 99)?, [0x11; 20]);
    Ok(())
}

#[test]
fn a_byte_starts_over_after_the_cursor_was_elsewhere() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.bin");
    fs::write(&path, [0x11; 9])?;
    for away in [
        Input::Select,
        Input::click(cell(7).cursor, 1, Modifiers::default()),
        Input::submit("goto", "7", false),
    ] {
        let mut document = open(&path)?;
        type_digits(&mut document, 5, "a")?;
        document.input(&InputParams::new(away.clone(), cell(7)))?;
        type_digits(&mut document, 5, "b")?;
        assert_eq!(document.bytes.read(5, 1)?, [0xb1], "{away:?}");
    }
    Ok(())
}

#[test]
fn saving_writes_every_byte_and_undo_goes_on() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.bin");
    // Longer than one chunk of the copy, with an edit in each.
    let mut expected = vec![7_u8; 1024 * 1024 + 3];
    fs::write(&path, &expected)?;
    let mut document = open(&path)?;
    type_digits(&mut document, 1, "ff")?;
    type_digits(&mut document, 1024 * 1024 + 2, "00")?;
    document.bytes.save(&path)?;
    assert!(!document.bytes.dirty());
    for (at, byte) in [(1, 0xff), (1024 * 1024 + 2, 0)] {
        *expected.get_mut(at).ok_or("too short")? = byte;
    }
    assert!(fs::read(&path)? == expected);
    document.input(&InputParams::new(Input::Undo, cell(0)))?;
    assert!(document.bytes.dirty());
    assert_eq!(document.bytes.read(1024 * 1024 + 2, 1)?, [0x07]);
    // Another edit drops the undone step that led to the saved content.
    type_digits(&mut document, 0, "1")?;
    assert!(document.bytes.dirty());
    Ok(())
}

#[test]
fn a_new_process_repeats_the_edits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.bin");
    fs::write(&path, [0; 32])?;
    let before = dir.path().join("before.bin");
    fs::copy(&path, &before)?;
    let mut document = open(&path)?;
    let mut steps = type_digits(&mut document, 3, "12")?;
    document.bytes.save(&path)?;
    let saved = Some(path.to_string_lossy().into_owned());
    steps.push(RestoreStep::saved(saved));
    steps.extend(type_digits(&mut document, 9, "3")?);

    let mut restored = open(&before)?;
    restored.restore(RestoreParams::new(steps))?;
    assert_eq!(restored.bytes.path(), path);
    assert_eq!(restored.bytes.read(0, 32)?, document.bytes.read(0, 32)?);
    assert!(restored.bytes.dirty());
    restored.input(&InputParams::new(Input::Undo, cell(0)))?;
    assert!(!restored.bytes.dirty(), "back at the saved content");
    restored.input(&InputParams::new(Input::Undo, cell(0)))?;
    assert_eq!(restored.bytes.read(3, 1)?, [0x10]);
    Ok(())
}

#[test]
fn typing_outside_the_bytes_changes_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.bin");
    fs::write(&path, [0; 3])?;
    let mut document = open(&path)?;
    // Past the end, the text column, and no hex digit.
    for (offset, column, typed) in [(3, 3, "a"), (0, 16, "a"), (0, 0, "g"), (0, 0, "ab")] {
        let mut selection = cell(offset);
        selection.cursor.column = column;
        document.input(&InputParams::new(Input::text(typed), selection))?;
        assert!(!document.bytes.dirty(), "{typed} at {offset}, {column}");
    }
    let empty = dir.path().join("empty.bin");
    fs::write(&empty, [])?;
    let mut document = open(&empty)?;
    assert_eq!(document.layout().rows, 1);
    document.input(&InputParams::new(Input::text("a"), cell(0)))?;
    assert!(!document.bytes.dirty());
    Ok(())
}

#[test]
fn offsets_are_decimal_or_hex() {
    let offsets = ["31", " 0x1f ", "x", "-1", ""].map(parse_offset);
    assert_eq!(offsets, [Some(31), Some(31), None, None, None]);
}
