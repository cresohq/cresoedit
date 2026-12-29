//! The actual binary, including reconstruction after stopping a shared session.
use std::fs;

use creso_extension_api::editors::{Input, Modifiers, Selection};
use creso_extension_api::testing::{TestDocument, TestEditors, TestError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn editors() -> TestEditors {
    TestEditors::new(env!("CARGO_BIN_EXE_creso-hex-editor")).with_recovery()
}

fn send(doc: &TestDocument, input: Input) -> Result<Option<String>, TestError> {
    Ok(doc.input(input, Selection::default(), 10)?.clipboard)
}

fn key(name: &str) -> Input {
    Input::key(name, Modifiers::default())
}

fn text(text: &str) -> Input {
    Input::text(text)
}

#[test]
fn disabled_recovery_retains_no_file_or_input_log() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.bin");
    fs::write(&path, [0])?;
    let editors = TestEditors::new(env!("CARGO_BIN_EXE_creso-hex-editor"));
    let (doc, layout) = editors.open("hex", &path.to_string_lossy())?;
    assert!(layout.recovery_format.is_none() && doc.recovery().is_none());
    let effect = doc.input(text("a"), Selection::default(), 10)?;
    assert_eq!(effect.dirty, Some(true));
    assert!(effect.recovery.is_none());
    Ok(())
}

#[test]
fn restores_half_bytes_selections_and_undo_across_multiple_saves() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.bin");
    let path = path.to_str().ok_or("path")?;
    fs::write(path, [0, 1, 2])?;
    let editors = editors();
    let (doc, _) = editors.open("hex", path)?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    send(&doc, key("right"))?;
    send(&doc, text("a"))?;
    doc.save(None)?;
    send(&doc, text("b"))?;
    doc.save(None)?;
    send(&doc, Input::Undo)?;
    editors.kill();
    assert!(!doc.session().is_running());
    let (doc, layout) = editors.reopen("hex", path, &recovery)?;
    assert!(layout.dirty);
    assert_eq!(fs::read(path)?, [0, 0xab, 2]);
    assert_eq!(send(&doc, Input::Copy)?.as_deref(), Some("A1"));
    assert_eq!(
        doc.input(Input::Redo, Selection::default(), 10)?.dirty,
        Some(false)
    );
    send(&doc, Input::SelectAll)?;
    send(&doc, key("tab"))?;
    send(&doc, Input::paste("test"))?;
    editors.kill();
    let (doc, _) = editors.reopen("hex", path, &recovery)?;
    doc.save(None)?;
    assert_eq!(fs::read(path)?, b"test");
    Ok(())
}

#[test]
fn recovery_never_overwrites_a_replacement_and_refuses_a_rewritten_base() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.bin");
    let path = path.to_str().ok_or("path")?;
    fs::write(path, [0, 1, 2])?;
    let editors = editors();
    let (doc, _) = editors.open("hex", path)?;
    send(&doc, text("f"))?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    editors.kill();
    let moved = dir.path().join("old.bin");
    fs::rename(path, &moved)?;
    fs::write(path, b"outside")?;
    let (doc, _) = editors.reopen("hex", path, &recovery)?;
    assert!(matches!(doc.save(None), Err(TestError::Conflict)));
    assert!(matches!(doc.save(Some(path)), Err(TestError::Conflict)));
    let copy = dir.path().join("copy.bin");
    doc.save(Some(&copy.to_string_lossy()))?;
    assert_eq!(fs::read(&copy)?, [0xf0, 1, 2]);
    assert_eq!(fs::read(path)?, b"outside");
    send(&doc, text("c"))?;
    editors.kill();
    fs::write(moved, b"changed")?;
    assert!(
        editors
            .reopen("hex", &copy.to_string_lossy(), &recovery)
            .is_err()
    );
    Ok(())
}

#[test]
fn discarded_edits_stay_discarded_and_many_edits_span_batches() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("empty.bin");
    let path = path.to_str().ok_or("path")?;
    fs::write(path, [])?;
    let editors = editors();
    let (doc, _) = editors.open("hex", path)?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    send(&doc, text("f"))?;
    for id in ["reload", "discard"] {
        send(&doc, Input::command(id))?;
    }
    for _ in 0..260 {
        send(&doc, text("5"))?;
    }
    editors.kill();
    let (doc, _) = editors.reopen("hex", path, &recovery)?;
    doc.save(None)?;
    assert_eq!(fs::read(path)?, vec![0x55; 130]);
    Ok(())
}
