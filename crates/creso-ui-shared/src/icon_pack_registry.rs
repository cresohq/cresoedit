//! Load manifest associations once, before any explorer rows are rendered.
use creso_core::LanguageId;
use creso_core::icon_pack::IconPackManifest;
use creso_core::language_addons::{AddonIcons, AddonSpec};
use creso_kit::{Image, ImageFormat, SharedString, component::IconName};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use tracing::warn;

pub const DEFAULT_ID: &str = "vscode-icons-mac";

pub(crate) enum ResolvedIcon {
    Embedded(SharedString),
    FilePath(PathBuf),
    Image(Arc<Image>),
    MinimalLucide(IconName),
}

#[derive(Clone, Debug)]
struct LanguageIconPair {
    default: Option<Arc<Image>>,
    light: Option<Arc<Image>>,
}

impl LanguageIconPair {
    fn from_addon(icons: &AddonIcons) -> Self {
        Self {
            default: icons
                .default
                .as_ref()
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.clone()))),
            light: icons
                .light
                .as_ref()
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.clone()))),
        }
    }

    fn matches(&self, icons: &AddonIcons) -> bool {
        self.default.as_deref().map(Image::bytes) == icons.default.as_deref()
            && self.light.as_deref().map(Image::bytes) == icons.light.as_deref()
    }
}

/// Optional SVG file icons supplied by installed language packs, keyed by package ID.
#[derive(Clone, Default, Debug)]
pub struct LanguageIcons {
    by_id: BTreeMap<String, LanguageIconPair>,
}

impl LanguageIcons {
    /// Replaces or clears the icon pair for `id`. Returns whether the table changed.
    pub fn set(&mut self, id: &str, icons: &AddonIcons) -> bool {
        if icons.is_empty() {
            return self.remove(id);
        }
        if self
            .by_id
            .get(id)
            .is_some_and(|existing| existing.matches(icons))
        {
            return false;
        }
        self.by_id
            .insert(id.to_owned(), LanguageIconPair::from_addon(icons));
        true
    }

    /// Removes the icon pair for `id`. Returns whether an entry was present.
    pub fn remove(&mut self, id: &str) -> bool {
        self.by_id.remove(id).is_some()
    }

    /// Returns the SVG image for `id` and theme appearance, if one is registered.
    pub fn resolve(&self, id: &str, light: bool) -> Option<Arc<Image>> {
        let pair = self.by_id.get(id)?;
        let image = if light {
            pair.light.as_ref().or(pair.default.as_ref())
        } else {
            pair.default.as_ref().or(pair.light.as_ref())
        };
        image.cloned()
    }
}

#[derive(Debug)]
struct Pack {
    manifest: IconPackManifest,
    directory: Option<PathBuf>,
}

impl Pack {
    fn resolved(&self, asset: &str) -> ResolvedIcon {
        if let Some(root) = &self.directory {
            return ResolvedIcon::FilePath(root.join(asset));
        }
        ResolvedIcon::Embedded(format!("icon-packs/{DEFAULT_ID}/{asset}").into())
    }
}

#[derive(Clone, Default, Debug)]
pub struct IconPackRegistry {
    packs: Arc<BTreeMap<String, Pack>>,
    language_icons: Arc<LanguageIcons>,
}

impl IconPackRegistry {
    /// Loads the bundled icon manifest supplied by the app.
    pub fn builtin(manifest: &str) -> Self {
        Self {
            packs: Arc::new(Self::builtin_packs(manifest)),
            language_icons: Arc::default(),
        }
    }

    fn builtin_packs(manifest: &str) -> BTreeMap<String, Pack> {
        match serde_json::from_str(manifest) {
            Ok(manifest) => BTreeMap::from([(
                DEFAULT_ID.into(),
                Pack {
                    manifest,
                    directory: None,
                },
            )]),
            Err(err) => {
                warn!(?err, "Invalid embedded icon manifest");
                BTreeMap::new()
            }
        }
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
        let mut packs = Self::builtin_packs(manifest);
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let path = entry.path();
            match read_pack(&path) {
                Ok(pack) => {
                    packs.insert(pack.manifest.id.clone(), pack);
                }
                Err(err) => warn!(?path, ?err, "Ignoring invalid icon pack"),
            }
        }
        Ok(Self {
            packs: Arc::new(packs),
            language_icons: Arc::default(),
        })
    }

    /// Returns a view of this registry paired with `language_icons`.
    #[must_use]
    pub fn with_language_icons(&self, language_icons: Arc<LanguageIcons>) -> Self {
        Self {
            packs: Arc::clone(&self.packs),
            language_icons,
        }
    }

    /// Returns the currently attached language-pack icon table.
    pub fn language_icons(&self) -> Arc<LanguageIcons> {
        Arc::clone(&self.language_icons)
    }

    /// Whether this registry already points to the exact `language_icons` table.
    pub fn has_language_icons(&self, language_icons: &Arc<LanguageIcons>) -> bool {
        Arc::ptr_eq(&self.language_icons, language_icons)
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
            return pack.resolved(select(&pack.manifest));
        }
        ResolvedIcon::MinimalLucide(minimal)
    }

    pub(crate) fn resolve_file(
        &self,
        id: &str,
        name: &str,
        language: LanguageId,
        light: bool,
    ) -> ResolvedIcon {
        if id == "minimal" {
            return ResolvedIcon::MinimalLucide(IconName::File);
        }
        let Some(pack) = self.packs.get(id).or_else(|| self.packs.get(DEFAULT_ID)) else {
            return ResolvedIcon::MinimalLucide(IconName::File);
        };
        let language_key = match language {
            LanguageId::Jsx => "jsx",
            LanguageId::Xliff => "xliff",
            _ => language.syntax_key(),
        };
        if let Some(asset) = pack
            .manifest
            .resolve_file_specific(name, language_key, light)
        {
            return pack.resolved(asset);
        }
        if !self.language_icons.by_id.is_empty()
            && let Some(spec) = AddonSpec::for_language(language)
            && let Some(image) = self.language_icons.resolve(spec.id, light)
        {
            return ResolvedIcon::Image(image);
        }
        pack.resolved(&pack.manifest.default_file)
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
mod tests;
