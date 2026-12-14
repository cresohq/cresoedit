//! The actual binary, including reconstruction after stopping a shared session.
use std::{fs, sync::Arc};

use creso_extensions::{
    ExtensionError,
    editors::{EditorContribution, ExtensionEditors, Input, OpenDocument, Selection},
    session::{SessionProgram, SessionRegistry},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn editors(registry: &Arc<SessionRegistry>) -> std::io::Result<ExtensionEditors> {
    Ok(ExtensionEditors::new(
        9,
        "example.bytes",
        SessionProgram::from_binary(fs::read(env!("CARGO_BIN_EXE_creso-hex-editor"))?),
        &[EditorContribution {
            id: "hex".into(),
            title: "Bytes".into(),
            extensions: vec![],
            text_buffer: false,
            binary: true,
            default: true,
            surface: creso_extensions::editors::Surface::Grid,
        }],
        Arc::clone(registry),
    )
    .with_recovery(true))
}

fn send(doc: &OpenDocument, input: Input) -> Result<Option<String>, ExtensionError> {
    Ok(doc.input(input, Selection::default(), 10)?.clipboard)
}

fn key(name: &str) -> Input {
    Input::Key {
        key: name.into(),
        modifiers: creso_extensions::editors::Modifiers::default(),
    }
}

fn text(text: &str) -> Input {
    Input::Text { text: text.into() }
}

#[test]
fn disabled_recovery_retains_no_file_or_input_log() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.bin");
    fs::write(&path, [0])?;
    let editors = editors(&Arc::default())?.with_recovery(false);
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
    let registry = Arc::default();
    let editors = editors(&registry)?;
    let (doc, _) = editors.open("hex", path)?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    send(&doc, key("right"))?;
    send(&doc, text("a"))?;
    doc.save(None)?;
    send(&doc, text("b"))?;
    doc.save(None)?;
    send(&doc, Input::Undo)?;
    registry.stop_extension("example.bytes");
    assert!(!doc.is_running());
    let (doc, layout) = editors.reopen("hex", path, Some(&recovery))?;
    assert!(layout.dirty);
    assert_eq!(fs::read(path)?, [0, 0xab, 2]);
    assert_eq!(send(&doc, Input::Copy)?.as_deref(), Some("A1"));
    assert_eq!(
        doc.input(Input::Redo, Selection::default(), 10)?.dirty,
        Some(false)
    );
    send(&doc, Input::SelectAll)?;
    send(&doc, key("tab"))?;
    send(
        &doc,
        Input::Paste {
            text: "test".into(),
        },
    )?;
    registry.stop_extension("example.bytes");
    let (doc, _) = editors.reopen("hex", path, Some(&recovery))?;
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
    let registry = Arc::default();
    let editors = editors(&registry)?;
    let (doc, _) = editors.open("hex", path)?;
    send(&doc, text("f"))?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    registry.stop_extension("example.bytes");
    let moved = dir.path().join("old.bin");
    fs::rename(path, &moved)?;
    fs::write(path, b"outside")?;
    let (doc, _) = editors.reopen("hex", path, Some(&recovery))?;
    assert!(matches!(doc.save(None), Err(ExtensionError::Conflict)));
    assert!(matches!(
        doc.save(Some(path)),
        Err(ExtensionError::Conflict)
    ));
    let copy = dir.path().join("copy.bin");
    doc.save(Some(&copy.to_string_lossy()))?;
    assert_eq!(fs::read(&copy)?, [0xf0, 1, 2]);
    assert_eq!(fs::read(path)?, b"outside");
    send(&doc, text("c"))?;
    registry.stop_extension("example.bytes");
    fs::write(moved, b"changed")?;
    assert!(
        editors
            .reopen("hex", &copy.to_string_lossy(), Some(&recovery))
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
    let registry = Arc::default();
    let editors = editors(&registry)?;
    let (doc, _) = editors.open("hex", path)?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    send(&doc, text("f"))?;
    for id in ["reload", "discard"] {
        send(&doc, Input::Command { id: id.into() })?;
    }
    for _ in 0..260 {
        send(&doc, text("5"))?;
    }
    registry.stop_extension("example.bytes");
    let (doc, _) = editors.reopen("hex", path, Some(&recovery))?;
    doc.save(None)?;
    assert_eq!(fs::read(path)?, vec![0x55; 130]);
    Ok(())
}
