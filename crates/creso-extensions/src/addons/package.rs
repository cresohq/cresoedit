use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::sync::Arc;

use zip::ZipArchive;

use super::themes::ThemeSource;
use super::{AddonError, AddonKind, AddonManifest, AddonRuntime, MAX_NATIVE_PACKAGE, read_limited};
use crate::editor_api::EditorPlugin;
use crate::native_binary::{NativeBinary, Source};

const MANIFEST_FILE: &str = "extension.toml";
const MODULE_FILE: &str = "plugin.wasm";
const NATIVE_FILE: &str = "plugin";
const MAX_MANIFEST: usize = 32 * 1024;

/// Most entries a theme archive holds: the manifest and its theme files.
const MAX_THEME_ENTRIES: usize = 1 + super::themes::MAX_FILES;

pub(super) struct Package {
    pub(super) manifest: AddonManifest,
    payload: Vec<u8>,
    /// The checked theme files of a `kind = "theme"` package; empty otherwise.
    pub(super) themes: Vec<ThemeSource>,
}

impl Package {
    pub(super) fn read(bytes: &[u8]) -> Result<Self, AddonError> {
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        if read_manifest_entry(&mut archive)?.kind == AddonKind::Theme {
            return Self::read_theme(&mut archive, bytes.len());
        }
        let mut manifest = None;
        let mut payload = None;
        if archive.len() > 2 {
            return Err(AddonError::Invalid("unexpected archive entries"));
        }
        for index in 0..archive.len() {
            let file = archive.by_index(index)?;
            match file.name()?.as_ref() {
                MANIFEST_FILE if manifest.is_none() => {
                    let bytes = read_limited(file, MAX_MANIFEST)?;
                    let text = std::str::from_utf8(&bytes)
                        .map_err(|_| AddonError::Invalid("manifest must be UTF-8"))?;
                    manifest = Some(parse_manifest(text)?);
                }
                name @ (MODULE_FILE | NATIVE_FILE) if payload.is_none() => {
                    let native = name == NATIVE_FILE;
                    payload = Some((native, read_limited(file, MAX_NATIVE_PACKAGE)?));
                }
                _ => return Err(AddonError::Invalid("unexpected archive entry")),
            }
        }
        let manifest = manifest.ok_or(AddonError::Invalid("missing extension.toml"))?;
        // Second stage: the archive was read with the largest limit; the kind sets the real one.
        if bytes.len() > manifest.kind.max_package() {
            return Err(AddonError::Size);
        }
        if matches!(
            manifest.kind,
            AddonKind::HexEditor | AddonKind::Tables | AddonKind::GithubStars
        ) {
            // The editor is built in: the package only turns it on.
            return match payload {
                None => Ok(Self {
                    manifest,
                    payload: Vec::new(),
                    themes: Vec::new(),
                }),
                Some(_) => Err(AddonError::Invalid(
                    "a built-in extension package holds only its manifest",
                )),
            };
        }
        let (native, payload) = payload.ok_or(AddonError::Invalid("missing executable payload"))?;
        if manifest.kind == AddonKind::Extension && payload.is_empty() {
            return Err(AddonError::Invalid("empty executable"));
        }
        if payload.len() > manifest.kind.max_package() {
            return Err(AddonError::Size);
        }
        if manifest.kind == AddonKind::Language || manifest.kind.is_native() != native {
            return Err(AddonError::Invalid(
                "payload does not match the add-on kind",
            ));
        }
        Ok(Self {
            manifest,
            payload,
            themes: Vec::new(),
        })
    }

    /// Reads a theme package: the manifest and exactly the files it names, all checked.
    fn read_theme<R: Read + Seek>(
        archive: &mut ZipArchive<R>,
        size: usize,
    ) -> Result<Self, AddonError> {
        let manifest = read_manifest_entry(archive)?;
        if size > manifest.kind.max_package() {
            return Err(AddonError::Size);
        }
        if archive.len() != manifest.themes.len() + 1 {
            return Err(AddonError::Invalid(
                "a theme package holds its manifest and the listed theme files",
            ));
        }
        let mut themes = Vec::with_capacity(manifest.themes.len());
        for contribution in &manifest.themes {
            let file = archive
                .by_name(&contribution.file)
                .map_err(|_| AddonError::Invalid("a listed theme file is missing"))?;
            let bytes = read_limited(file, super::themes::MAX_FILE)?;
            let json = String::from_utf8(bytes)
                .map_err(|_| AddonError::Invalid("theme files must be UTF-8"))?;
            super::themes::validate_file(&contribution.file, &json)?;
            themes.push(ThemeSource {
                file: contribution.file.clone(),
                json,
            });
        }
        Ok(Self {
            manifest,
            payload: Vec::new(),
            themes,
        })
    }

    pub(super) fn into_payload(self) -> Vec<u8> {
        self.payload
    }

    pub(super) fn check_compatibility(&self) -> Result<(), AddonError> {
        self.manifest.check_compatibility()
    }

    /// Creates the runtime. Native executables are extracted on first use: from `archive`
    /// (the installed package this was read from) when given, otherwise from memory.
    pub(super) fn activate(&self, archive: Option<&Path>) -> Result<AddonRuntime, AddonError> {
        let binary = || {
            let source = archive.map_or_else(
                || Source::Bytes(self.payload.as_slice().into()),
                |path| Source::Archive {
                    path: path.to_owned(),
                    manifest: Box::new(self.manifest.clone()),
                },
            );
            Arc::new(NativeBinary::new(source).with_log(&self.manifest.id))
        };
        match self.manifest.kind {
            AddonKind::Extension => Ok(super::NativeExtension::runtime(&self.manifest, binary())),
            AddonKind::Editor => Ok(AddonRuntime::Editor(EditorPlugin::compile(&self.payload)?)),
            AddonKind::Language | AddonKind::Theme => {
                Err(AddonError::Invalid("expected an executable extension"))
            }
            AddonKind::Tables
            | AddonKind::PagedDocument
            | AddonKind::HexEditor
            | AddonKind::GithubStars
            | AddonKind::DocumentProvider
            | AddonKind::ImageTool
            | AddonKind::ColorPicker => Err(AddonError::Retired),
        }
    }
}

/// Reads only `extension.toml` from an archive, without loading the executable.
pub(super) fn read_manifest(reader: impl Read + Seek) -> Result<AddonManifest, AddonError> {
    let mut archive = ZipArchive::new(reader)?;
    let manifest = read_manifest_entry(&mut archive)?;
    if archive.len() > 2 && manifest.kind != AddonKind::Theme {
        return Err(AddonError::Invalid("unexpected archive entries"));
    }
    Ok(manifest)
}

/// Reads and validates `extension.toml`; the entry count is the caller's to check, but a
/// hostile archive cannot make this walk more than [`MAX_THEME_ENTRIES`] entries.
fn read_manifest_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<AddonManifest, AddonError> {
    if archive.len() > MAX_THEME_ENTRIES {
        return Err(AddonError::Invalid("unexpected archive entries"));
    }
    let file = archive.by_name(MANIFEST_FILE)?;
    let bytes = read_limited(file, MAX_MANIFEST)?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| AddonError::Invalid("manifest must be UTF-8"))?;
    parse_manifest(text)
}

pub(super) fn parse_manifest(text: &str) -> Result<AddonManifest, AddonError> {
    let manifest: AddonManifest = toml::from_str(text)?;
    manifest.validate()?;
    Ok(manifest)
}
