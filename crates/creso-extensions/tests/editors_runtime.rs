//! Custom editors against a real session process (`tests/support/fake_editor.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;

use creso_extension_api::editors::{Cell, Changed, Input, Selection};
use creso_extensions::ExtensionError;
use creso_extensions::editors::{EditorContribution, ExtensionEditors, Surface, TileRequest};
use creso_extensions::session::{SessionProgram, SessionRegistry};

type TestResult = Result<(), Box<dyn Error>>;

fn editors(registry: &Arc<SessionRegistry>) -> Result<ExtensionEditors, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_creso-fake-editor-extension"))?;
    let editor = |id: &str| EditorContribution {
        id: id.into(),
        title: "Grid".into(),
        extensions: vec!["grid".into()],
        binary: false,
        text_buffer: false,
        default: true,
        surface: Surface::Grid,
    };
    Ok(ExtensionEditors::new(
        3,
        "test.grid",
        SessionProgram::from_binary(bytes),
        &[
            editor("grid"),
            editor("broken"),
            EditorContribution {
                surface: Surface::Canvas,
                ..editor("canvas")
            },
            EditorContribution {
                surface: Surface::Canvas,
                ..editor("grid-as-canvas")
            },
        ],
        Arc::clone(registry),
    ))
}

const fn at(row: u64, column: u16) -> Selection {
    Selection {
        cursor: Cell { row, column },
        anchor: None,
    }
}

#[test]
fn opens_reads_rows_edits_undoes_and_saves() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("data.grid");
    let registry = Arc::new(SessionRegistry::default());
    let editors = editors(&registry)?;
    assert_eq!(registry.running(), 0);
    let (document, layout) = editors.open("grid", &path.to_string_lossy())?;
    assert_eq!(layout.rows, 100_000);
    assert_eq!(registry.running(), 1);

    let rows = document.rows(99_998, 10)?;
    assert_eq!(rows.rows.len(), 2, "fewer rows at the end");
    assert_eq!(
        rows.rows
            .first()
            .and_then(|row| row.cells.get(1))
            .map(|cell| cell.text.as_str()),
        Some("r99998c1")
    );

    let typed = document.input(Input::Text { text: "hi".into() }, at(5, 0), 20)?;
    assert_eq!(typed.changed, Changed::Rows { start: 5, count: 1 });
    assert_eq!(typed.dirty, Some(true));
    let cell =
        |document: &creso_extensions::editors::OpenDocument| -> Result<String, ExtensionError> {
            Ok(document
                .rows(5, 1)?
                .rows
                .first()
                .and_then(|row| row.cells.first())
                .map_or_else(String::new, |cell| cell.text.clone()))
        };
    assert_eq!(cell(&document)?, "hi");
    assert_eq!(
        document
            .input(Input::Copy, at(5, 0), 20)?
            .clipboard
            .as_deref(),
        Some("hi")
    );

    let saved = document.save(None)?;
    assert_eq!(saved.dirty, Some(false));
    assert_eq!(std::fs::read_to_string(&path)?, "5,0,hi\n");

    document.input(Input::Undo, at(0, 0), 20)?;
    assert_eq!(cell(&document)?, "r5c0");
    Ok(())
}

#[test]
fn documents_share_one_process_that_ends_with_the_last_one() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let editors = editors(&registry)?;
    let (first, _) = editors.open("grid", "/tmp/a.grid")?;
    let (second, _) = editors.open("grid", "/tmp/b.grid")?;
    assert_eq!(registry.running(), 1);
    first.input(Input::Text { text: "a".into() }, at(0, 0), 20)?;
    let other = second.rows(0, 1)?;
    assert_eq!(
        other
            .rows
            .first()
            .and_then(|row| row.cells.first())
            .map(|cell| cell.text.as_str()),
        Some("r0c0"),
        "documents are separate"
    );
    drop(first);
    assert_eq!(registry.running(), 1);
    drop(second);
    assert_eq!(registry.running(), 0);
    Ok(())
}

#[test]
fn retry_after_crash_is_explicit_and_preserves_a_restarted_sibling() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let editors = editors(&registry)?;
    let (a, _) = editors.open("grid", "a.grid")?;
    let (b, _) = editors.open("grid", "b.grid")?;
    let (first, second) = (a.watch_end(), b.watch_end());
    assert!(!first.is_closed() && !second.is_closed());
    assert!(editors.open("grid", "crash.grid").is_err());
    assert!(!a.is_running() && !b.is_running());
    assert!(first.is_closed() && second.is_closed());
    assert!(matches!(
        editors.open("grid", "new.grid"),
        Err(ExtensionError::Stopped)
    ));
    let (a, _) = editors.reopen("grid", "a.grid", None)?;
    let (b, _) = editors.reopen("grid", "b.grid", None)?;
    assert!(a.is_running() && b.is_running());
    assert_eq!(registry.running(), 1);
    let (first, second) = (a.watch_end(), b.watch_end());
    drop(a);
    assert!(first.is_closed() && !second.is_closed());
    registry.stop_extension("test.grid");
    assert!(second.is_closed());
    Ok(())
}

#[test]
fn invalid_layouts_and_unknown_editors_are_refused() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let editors = editors(&registry)?;
    assert!(matches!(
        editors.open("broken", "/tmp/x.grid"),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(editors.open("missing", "/tmp/x.grid").is_err());
    Ok(())
}

#[test]
fn canvas_tiles_travel_through_a_host_file() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let editors = editors(&registry)?;
    let (document, layout) = editors.open("canvas", "/tmp/picture.ppm")?;
    assert!(document.is_canvas());
    assert_eq!(
        layout.canvas.map(|canvas| (canvas.width, canvas.height)),
        Some((300, 200))
    );
    let request = |page| TileRequest {
        page,
        scale: 2.0,
        x: 512,
        y: 0,
        width: 88,
        height: 400,
    };
    let tile = document.tile(request(5))?;
    assert_eq!((tile.width, tile.height), (88, 400));
    assert_eq!(tile.bgra.len(), 88 * 400 * 4);
    assert_eq!(tile.bgra.get(..4), Some(&[3, 2, 5, 255][..]), "BGRA order");
    assert!(matches!(
        document.tile(request(8)),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(matches!(
        document.tile(request(9)),
        Err(ExtensionError::InvalidResponse)
    ));
    let too_wide = TileRequest {
        width: 2048,
        ..request(0)
    };
    assert!(document.tile(too_wide).is_err());
    // A grid document draws no tiles, and a canvas editor must answer with a canvas.
    let (grid, _) = editors.open("grid", "/tmp/x.grid")?;
    assert!(grid.tile(request(0)).is_err());
    assert!(matches!(
        editors.open("grid-as-canvas", "/tmp/x.grid"),
        Err(ExtensionError::InvalidResponse)
    ));
    Ok(())
}
