use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::sync::Arc;

use zip::ZipArchive;

use super::{AddonError, AddonKind, AddonManifest, AddonRuntime, MAX_PAGED_PACKAGE, read_limited};
use crate::color_api::ColorProvider;
use crate::editor_api::EditorPlugin;
use crate::native_binary::{NativeBinary, Source};

const MANIFEST_FILE: &str = "extension.toml";
const MODULE_FILE: &str = "plugin.wasm";
const NATIVE_FILE: &str = "plugin";
const MAX_MANIFEST: usize = 32 * 1024;

pub(super) struct Package {
    pub(super) manifest: AddonManifest,
    payload: Vec<u8>,
}

impl Package {
    pub(super) fn read(bytes: &[u8]) -> Result<Self, AddonError> {
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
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
                    payload = Some((native, read_limited(file, MAX_PAGED_PACKAGE)?));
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
        Ok(Self { manifest, payload })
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
            Arc::new(NativeBinary::new(source))
        };
        match self.manifest.kind {
            AddonKind::Extension => Ok(super::NativeExtension::runtime(&self.manifest, binary())),
            AddonKind::Editor => Ok(AddonRuntime::Editor(EditorPlugin::compile(&self.payload)?)),
            AddonKind::DocumentProvider => Ok(AddonRuntime::DocumentProvider(
                crate::host::managed_joplin(binary())?,
            )),
            AddonKind::Language => Err(AddonError::Invalid("expected an executable extension")),
            AddonKind::ImageTool => Ok(AddonRuntime::ImageTool(crate::image_api::ImageTool::new(
                binary(),
            ))),
            AddonKind::ColorPicker => Ok(AddonRuntime::ColorPicker(ColorProvider::new(binary()))),
            AddonKind::PagedDocument => Ok(AddonRuntime::PagedDocument(
                crate::paged_api::PagedDocumentTool::new(binary()),
            )),
            AddonKind::HexEditor => Ok(AddonRuntime::HexEditor),
            AddonKind::Tables => Ok(AddonRuntime::Tables),
            AddonKind::GithubStars => Ok(AddonRuntime::GithubStars),
        }
    }
}

/// Reads only `extension.toml` from an archive, without loading the executable.
pub(super) fn read_manifest(reader: impl Read + Seek) -> Result<AddonManifest, AddonError> {
    let mut archive = ZipArchive::new(reader)?;
    if archive.len() > 2 {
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
