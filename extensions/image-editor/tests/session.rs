//! The actual binary behind the SDK's test host: tiles, edits, dialogs answered as
//! input, saving, and unsaved edits that survive a restart of the extension (#387).
use creso_extension_api::dialog::{Answer, Response};
use creso_extension_api::editors::{
    CanvasPoint, Changed, Effect, Input, Modifiers, PointerAction, Selection,
};
use creso_extension_api::testing::{TestDocument, TestEditors};
use image::{Rgb, RgbImage};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn editors() -> TestEditors {
    TestEditors::new(env!("CARGO_BIN_EXE_creso-image-editor")).with_canvas()
}

fn input(doc: &TestDocument, input: Input) -> Result<Effect, Box<dyn std::error::Error>> {
    Ok(doc.input(input, Selection::default(), 0)?)
}

fn command(id: &str) -> Input {
    Input::command(id)
}

fn pointer(action: PointerAction, x: f32, y: f32) -> Input {
    Input::pointer(
        action,
        CanvasPoint { page: 0, x, y },
        1,
        Modifiers::default(),
    )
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
    let editors = editors().with_recovery();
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
    let tile = doc.tile(0, 1.0, (0, 0), (64, 32))?;
    let at = |x: usize, y: usize| tile.bytes.get((y * 64 + x) * 4..(y * 64 + x) * 4 + 4);
    assert_eq!(at(60, 30), Some(&[255, 255, 255, 255][..]));
    let [red, green, blue, _] = at(17, 4).ok_or("pixel")?.try_into()?;
    assert!(
        red > 200 && green < 120 && blue < 120,
        "red stroke: {red} {green} {blue}"
    );

    // Resize & Compress answers through the form as input on the document.
    let asked = input(&doc, command("resize"))?;
    assert_eq!(asked, Effect::default());
    let resized = input(
        &doc,
        Input::answer(Answer::new(
            "resize",
            Response::submitted([("scale".to_owned(), serde_json::Value::from(50))].into()),
        )),
    )?;
    let canvas = resized
        .layout
        .and_then(|layout| layout.canvas)
        .ok_or("canvas")?;
    assert_eq!((canvas.width, canvas.height), (32, 16));

    // Updating or refreshing the extension stops it; the edits come back.
    editors.kill();
    assert!(!doc.session().is_running());
    let (doc, layout) = editors.reopen("image", path, &recovery)?;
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
    let editors = editors();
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
