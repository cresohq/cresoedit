use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, TABLES};

/// The current package: a session extension with editors for shared buffers and workbooks.
const MANIFEST: &str = include_str!("../../../../extensions/tables/extension.toml");

#[test]
fn tables_contributes_two_regular_editors() -> Result<(), AddonError> {
    let text = MANIFEST.replace("linux-x86_64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, TABLES);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    let [table, book] = manifest.editors.as_slice() else {
        return Err(AddonError::Invalid("expected two editors"));
    };
    assert!(table.text_buffer && table.default && !table.binary);
    assert!(!book.text_buffer && book.default && !book.binary);
    assert_eq!(table.extensions, ["csv", "tsv", "tab"]);
    assert_eq!(book.extensions, ["xlsx", "xlsm", "xls"]);
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(
        package.activate(None)?,
        AddonRuntime::Extension(_)
    ));
    // Without its executable, the package is rejected.
    assert!(Package::read(&archive(&text, None)?).is_err());
    Ok(())
}
