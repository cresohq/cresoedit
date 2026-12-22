//! Platform-independent add-on inventory and package installation.

mod capabilities;
mod catalog;
pub mod command_menus;
mod development;
pub(crate) mod extension;
#[cfg(all(test, unix))]
mod extension_tests;
pub use extension::{
    CommandOutcome, NativeExtension, OLDEST_EXTENSION_API, SUPPORTED_EXTENSION_APIS,
};
mod github_release;
#[cfg(all(test, unix))]
mod github_stars_tests;
#[cfg(all(test, unix))]
mod hex_tests;
#[cfg(test)]
mod image_editor_tests;
#[cfg(all(test, unix))]
mod joplin_tests;
mod manifest;
pub mod mcp_servers;
mod package;
#[cfg(all(test, unix))]
mod pdf_viewer_tests;
mod pending;
pub mod settings;
#[cfg(all(test, unix))]
mod tables_tests;
#[cfg(test)]
mod tests;
mod themes;
#[cfg(test)]
mod themes_tests;

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tempfile::NamedTempFile;
use thiserror::Error;

use crate::ExtensionError;
use crate::editor_api::{CommandError, EditorPlugin};

pub use capabilities::{
    Capabilities, Capability, CapabilityKind, CapabilityReport, Declared, NOT_SANDBOXED,
    TrustChange,
};
pub use catalog::{CatalogSource, Release, StoreCatalog, is_community_id};
pub use development::DevelopmentError;
pub use github_release::ReleaseSource;
use manifest::MAX_NATIVE_PACKAGE;
pub use manifest::{AddonCommand, AddonKind, AddonManifest, EditorAccess, Incompatibility};
pub use pending::PendingInstall;
pub use themes::{ThemeContribution, ThemeSource};

const LANGUAGE_PREFIX: &str = "creso.language-";
const BUNDLED_COLOR_PICKER: &str = include_str!("../../../extensions/color-picker/extension.toml");
/// Stable ID of the bundled Color Picker.
pub const COLOR_PICKER: &str = "creso.color-picker";
/// Stable ID of the Hex Editor extension.
pub const HEX_EDITOR: &str = "creso.hex-editor";
/// Stable ID of the Image Editor extension.
pub const IMAGE_EDITOR: &str = "creso.image-editor";
/// Stable ID of the Creso Tables extension.
pub const TABLES: &str = "creso.tables";
/// Stable ID of the GitHub Stars extension (star count in the status bar).
pub const GITHUB_STARS: &str = "creso.github-stars";
/// Stable ID of the PDF Viewer extension.
pub const PDF_VIEWER: &str = "creso.pdf-viewer";
/// Stable ID shared with local Joplin installations.
pub(crate) const JOPLIN: &str = "creso.joplin";

/// An add-on reflects the last successfully read on-disk state.
#[derive(Debug, Clone)]
pub struct InstalledAddon {
    /// Installed package metadata.
    pub manifest: AddonManifest,
    /// Whether the add-on contributes features in this session.
    pub enabled: bool,
    /// Executable runtime, available when enabled and active.
    pub runtime: Option<AddonRuntime>,
    /// The development folder this add-on runs from, instead of an installed package.
    pub development: Option<PathBuf>,
    /// The GitHub repository it was installed from, where updates are looked up.
    pub source: Option<ReleaseSource>,
    /// Tells a replaced package or a new development build apart from the one before.
    pub build: Option<Build>,
}

/// Size and modification time of a package or development executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Build {
    size: u64,
    modified: SystemTime,
}

