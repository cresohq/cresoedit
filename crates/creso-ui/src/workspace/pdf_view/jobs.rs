//! The request queue of one PDF tab. The extension handles one request at a time, so the tab
//! sends the most useful next request: a save first, then text a selection or search waits for,
//! then renders of the current generation (visible pages first), then the next search chunk.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use creso_extensions::ExtensionError;
use creso_extensions::paged_api::{
    Markup, RenderRequest, SavePage, SaveTarget, SearchChunk, TextChar,
};
use gpui_kit::RenderImage;

use super::backend::{PdfBackend, to_image};
use super::cache::BitmapKey;

/// One render request with its cache key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RenderJob {
    pub(crate) key: BitmapKey,
    pub(crate) request: RenderRequest,
    pub(crate) generation: u64,
}

/// A save with everything it needs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SaveJob {
    pub(crate) pages: Vec<SavePage>,
    pub(crate) markup: Vec<Markup>,
    pub(crate) target: SaveTarget,
    pub(crate) close_after: bool,
}

/// Work for the background executor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Job {
    Save(SaveJob),
    Text(u32),
    Render(RenderJob),
    Search {
        generation: u64,
        query: String,
        match_case: bool,
        start: u32,
    },
}

/// A finished save: the written path and its size and modification time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Saved {
    pub(crate) path: PathBuf,
    pub(crate) stamp: Option<(u64, std::time::SystemTime)>,
}

/// What a job produced.
pub(crate) enum JobResult {
    Save(SaveJob, Result<Saved, ExtensionError>),
    Text(u32, Result<Vec<TextChar>, ExtensionError>),
    Render(
        RenderJob,
        Result<Option<(Arc<RenderImage>, u64)>, ExtensionError>,
    ),
    Search(u64, Result<SearchChunk, ExtensionError>),
}

impl Job {
    /// Runs the job against the open document. Blocks; call on the background executor.
    #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
    pub(crate) fn run(self, backend: &mut dyn PdfBackend) -> JobResult {
        match self {
            Self::Save(job) => {
                let result = backend
                    .save(job.pages.clone(), job.markup.clone(), &job.target)
                    .map(|path| {
                        let stamp = std::fs::metadata(&path)
                            .ok()
                            .and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
                        Saved { path, stamp }
                    });
                JobResult::Save(job, result)
            }
            Self::Text(page) => JobResult::Text(page, backend.text(page)),
            Self::Render(job) => {
                let result = backend.render(job.request, job.generation).map(|page| {
                    page.and_then(|page| {
                        let bytes = u64::try_from(page.bgra.len()).unwrap_or(u64::MAX);
                        to_image(page).map(|image| (image, bytes))
                    })
                });
                JobResult::Render(job, result)
            }
            Self::Search {
                generation,
                query,
                match_case,
                start,
            } => JobResult::Search(generation, backend.search(&query, match_case, start)),
        }
    }
}

/// Pending work, at most one search chunk at a time.
#[derive(Debug, Default)]
pub(crate) struct JobQueue {
    save: Option<SaveJob>,
    /// The file changed on disk; reopen once the running request is done.
    reload: bool,
    text: VecDeque<u32>,
    renders: VecDeque<RenderJob>,
    search: Option<(u64, String, bool, u32)>,
}

impl JobQueue {
    pub(crate) fn queue_save(&mut self, job: SaveJob) {
        self.save = Some(job);
    }

    /// Removes a queued save that has not been sent.
    pub(crate) const fn take_save(&mut self) -> Option<SaveJob> {
        self.save.take()
    }

    pub(crate) const fn request_reload(&mut self) {
        self.reload = true;
    }

    /// Whether a reload was requested (and clears the request).
    pub(crate) const fn take_reload(&mut self) -> bool {
        std::mem::replace(&mut self.reload, false)
    }

    /// Asks for a page's text once.
    pub(crate) fn queue_text(&mut self, page: u32) {
        if !self.text.contains(&page) {
            self.text.push_back(page);
        }
    }

    /// Replaces queued renders with `jobs` (in priority order); older ones are dropped unsent.
    pub(crate) fn replace_renders(&mut self, jobs: impl IntoIterator<Item = RenderJob>) {
        self.renders = jobs.into_iter().collect();
    }

    /// Queues the next search chunk, replacing an older one.
    pub(crate) fn queue_search(
        &mut self,
        generation: u64,
        query: String,
        match_case: bool,
        start: u32,
    ) {
        self.search = Some((generation, query, match_case, start));
    }

    pub(crate) fn clear_search(&mut self) {
        self.search = None;
    }

    /// Drops everything except a pending save.
    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.renders.clear();
        self.search = None;
    }

    /// The next job, if any.
    pub(crate) fn next(&mut self) -> Option<Job> {
        if let Some(save) = self.save.take() {
            return Some(Job::Save(save));
        }
        if let Some(page) = self.text.pop_front() {
            return Some(Job::Text(page));
        }
        if let Some(render) = self.renders.pop_front() {
            return Some(Job::Render(render));
        }
        self.search
            .take()
            .map(|(generation, query, match_case, start)| Job::Search {
                generation,
                query,
                match_case,
                start,
            })
    }
}

#[cfg(test)]
mod tests {
    use creso_extensions::paged_api::PageRotation;

    use super::*;

    fn render(source: u32, generation: u64) -> RenderJob {
        RenderJob {
            key: BitmapKey {
                session: 1,
                source,
                rotation: PageRotation::None,
                scale_milli: 2000,
                tile: None,
            },
            request: RenderRequest {
                page: source,
                rotation: PageRotation::None,
                scale: 2.0,
                clip: None,
            },
            generation,
        }
    }

    #[test]
    fn saves_then_text_then_renders_then_search() {
        let mut queue = JobQueue::default();
        queue.queue_search(1, "q".into(), false, 0);
        queue.replace_renders([render(0, 1), render(1, 1)]);
        queue.queue_text(4);
        queue.queue_text(4);
        queue.queue_save(SaveJob {
            pages: Vec::new(),
            markup: Vec::new(),
            target: SaveTarget::InPlace,
            close_after: false,
        });
        assert!(matches!(queue.next(), Some(Job::Save(_))));
        assert_eq!(queue.next(), Some(Job::Text(4)));
        assert_eq!(queue.next(), Some(Job::Render(render(0, 1))));
        // A scroll replaces the queued renders before they are sent.
        queue.replace_renders([render(7, 2)]);
        assert_eq!(queue.next(), Some(Job::Render(render(7, 2))));
        assert!(matches!(queue.next(), Some(Job::Search { start: 0, .. })));
        assert_eq!(queue.next(), None);
        queue.queue_text(1);
        queue.request_reload();
        queue.clear();
        assert_eq!(queue.next(), None);
        assert!(
            queue.take_reload(),
            "a reload survives clearing the requests"
        );
        assert!(!queue.take_reload());
    }
}
