//! Platform-independent add-on inventory and package installation.

mod catalog;
mod package;
#[cfg(all(test, unix))]
mod tests;

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use semver::Version;
use serde::Deserialize;
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::ExtensionError;
use crate::color_api::{self, ColorProvider};
use crate::editor_api::{self, CommandError, EditorPlugin};

pub use catalog::{Release, StoreCatalog};

const LANGUAGE_PREFIX: &str = "creso.language-";
const MAX_PACKAGE: usize = 4 * 1024 * 1024;
const BUNDLED_COLOR_PICKER: &str = include_str!("../../../extensions/color-picker/extension.toml");
/// Stable ID of the bundled Color Picker.
pub const COLOR_PICKER: &str = "creso.color-picker";
/// Stable ID shared with local Joplin installations.
pub(crate) const JOPLIN: &str = "creso.joplin";
/// Command exposed by the color provider.
pub(crate) const EDIT_COLOR: &str = "edit-color-at-cursor";

/// Supported add-on entry points.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AddonKind {
    /// A sandboxed WebAssembly editor plugin.
    Editor,
    /// Standalone native color provider.
    ColorPicker,
    /// A native tool for rectangular selections in the image preview.
    ImageTool,
    /// Native document provider using the local extension protocol.
    DocumentProvider,
    /// Tree-sitter grammars and highlighting queries.
    Language,
}

impl AddonKind {
    /// Whether the package runs a native process with the user's permissions.
    pub const fn is_native(self) -> bool {
        matches!(
            self,
            Self::ColorPicker | Self::DocumentProvider | Self::ImageTool
        )
    }
}

/// Access granted when the user invokes a contributed command.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EditorAccess {
    /// The plugin receives the command ID only.
    #[default]
    None,
    /// The plugin receives the active selection and language.
    ReadSelection,
    /// The plugin can also propose replacing that selection.
    EditSelection,
}

/// A command exposed in the editor UI.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AddonCommand {
    /// Command ID local to the add-on.
    pub id: String,
    /// Label shown in the editor UI.
    pub label: String,
    /// Interaction requested by an API 2 image tool. Defaults to rectangular selection.
    pub image_mode: Option<crate::image_api::ImageMode>,
    /// Whether this image command receives annotations (API 3).
    #[serde(default)]
    pub image_annotations: bool,
}

impl AddonCommand {
    /// Input to collect in the image viewer.
    pub fn image_interaction(&self) -> crate::image_api::ImageMode {
        if self.image_annotations {
            crate::image_api::ImageMode::Annotate
        } else {
            self.image_mode.unwrap_or_default()
        }
    }
}

/// Metadata embedded in each archive and included in the authenticated catalog.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AddonManifest {
    /// Publisher-qualified identifier, for example `creso.color-picker`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Short package description.
    pub description: String,
    /// Independent package version.
    pub version: Version,
    /// Required editor API version.
    pub api_version: u32,
    /// Entry point used to activate the add-on.
    pub kind: AddonKind,
    /// Required OS and architecture for a native executable.
    pub platform: Option<String>,
    /// Editor access requested by commands.
    #[serde(default)]
    pub editor_access: EditorAccess,
    /// Commands contributed by an editor plugin.
    #[serde(default)]
    pub commands: Vec<AddonCommand>,
    /// File formats advertised by an image tool.
    #[serde(default)]
    pub image_formats: Vec<crate::image_api::RasterFormat>,
}

impl AddonManifest {
    /// Whether this package can be loaded by the current editor API.
    pub fn compatible(&self) -> bool {
        self.supports_api()
            && self.platform.as_ref().is_none_or(|platform| {
                *platform == format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
            })
    }

    const fn supports_api(&self) -> bool {
        self.api_version == self.expected_api()
            || (matches!(self.kind, AddonKind::ImageTool) && matches!(self.api_version, 1 | 2))
    }

    const fn expected_api(&self) -> u32 {
        match self.kind {
            AddonKind::Editor => editor_api::VERSION,
            AddonKind::ColorPicker => color_api::VERSION,
            AddonKind::ImageTool => crate::image_api::VERSION,
            AddonKind::Language => 1,
            AddonKind::DocumentProvider => crate::protocol::VERSION,
        }
    }

