use std::collections::{BTreeSet, HashMap};

use creso_extensions::addons::AddonManifest;

use super::{ExtensionOffer, build_checklist_from_offers, format_download_size};

fn host_platform() -> &'static str {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-aarch64"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "macos-x86_64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "linux-aarch64"
    } else {
        "linux-x86_64"
    }
}

fn manifest(
    id: &str,
    name: &str,
    description: &str,
    version: &str,
    kind: &str,
    platform: Option<&str>,
) -> serde_json::Result<AddonManifest> {
    let platform_field = platform.map_or_else(String::new, |p| format!(r#","platform":"{p}""#));
    serde_json::from_str(&format!(
        r#"{{"id":"{id}","name":"{name}","description":"{description}","version":"{version}","api_version":1,"kind":"{kind}"{platform_field}}}"#
    ))
}

fn sample_manifests(host: &str) -> serde_json::Result<Vec<(AddonManifest, Option<u64>)>> {
    Ok(vec![
        (
            manifest(
                "creso.tables",
                "Creso Tables",
                "Edit CSV and Excel tables.",
                "1.0.0",
                "extension",
                Some(host),
            )?,
            Some(1_000_000),
        ),
        (
            manifest(
                "creso.tables",
                "Creso Tables",
                "Edit CSV and Excel tables.",
                "1.2.0",
                "extension",
                Some(host),
            )?,
            Some(1_500_000),
        ),
        (
            manifest(
                "creso.hex-editor",
                "Hex Editor",
                "Inspect binary files.",
                "1.0.0",
                "extension",
                Some(host),
            )?,
            None,
        ),
        (
            manifest(
                "acme.cool-tool",
                "Community Tool",
                "Third-party tool.",
                "1.0.0",
                "extension",
                Some(host),
            )?,
            Some(500_000),
        ),
        (
            manifest(
                "creso.language-rust",
                "Rust",
                "Rust grammar.",
                "1.0.0",
                "language",
                None,
            )?,
            Some(200_000),
        ),
        (
            manifest(
                "creso.other-os",
                "Other OS",
                "Wrong platform.",
                "1.0.0",
                "extension",
                Some("plan9-mips"),
            )?,
            Some(300_000),
        ),
        (
            manifest(
                "creso.image-editor",
                "Image Editor",
                "Retired kind.",
                "1.0.0",
                "image-tool",
                Some(host),
            )?,
            Some(400_000),
        ),
    ])
}

#[test]
fn builds_official_compatible_checklist_sorted_and_deduplicated()
-> Result<(), Box<dyn std::error::Error>> {
    let entries = sample_manifests(host_platform())?;
    let offers: Vec<ExtensionOffer<'_>> = entries
        .iter()
        .map(|(manifest, size)| ExtensionOffer {
            manifest,
            size: *size,
        })
        .collect();
    let installed = BTreeSet::from([String::from("creso.hex-editor")]);
    let probed = HashMap::from([(String::from("creso.hex-editor"), 750_000)]);

    let checklist = build_checklist_from_offers(&offers, &installed, &probed);
    let [first, second] = checklist.as_slice() else {
        return Err(format!("expected 2 items, got {}", checklist.len()).into());
    };
    assert_eq!(first.id, "creso.tables");
    assert_eq!(first.version, "1.2.0");
    assert_eq!(first.size_bytes, Some(1_500_000));
    assert!(!first.installed);

    assert_eq!(second.id, "creso.hex-editor");
    assert_eq!(second.size_bytes, Some(750_000));
    assert!(second.installed);

    assert_ne!(format_download_size(1_500_000), "");
    Ok(())
}
