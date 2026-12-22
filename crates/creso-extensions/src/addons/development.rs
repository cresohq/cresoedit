//! Development folders: an unpacked extension (its `extension.toml` and the `cargo build` output
//! named by `dev_binary`) that runs in place while it is being written.
//!
//! The folders are remembered in `development.json` in the add-on directory until they are
//! removed. Their manifests are read only when the inventory loads (at startup, after a change,
//! and on **Reload**).

#[cfg(all(test, unix))]
mod tests;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::manifest::{field, host_platform_manifest};
use super::{AddonError, AddonKind, AddonManifest, AddonStore, InstalledAddon, NativeExtension};
use crate::native_binary::{NativeBinary, Source};

/// File in the add-on directory that lists the folders.
const LIST_FILE: &str = "development.json";
/// Manifest file of a folder.
const MANIFEST_FILE: &str = "extension.toml";
/// Largest manifest read from a folder.
const MAX_MANIFEST: usize = 32 * 1024;
/// Most remembered folders.
const MAX_FOLDERS: usize = 64;

/// A remembered development folder that could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevelopmentError {
    /// The folder as it was loaded.
    pub folder: PathBuf,
    /// Why it could not be loaded, naming the manifest field where one is at fault.
    pub error: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    folders: Vec<PathBuf>,
}

/// A folder's manifest and the executable it runs.
#[derive(Debug)]
pub(super) struct Loaded {
    pub(super) manifest: AddonManifest,
    pub(super) binary: PathBuf,
}

/// Reads and validates the extension in `folder`.
pub(super) fn load(folder: &Path) -> Result<Loaded, AddonError> {
    let path = folder.join(MANIFEST_FILE);
    let file = File::open(&path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            AddonError::Invalid("the folder has no extension.toml")
        } else {
            error.into()
        }
    })?;
    let bytes = super::read_limited(file, MAX_MANIFEST)?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| AddonError::Invalid("manifest must be UTF-8"))?;
    let manifest = host_platform_manifest(text)?;
    if manifest.kind != AddonKind::Extension {
        return Err(field(
            "kind",
            "development folders load `kind = \"extension\"` packages",
        ));
    }
    manifest.validate()?;
    manifest.check_compatibility()?;
    let binary = binary_path(folder, manifest.dev_binary.as_deref())?;
    Ok(Loaded { manifest, binary })
}

/// The executable `dev_binary` names, which must exist.
fn binary_path(folder: &Path, dev_binary: Option<&str>) -> Result<PathBuf, AddonError> {
    let relative = dev_binary
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| {
            field(
                "dev_binary",
                "missing: set it to the `cargo build` output, for example \"target/debug/my-extension\"",
            )
        })?;
    let mut binary = folder.join(relative);
    if cfg!(windows) && binary.extension().is_none() {
        binary.set_extension("exe");
    }
    if !binary.is_file() {
        return Err(field(
            "dev_binary",
            format!(
                "{} does not exist. Run `cargo build` in the extension folder",
                binary.display()
            ),
        ));
    }
    Ok(binary)
}

impl Loaded {
    /// The extension as an installed add-on that runs `binary` in place.
    pub(super) fn into_addon(self, folder: PathBuf, enabled: bool) -> InstalledAddon {
        let build = super::Build::of(&self.binary);
        let runtime = enabled.then(|| {
            let binary =
                NativeBinary::new(Source::Development(self.binary)).with_log(&self.manifest.id);
            NativeExtension::runtime(&self.manifest, Arc::new(binary))
        });
        InstalledAddon {
            manifest: self.manifest,
            enabled,
            runtime,
            development: Some(folder),
            source: None,
            build,
        }
    }
}

impl AddonStore {
    fn list_path(&self) -> PathBuf {
        self.directory.join(LIST_FILE)
    }

    /// The remembered development folders, in the order they were added.
    ///
    /// # Errors
    /// Fails when the list exists but cannot be read.
    pub fn development_folders(&self) -> Result<Vec<PathBuf>, AddonError> {
        match fs::read(self.list_path()) {
            Ok(bytes) => Ok(serde_json::from_slice::<List>(&bytes)?.folders),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    fn save_development_folders(&self, folders: Vec<PathBuf>) -> Result<(), AddonError> {
        fs::create_dir_all(&self.directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer_pretty(&mut file, &List { folders })?;
        file.as_file().sync_all()?;
        file.persist(self.list_path())
            .map_err(|error| error.error)?;
        Ok(())
    }

    /// Validates the extension in `folder` and remembers the folder. Returns its manifest.
    ///
    /// # Errors
    /// Fails with the manifest field and reason when the folder does not hold a valid
    /// extension, and when an installed or development extension already uses its id.
    pub fn add_development_folder(&self, folder: &Path) -> Result<AddonManifest, AddonError> {
        let folder = folder.canonicalize()?;
        let loaded = load(&folder)?;
        let id = &loaded.manifest.id;
        let mut folders = self.development_folders()?;
        if folders.contains(&folder) {
            return Ok(loaded.manifest);
        }
        if self.marker(id, "zip").try_exists()? {
            return Err(field(
                "id",
                format!("`{id}` is installed. Remove the installed extension to develop it"),
            ));
        }
        if folders
            .iter()
            .any(|other| load(other).is_ok_and(|other| other.manifest.id == *id))
        {
            return Err(field(
                "id",
                format!("another development folder already loads `{id}`"),
            ));
        }
        if folders.len() >= MAX_FOLDERS {
            return Err(AddonError::Invalid("too many development folders"));
        }
        folders.push(folder);
        self.save_development_folders(folders)?;
        Ok(loaded.manifest)
    }

    /// Forgets the development folder `folder`. Its files stay where they are.
    ///
    /// # Errors
    /// Fails when the list cannot be written.
    pub fn remove_development_folder(&self, folder: &Path) -> Result<(), AddonError> {
        let mut folders = self.development_folders()?;
        let before = folders.len();
        folders.retain(|other| other != folder);
        if folders.len() != before {
            self.save_development_folders(folders)?;
        }
        // A later install of the same id starts enabled, unless that package is installed.
        if let Ok(loaded) = load(folder) {
            let id = &loaded.manifest.id;
            if !self.marker(id, "zip").try_exists()? {
                super::remove_file(&self.marker(id, "disabled"))?;
            }
            crate::logs::clear(id);
        }
        Ok(())
    }

    /// Loads every remembered folder into `inventory`. A folder whose id is already taken by an
    /// installed package (or an earlier folder) is reported instead.
    pub(super) fn load_development(&self, inventory: &mut super::Inventory) {
        let folders = match self.development_folders() {
            Ok(folders) => folders,
            Err(error) => {
                inventory
                    .errors
                    .push(format!("Development folders: {error}"));
                return;
            }
        };
        for folder in folders {
            let result = load(&folder).and_then(|loaded| {
                let id = &loaded.manifest.id;
                if inventory
                    .installed
                    .iter()
                    .any(|addon| addon.manifest.id == *id)
                {
                    return Err(field(
                        "id",
                        format!(
                            "`{id}` is installed. Remove the installed extension to develop it"
                        ),
                    ));
                }
                let disabled = self.marker(id, "disabled").try_exists()?;
                Ok((loaded, !disabled))
            });
            match result {
                Ok((loaded, enabled)) => {
                    inventory.installed.push(loaded.into_addon(folder, enabled));
                }
                Err(error) => inventory.development_errors.push(DevelopmentError {
                    folder,
                    error: error.to_string(),
                }),
            }
        }
    }
}
