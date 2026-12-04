//! Load manifest associations once, before any explorer rows are rendered.
use creso_core::icon_pack::IconPackManifest;
use gpui_kit::{SharedString, component::IconName};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};
use tracing::warn;

const BUILTIN: &str = include_str!("../assets/icon-packs/vscode-icons-mac/manifest.json");
const DEFAULT_ID: &str = "vscode-icons-mac";

pub(crate) enum ResolvedIcon {
    Embedded(SharedString),
    FilePath(PathBuf),
    MinimalLucide(IconName),
}

#[derive(Debug)]
struct Pack {
    manifest: IconPackManifest,
    directory: Option<PathBuf>,
}

#[derive(Default, Debug)]
pub(crate) struct IconPackRegistry {
    packs: BTreeMap<String, Pack>,
}

impl IconPackRegistry {
    pub(crate) fn builtin() -> Self {
        let mut registry = Self::default();
        match serde_json::from_str(BUILTIN) {
            Ok(manifest) => {
                registry.packs.insert(
                    DEFAULT_ID.into(),
                    Pack {
                        manifest,
                        directory: None,
                    },
                );
            }
            Err(err) => warn!(?err, "Invalid embedded icon manifest"),
        }
        registry
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "only called from background executor tasks or worker threads"
    )]
    pub(crate) fn load_user_packs(directory: &Path) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let mut registry = Self::builtin();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let path = entry.path();
            match read_pack(&path) {
                Ok(pack) => {
                    registry.packs.insert(pack.manifest.id.clone(), pack);
                }
                Err(err) => warn!(?path, ?err, "Ignoring invalid icon pack"),
            }
        }
        Ok(registry)
    }

    pub(crate) fn choices(&self) -> Vec<(String, String)> {
        self.packs
            .iter()
            .map(|(id, p)| (id.clone(), p.manifest.name.clone()))
            .chain(std::iter::once(("minimal".into(), "Minimal".into())))
            .collect()
    }

    pub(crate) fn resolve<'a>(
        &'a self,
        id: &str,
        minimal: IconName,
        select: impl FnOnce(&'a IconPackManifest) -> &'a str,
    ) -> ResolvedIcon {
        if id != "minimal"
            && let Some(pack) = self.packs.get(id).or_else(|| self.packs.get(DEFAULT_ID))
        {
            let asset = select(&pack.manifest);
            if let Some(root) = &pack.directory {
                return ResolvedIcon::FilePath(root.join(asset));
            }
            return ResolvedIcon::Embedded(format!("icon-packs/{DEFAULT_ID}/{asset}").into());
        }
        ResolvedIcon::MinimalLucide(minimal)
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn read_pack(path: &Path) -> io::Result<Pack> {
    let manifest: IconPackManifest =
        serde_json::from_slice(&fs::read(path.join("manifest.json"))?)?;
    if Some(manifest.id.as_str()) != path.file_name().and_then(|s| s.to_str())
        || matches!(manifest.id.as_str(), DEFAULT_ID | "minimal")
        || manifest.name.trim().is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid or reserved pack identity",
        ));
    }
    let root = path.canonicalize()?;
    for asset in manifest.asset_paths() {
        let relative = Path::new(asset);
        if !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
            || !root.join(relative).canonicalize()?.starts_with(&root)
            || !root.join(relative).is_file()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid icon path {asset}"),
            ));
        }
    }
    Ok(Pack {
        manifest,
        directory: Some(root),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::CresoAssets;
    use gpui_kit::AssetSource;
    #[test]
    fn loads_custom_pack_and_resolves_images_relative_to_manifest() -> gpui_kit::Result<()> {
        let parent = tempfile::tempdir()?;
        let root = parent.path().join("local");
        fs::create_dir(&root)?;
        fs::write(
            root.join("icon.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#,
        )?;
        fs::write(
            root.join("manifest.json"),
            r#"{"name":"Local","id":"local","default_file":"icon.svg","default_folder":"icon.svg","default_folder_open":"icon.svg"}"#,
        )?;
        let registry = IconPackRegistry::load_user_packs(parent.path())?;
        let icon = registry.resolve("local", IconName::File, |p| {
            p.resolve_file("file", "", false)
        });
        assert!(
            matches!(icon,ResolvedIcon::FilePath(path) if path==root.canonicalize()?.join("icon.svg"))
        );
        Ok(())
    }

    #[test]
    fn all_manifest_images_are_shipped() -> gpui_kit::Result<()> {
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
