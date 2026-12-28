//! Load manifest associations once, before any explorer rows are rendered.
use creso_core::icon_pack::IconPackManifest;
use creso_kit::{SharedString, component::IconName};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};
use tracing::warn;

pub const DEFAULT_ID: &str = "vscode-icons-mac";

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
pub struct IconPackRegistry {
    packs: BTreeMap<String, Pack>,
}

impl IconPackRegistry {
    /// Loads the bundled icon manifest supplied by the app.
    pub fn builtin(manifest: &str) -> Self {
        let mut registry = Self::default();
        match serde_json::from_str(manifest) {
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
    /// Loads the built-in manifest and the valid user icon packs in the directory.
    ///
    /// # Errors
    /// Returns an error if the pack directory cannot be created or read.
    pub fn load_user_packs(directory: &Path, manifest: &str) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let mut registry = Self::builtin(manifest);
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

    pub fn choices(&self) -> Vec<(String, String)> {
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
    #[test]
    fn loads_custom_pack_and_resolves_images_relative_to_manifest() -> creso_kit::Result<()> {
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
        let registry = IconPackRegistry::load_user_packs(
            parent.path(),
            r#"{"name":"Built-in","id":"vscode-icons-mac","default_file":"file.svg","default_folder":"folder.svg","default_folder_open":"folder-open.svg"}"#,
        )?;
        let icon = registry.resolve("local", IconName::File, |p| {
            p.resolve_file("file", "", false)
        });
        assert!(
            matches!(icon,ResolvedIcon::FilePath(path) if path==root.canonicalize()?.join("icon.svg"))
        );
        Ok(())
    }
}
