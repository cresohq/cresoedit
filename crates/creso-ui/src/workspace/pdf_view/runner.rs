//! Sends queued requests one at a time and applies their results.

use std::collections::HashSet;
use std::ops::Range;

use creso_extensions::paged_api::{PageSize, RenderRequest, render_output_size};
use gpui_kit::Context;

use super::cache::BitmapKey;
use super::jobs::{JobResult, RenderJob};
use super::layout::{TILE_SIDE, plan_tiles};
use super::{PdfView, Phase, render, tabs};

/// Pages beyond the visible ones (±) whose bitmaps a tab keeps.
const KEEP_MARGIN: usize = 4;

impl PdfView {
    /// Page sizes in display order with the user's rotations applied.
    pub(super) fn display_sizes(&self) -> Vec<PageSize> {
        self.edits
            .pages()
            .iter()
            .filter_map(|entry| {
                let size = self.pages.get(entry.source as usize)?;
                Some(size.rotated(entry.rotation))
            })
            .collect()
    }

    /// Source page shown at display `index`.
    pub(super) fn source_at(&self, index: usize) -> Option<u32> {
        self.edits.pages().get(index).map(|entry| entry.source)
    }

    /// Display order as source pages (search and selection map through it).
    pub(super) fn display_order(&self) -> Vec<u32> {
        self.edits
            .pages()
            .iter()
            .map(|entry| entry.source)
            .collect()
    }

    /// Render scale in thousandths for the cache key.
    pub(super) fn scale_milli(&self) -> u32 {
        let scale = self.view.render_scale();
        format!("{:.0}", scale * 1000.0).parse().unwrap_or(1000)
    }

    /// Queues renders for the visible pages (±1) and text the tab needs, then sends the next.
    pub(super) fn request_visible(&mut self, cx: &mut Context<'_, Self>) {
        if self.phase != Phase::Open {
            return;
        }
        self.render_generation = self.generation.bump();
        let sizes = self.display_sizes();
        let layout = self.view.layout(self.edit_revision, &sizes).clone();
        let visible = self.view.visible_range(&layout);
        let wanted = layout.with_margin(&visible, 1);
        let scale = self.view.render_scale();
        let scale_milli = self.scale_milli();
        let mut jobs = Vec::new();
        // Visible pages first, then the neighbours above and below.
        let order = visible
            .clone()
            .chain(wanted.start..visible.start)
            .chain(visible.end..wanted.end);
        for index in order {
            let Some(entry) = self.edits.pages().get(index).copied() else {
                continue;
            };
            let Some(size) = self.pages.get(entry.source as usize).copied() else {
                continue;
            };
            let (width, height) = render_output_size(size, entry.rotation, scale);
            let tiles = if width <= TILE_SIDE && height <= TILE_SIDE {
                vec![None]
            } else if visible.contains(&index) {
                let window = self.view.visible_tile_window(&layout, index);
                plan_tiles(width, height)
                    .into_iter()
                    .filter(|tile| render::intersects(*tile, window))
                    .map(Some)
                    .collect()
            } else {
                Vec::new()
            };
            for tile in tiles {
                let key = BitmapKey {
                    session: self.session,
                    source: entry.source,
                    rotation: entry.rotation,
                    scale_milli,
                    tile: tile.map(|clip| (clip.x, clip.y, clip.width, clip.height)),
                };
                if self.cache.contains(&key) || self.in_flight == Some(key) {
                    continue;
                }
                jobs.push(RenderJob {
                    key,
                    request: RenderRequest {
                        page: entry.source,
                        rotation: entry.rotation,
                        scale,
                        clip: tile,
                    },
                    generation: self.render_generation,
                });
            }
        }
        if self.chrome.panel_open {
            jobs.extend(self.thumbnail_jobs());
        }
        self.queue.replace_renders(jobs);
        self.drop_far_bitmaps(&wanted, cx);
        if self.text.enabled {
            for index in visible {
                if let Some(source) = self.source_at(index)
                    && !self.text.pages.contains_key(&source)
                {
                    self.queue.queue_text(source);
                }
            }
        }
        self.pump(cx);
    }

