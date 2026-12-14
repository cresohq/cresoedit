//! A paged document opened in a long-lived extension process.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use creso_extension_api::paged::{
    MAX_QUERY_CHARS, PageRotation, PageSize, PagedRequest, PagedResponse, RenderClip,
    SEARCH_CHUNK_PAGES, SearchHit, TextChar, render_buffer_len, render_output_size, valid_matches,
};
use tempfile::TempDir;

use super::process::Process;
use super::{Fingerprint, PagedDocumentTool};
use crate::ExtensionError;

/// Most pages a document may have.
const MAX_PAGES: usize = 100_000;

/// Newest render generation; renders queued for an older one are dropped before they are sent.
#[derive(Debug, Clone, Default)]
pub struct RenderGeneration(Arc<AtomicU64>);

impl RenderGeneration {
    /// Starts a new generation (after a scroll or zoom) and returns it.
    pub fn bump(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    /// The newest generation.
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    /// Whether a render queued for `generation` is outdated.
    pub fn is_stale(&self, generation: u64) -> bool {
        generation < self.current()
    }
}

/// One page render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderRequest {
    /// Zero-based source page.
    pub page: u32,
    /// Rotation added by the user.
    pub rotation: PageRotation,
    /// Output pixels per point.
    pub scale: f32,
    /// Tile of the full rotated output.
    pub clip: Option<RenderClip>,
}

/// Opaque BGRA8 pixels, rows top to bottom without padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width × height × 4` bytes.
    pub bgra: Vec<u8>,
}

/// Results of one search chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchChunk {
    /// Matches in page and text order.
    pub hits: Vec<SearchHit>,
    /// First page of the next chunk, or `None` at the end.
    pub next_page: Option<u32>,
}

/// A document opened in a paged-document extension. Requests block; run them off the UI thread.
#[derive(Debug)]
pub struct PagedSession {
    tool: PagedDocumentTool,
    original: PathBuf,
    directory: Option<TempDir>,
    snapshot: PathBuf,
    fingerprint: Fingerprint,
    pages: Vec<PageSize>,
    process: Option<Process>,
    next_id: u64,
    generation: RenderGeneration,
}

impl PagedSession {
    pub(super) fn start(
        tool: PagedDocumentTool,
        original: PathBuf,
        directory: TempDir,
        snapshot: PathBuf,
        fingerprint: Fingerprint,
    ) -> Result<Self, ExtensionError> {
        let mut session = Self {
            tool,
            original,
            directory: Some(directory),
            snapshot,
            fingerprint,
            pages: Vec::new(),
            process: None,
            next_id: 0,
            generation: RenderGeneration::default(),
        };
        session.ensure_process()?;
        Ok(session)
    }

    /// Page sizes in points, in displayed orientation.
    pub fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    /// The file this session was opened from.
    pub fn path(&self) -> &Path {
        &self.original
    }

    /// Handle that advances the render generation without locking the session.
    pub fn generation(&self) -> RenderGeneration {
        self.generation.clone()
    }

    /// Whether a process is running (a failed one restarts on the next request).
    pub const fn is_running(&self) -> bool {
        self.process.is_some()
    }

    pub(super) fn page_count(&self) -> u32 {
        u32::try_from(self.pages.len()).unwrap_or(u32::MAX)
    }

    pub(super) const fn tool_ref(&self) -> &PagedDocumentTool {
        &self.tool
    }

    pub(super) const fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    const fn next_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    /// Starts the process and opens the snapshot if no process is running.
    fn ensure_process(&mut self) -> Result<&mut Process, ExtensionError> {
        if self.process.is_none() {
            let mut process = Process::start(self.tool.binary())?;
            let id = self.next_id();
            let request = PagedRequest::Open {
                id,
                source: self.snapshot.clone(),
            };
            let pages = match process.call(&request, self.tool.timeouts().open) {
                Ok(PagedResponse::Opened { pages, .. }) => pages,
                Ok(PagedResponse::Error { message, .. }) => {
                    let _ = process.abandon().wait();
                    return Err(ExtensionError::Provider(message));
                }
                Ok(_) => {
                    let _ = process.abandon().wait();
                    return Err(ExtensionError::InvalidResponse);
                }
                Err(error) => {
                    let _ = process.abandon().wait();
                    return Err(error);
                }
            };
            let valid = !pages.is_empty()
                && pages.len() <= MAX_PAGES
                && pages.iter().all(|page| page.is_valid())
                && (self.pages.is_empty() || self.pages == pages);
            if !valid {
                let _ = process.abandon().wait();
                return Err(ExtensionError::InvalidResponse);
            }
            self.pages = pages;
            self.process = Some(process);
        }
        self.process.as_mut().ok_or(ExtensionError::InvalidResponse)
    }

    /// Sends one request; kills the process on a timeout, protocol error, or exit. Failures go
    /// to the extension's log.
    pub(super) fn call(
        &mut self,
        build: impl FnOnce(u64) -> PagedRequest,
        timeout: Duration,
    ) -> Result<PagedResponse, ExtensionError> {
        let result = self.call_logged(build, timeout);
        if let Err(error) = &result {
            self.tool.binary().record_error(error);
        }
        result
    }

    fn call_logged(
        &mut self,
        build: impl FnOnce(u64) -> PagedRequest,
        timeout: Duration,
    ) -> Result<PagedResponse, ExtensionError> {
        self.ensure_process()?;
        let request = build(self.next_id());
        let process = self
            .process
            .as_mut()
            .ok_or(ExtensionError::InvalidResponse)?;
        match process.call(&request, timeout) {
            Ok(PagedResponse::Error { message, .. }) => Err(ExtensionError::Provider(message)),
            Ok(response) => Ok(response),
            // Nothing was sent, so the process is still in step with the host.
            Err(error @ ExtensionError::Request(_)) => Err(error),
            Err(error) => {
                self.fail();
                Err(error)
            }
        }
    }

