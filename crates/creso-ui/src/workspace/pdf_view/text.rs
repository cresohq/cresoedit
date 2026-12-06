//! Page text: loaded lazily (visible pages, once a selection or search starts), copy, Select
//! All, highlights from the selection, and search results.

use std::collections::HashMap;
use std::sync::Arc;

use creso_extensions::ExtensionError;
use creso_extensions::paged_api::{SearchChunk, SearchHit, TextChar};
use gpui_kit::{ClipboardItem, Context};

use super::selection::{Selection, TextPoint, line_boxes, selected_text};
use super::{PdfView, render};

/// Page text by source page, loaded once a selection or search needs it.
#[derive(Debug, Default)]
pub(super) struct TextLayer {
    pub(super) pages: HashMap<u32, Arc<[TextChar]>>,
    /// Text is requested for visible pages (after the first selection or search).
    pub(super) enabled: bool,
    /// Select All waits for every page's text; Copy may wait for it too.
    pub(super) select_all_pending: bool,
    pub(super) copy_pending: bool,
}

impl PdfView {
    /// Starts loading text for the visible pages (first selection or search).
    pub(super) fn enable_text(&mut self, cx: &mut Context<'_, Self>) {
        if !self.text.enabled {
            self.text.enabled = true;
            self.request_visible(cx);
        }
    }

    pub(super) fn finish_text(
        &mut self,
        page: u32,
        result: Result<Vec<TextChar>, ExtensionError>,
        cx: &mut Context<'_, Self>,
    ) {
        match result {
            Ok(chars) => {
                self.text.pages.insert(page, Arc::from(chars));
            }
            Err(error) => {
                // Keep an empty layer so the page is not requested again and again.
                self.text.pages.insert(page, Arc::from(Vec::new()));
                self.banner = Some(render::Banner::error(error.to_string(), false));
            }
        }
        if self.text.select_all_pending && self.all_text_loaded() {
            self.text.select_all_pending = false;
            self.apply_select_all();
        }
        if self.text.copy_pending && !self.text.select_all_pending {
            self.text.copy_pending = false;
            self.copy_selection(cx);
        }
        cx.notify();
    }

    fn all_text_loaded(&self) -> bool {
        self.edits
            .pages()
            .iter()
            .all(|entry| self.text.pages.contains_key(&entry.source))
    }

    /// Characters of the page at display `index`, if loaded.
    fn chars_at(&self, index: usize) -> Option<&[TextChar]> {
        let source = self.source_at(index)?;
        self.text.pages.get(&source).map(AsRef::as_ref)
    }

    /// Copies the selection; waits for text that Select All is still loading.
    pub(super) fn copy_selection(&mut self, cx: &Context<'_, Self>) {
        if self.text.select_all_pending {
            self.text.copy_pending = true;
            return;
        }
        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return;
        };
        let ranges = selection.page_ranges(|index| self.chars_at(index).map(<[TextChar]>::len));
        let text = selected_text(&ranges, |index| self.chars_at(index));
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Selects the whole document; text of every page loads in the background first.
    pub(super) fn select_all(&mut self, cx: &mut Context<'_, Self>) {
        if self.edits.pages().is_empty() {
            return;
        }
        self.text.enabled = true;
        if self.all_text_loaded() {
            self.apply_select_all();
            cx.notify();
            return;
        }
        self.text.select_all_pending = true;
        let missing: Vec<u32> = self
            .edits
            .pages()
            .iter()
            .map(|entry| entry.source)
            .filter(|source| !self.text.pages.contains_key(source))
            .collect();
        for source in missing {
            self.queue.queue_text(source);
        }
        self.pump(cx);
        cx.notify();
    }

    fn apply_select_all(&mut self) {
        let last = self.edits.pages().len().saturating_sub(1);
        let end = self.chars_at(last).map_or(0, <[TextChar]>::len);
        self.selection = Some(Selection {
            anchor: TextPoint { page: 0, caret: 0 },
            head: TextPoint {
                page: last,
                caret: end,
            },
        });
    }

    /// Turns the selection into highlights (one box per line) as one undo step.
    pub(super) fn highlight_selection(&mut self, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return;
        };
        let ranges = selection.page_ranges(|index| self.chars_at(index).map(<[TextChar]>::len));
        let marks: Vec<(u32, Vec<[f32; 4]>)> = ranges
            .into_iter()
            .filter_map(|(index, range)| {
                let source = self.source_at(index)?;
                let quads = line_boxes(self.chars_at(index)?, range);
                (!quads.is_empty()).then_some((source, quads))
            })
            .collect();
        if self
            .edits
            .add_highlights(marks, self.highlight_color)
            .is_ok()
        {
            self.after_edit(cx);
        }
    }

    /// Searches again with the current query (after a new session or a query change).
    pub(super) fn restart_search(&mut self) {
        let query = self.search.query().to_owned();
        let match_case = self.search.match_case();
        self.start_search_with(&query, match_case);
    }

    pub(super) fn start_search_with(&mut self, query: &str, match_case: bool) {
        let generation = self.search.start(query, match_case);
        self.queue.clear_search();
        if let Some(start) = self.search.pending_page() {
            self.text.enabled = true;
            self.queue
                .queue_search(generation, query.to_owned(), match_case, start);
        }
    }

    pub(super) fn finish_search(
        &mut self,
        generation: u64,
        result: Result<SearchChunk, ExtensionError>,
        cx: &mut Context<'_, Self>,
    ) {
        let had_current = self.search.current(&self.display_order()).is_some();
        match result {
            Ok(chunk) => {
                let order = self.display_order();
                if self
                    .search
                    .add_chunk(generation, chunk.hits, chunk.next_page, &order)
                    && let Some(start) = self.search.pending_page()
                {
                    let query = self.search.query().to_owned();
                    let match_case = self.search.match_case();
                    self.queue
                        .queue_search(generation, query, match_case, start);
                }
            }
            Err(error) => {
                if generation == self.search.generation() {
                    self.search.stop();
                    self.banner = Some(render::Banner::error(error.to_string(), false));
                }
            }
        }
        if !had_current && let Some((_, hit)) = self.search.current(&self.display_order()) {
            self.reveal_hit(hit, cx);
        }
        cx.notify();
    }

    /// Moves to the next or previous match and scrolls it into view.
    pub(super) fn step_search(&mut self, forward: bool, cx: &mut Context<'_, Self>) {
        let order = self.display_order();
        if let Some(hit) = self.search.step(forward, &order) {
            self.reveal_hit(hit, cx);
        }
        cx.notify();
    }

    /// Scrolls the page of `hit` into view and loads its text for the highlight boxes.
    fn reveal_hit(&mut self, hit: SearchHit, cx: &mut Context<'_, Self>) {
        let Some(index) = self
            .display_order()
            .iter()
            .position(|page| *page == hit.page)
        else {
            return;
        };
        if !self.text.pages.contains_key(&hit.page) {
            self.queue.queue_text(hit.page);
        }
        let page_range = {
            let sizes = self.display_sizes();
            let (scroll_top, viewport_height) = (self.view.scroll.1, self.view.viewport[3]);
            let layout = self.view.layout(self.edit_revision, &sizes);
            layout.visible_range(scroll_top, viewport_height)
        };
        if page_range.contains(&index) {
            self.pump(cx);
        } else {
            self.go_to_page(index, cx);
        }
    }
}
