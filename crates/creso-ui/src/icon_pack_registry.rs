pub(crate) use creso_ui_shared::icon_pack_registry::IconPackRegistry;

pub(crate) const BUILTIN: &str =
    include_str!("../assets/icon-packs/vscode-icons-mac/manifest.json");

#[cfg(test)]
mod tests {
    use super::BUILTIN;
    use crate::assets::CresoAssets;
    use creso_core::icon_pack::IconPackManifest;
    use creso_kit::AssetSource;
    use creso_ui_shared::icon_pack_registry::DEFAULT_ID;
    #[test]
    fn all_manifest_images_are_shipped() -> creso_kit::Result<()> {
        let pack: IconPackManifest = serde_json::from_str(BUILTIN)?;
        for asset in pack.asset_paths() {
            assert!(
                CresoAssets
                    .load(&format!("icon-packs/{DEFAULT_ID}/{asset}"))?
                    .is_some_and(|data| !data.is_empty()),
                "{asset}"
            );
        }
        Ok(())
    }

    #[test]
    fn resolves_xliff_extensions() -> Result<(), serde_json::Error> {
        let pack: IconPackManifest = serde_json::from_str(BUILTIN)?;
        for name in ["messages.xlf", "Messages.XLF", "catalog.xliff"] {
            assert_eq!(
                pack.resolve_file(name, "", false),
                "file_type_xliff.svg",
                "{name}"
            );
        }
        assert_eq!(pack.resolve_file("", "xliff", false), "file_type_xliff.svg");
        Ok(())
    }
}