    /// Kills the current process; the next request starts a new one on the same snapshot.
    pub(super) fn fail(&mut self) {
        if let Some(process) = self.process.take() {
            let mut child = process.abandon();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }

    pub(super) fn scratch_dir(&self) -> Result<&Path, ExtensionError> {
        self.directory
            .as_ref()
            .map(TempDir::path)
            .ok_or(ExtensionError::InvalidResponse)
    }

    /// Renders a page unless `generation` is outdated, in which case it returns `Ok(None)`
    /// without contacting the extension.
    ///
    /// # Errors
    /// Fails for invalid requests, extension errors, and renders that break the limits.
    pub fn render(
        &mut self,
        request: RenderRequest,
        generation: u64,
    ) -> Result<Option<RenderedPage>, ExtensionError> {
        if self.generation.is_stale(generation) {
            return Ok(None);
        }
        let page = usize::try_from(request.page)
            .ok()
            .and_then(|index| self.pages.get(index))
            .copied()
            .ok_or_else(|| ExtensionError::Provider("This page does not exist".into()))?;
        if !request.scale.is_finite() || request.scale <= 0.0 {
            return Err(ExtensionError::Provider("Invalid zoom".into()));
        }
        let (full_width, full_height) = render_output_size(page, request.rotation, request.scale);
        let expected = match request.clip {
            Some(clip) if clip.fits(full_width, full_height) => (clip.width, clip.height),
            Some(_) => return Err(ExtensionError::Provider("Invalid render tile".into())),
            None => (full_width, full_height),
        };
        if render_buffer_len(expected.0, expected.1).is_none() {
            return Err(ExtensionError::Provider(
                "The page is too large to render at this zoom".into(),
            ));
        }
        let output = tempfile::Builder::new()
            .prefix("render-")
            .tempfile_in(self.scratch_dir()?)?
            .into_temp_path();
        let path = output.to_path_buf();
        let response = self.call(
            |id| PagedRequest::Render {
                id,
                page: request.page,
                rotation: request.rotation,
                scale: request.scale,
                clip: request.clip,
                output: path,
            },
            self.tool.timeouts().request,
        )?;
        let PagedResponse::Rendered { width, height, .. } = response else {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        };
        let size_ok = width.abs_diff(expected.0) <= 1 && height.abs_diff(expected.1) <= 1;
        let Some(bytes) = render_buffer_len(width, height).filter(|_| size_ok) else {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        };
        let bgra = read_exact_file(&output, bytes).inspect_err(|_| self.fail())?;
        Ok(Some(RenderedPage {
            width,
            height,
            bgra,
        }))
    }

    /// Returns the page's text layer.
    ///
    /// # Errors
    /// Fails for a missing page, extension errors, or invalid boxes.
    pub fn text(&mut self, page: u32) -> Result<Vec<TextChar>, ExtensionError> {
        if page >= self.page_count() {
            return Err(ExtensionError::Provider("This page does not exist".into()));
        }
        let response = self.call(
            |id| PagedRequest::Text { id, page },
            self.tool.timeouts().request,
        )?;
        let PagedResponse::Text { chars, .. } = response else {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        };
        let valid = chars.iter().all(|entry| {
            entry
                .rect
                .is_none_or(|rect| rect.iter().all(|value| value.is_finite()))
        });
        if !valid {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(chars)
    }

    /// Searches one chunk of pages starting at `start_page`.
    ///
    /// # Errors
    /// Fails for an empty or overlong query, extension errors, or invalid results.
    pub fn search(
        &mut self,
        query: &str,
        match_case: bool,
        start_page: u32,
    ) -> Result<SearchChunk, ExtensionError> {
        let page_count = self.page_count();
        if query.is_empty() || query.chars().count() > MAX_QUERY_CHARS || start_page >= page_count {
            return Err(ExtensionError::Provider("Invalid search".into()));
        }
        let query = query.to_owned();
        let response = self.call(
            |id| PagedRequest::Search {
                id,
                query,
                match_case,
                start_page,
                max_pages: SEARCH_CHUNK_PAGES,
            },
            self.tool.timeouts().request,
        )?;
        let PagedResponse::Matches {
            hits, next_page, ..
        } = response
        else {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        };
        if !valid_matches(&hits, next_page, start_page, SEARCH_CHUNK_PAGES, page_count) {
            self.fail();
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(SearchChunk { hits, next_page })
    }

    /// Asks the process to exit, waits briefly, kills it, and deletes the snapshot.
    /// Blocks for up to the close timeout; call from a background task.
    pub fn close(mut self) {
        if let Some(process) = self.process.take() {
            let id = self.next_id();
            process.close(&PagedRequest::Close { id }, self.tool.timeouts().close);
        }
        drop(self.directory.take());
    }
}

impl Drop for PagedSession {
    fn drop(&mut self) {
        let child = self.process.take().map(Process::abandon);
        let directory = self.directory.take();
        if child.is_none() && directory.is_none() {
            return;
        }
        std::thread::spawn(move || {
            if let Some(mut child) = child {
                let _ = child.wait();
            }
            drop(directory);
        });
    }
}

/// Reads a render file that must hold exactly `expected` bytes.
fn read_exact_file(path: &Path, expected: u64) -> Result<Vec<u8>, ExtensionError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() != expected {
        return Err(ExtensionError::InvalidResponse);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(expected).unwrap_or(0));
    fs::File::open(path)?
        .take(expected + 1)
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).ok() != Some(expected) {
        return Err(ExtensionError::InvalidResponse);
    }
    Ok(bytes)
}
