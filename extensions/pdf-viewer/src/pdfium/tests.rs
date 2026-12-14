//! PDFium fixture tests: opening, renders and tiles, the text layer, search, saving, and the
//! editor end to end on a real file.

use std::error::Error;
use std::path::Path;

use creso_extension_api::editors::{
    CanvasPoint, Input, InputParams, Modifiers, PointerAction, Selection, TileParams,
};
use pdfium_render::prelude::Pdfium;

use super::PdfiumEngine;
use crate::editor::PdfEditor;
use crate::model::{Markup, Rotation, SavePage, TextChar};
use crate::pdf::{Clip, Engine};

mod colors;

type TestResult = Result<(), Box<dyn Error>>;
type Check = fn(PdfiumEngine, &Path) -> TestResult;

/// PDFium binds once per process, so one test runs every PDFium check in turn.
#[test]
fn pdfium_fixture_suite() -> TestResult {
    let pdfium: &'static Pdfium = Box::leak(Box::new(super::binding::bind()?));
    let engine = PdfiumEngine::new(pdfium);
    // Embedded rather than read from the source tree: a test binary reused from another
    // checkout sharing `target/` would point at that checkout's (possibly deleted) folder.
    let dir = tempfile::tempdir()?;
    let fixture = dir.path().join("sample.pdf");
    std::fs::write(&fixture, include_bytes!("../../tests/fixtures/sample.pdf"))?;
    let checks: [(&str, Check); 7] = [
        ("open", opens_pages_in_displayed_orientation),
        ("render", renders_opaque_tiles_with_rotation),
        ("colors", colors::renders_rgba_channels_in_order),
        ("text", text_boxes_use_the_displayed_crop_box_space),
        ("search", search_hits_index_the_text_chars),
        ("save", saves_reordered_rotated_pages_with_highlights),
        ("editor", editor_saves_over_the_open_file),
    ];
    for (name, check) in checks {
        check(engine, &fixture).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

fn first_rect(chars: &[TextChar], c: char) -> Result<[f32; 4], Box<dyn Error>> {
    chars
        .iter()
        .find(|entry| entry.c == c)
        .and_then(|entry| entry.rect)
        .ok_or_else(|| format!("no box for {c}").into())
}

fn opens_pages_in_displayed_orientation(engine: PdfiumEngine, fixture: &Path) -> TestResult {
    let document = engine.open(fixture)?;
    let sizes: Vec<_> = document
        .pages()
        .iter()
        .map(|page| (page.width, page.height))
        .collect();
    assert_eq!(sizes, [(200.0, 100.0), (100.0, 200.0), (200.0, 100.0)]);
    let dir = tempfile::tempdir()?;
    let broken = dir.path().join("broken.pdf");
    std::fs::write(&broken, b"not a pdf")?;
    assert_eq!(
        engine.open(&broken).err().as_deref(),
        Some("This file is not a valid PDF")
    );
    assert!(engine.open(&dir.path().join("missing.pdf")).is_err());
    Ok(())
}

pub(super) fn clip(full: (u32, u32), x: u32, y: u32, width: u32, height: u32) -> Clip {
    Clip {
        full,
        x,
        y,
        width,
        height,
    }
}

fn renders_opaque_tiles_with_rotation(engine: PdfiumEngine, fixture: &Path) -> TestResult {
    let document = engine.open(fixture)?;
    let pixels = document.render(0, Rotation::None, clip((400, 200), 0, 0, 400, 200))?;
    assert_eq!(pixels.len(), 400 * 200 * 4);
    assert!(pixels.iter().skip(3).step_by(4).all(|alpha| *alpha == 255));
    assert!(pixels.iter().any(|byte| *byte < 128), "text is drawn");
    let turned = document.render(0, Rotation::Clockwise, clip((100, 200), 0, 0, 100, 200))?;
    assert_eq!(turned.len(), 100 * 200 * 4);
    let tile = document.render(0, Rotation::None, clip((400, 200), 100, 50, 64, 32))?;
    assert_eq!(tile.len(), 64 * 32 * 4);
    assert!(
        document
            .render(0, Rotation::None, clip((400, 200), 390, 0, 64, 32))
            .is_err()
    );
    assert!(
        document
            .render(7, Rotation::None, clip((1, 1), 0, 0, 1, 1))
            .is_err()
    );
    Ok(())
}

fn text_boxes_use_the_displayed_crop_box_space(engine: PdfiumEngine, fixture: &Path) -> TestResult {
    let document = engine.open(fixture)?;
    let first = document.text(0)?;
    let joined: String = first.iter().map(|entry| entry.c).collect();
    assert!(joined.starts_with("Hello PDF world"), "{joined:?}");
    assert!(joined.contains("Second line hello"), "{joined:?}");
    // Baseline at y = 70 on a 100 pt high page is 30 pt from the top.
    let h = first_rect(&first, 'H')?;
    assert!(
        (9.0..12.0).contains(&h[0]) && (25.0..36.0).contains(&h[3]),
        "{h:?}"
    );
    // /Rotate 90: user (10, 70) is displayed at (70, 10).
    let rotated = first_rect(&document.text(1)?, 'R')?;
    assert!((8.0..12.0).contains(&rotated[1]), "{rotated:?}");
    assert!((55.0..75.0).contains(&rotated[0]), "{rotated:?}");
    // CropBox [50 50 250 150]: user (60, 120) is displayed at (10, 30).
    let cropped = first_rect(&document.text(2)?, 'C')?;
    assert!((9.0..12.0).contains(&cropped[0]) && (25.0..36.0).contains(&cropped[3]));
    Ok(())
}

fn search_hits_index_the_text_chars(engine: PdfiumEngine, fixture: &Path) -> TestResult {
    let document = engine.open(fixture)?;
    let chars = document.text(0)?;
    let hits = crate::search::find(&chars, 0, "hello", false);
    assert_eq!(hits.len(), 2);
    for hit in &hits {
        let found: String = chars
            .iter()
            .skip(hit.start as usize)
            .take(hit.len as usize)
            .map(|entry| entry.c.to_ascii_lowercase())
            .collect();
        assert_eq!(found, "hello");
    }
    assert_eq!(crate::search::find(&chars, 0, "Hello", true).len(), 1);
    Ok(())
}

fn saves_reordered_rotated_pages_with_highlights(
    engine: PdfiumEngine,
    fixture: &Path,
) -> TestResult {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("out.pdf");
    let kept = dir.path().join("kept.pdf");
    let document = engine.open(fixture)?;
    let highlight = Markup {
        page: 0,
        quads: vec![[10.0, 18.0, 90.0, 32.0], [10.0, 38.0, 60.0, 52.0]],
        color: [255, 215, 54],
    };
    let page = |source, rotation| SavePage { source, rotation };
    document.save(
        &output,
        &[page(2, Rotation::None), page(0, Rotation::Clockwise)],
        std::slice::from_ref(&highlight),
    )?;
    document.save(
        &kept,
        &[page(0, Rotation::None), page(1, Rotation::Half)],
        &[highlight],
    )?;
    let saved = engine.open(&output)?;
    let sizes: Vec<_> = saved.pages().iter().map(|p| (p.width, p.height)).collect();
    assert_eq!(sizes, [(200.0, 100.0), (100.0, 200.0)]);
    let kept = engine.open(&kept)?;
    let sizes: Vec<_> = kept.pages().iter().map(|p| (p.width, p.height)).collect();
    // Page 2 (/Rotate 90) turned 180° more is still portrait.
    assert_eq!(sizes, [(200.0, 100.0), (100.0, 200.0)]);
    Ok(())
}

fn input(input: Input) -> InputParams {
    InputParams {
        input,
        selection: Selection::default(),
        visible_rows: 0,
        view_page: Some(0),
        clipboard_path: None,
    }
}

fn editor_saves_over_the_open_file(engine: PdfiumEngine, fixture: &Path) -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("doc.pdf");
    std::fs::copy(fixture, &path)?;
    let mut editor = PdfEditor::open(&engine, &path, false)?;
    // Double-click "Hello" (x ≈ 10..40, y ≈ 25..35), highlight it, delete page 3, save.
    editor.input(input(Input::Pointer {
        action: PointerAction::Down,
        point: CanvasPoint {
            page: 0,
            x: 15.0,
            y: 30.0,
        },
        count: 2,
        modifiers: Modifiers::default(),
    }));
    let copied = editor.input(input(Input::Copy));
    assert_eq!(copied.clipboard.as_deref(), Some("Hello"));
    editor.input(input(Input::Command {
        id: "highlight".into(),
    }));
    let tile = editor.tile(&TileParams {
        page: 0,
        scale: 2.0,
        x: 0,
        y: 0,
        width: 256,
        height: 128,
        path: String::new(),
    })?;
    assert_eq!(tile.1.len(), 256 * 128 * 4);
    editor.input(InputParams {
        view_page: Some(2),
        ..input(Input::Command {
            id: "delete-pages".into(),
        })
    });
    editor.save(None)?;
    // The document still reads from its copy; a second save writes the same pages.
    editor.save(None)?;
    let saved = engine.open(&path)?;
    assert_eq!(saved.pages().len(), 2);
    Ok(())
}
