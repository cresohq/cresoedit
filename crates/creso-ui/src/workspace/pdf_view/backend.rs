//! What a PDF tab needs from an open document, so the perf harness can use a fake one.

use std::path::PathBuf;
use std::sync::Arc;

use creso_extensions::ExtensionError;
use creso_extensions::paged_api::{
    Markup, PageSize, PagedSession, RenderGeneration, RenderRequest, RenderedPage, SavePage,
    SaveTarget, SearchChunk, TextChar,
};
use gpui_kit::RenderImage;

/// An open document. Calls block; they run on the background executor, one at a time.
pub(crate) trait PdfBackend: Send {
    fn pages(&self) -> &[PageSize];
    /// `Ok(None)` when `generation` is outdated and nothing was rendered.
    fn render(
        &mut self,
        request: RenderRequest,
        generation: u64,
    ) -> Result<Option<RenderedPage>, ExtensionError>;
    fn text(&mut self, page: u32) -> Result<Vec<TextChar>, ExtensionError>;
    fn search(
        &mut self,
        query: &str,
        match_case: bool,
        start_page: u32,
    ) -> Result<SearchChunk, ExtensionError>;
    fn save(
        &mut self,
        pages: Vec<SavePage>,
        markup: Vec<Markup>,
        target: &SaveTarget,
    ) -> Result<PathBuf, ExtensionError>;
    /// Handle that marks renders queued for older generations as outdated.
    fn generation(&self) -> RenderGeneration;
    /// Ends the process and removes temporary files; may block for a moment.
    fn close(self: Box<Self>);
}

impl PdfBackend for PagedSession {
    fn pages(&self) -> &[PageSize] {
        Self::pages(self)
    }

    fn render(
        &mut self,
        request: RenderRequest,
        generation: u64,
    ) -> Result<Option<RenderedPage>, ExtensionError> {
        Self::render(self, request, generation)
    }

    fn text(&mut self, page: u32) -> Result<Vec<TextChar>, ExtensionError> {
        Self::text(self, page)
    }

    fn search(
        &mut self,
        query: &str,
        match_case: bool,
        start_page: u32,
    ) -> Result<SearchChunk, ExtensionError> {
        Self::search(self, query, match_case, start_page)
    }

    fn save(
        &mut self,
        pages: Vec<SavePage>,
        markup: Vec<Markup>,
        target: &SaveTarget,
    ) -> Result<PathBuf, ExtensionError> {
        Self::save(self, pages, markup, target)
    }

    fn generation(&self) -> RenderGeneration {
        Self::generation(self)
    }

    fn close(self: Box<Self>) {
        Self::close(*self);
    }
}

/// Wraps rendered pixels for GPUI without copying them.
pub(crate) fn to_image(page: RenderedPage) -> Option<Arc<RenderImage>> {
    image::RgbaImage::from_raw(page.width, page.height, page.bgra)
        .map(|buffer| Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// A document without an extension process, for the render-count harness.
#[cfg(test)]
pub(crate) struct FakeBackend {
    pub(crate) pages: Vec<PageSize>,
    pub(crate) generation: RenderGeneration,
}

#[cfg(test)]
impl FakeBackend {
    pub(crate) fn letter_pages(count: usize) -> Self {
        Self {
            pages: vec![
                PageSize {
                    width: 612.0,
                    height: 792.0,
                };
                count
            ],
            generation: RenderGeneration::default(),
        }
    }
}

#[cfg(test)]
impl PdfBackend for FakeBackend {
    fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    fn render(
        &mut self,
        request: RenderRequest,
        generation: u64,
    ) -> Result<Option<RenderedPage>, ExtensionError> {
        if self.generation.is_stale(generation) {
            return Ok(None);
        }
        let page = self
            .pages
            .get(request.page as usize)
            .copied()
            .ok_or(ExtensionError::InvalidResponse)?;
        let (width, height) = request.clip.map_or_else(
            || {
                creso_extensions::paged_api::render_output_size(
                    page,
                    request.rotation,
                    request.scale,
                )
            },
            |clip| (clip.width, clip.height),
        );
        let bytes = usize::try_from(u64::from(width) * u64::from(height) * 4)
            .map_err(|_| ExtensionError::InvalidResponse)?;
        Ok(Some(RenderedPage {
            width,
            height,
            bgra: vec![0xFF; bytes],
        }))
    }

    fn text(&mut self, _page: u32) -> Result<Vec<TextChar>, ExtensionError> {
        Ok(Vec::new())
    }

    fn search(
        &mut self,
        _query: &str,
        _match_case: bool,
        _start_page: u32,
    ) -> Result<SearchChunk, ExtensionError> {
        Ok(SearchChunk {
            hits: Vec::new(),
            next_page: None,
        })
    }

    fn save(
        &mut self,
        _pages: Vec<SavePage>,
        _markup: Vec<Markup>,
        _target: &SaveTarget,
    ) -> Result<PathBuf, ExtensionError> {
        Err(ExtensionError::Provider(
            "The fake document cannot be saved".into(),
        ))
    }

    fn generation(&self) -> RenderGeneration {
        self.generation.clone()
    }

    fn close(self: Box<Self>) {}
}