impl Build {
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            size: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

impl InstalledAddon {
    /// Whether a session started from `self` may go on for `next`, the same add-on in a later
    /// inventory: both are enabled and neither the manifest nor the executable changed.
    pub fn continues_as(&self, next: &Self) -> bool {
        self.enabled
            && next.enabled
            && self.build == next.build
            && self.development == next.development
            && self.manifest == next.manifest
    }
}

/// Executable payload activated from an add-on ZIP.
#[derive(Debug, Clone)]
pub enum AddonRuntime {
    /// One executable serving all of its declared contributions.
    Extension(Arc<NativeExtension>),
    /// Sandboxed editor commands.
    Editor(EditorPlugin),
}

/// Installed packages and any individual package load errors.
#[derive(Debug, Default)]
pub struct Inventory {
    /// Packages successfully read from local storage.
    pub installed: Vec<InstalledAddon>,
    /// Installed archives with a retired kind or unsupported API. Never activated.
    pub incompatible: Vec<AddonManifest>,
    /// Errors from loading individual archives.
    pub errors: Vec<String>,
    /// Whether the app ships a reinstallable Color Picker archive.
    pub bundled_color_available: bool,
    /// Remembered development folders that could not be loaded.
    pub development_errors: Vec<DevelopmentError>,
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
    /// The signed catalog is older than one this machine already accepted.
    #[error(
        "The add-on catalog is out of date (version {serial}, but version {accepted} was already seen). Try again later"
    )]
    OutdatedCatalog {
        /// Serial of the catalog that was received.
        serial: u64,
        /// Highest serial accepted before.
        accepted: u64,
    },
    /// The manifest, release or archive structure was invalid.
    #[error("Invalid add-on: {0}")]
    Invalid(&'static str),
    /// A GitHub release link or release could not be used.
    #[error("{0}")]
    Release(String),
    /// A manifest field is invalid.
    #[error("Invalid add-on: {field}: {reason}")]
    Field {
        /// Path of the field, for example `commands[2].keybinding` (indices count from 0).
        field: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A `[[settings]]` entry of the manifest is invalid.
    #[error("Invalid add-on: setting `{id}`: {reason}")]
    InvalidSetting {
        /// Id of the setting as written in the manifest (shortened).
        id: String,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// The package needs a newer editor API than this CresoEdit has.
    #[error("This add-on uses API version {0} and needs a newer CresoEdit")]
    NeedsNewerEditor(u32),
    /// The package's `min_editor` is newer than this CresoEdit.
    #[error("This add-on needs CresoEdit {0} or newer")]
    NeedsEditorVersion(semver::Version),
    /// The package was built for an editor API this CresoEdit no longer supports.
    #[error("This add-on was built for API version {0}, which this CresoEdit no longer supports")]
    UnsupportedApi(u32),
    /// The executable targets another platform.
    #[error("This add-on was built for a different platform")]
    Platform,
    /// An early package format this editor no longer runs.
    #[error("This version is no longer supported.")]
    Retired,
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

/// Folder of the add-ons shipped with the app at `executable`: `addons` next to `cresoedit.exe`
/// in the Windows package (also for its console copy `bin\cresoedit.exe`), and
/// `Contents/Resources/addons` in the macOS app bundle.
fn bundled_addons_dir(executable: &Path) -> Option<PathBuf> {
    let folder = executable.parent()?;
    if !cfg!(windows) {
        return Some(folder.parent()?.join("Resources").join("addons"));
    }
    let is_console_copy = folder
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("bin"));
    Some(match folder.parent() {
        Some(package) if is_console_copy => package.join("addons"),
        _ => folder.join("addons"),
    })
}

/// Per-user manager for add-on archives and enablement state.
#[derive(Debug)]
pub struct AddonStore {
    directory: PathBuf,
    bundled_color: Option<PathBuf>,
}

impl AddonStore {
    /// Locates the user's managed add-on directory (in the data directory on Linux).
    ///
    /// # Errors
    /// Kept fallible for callers; the directory itself always resolves.
    pub fn for_user() -> Result<Self, AddonError> {
        let directory = creso_core::paths::addons_dir();
        let bundle = std::env::var_os("CRESO_BUNDLED_ADDONS_DIR")
            .map(PathBuf::from)
            .or_else(|| bundled_addons_dir(&std::env::current_exe().ok()?));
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
                    match Self::archive(id, &path).and_then(|(file, manifest)| {
                        if matches!(
                            manifest.incompatibility(),
                            Some(
                                Incompatibility::Retired
                                    | Incompatibility::OlderApi
                                    | Incompatibility::NewerApi
                                    | Incompatibility::NewerEditor
                            )
                        ) {
                            result.incompatible.push(manifest);
                            return Ok(None);
                        }
                        self.activate_archive(file, manifest, &path).map(Some)
                    }) {
                        Ok(Some(addon)) => {
                            has_color_picker |= id == COLOR_PICKER;
                            result.installed.push(addon);
                        }
                        Ok(None) => {}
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
        self.load_development(&mut result);
        // A working bundle or development folder takes precedence over a stale archive.
        result.incompatible.retain(|broken| {
            !result
                .installed
                .iter()
                .any(|addon| addon.manifest.id == broken.id)
        });
        result.incompatible.sort_by(|a, b| a.id.cmp(&b.id));
        result
            .installed
            .sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        Ok(result)
    }

    fn load(&self, id: &str, path: &Path) -> Result<InstalledAddon, AddonError> {
        let (file, manifest) = Self::archive(id, path)?;
        self.activate_archive(file, manifest, path)
    }

    fn archive(id: &str, path: &Path) -> Result<(File, AddonManifest), AddonError> {
        let mut file = File::open(path)?;
        if file.metadata()?.len() > MAX_NATIVE_PACKAGE as u64 {
            return Err(AddonError::Size);
        }
        let manifest = package::read_manifest(&mut file)?;
        if manifest.id != id {
            return Err(AddonError::Invalid(
                "package ID does not match its filename",
            ));
        }
        Ok((file, manifest))
    }

    fn activate_archive(
        &self,
        mut file: File,
        manifest: AddonManifest,
        path: &Path,
    ) -> Result<InstalledAddon, AddonError> {
        let id = &manifest.id;
        manifest.check_compatibility()?;
        let enabled = !self.marker(id, "disabled").try_exists()?;
        let source = self.release_source(id);
        let build = Build::of(path);
        if manifest.kind == AddonKind::Extension {
            // Only metadata is needed until a contribution is used.
            let runtime = enabled.then(|| {
                let binary = crate::native_binary::NativeBinary::new(
                    crate::native_binary::Source::Archive {
                        path: path.to_owned(),
                        manifest: Box::new(manifest.clone()),
                    },
                )
                .with_log(&manifest.id);
                NativeExtension::runtime(&manifest, Arc::new(binary))
            });
            return Ok(InstalledAddon {
                manifest,
                enabled,
                runtime,
                development: None,
                source,
                build,
            });
        }
        if manifest.kind == AddonKind::Theme {
            // Only metadata is needed until the theme picker or the active theme asks for it.
            return Ok(InstalledAddon {
                manifest,
                enabled,
                runtime: None,
                development: None,
                source,
                build,
            });
        }
        file.rewind()?;
        let bytes = read_limited(file, manifest.kind.max_package())?;
        let package = package::Package::read(&bytes)?;
        if package.manifest != manifest {
            return Err(AddonError::Invalid("package changed while loading"));
        }
        let runtime = if enabled {
            // Native executables are read from the archive again when they are first used.
            Some(package.activate(Some(path))?)
        } else {
            None
        };
        Ok(InstalledAddon {
            manifest: package.manifest,
            enabled,
            runtime,
            development: None,
            source,
            build,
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
        let bytes = read_limited(File::open(path)?, MAX_NATIVE_PACKAGE)?;
        self.install_archive(&bytes, None, false)
    }

    /// Installs a local executable archive after the user has chosen to trust it.
    ///
    /// # Errors
    /// Returns an error if the archive cannot be read, validated or stored.
    pub fn install_trusted_local(&self, path: &Path) -> Result<(), AddonError> {
        let bytes = read_limited(File::open(path)?, MAX_NATIVE_PACKAGE)?;
        self.install_archive(&bytes, None, true)
    }

    fn install_archive(
        &self,
        bytes: &[u8],
        expected: Option<&AddonManifest>,
        allow_native: bool,
    ) -> Result<(), AddonError> {
        self.store_archive(bytes, expected, allow_native, None)
    }

    /// Validates and stores a package; `source` is the release repository it came from.
    fn store_archive(
        &self,
        bytes: &[u8],
        expected: Option<&AddonManifest>,
        allow_native: bool,
        source: Option<&ReleaseSource>,
    ) -> Result<(), AddonError> {
        let package = package::Package::read(bytes)?;
        package.check_compatibility()?;
        if expected.is_some_and(|expected| expected != &package.manifest) {
            return Err(AddonError::Verification);
        }
        if package.manifest.kind.is_native() && !allow_native {
            return Err(AddonError::NativeTrustRequired);
        }
        // Compiles editor plugins and checks native payloads before the package is stored.
        // Theme files were checked while reading.
        if package.manifest.kind != AddonKind::Theme {
            package.activate(None)?;
        }
        fs::create_dir_all(&self.directory)?;
        let mut archive = NamedTempFile::new_in(&self.directory)?;
        archive.write_all(bytes)?;
        archive.as_file().sync_all()?;
        archive
            .persist(self.marker(&package.manifest.id, "zip"))
            .map_err(|error| error.error)?;
        if let Err(error) = self.set_release_source(&package.manifest.id, source) {
            // The package is installed; only Check for Updates misses its repository.
            tracing::warn!(id = %package.manifest.id, %error, "could not store the release source");
        }
        Ok(())
    }

    /// Reads the theme files of an installed `kind = "theme"` package. Run in the background.
    ///
    /// # Errors
    /// Returns an error if the ID is invalid, the package is not an installed theme package
    /// or its files no longer pass validation.
    pub fn theme_sources(&self, id: &str) -> Result<Vec<ThemeSource>, AddonError> {
        check_id(id)?;
        let bytes = read_limited(
            File::open(self.marker(id, "zip"))?,
            AddonKind::Theme.max_package(),
        )?;
        let package = package::Package::read(&bytes)?;
        if package.manifest.id != id || package.manifest.kind != AddonKind::Theme {
            return Err(AddonError::Invalid("not a theme package"));
        }
        package.check_compatibility()?;
        Ok(package.themes)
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
        remove_file(&self.marker(id, "source"))?;
        crate::logs::clear(id);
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

/// This machine's native target in the spelling of [`valid_platform`], e.g. `linux-x86_64`.
fn host_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// A native target as `<os>-<arch>` in the spelling of `std::env::consts`, e.g. `macos-aarch64`
/// or `linux-x86_64` (architectures may contain an underscore).
fn valid_platform(platform: &str) -> bool {
    platform.len() <= 64
        && platform.split_once('-').is_some_and(|(os, arch)| {
            let word = |text: &str, extra: u8| {
                !text.is_empty()
                    && text.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == extra
                    })
            };
            word(os, b'-') && word(arch, b'_')
        })
}

fn read_limited(reader: impl io::Read, max: usize) -> Result<Vec<u8>, AddonError> {
    let mut bytes = Vec::new();
    reader.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(AddonError::Size);
    }
    Ok(bytes)
}

/// Reads an installed native package and returns its executable, provided the package still
/// has the `expected` manifest it was loaded with.
pub(crate) fn native_executable(
    path: &Path,
    expected: &AddonManifest,
) -> Result<Vec<u8>, AddonError> {
    let bytes = read_limited(File::open(path)?, expected.kind.max_package())?;
    let package = package::Package::read(&bytes)?;
    if package.manifest != *expected {
        return Err(AddonError::Invalid("the installed package changed"));
    }
    package.check_compatibility()?;
    Ok(package.into_payload())
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
