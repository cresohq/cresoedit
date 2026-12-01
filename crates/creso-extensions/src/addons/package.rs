use std::io::Cursor;

use zip::ZipArchive;

use super::{AddonError, AddonKind, AddonManifest, AddonRuntime, MAX_PACKAGE, read_limited};
use crate::color_api::ColorProvider;
use crate::editor_api::EditorPlugin;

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
                    payload = Some((native, read_limited(file, MAX_PACKAGE)?));
                }
                _ => return Err(AddonError::Invalid("unexpected archive entry")),
            }
        }
        let manifest = manifest.ok_or(AddonError::Invalid("missing extension.toml"))?;
        let (native, payload) = payload.ok_or(AddonError::Invalid("missing executable payload"))?;
        if manifest.kind == AddonKind::Language || manifest.kind.is_native() != native {
            return Err(AddonError::Invalid(
                "payload does not match the add-on kind",
            ));
        }
        Ok(Self { manifest, payload })
    }

    pub(super) fn check_compatibility(&self) -> Result<(), AddonError> {
        if self.manifest.api_version != self.manifest.expected_api() {
            return Err(AddonError::Incompatible(self.manifest.api_version));
        }
        if !self.manifest.compatible() {
            return Err(AddonError::Platform);
        }
        Ok(())
    }

    pub(super) fn activate(&self) -> Result<AddonRuntime, AddonError> {
        match self.manifest.kind {
            AddonKind::Editor => Ok(AddonRuntime::Editor(EditorPlugin::compile(&self.payload)?)),
            AddonKind::DocumentProvider => Ok(AddonRuntime::DocumentProvider(
                crate::host::managed_joplin(&self.payload)?,
            )),
            AddonKind::Language => Err(AddonError::Invalid("expected an executable extension")),
            AddonKind::ImageTool => Ok(AddonRuntime::ImageTool(
                crate::image_api::ImageTool::from_binary(&self.payload)?,
            )),
            AddonKind::ColorPicker => Ok(AddonRuntime::ColorPicker(ColorProvider::from_binary(
                &self.payload,
            )?)),
        }
    }
}

pub(super) fn parse_manifest(text: &str) -> Result<AddonManifest, AddonError> {
    let manifest: AddonManifest = toml::from_str(text)?;
    manifest.validate()?;
    Ok(manifest)
}
