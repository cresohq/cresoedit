use std::error::Error;
use std::path::Path;

use creso_extensions::addons::AddonManifest;

use super::{EditFate, EditStatus, fate, file_name, question_detail, tool_unchanged};

fn manifest(id: &str, version: &str) -> Result<AddonManifest, Box<dyn Error>> {
    Ok(serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "Markup",
        "description": "Draws on images",
        "version": version,
        "api_version": 3,
        "kind": "image-tool",
        "image_formats": ["png"],
        "commands": [{ "id": "annotate", "label": "Annotate", "image_annotations": true }],
    }))?)
}

const PENDING: EditStatus = EditStatus {
    pending: true,
    exporting: false,
    kept: false,
};

#[test]
fn unrelated_inventory_change_keeps_the_tool() -> Result<(), Box<dyn Error>> {
    let used = manifest("creso.markup", "1.0.0")?;
    let reloaded = manifest("creso.markup", "1.0.0")?;
    let other = manifest("creso.resize", "2.0.0")?;
    assert!(tool_unchanged(&used, [&other, &reloaded]));
    Ok(())
}

#[test]
fn updated_disabled_or_removed_tool_counts_as_changed() -> Result<(), Box<dyn Error>> {
    let used = manifest("creso.markup", "1.0.0")?;
    let updated = manifest("creso.markup", "1.1.0")?;
    let other = manifest("creso.resize", "1.0.0")?;
    assert!(!tool_unchanged(&used, [&updated]));
    assert!(!tool_unchanged(&used, [&other]));
    assert!(!tool_unchanged(&used, []));
    Ok(())
}

/// Regression for #387: a refresh with unchanged tools dropped every pending mark.
#[test]
fn pending_marks_survive_when_the_tool_is_unchanged() {
    assert_eq!(fate(true, PENDING), EditFate::Keep);
}

#[test]
fn changed_tool_asks_before_discarding_pending_work() {
    assert_eq!(fate(false, PENDING), EditFate::Ask);
}

#[test]
fn changed_tool_without_pending_work_closes_silently() {
    let status = EditStatus {
        pending: false,
        ..PENDING
    };
    assert_eq!(fate(false, status), EditFate::Discard);
}

#[test]
fn kept_or_exporting_edits_are_not_asked_again() {
    let kept = EditStatus {
        kept: true,
        ..PENDING
    };
    let exporting = EditStatus {
        exporting: true,
        pending: false,
        ..PENDING
    };
    assert_eq!(fate(false, kept), EditFate::Keep);
    assert_eq!(fate(false, exporting), EditFate::Keep);
}

#[test]
fn question_names_each_tool_and_file_once() {
    let detail = question_detail(["Markup", "Markup", "Resize"], ["a.png", "b.png", "a.png"]);
    assert!(detail.starts_with("Markup, Resize changed or was removed."));
    assert!(detail.contains("Unsaved edits in a.png, b.png are lost"));
}

#[test]
fn file_name_falls_back_without_a_path() {
    assert_eq!(file_name(Some(Path::new("/tmp/shot.png"))), "shot.png");
    assert_eq!(file_name(None), "an image");
}
