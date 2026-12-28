use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, GITHUB_STARS};

/// The current package: a session extension with a status view.
const MANIFEST: &str = include_str!("../../../../extensions/github-stars/extension.toml");

#[test]
fn github_stars_is_a_regular_extension_with_a_status_view() -> Result<(), AddonError> {
    let text = MANIFEST.replace("linux-x86_64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, GITHUB_STARS);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    assert!(manifest.environment.iter().any(|name| name == "HOME"));
    let [view] = manifest.views.as_slice() else {
        return Err(AddonError::Invalid("expected one view"));
    };
    assert_eq!(view.id, "stars");
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    let AddonRuntime::Extension(runtime) = package.activate(None)? else {
        return Err(AddonError::Invalid("expected an extension runtime"));
    };
    assert_eq!(runtime.views().len(), 1);
    // Without its executable, the package is rejected.
    assert!(Package::read(&archive(&text, None)?).is_err());
    Ok(())
}
