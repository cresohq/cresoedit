use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, HEX_EDITOR};

/// The current package: a session extension with a custom editor for binary files.
const MANIFEST: &str = include_str!("../../../../extensions/hex-editor/extension.toml");

#[test]
fn the_hex_editor_is_a_regular_extension_with_a_binary_editor() -> Result<(), AddonError> {
    let text = MANIFEST.replace("linux-x86_64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, HEX_EDITOR);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    let [editor] = manifest.editors.as_slice() else {
        return Err(AddonError::Invalid("expected one editor"));
    };
    assert!(editor.binary && editor.extensions.is_empty());
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(
        package.activate(None)?,
        AddonRuntime::Extension(_)
    ));
    // Without its executable, the package is rejected.
    assert!(Package::read(&archive(&text, None)?).is_err());
    Ok(())
}
