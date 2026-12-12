//! Host runtime for an installed native image tool.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tempfile::{NamedTempFile, TempDir};

use crate::native_binary::NativeBinary;
use crate::staging::staged_file_in;
use crate::{ExtensionError, host};

pub use creso_extension_api::image::{
    Annotation, AnnotationColor, AnnotationShape, ImageMode, ImageRequest, ImageResponse,
    ImageSelection, ImageSize, MAX_ANNOTATIONS, RasterFormat, ResizeSettings, VERSION,
    annotation_width,
};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// Executable from an approved image tool package.
#[derive(Debug, Clone)]
pub struct ImageTool(Arc<NativeBinary>);

impl ImageTool {
    pub(crate) const fn new(binary: Arc<NativeBinary>) -> Self {
        Self(binary)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn from_binary(bytes: &[u8]) -> Self {
        Self::new(Arc::new(NativeBinary::new(
            crate::native_binary::Source::Bytes(bytes.into()),
        )))
    }

    /// Takes a bounded snapshot and generates its preview. Call off the UI thread.
    ///
    /// # Errors
    /// Fails if the image cannot be read or the tool cannot prepare it.
    pub fn prepare(
        &self,
        source: &Path,
        format: RasterFormat,
    ) -> Result<PreparedImage, ExtensionError> {
        let directory = tempfile::tempdir()?;
        let snapshot = directory.path().join("source");
        let preview = directory.path().join("preview.png");
        let source_bytes = copy_bounded(source, &mut File::create(&snapshot)?)?;
        let response = self.call(&ImageRequest::Prepare {
            source: snapshot.clone(),
            preview: preview.clone(),
            format,
        })?;
        let ImageResponse::Prepared { size, preview_size } = response else {
            return Err(invalid_response());
        };
        if size.width == 0
            || size.height == 0
            || preview_size.width == 0
            || preview_size.height == 0
            || preview_size.width > size.width
            || preview_size.height > size.height
        {
            return Err(invalid_response());
        }
        check_file(&preview)?;
        Ok(PreparedImage {
            tool: self.clone(),
            directory,
            snapshot,
            preview,
            size,
            preview_size,
            format,
            source_bytes,
        })
    }

    fn call(&self, request: &ImageRequest) -> Result<ImageResponse, ExtensionError> {
        let mut command = self.0.command()?;
        command.env_clear();
        match host::run_json(command, Some(&self.0), request, TIMEOUT)? {
            ImageResponse::Error { message } => Err(ExtensionError::Provider(message)),
            response => Ok(response),
        }
    }
}

/// User input for an image command.
#[derive(Debug, Clone)]
pub enum ImageOperation {
    /// An area selected in the oriented image.
    Selection(ImageSelection),
    /// Settings for resizing and compression.
    Resize(ResizeSettings),
    /// Shapes to draw on the image.
    Annotate(Vec<Annotation>),
}

/// A preview paired with the exact source snapshot and tool that prepared it.
#[derive(Debug)]
pub struct PreparedImage {
    tool: ImageTool,
    directory: TempDir,
    snapshot: PathBuf,
    preview: PathBuf,
    size: ImageSize,
    preview_size: ImageSize,
    format: RasterFormat,
    source_bytes: u64,
}

impl PreparedImage {
    /// Path to the full-resolution source snapshot.
    pub fn source_preview(&self) -> &Path {
        &self.snapshot
    }

    /// Path to the prepared PNG.
    pub fn preview(&self) -> &Path {
        &self.preview
    }

    /// Full-size oriented image dimensions.
    pub const fn size(&self) -> ImageSize {
        self.size
    }

    /// Dimensions used for letterboxing the prepared PNG.
    pub const fn preview_size(&self) -> ImageSize {
        self.preview_size
    }

    /// Encoding of the original and the exported copy.
    pub const fn format(&self) -> RasterFormat {
        self.format
    }

    /// Byte length of the snapshot used to prepare this image.
    pub const fn source_bytes(&self) -> u64 {
        self.source_bytes
    }

    /// Applies a tool's command and publishes the result as a new file.
    ///
    /// # Errors
    /// Fails for an invalid selection, a provider failure, or an unwritable or occupied
    /// destination. Call off the UI thread.
    pub fn export(
        &self,
        command: String,
        operation: ImageOperation,
        target: &Path,
    ) -> Result<u64, ExtensionError> {
        if RasterFormat::from_path(target) != Some(self.format) {
            return Err(ExtensionError::Provider(format!(
                "Choose a .{} filename for this copy",
                self.format.extension()
            )));
        }
        let output = NamedTempFile::new_in(self.directory.path())?;
        let source = self.snapshot.clone();
        let format = self.format;
        let output_path = output.path().to_owned();
        let request = match operation {
            ImageOperation::Selection(selection) if selection.fits(self.size) => {
                ImageRequest::Transform {
                    command,
                    source,
                    output: output_path,
                    format,
                    selection,
                }
            }
            ImageOperation::Resize(settings)
                if settings.output_size(self.size, format).is_some() =>
            {
                ImageRequest::Resize {
                    command,
                    source,
                    output: output_path,
                    format,
                    settings,
                }
            }
            ImageOperation::Annotate(annotations)
                if !annotations.is_empty()
                    && annotations.len() <= MAX_ANNOTATIONS
                    && annotations.iter().all(|mark| mark.fits(self.size)) =>
            {
                ImageRequest::Annotate {
                    command,
                    source,
                    output: output_path,
                    format,
                    annotations,
                }
            }
            _ => {
                return Err(ExtensionError::Provider(
                    "Invalid image edit settings".into(),
                ));
            }
        };
        let response = self.tool.call(&request)?;
        if !matches!(response, ImageResponse::Saved) {
            return Err(invalid_response());
        }
        let parent = target
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut staged = staged_file_in(parent, ".creso-copy-", ".tmp")?;
        check_file(output.path())?;
        let bytes = copy_bounded(output.path(), staged.as_file_mut())?;
        staged.as_file().sync_all()?;
        match staged.persist_noclobber(target) {
            Ok(_) => Ok(bytes),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Err(
                ExtensionError::Provider("Choose a new filename for the copy".into()),
            ),
            Err(error) => Err(error.error.into()),
        }
    }
}

fn check_file(path: &Path) -> Result<(), ExtensionError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(invalid_response());
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(too_large());
    }
    Ok(())
}

fn copy_bounded(source: &Path, destination: &mut File) -> Result<u64, ExtensionError> {
    let metadata = fs::metadata(source)?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(ExtensionError::Provider(
            "Expected a nonempty image file".into(),
        ));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let len = io::copy(
        &mut File::open(source)?.take(MAX_FILE_BYTES + 1),
        destination,
    )?;
    if len > MAX_FILE_BYTES {
        return Err(too_large());
    }
    if len == 0 {
        return Err(invalid_response());
    }
    Ok(len)
}

fn invalid_response() -> ExtensionError {
    ExtensionError::Provider("The image extension returned invalid data".into())
}

fn too_large() -> ExtensionError {
    ExtensionError::Provider("The image exceeds the 128 MiB file limit".into())
}

#[cfg(all(test, unix))]
mod tests;
