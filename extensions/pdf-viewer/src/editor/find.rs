//! Find in the PDF and Go to Page, both through toolbar prompts.
//!
//! A search reads pages until it runs out of time ([`SEARCH_BUDGET`]), so a long document never
//! holds up the tiles; the next Enter carries on where it stopped (`3 of 12+`).

use std::time::{Duration, Instant};

use creso_extension_api::editors::Effect;

use super::PdfEditor;
use crate::search::find;

/// How long one Enter may search before it answers.
const SEARCH_BUDGET: Duration = Duration::from_millis(1500);
/// Longest query in characters.
const MAX_QUERY_CHARS: usize = 512;

impl PdfEditor {
    /// Enter in the Find field: a new query searches from the start, the same one steps to the
    /// next match (previous with Shift).
    pub(super) fn find(&mut self, query: &str, backwards: bool) -> Effect {
        let query: String = query.chars().take(MAX_QUERY_CHARS).collect();
        let order = self.display_order();
        let fresh = query != self.search.query() || self.match_case != self.search.match_case();
        if fresh {
            self.search.start(&query, self.match_case);
            self.continue_search(&order);
            if backwards {
                self.search.step(false, &order);
            }
        } else {
            self.continue_search(&order);
            self.search.step(!backwards, &order);
        }
        self.search_effect()
    }

    /// Searches further pages of the current query until the budget is spent.
    fn continue_search(&mut self, order: &[u32]) {
        let started = Instant::now();
        let generation = self.search.generation();
        let count = u32::try_from(self.pdf.pages().len()).unwrap_or(u32::MAX);
        while let Some(page) = self.search.pending_page() {
            let hits = match self.text_of(page) {
                Ok(chars) => find(&chars, page, self.search.query(), self.match_case),
                Err(error) => {
                    log_skipped(&error);
                    Vec::new()
                }
            };
            let next = page.checked_add(1).filter(|next| *next < count);
            self.search.add_chunk(generation, hits, next, order);
            if started.elapsed() >= SEARCH_BUDGET {
                break;
            }
        }
    }

    /// Shows the current match: overlays, scroll, and the count next to the field.
    fn search_effect(&mut self) -> Effect {
        let order = self.display_order();
        let current = self.search.current(&order).map(|(_, hit)| hit);
        let reveal = current.and_then(|hit| self.hit_regions(hit).first().copied());
        Effect {
            canvas: Some(self.canvas_update(reveal)),
            prompt_message: Some(self.search.label(&order)),
            ..Effect::default()
        }
    }

    /// Match case turned on or off: the current query runs again.
    pub(super) fn toggle_match_case(&mut self) -> Effect {
        self.match_case = !self.match_case;
        let query = self.search.query().to_owned();
        let mut effect = if query.is_empty() {
            Effect::default()
        } else {
            self.find(&query, false)
        };
        effect.layout = Some(self.layout());
        effect
    }

    /// Clears the matches (Escape).
    pub(super) fn clear_search(&mut self) {
        self.search.start("", self.match_case);
    }

    /// Enter in the Go to Page field.
    pub(super) fn go_to(&mut self, text: &str) -> Effect {
        let count = self.edits.pages().len();
        match text.trim().parse::<usize>() {
            Ok(page) if (1..=count).contains(&page) => self.reveal_page(page - 1),
            _ => Effect {
                message: Some(format!("Enter a page number from 1 to {count}")),
                ..Effect::default()
            },
        }
    }

    /// Scrolls to the top of display page `index`.
    pub(super) fn reveal_page(&mut self, index: usize) -> Effect {
        let reveal = self.page_region(index);
        Effect {
            canvas: Some(self.canvas_update(reveal)),
            ..Effect::default()
        }
    }
}

/// Logs a page whose text could not be read; the search goes on with the next page.
fn log_skipped(error: &str) {
    use std::io::Write as _;
    // The host copies stderr into the extension's log.
    writeln!(std::io::stderr().lock(), "search skipped a page: {error}").ok();
}
