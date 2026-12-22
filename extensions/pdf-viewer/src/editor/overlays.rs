//! Overlay shapes the host draws above the tiles: picked pages, the picked highlight, the text
//! selection and search matches. They follow the pointer without a tile round trip.

use creso_extension_api::editors::{CanvasUpdate, MAX_OVERLAYS, Overlay, Region, Tone};

use super::PdfEditor;
use crate::model::SearchHit;
use crate::selection::line_boxes;

/// Pages around the view whose selection is drawn (a select-all spans every page).
const SELECTION_PAGES: usize = 3;

const fn rect(region: Region, tone: Tone, filled: bool) -> Overlay {
    Overlay::Rect {
        region,
        tone,
        filled,
    }
}

impl PdfEditor {
    /// The overlays for the current state, and `reveal` to scroll to.
    pub(crate) fn canvas_update(&mut self, reveal: Option<Region>) -> CanvasUpdate {
        let view_events =
            self.selection.is_some_and(|s| !s.is_empty()) || !self.search.hits().is_empty();
        let mut update = CanvasUpdate::new()
            .with_view_events(view_events)
            .with_overlays(self.overlays());
        update.reveal = reveal;
        update
    }

    fn overlays(&mut self) -> Vec<Overlay> {
        let mut shapes = Vec::new();
        for index in &self.selected_pages {
            if let Some(region) = self.page_region(*index) {
                shapes.push(rect(region, Tone::Accent, false));
            }
        }
        if let Some(id) = self.selected_highlight {
            let picked = self
                .edits
                .highlights()
                .iter()
                .find(|highlight| highlight.id == id)
                .map(|highlight| (highlight.source, highlight.quads.clone()));
            if let Some((source, quads)) = picked {
                for index in self.display_indices(source) {
                    shapes.extend(
                        quads
                            .iter()
                            .filter_map(|quad| self.region(index, *quad))
                            .map(|region| rect(region, Tone::Accent, false)),
                    );
                }
            }
        }
        self.search_shapes(&mut shapes);
        shapes.truncate(MAX_OVERLAYS);
        shapes
    }

    /// Display indices that show source page `source` (one, or none once deleted).
    pub(crate) fn display_indices(&self, source: u32) -> Vec<usize> {
        self.edits
            .pages()
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.source == source)
            .map(|(index, _)| index)
            .collect()
    }

    fn selection_shapes(&mut self, shapes: &mut Vec<Overlay>) {
        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return;
        };
        let near =
            self.view_page.saturating_sub(SELECTION_PAGES)..=self.view_page + SELECTION_PAGES;
        let (start, end) = selection.ordered();
        let wanted = |page: usize| near.contains(&page) || page == start.page || page == end.page;
        let mut pages = self.selection_texts(selection, wanted, |_| {});
        pages.sort_unstable_by_key(|(page, _, _)| page.abs_diff(self.view_page));
        for (page, range, chars) in pages {
            if shapes.len() >= MAX_OVERLAYS {
                break;
            }
            for line in line_boxes(&chars, range) {
                if let Some(region) = self.region(page, line) {
                    shapes.push(rect(region, Tone::Accent, true));
                }
            }
        }
    }

    /// The boxes of a match on every display page showing it.
    pub(crate) fn hit_regions(&mut self, hit: SearchHit) -> Vec<Region> {
        let Ok(chars) = self.text_of(hit.page) else {
            return Vec::new();
        };
        let start = usize::try_from(hit.start).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::try_from(hit.len).unwrap_or(0));
        let lines = line_boxes(&chars, start..end);
        let this: &Self = self;
        this.display_indices(hit.page)
            .into_iter()
            .flat_map(|index| {
                lines
                    .iter()
                    .filter_map(move |line| this.region(index, *line))
            })
            .collect()
    }

    /// The current match, then the selection, then the other matches while room is left, so a
    /// large selection never pushes out the match Find moved to.
    fn search_shapes(&mut self, shapes: &mut Vec<Overlay>) {
        let current = self.search.active_hit();
        if let Some(hit) = current {
            for region in self.hit_regions(hit) {
                shapes.push(rect(region, Tone::Warning, true));
            }
        }
        self.selection_shapes(shapes);
        // The other matches, nearest to the view first, while room is left.
        if self.search.hits().is_empty() {
            return;
        }
        let count = self.edits.pages().len();
        let center = self.view_page.min(count.saturating_sub(1));
        for distance in 0..count {
            let left = center.checked_sub(distance);
            let right = (distance > 0 && center + distance < count).then_some(center + distance);
            for index in [left, right].into_iter().flatten() {
                let Some(source) = self.edits.pages().get(index).map(|page| page.source) else {
                    continue;
                };
                if self.search.hits_on(source).next().is_none() {
                    continue;
                }
                let Ok(chars) = self.text_of(source) else {
                    continue;
                };
                for (active, hit) in self.search.hits_on(source) {
                    if active {
                        continue;
                    }
                    let start = usize::try_from(hit.start).unwrap_or(usize::MAX);
                    let end = start.saturating_add(usize::try_from(hit.len).unwrap_or(0));
                    for line in line_boxes(&chars, start..end) {
                        if let Some(region) = self.region(index, line) {
                            shapes.push(rect(region, Tone::Highlight, true));
                            if shapes.len() >= MAX_OVERLAYS {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Source pages in display order.
    pub(crate) fn display_order(&self) -> Vec<u32> {
        self.edits
            .pages()
            .iter()
            .map(|entry| entry.source)
            .collect()
    }
}
