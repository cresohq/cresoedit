use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, IMAGE_EDITOR, Incompatibility};
use crate::editors::Surface;

/// The current package: a session extension with a canvas editor for PNG and JPEG files.
const MANIFEST: &str = include_str!("../../../../extensions/image-editor/extension.toml");
/// Version 1.0.0 ran one request per edit and relied on image editing built into the editor.
pub(super) const RETIRED: &str = r#"id = "creso.image-editor"
name = "Image Editor"
description = "Crop, annotate, resize, and compress PNG or JPEG images."
version = "1.0.0"
api_version = 3
kind = "image-tool"
platform = "macos-aarch64"
image_formats = ["png", "jpeg"]

[[commands]]
id = "crop"
label = "Crop"

[[commands]]
id = "resize"
label = "Resize & Compress"
image_mode = "resize"

[[commands]]
id = "annotate"
label = "Annotate"
image_annotations = true
"#;

#[test]
fn the_image_editor_is_a_regular_extension_with_a_canvas_editor() -> Result<(), AddonError> {
    let text = MANIFEST.replace("macos-aarch64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, IMAGE_EDITOR);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert_eq!(manifest.version.major, 2);
    assert!(manifest.compatible());
    let [editor] = manifest.editors.as_slice() else {
        return Err(AddonError::Invalid("expected one editor"));
    };
    assert_eq!(editor.surface, Surface::Canvas);
    // The built-in viewer keeps opening images; the editor is offered under Open With.
    assert!(!editor.default && !editor.binary && !editor.text_buffer);
    for name in ["photo.png", "photo.JPG", "photo.jpeg"] {
        assert!(editor.matches(name), "{name}");
    }
    assert!(!editor.matches("drawing.svg"));
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(
        package.activate(None)?,
        AddonRuntime::Extension(_)
    ));
    Ok(())
}

#[test]
fn image_tool_packages_are_retired() -> Result<(), AddonError> {
    let text = RETIRED.replace("macos-aarch64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.kind, AddonKind::ImageTool);
    assert_eq!(manifest.incompatibility(), Some(Incompatibility::Retired));
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(
        package.check_compatibility(),
        Err(AddonError::Retired)
    ));
    assert!(matches!(package.activate(None), Err(AddonError::Retired)));
    // Older API versions of the kind are retired as well, not reported as incompatible.
    let older = parse_manifest(&text.replace("api_version = 3", "api_version = 1"))?;
    assert_eq!(older.incompatibility(), Some(Incompatibility::Retired));

    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    assert!(matches!(
        store.install_archive(&archive(&text, Some(("plugin", b"\x7fELF")))?, None, true),
        Err(AddonError::Retired)
    ));
    Ok(())
}