    fn validate_image_modes(&self) -> Result<(), AddonError> {
        if (self.kind != AddonKind::ImageTool || self.api_version < 2)
            && self
                .commands
                .iter()
                .any(|command| command.image_mode.is_some())
        {
            return Err(AddonError::Invalid("image modes require image tool API 2"));
        }
        if self
            .commands
            .iter()
            .any(|command| command.image_annotations)
        {
            if self.kind != AddonKind::ImageTool || self.api_version < 3 {
                return Err(AddonError::Invalid("annotations require image tool API 3"));
            }
            if self
                .commands
                .iter()
                .any(|command| command.image_annotations && command.image_mode.is_some())
            {
                return Err(AddonError::Invalid(
                    "an image command can only request one input mode",
                ));
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), AddonError> {
        let mut command_ids = HashSet::new();
        if !valid_id(&self.id)
            || self.name.trim().is_empty()
            || self.name.len() > 100
            || self.description.len() > 500
            || self.commands.len() > 32
            || self.commands.iter().any(|command| {
                !valid_segment(&command.id)
                    || command.label.trim().is_empty()
                    || command.label.len() > 100
                    || !command_ids.insert(&command.id)
            })
        {
            return Err(AddonError::Invalid("invalid add-on metadata"));
        }
        if (self.kind == AddonKind::Language) != self.id.starts_with(LANGUAGE_PREFIX) {
            return Err(AddonError::Invalid("invalid language extension ID"));
        }
        if (self.kind == AddonKind::DocumentProvider) != (self.id == JOPLIN) {
            return Err(AddonError::Invalid("invalid document provider ID"));
        }
        if self.kind != AddonKind::ImageTool && !self.image_formats.is_empty() {
            return Err(AddonError::Invalid("image formats require an image tool"));
        }
        self.validate_image_modes()?;
        match self.kind {
            AddonKind::ImageTool
                if self
                    .platform
                    .as_ref()
                    .is_none_or(|platform| !valid_segment(platform))
                    || self.commands.is_empty()
                    || self.image_formats.is_empty()
                    || self
                        .image_formats
                        .iter()
                        .enumerate()
                        .any(|(index, format)| {
                            self.image_formats
                                .iter()
                                .take(index)
                                .any(|previous| previous == format)
                        })
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid image tool"))
            }
            AddonKind::DocumentProvider
                if self
                    .platform
                    .as_ref()
                    .is_none_or(|platform| !valid_segment(platform))
                    || !self.commands.is_empty()
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid document provider"))
            }
            AddonKind::Language
                if self
                    .id
                    .strip_prefix(LANGUAGE_PREFIX)
                    .is_none_or(|id| !valid_segment(id))
                    || self.platform.is_some()
                    || !self.commands.is_empty()
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid language extension"))
            }
            AddonKind::Editor
                if self.id == COLOR_PICKER
                    || self.commands.is_empty()
                    || self.platform.is_some() =>
            {
                Err(AddonError::Invalid("invalid editor add-on"))
            }
            AddonKind::ColorPicker
                if self.id != COLOR_PICKER
                    || (self.api_version >= color_api::VERSION
                        && self
                            .platform
                            .as_ref()
                            .is_none_or(|platform| !valid_segment(platform)))
                    || self.commands.len() != 1
                    || self
                        .commands
                        .first()
                        .is_none_or(|command| command.id != EDIT_COLOR)
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid color provider"))
            }
            _ => Ok(()),
        }
    }
}

/// An add-on reflects the last successfully read on-disk state.
#[derive(Debug, Clone)]
pub struct InstalledAddon {
    /// Installed package metadata.
    pub manifest: AddonManifest,
    /// Whether the add-on contributes features in this session.
    pub enabled: bool,
    /// Executable runtime, available when enabled.
    pub runtime: Option<AddonRuntime>,
}

/// Executable payload activated from an add-on ZIP.
#[derive(Debug, Clone)]
pub enum AddonRuntime {
    /// Sandboxed editor commands.
    Editor(EditorPlugin),
    /// Standalone color analysis and formatting.
    ColorPicker(ColorProvider),
    /// Standalone image preview and transform provider.
    ImageTool(crate::image_api::ImageTool),
    /// Native document provider sharing the same credentials as its local counterpart.
    DocumentProvider(crate::Extension),
}

/// Installed packages and any individual package load errors.
#[derive(Debug, Default)]
pub struct Inventory {
    /// Packages successfully read from local storage.
    pub installed: Vec<InstalledAddon>,
    /// Errors from loading individual archives.
    pub errors: Vec<String>,
    /// Whether the app ships a reinstallable Color Picker archive.
    pub bundled_color_available: bool,
}

