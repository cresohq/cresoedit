//! Color theme packages live in `themes`, which older CresoEdit versions ignore.

use serde_json::{Value, json};

use super::super::AddonError;
use super::{check, reasons};

const MAC: &str = "macos-aarch64";

fn theme() -> Value {
    json!({
        "manifest": {
            "id": "acme.night-themes",
            "name": "Night Themes",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "theme",
            "themes": [{"file": "themes/night.json"}]
        },
        "sha256": "ab".repeat(32)
    })
}

#[test]
fn themes_come_from_their_own_list() -> Result<(), AddonError> {
    let verified = check(
        &json!({"schema": 1, "releases": [], "themes": [theme()]}),
        MAC,
    )?;
    let [release] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid("expected one theme release"));
    };
    assert!(release.manifest.compatible());
    assert!(verified.rejected.is_empty());
    Ok(())
}

#[test]
fn themes_in_another_list_are_rejected() -> Result<(), AddonError> {
    for list in ["releases", "extensions"] {
        let mut catalog = serde_json::Map::new();
        catalog.insert("schema".into(), json!(1));
        catalog.insert("releases".into(), json!([]));
        catalog.insert(list.into(), json!([theme()]));
        let catalog = Value::Object(catalog);
        let verified = check(&catalog, MAC)?;
        assert!(verified.releases.is_empty(), "{list}");
        assert_eq!(
            reasons(&verified),
            ["Invalid add-on: invalid release kind in catalog"],
            "{list}"
        );
    }
    Ok(())
}
