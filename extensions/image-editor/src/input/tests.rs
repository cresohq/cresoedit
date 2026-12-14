use std::collections::BTreeMap;

use creso_extension_api::editors::{
    Changed, Modifiers, Overlay, RestoreParams, RestoreStep, Selection,
};
use serde_json::Value;

use super::*;
use crate::annotation::AnnotationColor;
use crate::doc::tests::sample;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn params(input: Input) -> InputParams {
    InputParams {
        input,
        selection: Selection::default(),
        visible_rows: 0,
        view_page: None,
        clipboard_path: None,
    }
}

fn command(doc: &mut ImageDoc, id: &str) -> Outcome {
    doc.input(params(Input::Command { id: id.into() }))
}

fn pointer(doc: &mut ImageDoc, action: PointerAction, x: f32, y: f32) -> Effect {
    doc.input(params(Input::Pointer {
        action,
        point: CanvasPoint { page: 0, x, y },
        count: 1,
        modifiers: Modifiers::default(),
    }))
    .effect
}

fn key(doc: &mut ImageDoc, name: &str) -> Effect {
    doc.input(params(Input::Key {
        key: name.into(),
        modifiers: Modifiers::default(),
    }))
    .effect
}

fn overlays(effect: &Effect) -> Option<&Vec<Overlay>> {
    effect.canvas.as_ref()?.overlays.as_ref()
}

/// Only overlays changed: no tile is requested again and the size stays that of `doc`.
fn overlay_only(effect: &Effect, doc: &ImageDoc) -> bool {
    let size = doc.size();
    let canvas = creso_extension_api::editors::Canvas::single(size.width, size.height);
    effect.changed == Changed::Nothing
        && effect
            .canvas
            .as_ref()
            .is_some_and(|canvas| canvas.redraw.is_empty())
        && effect
            .layout
            .as_ref()
            .is_none_or(|layout| layout.canvas.as_ref() == Some(&canvas))
}

fn open(dir: &std::path::Path) -> Result<ImageDoc, Box<dyn std::error::Error>> {
    let mut doc = ImageDoc::open(&sample(dir, "a.png")?)?;
    doc.recovery = true;
    Ok(doc)
}

#[test]
fn cropping_drags_overlays_and_enter_applies() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut doc = open(dir.path())?;
    let entered = command(&mut doc, "crop").effect;
    assert!(overlay_only(&entered, &doc));
    assert_eq!(overlays(&entered).map(Vec::len), Some(10));
    // Drag the bottom-right corner inwards: only the overlays follow.
    assert_eq!(
        pointer(&mut doc, PointerAction::Down, 40.0, 20.0),
        Effect::default()
    );
    let dragged = pointer(&mut doc, PointerAction::Drag, 30.0, 15.0);
    assert!(overlay_only(&dragged, &doc));
    assert!(dragged.recovery.is_none());
    pointer(&mut doc, PointerAction::Up, 30.0, 15.0);
    assert!(doc.status().contains("Crop to 30 × 15 px"));
    let applied = key(&mut doc, "enter");
    assert_eq!(applied.changed, Changed::All);
    let layout = applied.layout.ok_or("layout")?;
    assert_eq!(
        layout.canvas,
        Some(creso_extension_api::editors::Canvas::single(30, 15))
    );
    assert!(layout.dirty);
    assert!(matches!(
        applied.recovery,
        Some(RecoveryAction::Record { .. })
    ));
    assert_eq!(doc.mode, Mode::View);
    // Escape leaves crop mode without an edit.
    command(&mut doc, "crop");
    let escaped = key(&mut doc, "escape");
    assert!(overlay_only(&escaped, &doc));
    assert_eq!(doc.mode, Mode::View);
    assert_eq!(doc.history.applied().len(), 1);
    Ok(())
}