/// An add-on could not be downloaded, verified, installed or loaded.
#[derive(Debug, Error)]
pub enum AddonError {
    /// No per-user configuration directory is available.
    #[error("No add-on directory is available")]
    Directory,
    /// The signature or package digest could not be verified.
    #[error("Add-on verification failed")]
    Verification,
    /// The manifest, release or archive structure was invalid.
    #[error("Invalid add-on: {0}")]
    Invalid(&'static str),
    /// The package needs a different editor API.
    #[error("This add-on requires editor API version {0}")]
    Incompatible(u32),
    /// The executable targets another platform.
    #[error("This add-on was built for a different platform")]
    Platform,
    /// Installing a native archive needs explicit trust.
    #[error("Install this executable through Install Trusted Native ZIP")]
    NativeTrustRequired,
    /// No bundled package is available.
    #[error("The Color Picker package is not bundled with this build")]
    MissingBundle,
    /// The standalone color provider failed to initialize.
    #[error(transparent)]
    Native(#[from] ExtensionError),
    /// An input exceeded its size limit.
    #[error("Add-on data exceeds the allowed size")]
    Size,
    /// An HTTP request failed.
    #[error("Add-on download failed: {0}")]
    Download(#[from] Box<ureq::Error>),
    /// A file could not be read or stored.
    #[error("Add-on storage: {0}")]
    Io(#[from] io::Error),
    /// An archive could not be opened.
    #[error("Invalid add-on archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// A signed catalog could not be decoded.
    #[error("Invalid add-on catalog: {0}")]
    Json(#[from] serde_json::Error),
    /// A package manifest could not be decoded.
    #[error("Invalid add-on manifest: {0}")]
    Manifest(#[from] toml::de::Error),
    /// An editor plugin failed validation.
    #[error(transparent)]
    Plugin(#[from] CommandError),
}

/// Per-user manager for add-on archives and enablement state.
#[derive(Debug)]
pub struct AddonStore {
    directory: PathBuf,
    bundled_color: Option<PathBuf>,
}

impl AddonStore {
    /// Locates the user's managed add-on directory.
    ///
    /// # Errors
    /// Returns an error if a user configuration directory cannot be located.
    pub fn for_user() -> Result<Self, AddonError> {
        let directory = dirs::config_dir()
            .ok_or(AddonError::Directory)?
            .join("cresoedit")
            .join("addons");
        let bundle = std::env::var_os("CRESO_BUNDLED_ADDONS_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_exe().ok().and_then(|executable| {
                    Some(
                        executable
                            .parent()?
                            .parent()?
                            .join("Resources")
                            .join("addons"),
                    )
                })
            });
        let bundled_color = bundle.map(|bundle| bundle.join(format!("{COLOR_PICKER}.zip")));
        Ok(Self {
            directory,
            bundled_color,
        })
    }

    /// Returns metadata for the copy of Color Picker included with the app.
    ///
    /// # Errors
    /// Returns an error if the bundled manifest is invalid.
    pub fn bundled_color_picker() -> Result<AddonManifest, AddonError> {
        package::parse_manifest(BUNDLED_COLOR_PICKER)
    }

    /// Loads installed packages and the bundled add-on. Run in the background.
    ///
    /// # Errors
    /// Returns an error if the store cannot be opened.
    pub fn inventory(&self) -> Result<Inventory, AddonError> {
        let bundled = self.bundled_color.as_deref().filter(|path| path.is_file());
        let mut result = Inventory {
            bundled_color_available: bundled.is_some(),
            ..Inventory::default()
        };
        let mut has_color_picker = false;
        match self.directory.read_dir() {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    let path = entry.path();
                    let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                        continue;
                    };
                    if !valid_id(id)
                        || path.extension().is_none_or(|extension| extension != "zip")
                        || !entry.file_type()?.is_file()
                    {
                        continue;
                    }
                    match self.load(id, &path) {
                        Ok(addon) => {
                            has_color_picker |= id == COLOR_PICKER;
                            result.installed.push(addon);
                        }
                        Err(error) => result.errors.push(format!("{id}: {error}")),
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        if !has_color_picker
            && !self.marker(COLOR_PICKER, "removed").try_exists()?
            && let Some(path) = bundled
        {
            match self.load(COLOR_PICKER, path) {
                Ok(addon) => result.installed.push(addon),
                Err(error) => result.errors.push(format!("{COLOR_PICKER}: {error}")),
            }
        }
        result
            .installed
            .sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        Ok(result)
    }

    fn load(&self, id: &str, path: &Path) -> Result<InstalledAddon, AddonError> {
        let bytes = read_limited(File::open(path)?, MAX_PACKAGE)?;
        let package = package::Package::read(&bytes)?;
        if package.manifest.id != id {
            return Err(AddonError::Invalid(
                "package ID does not match its filename",
            ));
        }
        package.check_compatibility()?;
        let enabled = !self.marker(id, "disabled").try_exists()?;
        let runtime = if enabled {
            Some(package.activate()?)
        } else {
            None
        };
        Ok(InstalledAddon {
            manifest: package.manifest,
            enabled,
            runtime,
        })
    }

    /// Installs a verified catalog release. Run in the background.
    ///
    /// # Errors
    /// Returns an error if download, verification, validation or storage fails.
    pub fn install(&self, catalog: &StoreCatalog, release: &Release) -> Result<(), AddonError> {
        let bytes = catalog.download(release)?;
        self.install_archive(&bytes, Some(&release.manifest), true)
    }

    /// Installs an archive explicitly selected by the user. Run in the background.
    ///
    /// # Errors
    /// Returns an error if the archive cannot be read, validated or stored.
    pub fn install_local(&self, path: &Path) -> Result<(), AddonError> {
        let bytes = read_limited(File::open(path)?, MAX_PACKAGE)?;
        self.install_archive(&bytes, None, false)
    }

    /// Installs a local executable archive after the user has chosen to trust it.
    ///
    /// # Errors
    /// Returns an error if the archive cannot be read, validated or stored.
    pub fn install_trusted_local(&self, path: &Path) -> Result<(), AddonError> {
        let bytes = read_limited(File::open(path)?, MAX_PACKAGE)?;
        self.install_archive(&bytes, None, true)
    }

    fn install_archive(
        &self,
        bytes: &[u8],
        expected: Option<&AddonManifest>,
        allow_native: bool,
    ) -> Result<(), AddonError> {
        let package = package::Package::read(bytes)?;
        package.check_compatibility()?;
        if expected.is_some_and(|expected| expected != &package.manifest) {
            return Err(AddonError::Verification);
        }
        if package.manifest.kind.is_native() && !allow_native {
            return Err(AddonError::NativeTrustRequired);
        }
        if let AddonRuntime::ColorPicker(provider) = package.activate()? {
            provider.scan("#ffffff")?;
        }
        fs::create_dir_all(&self.directory)?;
        let mut archive = NamedTempFile::new_in(&self.directory)?;
        archive.write_all(bytes)?;
        archive.as_file().sync_all()?;
        archive
            .persist(self.marker(&package.manifest.id, "zip"))
            .map_err(|error| error.error)?;
        Ok(())
    }

    /// Restores a removed copy of the bundled Color Picker.
    ///
    /// # Errors
    /// Returns an error if local settings could not be updated.
    pub fn restore_color_picker(&self) -> Result<(), AddonError> {
        let path = self
            .bundled_color
            .as_deref()
            .ok_or(AddonError::MissingBundle)?;
        if !path.try_exists()? {
            return Err(AddonError::MissingBundle);
        }
        self.load(COLOR_PICKER, path)?;
        remove_file(&self.marker(COLOR_PICKER, "disabled"))?;
        remove_file(&self.marker(COLOR_PICKER, "removed"))?;
        Ok(())
    }

    /// Persists whether the given add-on is active.
    ///
    /// # Errors
    /// Returns an error if the ID is invalid or settings could not be written.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), AddonError> {
        check_id(id)?;
        let marker = self.marker(id, "disabled");
        if enabled {
            remove_file(&marker)?;
        } else {
            fs::create_dir_all(&self.directory)?;
            File::create(marker)?;
        }
        Ok(())
    }

    /// Uninstalls a managed add-on.
    ///
    /// # Errors
    /// Returns an error if the ID is invalid or storage could not be changed.
    pub fn remove(&self, id: &str) -> Result<(), AddonError> {
        check_id(id)?;
        if id == COLOR_PICKER {
            fs::create_dir_all(&self.directory)?;
            File::create(self.marker(id, "removed"))?;
        }
        remove_file(&self.marker(id, "zip"))?;
        remove_file(&self.marker(id, "disabled"))?;
        Ok(())
    }

    fn marker(&self, id: &str, suffix: &str) -> PathBuf {
        self.directory.join(format!("{id}.{suffix}"))
    }
}

fn check_id(id: &str) -> Result<(), AddonError> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(AddonError::Invalid("invalid add-on ID"))
    }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 100 && id.split_once('.').is_some() && id.split('.').all(valid_segment)
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 64
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn read_limited(reader: impl io::Read, max: usize) -> Result<Vec<u8>, AddonError> {
    let mut bytes = Vec::new();
    reader.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(AddonError::Size);
    }
    Ok(bytes)
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