    /// Thumbnails of the rows the Pages panel shows that are not cached yet.
    fn thumbnail_jobs(&self) -> Vec<RenderJob> {
        self.chrome
            .panel_range
            .clone()
            .filter_map(|index| {
                let key = self.thumbnail_key(index)?;
                if self.cache.contains(&key) || self.in_flight == Some(key) {
                    return None;
                }
                Some(RenderJob {
                    key,
                    request: RenderRequest {
                        page: key.source,
                        rotation: key.rotation,
                        scale: self.thumbnail_zoom(index) * self.view.scale_factor.max(1.0),
                        clip: None,
                    },
                    generation: self.render_generation,
                })
            })
            .collect()
    }

    /// Frees this tab's bitmaps of pages far outside `wanted` (thumbnails stay while shown).
    fn drop_far_bitmaps(&self, wanted: &Range<usize>, cx: &mut Context<'_, Self>) {
        let keep: HashSet<u32> = self
            .edits
            .pages()
            .get(
                wanted.start.saturating_sub(KEEP_MARGIN)
                    ..(wanted.end + KEEP_MARGIN).min(self.edits.pages().len()),
            )
            .unwrap_or_default()
            .iter()
            .map(|entry| entry.source)
            .collect();
        let thumbnails: HashSet<BitmapKey> = if self.chrome.panel_open {
            self.chrome
                .panel_range
                .clone()
                .filter_map(|index| self.thumbnail_key(index))
                .collect()
        } else {
            HashSet::new()
        };
        let session = self.session;
        let dropped = self.cache.remove_where(|key| {
            key.session == session && !keep.contains(&key.source) && !thumbnails.contains(key)
        });
        tabs::drop_images(dropped, cx);
    }

    /// Sends the next queued request unless one is running.
    pub(super) fn pump(&mut self, cx: &mut Context<'_, Self>) {
        if self.busy {
            return;
        }
        if self.queue.take_reload() {
            self.reload_from_disk(cx);
            return;
        }
        let Some(mut backend) = self.backend.take() else {
            return;
        };
        let Some(job) = self.queue.next() else {
            self.backend = Some(backend);
            return;
        };
        self.busy = true;
        self.in_flight = match &job {
            super::jobs::Job::Render(render) => Some(render.key),
            _ => None,
        };
        cx.spawn(async move |this, cx| {
            let (backend, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = job.run(backend.as_mut());
                    (backend, result)
                })
                .await;
            if this.upgrade().is_none() {
                // The tab closed while the request ran.
                cx.background_executor()
                    .spawn(async move { backend.close() })
                    .detach();
                return;
            }
            let returned = this.update(cx, |view, cx| {
                view.busy = false;
                view.in_flight = None;
                if view.phase != Phase::Open {
                    // A save still reports back, so the tab never stays stuck in "Saving…".
                    if let JobResult::Save(job, result) = result {
                        view.finish_save(job.close_after, result, cx);
                    }
                    return Some(backend);
                }
                view.backend = Some(backend);
                view.finish(result, cx);
                view.pump(cx);
                None
            });
            // The document moved on while the request ran: end this process too.
            if let Some(backend) = returned.ok().flatten() {
                cx.background_executor()
                    .spawn(async move { backend.close() })
                    .detach();
            }
        })
        .detach();
    }

    fn finish(&mut self, result: JobResult, cx: &mut Context<'_, Self>) {
        match result {
            JobResult::Render(job, Ok(Some((image, bytes)))) => {
                if job.key.session != self.session {
                    return;
                }
                let session = self.session;
                let sizes = self.display_sizes();
                let layout = self.view.layout(self.edit_revision, &sizes).clone();
                let visible: HashSet<u32> = self
                    .view
                    .visible_range(&layout)
                    .filter_map(|index| self.source_at(index))
                    .collect();
                let evicted = self.cache.insert(job.key, image, bytes, |key| {
                    key.session == session && visible.contains(&key.source)
                });
                tabs::drop_images(evicted, cx);
                self.render_errors = 0;
                cx.notify();
            }
            JobResult::Render(_, Ok(None)) => self.request_visible(cx),
            JobResult::Render(_, Err(error)) => {
                self.render_errors += 1;
                if self.render_errors == 1 {
                    // A crash or timeout restarts the process on the next request.
                    self.request_visible(cx);
                } else {
                    self.queue.replace_renders(Vec::new());
                    self.banner = Some(render::Banner::error(error.to_string(), false));
                    cx.notify();
                }
            }
            JobResult::Text(page, result) => self.finish_text(page, result, cx),
            JobResult::Search(generation, result) => self.finish_search(generation, result, cx),
            JobResult::Save(job, result) => self.finish_save(job.close_after, result, cx),
        }
    }
}
