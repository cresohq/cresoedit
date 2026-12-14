//! The actual binary behind CresoEdit's editor runtime: tiles, edits, dialogs answered as
//! input, saving, and unsaved edits that survive a restart of the extension (#387).
use std::{fs, sync::Arc};

use creso_extension_api::dialog::{Answer, Response};
use creso_extensions::{
    editors::{
        CanvasPoint, Changed, EditorContribution, Effect, ExtensionEditors, Input, Modifiers,
        OpenDocument, PointerAction, Selection, Surface, TileRequest,
    },
    session::{SessionProgram, SessionRegistry},
};
use image::{Rgb, RgbImage};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ID: &str = "creso.image-editor";

fn editors(registry: &Arc<SessionRegistry>) -> std::io::Result<ExtensionEditors> {
    Ok(ExtensionEditors::new(
        4,
        ID,
        SessionProgram::from_binary(fs::read(env!("CARGO_BIN_EXE_creso-image-editor"))?),
        &[EditorContribution {
            id: "image".into(),
            title: "Image Editor".into(),
            extensions: vec!["png".into(), "jpg".into(), "jpeg".into()],
            text_buffer: false,
            binary: false,
            default: false,
            surface: Surface::Canvas,
        }],
        Arc::clone(registry),
    )
    .with_recovery(true))
}

fn input(
    doc: &OpenDocument,
    input: Input,
) -> Result<creso_extensions::editors::Effect, Box<dyn std::error::Error>> {
    Ok(doc.input(input, Selection::default(), 0)?)
}

fn command(id: &str) -> Input {
    Input::Command { id: id.into() }
}

fn pointer(action: PointerAction, x: f32, y: f32) -> Input {
    Input::Pointer {
        action,
        point: CanvasPoint { page: 0, x, y },
        count: 1,
        modifiers: Modifiers::default(),
    }
}

/// A 64 × 32 white PNG.
fn white(path: &std::path::Path) -> TestResult {
    RgbImage::from_pixel(64, 32, Rgb([255, 255, 255])).save(path)?;
    Ok(())
}

#[test]
fn edits_draw_tiles_and_survive_a_restart() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("photo.png");
    white(&path)?;
    let path = path.to_str().ok_or("path")?;
    let registry = Arc::default();
    let editors = editors(&registry)?;
    let (doc, layout) = editors.open("image", path)?;
    let canvas = layout.canvas.ok_or("canvas")?;
    assert_eq!((canvas.width, canvas.height), (64, 32));
    assert_ne!(layout.toolbar, []);
    let recovery = doc.recovery().ok_or("recovery")?;

    // A red rectangle drawn on the white image shows in the next tile.
    input(&doc, command("annotate"))?;
    input(&doc, command("rectangle"))?;
    input(&doc, pointer(PointerAction::Down, 4.0, 4.0))?;
    let drag = input(&doc, pointer(PointerAction::Drag, 30.0, 20.0))?;
    assert_eq!(drag.changed, Changed::Nothing);
    assert!(drag.canvas.is_some_and(|canvas| canvas.redraw.is_empty()));
    let done = input(&doc, pointer(PointerAction::Up, 30.0, 20.0))?;
    assert_eq!(done.dirty, Some(true));
    let tile = doc.tile(TileRequest {
        page: 0,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 64,
        height: 32,
    })?;
    let at = |x: usize, y: usize| tile.bgra.get((y * 64 + x) * 4..(y * 64 + x) * 4 + 4);
    assert_eq!(at(60, 30), Some(&[255, 255, 255, 255][..]));
    let [blue, green, red, _] = at(17, 4).ok_or("pixel")?.try_into()?;
    assert!(
        red > 200 && green < 120 && blue < 120,
        "red stroke: {red} {green} {blue}"
    );

    // Resize & Compress answers through the form as input on the document.
    let asked = input(&doc, command("resize"))?;
    assert_eq!(asked, Effect::default());
    let resized = input(
        &doc,
        Input::Answer {
            answer: Answer {
                token: "resize".into(),
                response: Response::Submitted {
                    values: [("scale".to_owned(), serde_json::Value::from(50))].into(),
                },
            },
        },
    )?;
    let canvas = resized
        .layout
        .and_then(|layout| layout.canvas)
        .ok_or("canvas")?;
    assert_eq!((canvas.width, canvas.height), (32, 16));

    // Updating or refreshing the extension stops it; the edits come back.
    registry.stop_extension(ID);
    assert!(!doc.is_running());
    let (doc, layout) = editors.reopen("image", path, Some(&recovery))?;
    assert!(layout.dirty);
    let canvas = layout.canvas.ok_or("canvas")?;
    assert_eq!((canvas.width, canvas.height), (32, 16));
    doc.save(None)?;
    let saved = image::open(path)?;
    assert_eq!((saved.width(), saved.height()), (32, 16));
    Ok(())
}

#[test]
fn crop_rotate_and_save_as_keep_the_original() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("photo.png");
    white(&path)?;
    let registry = Arc::default();
    let editors = editors(&registry)?.with_recovery(false);
    let (doc, _) = editors.open("image", path.to_str().ok_or("path")?)?;
    input(&doc, command("crop"))?;
    input(&doc, pointer(PointerAction::Down, 64.0, 32.0))?;
    input(&doc, pointer(PointerAction::Up, 40.0, 20.0))?;
    let cropped = input(&doc, command("apply-crop"))?;
    assert!(
        cropped.recovery.is_none(),
        "nothing is recorded without recovery"
    );
    input(&doc, command("rotate-right"))?;
    let copy = dir.path().join("photo-edited.png");
    doc.save(Some(copy.to_str().ok_or("path")?))?;
    let saved = image::open(&copy)?;
    assert_eq!((saved.width(), saved.height()), (20, 40));
    let original = image::open(&path)?;
    assert_eq!((original.width(), original.height()), (64, 32));
    Ok(())
}
