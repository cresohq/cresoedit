//! Host runtime for paged-document extensions (PDF): one long-lived process per open document.
//!
//! [`PagedDocumentTool::open`] copies the file into a private snapshot, starts the process, and
//! returns a [`PagedSession`] that sends one request at a time. All calls block, so run them on a
//! background thread.

mod lines;
mod process;
mod save;
mod session;
#[cfg(all(test, unix))]
mod tests;

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use tempfile::TempPath;

use crate::addons::AddonError;
use crate::{ExtensionError, host};

pub use creso_extension_api::paged::render_output_size;
pub use creso_extension_api::paged::{
    DocumentFormat, MAX_RENDER_SIDE, Markup, MarkupColor, PageRotation, PageSize, RenderClip,
    SavePage, SearchHit, TextChar, VERSION,
};
pub use save::SaveTarget;
pub use session::{PagedSession, RenderGeneration, RenderRequest, RenderedPage, SearchChunk};

/// Largest document the host snapshots.
pub const MAX_DOCUMENT_BYTES: u64 = 512 * 1024 * 1024;

/// How long the host waits for each kind of request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// `open`, including the restart after a failure.
    pub open: Duration,
    /// `render`, `text`, and one `search` chunk.
    pub request: Duration,
    /// `save`.
    pub save: Duration,
    /// How long `close` waits for the process to exit before killing it.
    pub close: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            open: Duration::from_secs(30),
            request: Duration::from_secs(10),
            save: Duration::from_secs(120),
            close: Duration::from_secs(2),
        }
    }
}

#[derive(Debug)]
enum Source {
    /// Installed package; the executable is extracted on the first open.
    Archive { path: PathBuf, id: String },
    /// Executable bytes already in memory.
    Binary(Arc<[u8]>),
}

#[derive(Debug)]
struct ToolInner {
    source: Source,
    executable: Mutex<Option<Arc<TempPath>>>,
}

/// An installed paged-document extension.
#[derive(Debug, Clone)]
pub struct PagedDocumentTool {
    inner: Arc<ToolInner>,
    timeouts: Timeouts,
}

impl PagedDocumentTool {
    pub(crate) fn from_archive(path: PathBuf, id: String) -> Self {
        Self::new(Source::Archive { path, id })
    }

    /// Uses executable bytes directly (tests and freshly installed packages).
    pub fn from_binary(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::new(Source::Binary(bytes.into()))
    }

    fn new(source: Source) -> Self {
        Self {
            inner: Arc::new(ToolInner {
                source,
                executable: Mutex::new(None),
            }),
            timeouts: Timeouts::default(),
        }
    }

    /// Replaces the request timeouts.
    #[must_use]
    pub const fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// Snapshots `path`, starts the extension, and opens the snapshot. Call off the UI thread.
    ///
    /// # Errors
    /// Fails if the file cannot be copied, the process cannot start, or `open` fails.
    pub fn open(&self, path: &Path) -> Result<PagedSession, ExtensionError> {
        let directory = tempfile::Builder::new().prefix("creso-paged-").tempdir()?;
        let snapshot = directory.path().join("document");
        let fingerprint = copy_snapshot(path, &snapshot)?;
        PagedSession::start(
            self.clone(),
            path.to_owned(),
            directory,
            snapshot,
            fingerprint,
        )
    }

    pub(crate) const fn timeouts(&self) -> Timeouts {
        self.timeouts
    }

    /// The extracted executable, extracting it on first use.
    pub(crate) fn executable(&self) -> Result<Arc<TempPath>, ExtensionError> {
        let mut slot = self
            .inner
            .executable
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(executable) = slot.as_ref() {
            return Ok(executable.clone());
        }
        let executable = Arc::new(match &self.inner.source {
            Source::Binary(bytes) => host::temporary_executable(bytes)?,
            Source::Archive { path, id } => {
                let bytes = crate::addons::paged_executable(path, id).map_err(addon_error)?;
                host::temporary_executable(&bytes)?
            }
        });
        *slot = Some(executable.clone());
        Ok(executable)
    }
}

fn addon_error(error: AddonError) -> ExtensionError {
    match error {
        AddonError::Io(error) => ExtensionError::Io(error),
        other => ExtensionError::Provider(format!("Reinstall the extension: {other}")),
    }
}

/// Size and modification time of the original, recorded when the snapshot was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    len: u64,
    modified: Option<SystemTime>,
}

impl Fingerprint {
    pub(crate) fn of(path: &Path) -> io::Result<Self> {
        let metadata = std::fs::metadata(path)?;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// Copies `source` and returns its fingerprint; fails if the file changed during the copy, so
/// the snapshot and the fingerprint always describe the same version.
fn copy_snapshot(source: &Path, snapshot: &Path) -> Result<Fingerprint, ExtensionError> {
    let fingerprint = Fingerprint::of(source)?;
    let metadata = std::fs::metadata(source)?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(ExtensionError::Provider("This file is empty".into()));
    }
    if metadata.len() > MAX_DOCUMENT_BYTES {
        return Err(document_too_large());
    }
    let mut output = File::create(snapshot)?;
    let copied = io::copy(
        &mut File::open(source)?.take(MAX_DOCUMENT_BYTES + 1),
        &mut output,
    )?;
    if copied > MAX_DOCUMENT_BYTES {
        return Err(document_too_large());
    }
    if copied != fingerprint.len || Fingerprint::of(source)? != fingerprint {
        return Err(ExtensionError::Provider(
            "The file changed while it was being opened. Try again".into(),
        ));
    }
    output.sync_all()?;
    Ok(fingerprint)
}

fn document_too_large() -> ExtensionError {
    ExtensionError::Provider("The document exceeds the 512 MiB limit".into())
}