#[test]
fn drawing_follows_the_pointer_with_overlays_and_redraws_only_its_box() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut doc = open(dir.path())?;
    command(&mut doc, "annotate");
    command(&mut doc, "rectangle");
    pointer(&mut doc, PointerAction::Down, 5.0, 5.0);
    let drag = pointer(&mut doc, PointerAction::Drag, 15.0, 12.0);
    assert!(overlay_only(&drag, &doc));
    assert_eq!(overlays(&drag).map(Vec::len), Some(4));
    let done = pointer(&mut doc, PointerAction::Up, 15.0, 12.0);
    assert_eq!(done.changed, Changed::Nothing);
    assert!(done.layout.is_none(), "the size and toolbar stay");
    let canvas = done.canvas.ok_or("canvas")?;
    let [region] = canvas.redraw.as_slice() else {
        return Err("expected one redraw region".into());
    };
    assert!(region.x < 5.0 && region.y < 5.0 && region.x + region.width > 15.0);
    assert_eq!(canvas.overlays, Some(Vec::new()));
    assert_eq!(done.dirty, Some(true));
    assert!(matches!(doc.mode, Mode::Annotate { draft: None }));
    // A click without a drag draws nothing.
    pointer(&mut doc, PointerAction::Down, 8.0, 8.0);
    pointer(&mut doc, PointerAction::Up, 8.0, 8.0);
    assert_eq!(doc.history.applied().len(), 1);
    Ok(())
}

#[test]
fn resize_and_color_ask_through_dialogs_answered_as_input() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut doc = open(dir.path())?;
    let asked = command(&mut doc, "resize");
    assert!(matches!(asked.dialog, Some(Dialog::Input(_))));
    let values: BTreeMap<String, Value> = [("scale".to_owned(), Value::from(50))].into();
    let resized = doc
        .input(params(Input::Answer {
            answer: Answer {
                token: dialogs::RESIZE.into(),
                response: Response::Submitted { values },
            },
        }))
        .effect;
    assert_eq!(resized.changed, Changed::All);
    assert_eq!(doc.size().width, 20);
    assert!(resized.recovery.is_some());

    command(&mut doc, "annotate");
    assert!(matches!(
        command(&mut doc, "color").dialog,
        Some(Dialog::Pick(_))
    ));
    let picked = doc
        .input(params(Input::Answer {
            answer: Answer {
                token: dialogs::COLOR.into(),
                response: Response::Picked {
                    ids: vec!["blue".into()],
                },
            },
        }))
        .effect;
    assert_eq!(doc.color, AnnotationColor::Blue);
    assert!(picked.layout.is_some_and(|layout| {
        layout
            .toolbar
            .iter()
            .any(|tool| tool.label == "Color: Blue")
    }));
    let cancelled = doc.input(params(Input::Answer {
        answer: Answer {
            token: dialogs::RESIZE.into(),
            response: Response::Cancelled,
        },
    }));
    assert_eq!(cancelled.effect, Effect::default());
    Ok(())
}

/// Every recorded input with its context, as the host's journal keeps them.
fn journal(doc: &mut ImageDoc, inputs: Vec<Input>) -> Vec<RestoreStep> {
    inputs
        .into_iter()
        .filter_map(|input| {
            let params = params(input);
            match doc.input(params.clone()).effect.recovery {
                Some(RecoveryAction::Record { context }) => {
                    Some(RestoreStep::Edit { params, context })
                }
                _ => None,
            }
        })
        .collect()
}

#[test]
fn recorded_edits_restore_the_same_unsaved_image() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut doc = open(dir.path())?;
    let pointer_input = |action, x, y| Input::Pointer {
        action,
        point: CanvasPoint { page: 0, x, y },
        count: 1,
        modifiers: Modifiers::default(),
    };
    let steps = journal(
        &mut doc,
        vec![
            Input::Command {
                id: "rotate-left".into(),
            },
            Input::Command {
                id: "annotate".into(),
            },
            pointer_input(PointerAction::Down, 2.0, 2.0),
            pointer_input(PointerAction::Drag, 10.0, 30.0),
            pointer_input(PointerAction::Up, 12.0, 30.0),
            Input::Command {
                id: "flip-vertical".into(),
            },
            Input::Undo,
            Input::Redo,
            Input::Undo,
        ],
    );
    // Rotate, the shape, flip, undo, redo, undo: navigation and drags are not recorded.
    assert_eq!(steps.len(), 6);
    let mut restored = open(dir.path())?;
    restored.restore(RestoreParams { steps })?;
    assert_eq!(restored.current().to_rgba8(), doc.current().to_rgba8());
    assert!(restored.layout().dirty);
    assert_eq!(restored.history.applied(), doc.history.applied());
    // Redo works after a restore, too.
    assert!(restored.redo()?);
    // An edit the format does not know is rejected.
    let unknown = RestoreStep::Edit {
        params: params(Input::Command { id: "x".into() }),
        context: serde_json::json!({"type": "sharpen"}),
    };
    assert!(
        open(dir.path())?
            .restore(RestoreParams {
                steps: vec![unknown]
            })
            .is_err()
    );
    Ok(())
}
