//! Extensions with a canvas editor live in `canvas_extensions`, which CresoEdit 3.0 ignores.

use serde_json::{Value, json};

use super::super::AddonError;
use super::{check, reasons};
use crate::addons::Incompatibility;

const MAC: &str = "macos-aarch64";

/// PDF Viewer 1.0.1: the retired kind that drove the PDF tab built into CresoEdit.
fn retired_viewer() -> Value {
    json!({
        "manifest": {
            "id": "creso.pdf-viewer",
            "name": "PDF Viewer",
            "description": "",
            "version": "1.0.1",
            "api_version": 1,
            "kind": "paged-document",
            "platform": MAC,
            "document_formats": ["pdf"]
        },
        "sha256": "ab".repeat(32)
    })
}

/// PDF Viewer 2.0.0: a regular extension with a canvas editor for PDFs.
fn canvas_viewer(surface: &str) -> Value {
    json!({
        "manifest": {
            "id": "creso.pdf-viewer",
            "name": "PDF Viewer",
            "description": "",
            "version": "2.0.0",
            "api_version": 1,
            "kind": "extension",
            "platform": MAC,
            "editors": [{
                "id": "pdf",
                "title": "PDF Viewer",
                "extensions": ["pdf"],
                "surface": surface
            }]
        },
        "sha256": "cd".repeat(32)
    })
}

#[test]
fn canvas_editors_come_from_their_own_list_next_to_the_retired_viewer() -> Result<(), AddonError> {
    let verified = check(
        &json!({
            "schema": 1,
            "releases": [],
            "paged_documents": [retired_viewer()],
            "canvas_extensions": [canvas_viewer("canvas")]
        }),
        MAC,
    )?;
    // Compatibility is judged on this machine, so only the kind decides it here.
    assert!(verified.rejected.is_empty(), "{:?}", reasons(&verified));
    let [newest, old] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid("expected both PDF Viewer releases"));
    };
    assert_eq!(newest.manifest.version.to_string(), "2.0.0");
    assert_ne!(
        newest.manifest.incompatibility(),
        Some(Incompatibility::Retired)
    );
    assert_eq!(
        old.manifest.incompatibility(),
        Some(Incompatibility::Retired)
    );
    Ok(())
}

#[test]
fn extensions_in_the_wrong_canvas_list_are_rejected() -> Result<(), AddonError> {
    // CresoEdit 3.0 reads `extensions` and would install an editor it cannot draw.
    let canvas_outside = check(
        &json!({"schema": 1, "releases": [], "extensions": [canvas_viewer("canvas")]}),
        MAC,
    )?;
    // A grid editor in the canvas list would be hidden from CresoEdit 3.0 for no reason.
    let grid_inside = check(
        &json!({"schema": 1, "releases": [], "canvas_extensions": [canvas_viewer("grid")]}),
        MAC,
    )?;
    for verified in [canvas_outside, grid_inside] {
        assert!(verified.releases.is_empty());
        assert_eq!(
            reasons(&verified),
            ["Invalid add-on: extension in the wrong catalog list"]
        );
    }
    // Only extensions have editors; other kinds stay out of the list.
    let retired_inside = check(
        &json!({"schema": 1, "releases": [], "canvas_extensions": [retired_viewer()]}),
        MAC,
    )?;
    assert_eq!(
        reasons(&retired_inside),
        ["Invalid add-on: invalid release kind in catalog"]
    );
    Ok(())
}

#[test]
fn credential_extensions_with_a_canvas_editor_stay_in_the_credential_list() -> Result<(), AddonError>
{
    let mut entry = canvas_viewer("canvas");
    if let Some(manifest) = entry.get_mut("manifest").and_then(Value::as_object_mut) {
        manifest.insert("credential_help".into(), json!("Paste the token."));
        manifest.insert("document_search".into(), json!("Search notes"));
    }
    let canvas = check(
        &json!({"schema": 1, "releases": [], "canvas_extensions": [&entry]}),
        MAC,
    )?;
    assert_eq!(
        reasons(&canvas),
        ["Invalid add-on: extension in the wrong catalog list"]
    );
    let credential = check(
        &json!({"schema": 1, "releases": [], "credential_extensions": [&entry]}),
        MAC,
    )?;
    assert!(credential.rejected.is_empty(), "{:?}", reasons(&credential));
    assert_eq!(credential.releases.len(), 1);
    Ok(())
}
